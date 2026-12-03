//! Dictation for the composer, transcribed locally with Whisper.
//!
//! The microphone is tapped with `AVAudioEngine` while the user talks; when
//! they stop, the recording is resampled to 16 kHz and handed to whisper.cpp
//! (see `crate::whisper`) on a background thread. No audio leaves the Mac.
//!
//! The tap and the transcription thread report back over a channel that the
//! UI drains once a frame, so nothing here blocks the main thread.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
use objc2_avf_audio::{AVAudioEngine, AVAudioInputNode, AVAudioPCMBuffer, AVAudioTime};
use objc2_foundation::{NSBundle, NSLocale, NSString};

use crate::whisper::{self, ModelSpec, Whisper};

/// Longest single dictation. Whisper has no hard limit, but long recordings
/// take a while to transcribe and hold a lot of audio in memory.
const MAX_RECORDING: Duration = Duration::from_secs(5 * 60);
/// No speech for this long at the start ends the session.
const NO_SPEECH_TIMEOUT: Duration = Duration::from_secs(12);
/// This much silence after speech stops recording and transcribes.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(20);
/// Input level that counts as someone talking.
const SPEECH_LEVEL: f32 = 0.06;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VoiceState {
    Idle,
    /// Waiting for the macOS microphone prompt.
    Requesting,
    Listening,
    /// Recording has stopped; Whisper is transcribing.
    Finishing,
}

/// What the composer needs to hear about.
pub enum VoiceEvent {
    Final { target: egui::Id, text: String },
    Failed { message: String, detail: Option<String> },
}

/// Messages from the audio tap and the transcription thread.
enum Msg {
    MicPermission(bool),
    Level(f32),
    Final(String),
    Failed(String),
}

struct Envelope {
    session: u64,
    msg: Msg,
}

pub struct Voice {
    state: VoiceState,
    tx: Sender<Envelope>,
    rx: Receiver<Envelope>,
    ctx: egui::Context,
    whisper: Arc<Whisper>,
    session_id: u64,
    session: Option<Session>,
    target: Option<egui::Id>,
    model: Option<&'static ModelSpec>,
    language: Option<String>,
    prompt: Option<String>,
    mic_ok: Option<bool>,
    /// Smoothed 0..1 input level for the meter.
    level: f32,
    heard: bool,
    started: Option<Instant>,
    last_voice: Instant,
    abort: Arc<AtomicBool>,
    /// Events raised outside `poll`, handed out on the next one.
    pending: Vec<VoiceEvent>,
}

struct Session {
    engine: Retained<AVAudioEngine>,
    input: Retained<AVAudioInputNode>,
    /// Mono samples at `rate`, appended by the tap.
    samples: Arc<Mutex<Vec<f32>>>,
    rate: f64,
    /// The engine copies the tap, but holding the block keeps its captures
    /// alive for as long as the session.
    _tap: RcBlock<dyn Fn(NonNull<AVAudioPCMBuffer>, NonNull<AVAudioTime>)>,
}

impl Session {
    fn stop_audio(&self) {
        // SAFETY: Main-thread teardown of objects this session owns. Stopping
        // twice is harmless.
        unsafe {
            self.engine.stop();
            self.input.removeTapOnBus(0);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop_audio();
    }
}

impl Voice {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Self {
            state: VoiceState::Idle,
            tx,
            rx,
            ctx,
            whisper: Whisper::new(),
            session_id: 0,
            session: None,
            target: None,
            model: None,
            language: None,
            prompt: None,
            mic_ok: None,
            level: 0.0,
            heard: false,
            started: None,
            last_voice: Instant::now(),
            abort: Arc::new(AtomicBool::new(false)),
            pending: Vec::new(),
        }
    }

    /// Model downloads and the loaded model, shared with Settings › Voice.
    pub fn whisper(&self) -> &Arc<Whisper> {
        &self.whisper
    }

    pub fn state(&self) -> VoiceState {
        self.state
    }

    pub fn is_active(&self) -> bool {
        self.state != VoiceState::Idle
    }

    pub fn is_listening(&self) -> bool {
        self.state == VoiceState::Listening
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    /// How long the current recording has run.
    pub fn elapsed(&self) -> Option<Duration> {
        self.started.map(|s| s.elapsed())
    }

    /// The model this session transcribes with.
    pub fn model(&self) -> Option<&'static ModelSpec> {
        self.model
    }

    /// Begin dictating with `model_id`. `language` is a Whisper code such as
    /// `en`, or `None` to let Whisper detect it. `hints` are words to bias
    /// recognition toward (project and file names).
    pub fn start(&mut self, target: egui::Id, model_id: &str, language: Option<String>, hints: Vec<String>) -> Result<(), String> {
        if self.state != VoiceState::Idle {
            return Err("Dictation is already running.".into());
        }
        let Some(model) = whisper::find(model_id).or_else(|| whisper::find(whisper::DEFAULT_MODEL)) else {
            return Err("No speech model is configured. Choose one in Settings › Voice.".into());
        };
        if !whisper::is_installed(model) {
            return Err(format!(
                "Download the Whisper {} model ({}) in Settings › Voice first. It runs entirely on this Mac.",
                model.name,
                whisper::megabytes(model.bytes)
            ));
        }
        if !usage_descriptions_present() {
            return Err(
                "This copy of Palm is missing its microphone permission text. Launch Palm.app (not the bare binary), or copy assets/macos/Info.plist into Palm.app/Contents."
                    .into(),
            );
        }

        self.session_id = self.session_id.wrapping_add(1);
        self.target = Some(target);
        self.model = Some(model);
        self.language = language;
        self.prompt = prompt_from_hints(hints);
        self.level = 0.0;
        self.heard = false;
        self.session = None;
        self.started = None;
        self.abort = Arc::new(AtomicBool::new(false));

        let Some(media) = (unsafe { AVMediaTypeAudio }) else {
            return Err("No microphone input is available on this Mac.".into());
        };
        // SAFETY: `media` is a framework constant.
        let mic = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) };
        self.mic_ok = match mic {
            AVAuthorizationStatus::Authorized => Some(true),
            AVAuthorizationStatus::NotDetermined => None,
            _ => {
                return Err(
                    "Microphone access is off for Palm. Turn it on in System Settings › Privacy & Security › Microphone."
                        .into(),
                )
            }
        };

        // Load the model while the user talks, so stopping is quick.
        self.whisper.preload(model);

        if self.mic_ok == Some(true) {
            self.begin()?;
        } else {
            let session = self.session_id;
            let tx = self.tx.clone();
            let ctx = self.ctx.clone();
            let block = RcBlock::new(move |granted: Bool| {
                let _ = tx.send(Envelope { session, msg: Msg::MicPermission(granted.as_bool()) });
                ctx.request_repaint();
            });
            // SAFETY: The block is a valid completion handler and `media` is
            // one of the two media types the API accepts.
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &block) };
            self.state = VoiceState::Requesting;
        }
        Ok(())
    }

    /// Stop recording and transcribe what was said.
    pub fn stop(&mut self) {
        if self.state != VoiceState::Listening {
            return;
        }
        let Some(session) = self.session.take() else {
            self.cancel();
            return;
        };
        session.stop_audio();
        let raw = session.samples.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
        let rate = session.rate;
        drop(session);

        if !self.heard {
            let mut events = Vec::new();
            self.fail("Didn't catch that", Some("Palm heard only silence. Check the input device in System Settings › Sound, then try again.".into()), &mut events);
            self.report_now(events);
            return;
        }

        self.state = VoiceState::Finishing;
        self.level = 0.0;
        let Some(model) = self.model else {
            self.cancel();
            return;
        };
        let session = self.session_id;
        let (tx, ctx, whisper) = (self.tx.clone(), self.ctx.clone(), self.whisper.clone());
        let (language, prompt, abort) = (self.language.clone(), self.prompt.clone(), self.abort.clone());
        std::thread::Builder::new()
            .name("palm-whisper".into())
            .spawn(move || {
                let audio = whisper::resample_to_16k(&raw, rate);
                drop(raw);
                // Whisper works on 30 s windows and does poorly on very short
                // clips; pad anything under a second with silence.
                let mut audio = audio;
                if audio.len() < whisper::SAMPLE_RATE as usize {
                    audio.resize(whisper::SAMPLE_RATE as usize + whisper::SAMPLE_RATE as usize / 4, 0.0);
                }
                let msg = match whisper.transcribe(model, &audio, language.as_deref(), prompt.as_deref(), abort) {
                    Ok(text) => Msg::Final(text),
                    Err(message) => Msg::Failed(message),
                };
                let _ = tx.send(Envelope { session, msg });
                ctx.request_repaint();
            })
            .ok();
        self.ctx.request_repaint();
    }

    /// Abandon the session and drop any late results.
    pub fn cancel(&mut self) {
        if self.state == VoiceState::Idle {
            return;
        }
        self.abort.store(true, Ordering::SeqCst);
        self.reset();
        self.ctx.request_repaint();
    }

    /// Drain the mailbox. Call once per frame.
    pub fn poll(&mut self) -> Vec<VoiceEvent> {
        let mut events = std::mem::take(&mut self.pending);
        while let Ok(envelope) = self.rx.try_recv() {
            if envelope.session != self.session_id {
                continue;
            }
            self.handle(envelope.msg, &mut events);
        }
        self.tick(&mut events);
        events
    }

    fn report_now(&mut self, events: Vec<VoiceEvent>) {
        self.pending.extend(events);
        self.ctx.request_repaint();
    }

    fn handle(&mut self, msg: Msg, events: &mut Vec<VoiceEvent>) {
        match msg {
            Msg::MicPermission(granted) => {
                self.mic_ok = Some(granted);
                if !granted {
                    self.fail(
                        "Microphone access is off for Palm",
                        Some("Turn it on in System Settings › Privacy & Security › Microphone.".into()),
                        events,
                    );
                    return;
                }
                if self.state == VoiceState::Requesting {
                    if let Err(message) = self.begin() {
                        self.fail("Can't start dictation", Some(message), events);
                    }
                }
            }
            Msg::Level(level) => {
                if self.state != VoiceState::Listening {
                    return;
                }
                self.level = if level > self.level { level } else { self.level * 0.65 + level * 0.35 };
                if level > SPEECH_LEVEL {
                    self.heard = true;
                    self.last_voice = Instant::now();
                }
            }
            Msg::Final(text) => {
                if self.state == VoiceState::Finishing {
                    let text = text.trim().to_string();
                    if text.is_empty() {
                        self.fail("Didn't catch that", Some("Try again, a little closer to the microphone.".into()), events);
                    } else {
                        self.finish(text, events);
                    }
                }
            }
            Msg::Failed(message) => {
                if self.state != VoiceState::Idle {
                    self.fail("Transcription failed", Some(message), events);
                }
            }
        }
    }

    fn begin(&mut self) -> Result<(), String> {
        // SAFETY: All AVFAudio objects stay on the main thread; the tap block
        // is called by the audio engine on its own thread.
        let engine = unsafe { AVAudioEngine::new() };
        let input = unsafe { engine.inputNode() };
        let format = unsafe { input.outputFormatForBus(0) };
        let channels = unsafe { format.channelCount() } as usize;
        let rate = unsafe { format.sampleRate() };
        if channels == 0 || rate <= 0.0 {
            return Err("No microphone input is available. Check your input device and try again.".into());
        }

        let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity((rate * 30.0) as usize)));
        let limit = (rate * MAX_RECORDING.as_secs_f64()) as usize + 1;
        let session = self.session_id;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let sink = samples.clone();
        let tap = RcBlock::new(move |buffer: NonNull<AVAudioPCMBuffer>, _when: NonNull<AVAudioTime>| {
            // SAFETY: The engine owns the buffer for the duration of the tap.
            let buffer = unsafe { buffer.as_ref() };
            let frames = unsafe { buffer.frameLength() } as usize;
            let data = unsafe { buffer.floatChannelData() };
            if data.is_null() || frames == 0 {
                return;
            }
            // SAFETY: Non-interleaved float PCM exposes one pointer per
            // channel, each with `frames` valid samples.
            let planes: Vec<&[f32]> = (0..channels)
                .map(|c| unsafe { std::slice::from_raw_parts((*data.add(c)).as_ptr(), frames) })
                .collect();
            let mut sum = 0.0_f32;
            let mut mono = Vec::with_capacity(frames);
            for i in 0..frames {
                let sample = planes.iter().map(|p| p[i]).sum::<f32>() / channels as f32;
                sum += sample * sample;
                mono.push(sample);
            }
            if let Ok(mut all) = sink.lock() {
                let room = limit.saturating_sub(all.len());
                all.extend_from_slice(&mono[..mono.len().min(room)]);
            }
            let rms = (sum / frames as f32).sqrt();
            let level = (rms * 9.0).clamp(0.0, 1.0);
            let _ = tx.send(Envelope { session, msg: Msg::Level(level) });
            ctx.request_repaint();
        });
        // SAFETY: A tap is installed once per bus, with the input node's own
        // output format. 4096 frames is roughly 85–100 ms.
        unsafe { input.installTapOnBus_bufferSize_format_block(0, 4096, Some(&format), RcBlock::as_ptr(&tap)) };

        // SAFETY: The tap is installed and the format is valid.
        unsafe { engine.prepare() };
        if let Err(error) = unsafe { engine.startAndReturnError() } {
            // SAFETY: Roll back the tap installed above.
            unsafe { input.removeTapOnBus(0) };
            let detail = error.localizedDescription().to_string();
            return Err(format!("Couldn't start the microphone: {detail}"));
        }

        self.session = Some(Session { engine, input, samples, rate, _tap: tap });
        self.state = VoiceState::Listening;
        self.started = Some(Instant::now());
        self.last_voice = Instant::now();
        self.ctx.request_repaint();
        Ok(())
    }

    fn tick(&mut self, events: &mut Vec<VoiceEvent>) {
        if self.state != VoiceState::Listening {
            return;
        }
        let now = Instant::now();
        let elapsed = self.started.map(|s| now.duration_since(s)).unwrap_or_default();
        let quiet = now.duration_since(self.last_voice);
        if elapsed >= MAX_RECORDING {
            self.stop();
        } else if !self.heard && quiet >= NO_SPEECH_TIMEOUT {
            self.fail("No speech detected", Some("Palm stopped listening. Try again when you're ready.".into()), events);
        } else if self.heard && quiet >= SILENCE_TIMEOUT {
            self.stop();
        }
    }

    fn reset(&mut self) {
        self.session = None;
        self.state = VoiceState::Idle;
        self.level = 0.0;
        self.heard = false;
        self.started = None;
        // Invalidate anything still in flight from this session.
        self.session_id = self.session_id.wrapping_add(1);
    }

    fn finish(&mut self, text: String, events: &mut Vec<VoiceEvent>) {
        let target = self.target;
        self.reset();
        if let Some(target) = target {
            events.push(VoiceEvent::Final { target, text });
        }
        self.ctx.request_repaint();
    }

    fn fail(&mut self, message: &str, detail: Option<String>, events: &mut Vec<VoiceEvent>) {
        self.abort.store(true, Ordering::SeqCst);
        self.reset();
        events.push(VoiceEvent::Failed { message: message.to_string(), detail });
        self.ctx.request_repaint();
    }
}

/// BCP-47 identifier of the Mac's current locale, e.g. `en_US`.
pub fn system_locale_identifier() -> String {
    NSLocale::currentLocale().localeIdentifier().to_string()
}

fn usage_descriptions_present() -> bool {
    NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str("NSMicrophoneUsageDescription"))
        .is_some()
}

/// Whisper takes an "initial prompt": text it treats as coming just before
/// the recording. Listing project words there makes it spell them right.
fn prompt_from_hints(hints: Vec<String>) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for hint in hints {
        let hint = hint.split_whitespace().collect::<Vec<_>>().join(" ");
        if hint.is_empty() || words.iter().any(|w| w.eq_ignore_ascii_case(&hint)) {
            continue;
        }
        words.push(hint);
        if words.len() >= 12 {
            break;
        }
    }
    if words.is_empty() {
        None
    } else {
        Some(format!("{}.", words.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::prompt_from_hints;

    #[test]
    fn hints_become_a_short_prompt() {
        assert_eq!(prompt_from_hints(vec![]), None);
        assert_eq!(
            prompt_from_hints(vec!["palm".into(), "Palm".into(), " feature  voice ".into(), String::new()]).as_deref(),
            Some("palm, feature voice.")
        );
    }
}
