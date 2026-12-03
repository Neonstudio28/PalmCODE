//! Local speech-to-text with OpenAI's Whisper, run by whisper.cpp on this Mac.
//!
//! Models are the official ggml conversions published by the whisper.cpp
//! project on Hugging Face (`ggerganov/whisper.cpp`). Palm downloads one only
//! when the user asks for it in Settings › Voice, writes it to a `.part` file,
//! checks its size and SHA-256 against the values pinned below, and only then
//! moves it into place. Audio never leaves the Mac: transcription runs on the
//! GPU through Metal, falling back to the CPU.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// Whisper wants 16 kHz mono `f32` samples.
pub const SAMPLE_RATE: u32 = 16_000;

/// A Whisper model Palm knows how to fetch and verify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Multilingual models only, so every language Whisper knows works with each.
/// Sizes and hashes are those of the files in `ggerganov/whisper.cpp` on
/// Hugging Face.
pub const MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "large-v3-turbo",
        name: "Large v3 Turbo",
        blurb: "Most accurate. Fast on Apple silicon.",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    },
    ModelSpec {
        id: "small",
        name: "Small",
        blurb: "Good accuracy, lighter download.",
        file: "ggml-small-q5_1.bin",
        bytes: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    },
    ModelSpec {
        id: "base",
        name: "Base",
        blurb: "Fastest and smallest. Best for clear English.",
        file: "ggml-base-q5_1.bin",
        bytes: 59_707_625,
        sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
    },
];

pub const DEFAULT_MODEL: &str = "large-v3-turbo";

const SOURCE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";
/// Give up on a download that delivers nothing for this long.
const STALL: Duration = Duration::from_secs(60);

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    MODELS.iter().find(|m| m.id == id)
}

pub fn models_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Library/Application Support"))
        .join("Palm")
        .join("whisper")
}

pub fn model_path(spec: &ModelSpec) -> PathBuf {
    models_dir().join(spec.file)
}

/// A model counts as installed once a file of the exact size is in place.
/// Its hash was checked before it got there.
pub fn is_installed(spec: &ModelSpec) -> bool {
    std::fs::metadata(model_path(spec)).map(|m| m.len() == spec.bytes).unwrap_or(false)
}

pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1_000_000.0).round() as u64)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Download {
    Running { done: u64, total: u64 },
    Failed(String),
}

/// Shared by the dictation session and the settings page: model downloads and
/// the loaded model.
pub struct Whisper {
    downloads: Mutex<HashMap<&'static str, Download>>,
    cancels: Mutex<HashMap<&'static str, Arc<AtomicBool>>>,
    loaded: Mutex<Option<(&'static str, Arc<WhisperContext>)>>,
}

impl Whisper {
    pub fn new() -> Arc<Self> {
        // Route whisper.cpp's and ggml's chatter away from stderr.
        whisper_rs::install_logging_hooks();
        Arc::new(Self {
            downloads: Mutex::new(HashMap::new()),
            cancels: Mutex::new(HashMap::new()),
            loaded: Mutex::new(None),
        })
    }

    pub fn download_state(&self, spec: &ModelSpec) -> Option<Download> {
        self.downloads.lock().ok()?.get(spec.id).cloned()
    }

    pub fn downloading(&self, spec: &ModelSpec) -> bool {
        matches!(self.download_state(spec), Some(Download::Running { .. }))
    }

    pub fn any_downloading(&self) -> bool {
        self.downloads
            .lock()
            .map(|d| d.values().any(|s| matches!(s, Download::Running { .. })))
            .unwrap_or(false)
    }

    fn set_state(&self, spec: &ModelSpec, state: Option<Download>) {
        if let Ok(mut downloads) = self.downloads.lock() {
            match state {
                Some(state) => downloads.insert(spec.id, state),
                None => downloads.remove(spec.id),
            };
        }
    }

    /// Fetch a model in the background. The UI reads progress with
    /// `download_state`.
    pub fn download(self: &Arc<Self>, rt: &tokio::runtime::Handle, ctx: &egui::Context, http: reqwest::Client, spec: &'static ModelSpec) {
        if self.downloading(spec) || is_installed(spec) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut cancels) = self.cancels.lock() {
            cancels.insert(spec.id, cancel.clone());
        }
        self.set_state(spec, Some(Download::Running { done: 0, total: spec.bytes }));
        let (this, ctx) = (self.clone(), ctx.clone());
        rt.spawn(async move {
            let result = fetch(&this, &ctx, &http, spec, &cancel).await;
            if let Ok(mut cancels) = this.cancels.lock() {
                cancels.remove(spec.id);
            }
            match result {
                Ok(()) => this.set_state(spec, None),
                Err(_) if cancel.load(Ordering::SeqCst) => this.set_state(spec, None),
                Err(message) => this.set_state(spec, Some(Download::Failed(message))),
            }
            ctx.request_repaint();
        });
    }

    pub fn cancel_download(&self, spec: &ModelSpec) {
        if let Some(flag) = self.cancels.lock().ok().and_then(|c| c.get(spec.id).cloned()) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn dismiss_error(&self, spec: &ModelSpec) {
        if matches!(self.download_state(spec), Some(Download::Failed(_))) {
            self.set_state(spec, None);
        }
    }

    /// Delete a downloaded model and forget it if it is loaded.
    pub fn remove(&self, spec: &ModelSpec) -> Result<(), String> {
        if let Ok(mut loaded) = self.loaded.lock() {
            if loaded.as_ref().is_some_and(|(id, _)| *id == spec.id) {
                *loaded = None;
            }
        }
        match std::fs::remove_file(model_path(spec)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Couldn't delete {}: {e}", spec.file)),
        }
    }

    /// Load a model, or return the one already in memory. Slow the first
    /// time (hundreds of MB read from disk); call it off the UI thread.
    fn context(&self, spec: &'static ModelSpec) -> Result<Arc<WhisperContext>, String> {
        let mut loaded = self.loaded.lock().map_err(|_| "The speech model is unavailable.".to_string())?;
        if let Some((id, ctx)) = loaded.as_ref() {
            if *id == spec.id {
                return Ok(ctx.clone());
            }
        }
        if !is_installed(spec) {
            return Err(format!("The {} model isn't downloaded. Download it in Settings › Voice.", spec.name));
        }
        let mut params = WhisperContextParameters::default();
        params.use_gpu(true).flash_attn(true);
        let path = model_path(spec);
        let ctx = WhisperContext::new_with_params(&path, params)
            .map(Arc::new)
            .map_err(|e| format!("Couldn't load the {} model ({e}). Delete it in Settings › Voice and download it again.", spec.name))?;
        *loaded = Some((spec.id, ctx.clone()));
        Ok(ctx)
    }

    /// Warm the model up while the user is still talking.
    pub fn preload(self: &Arc<Self>, spec: &'static ModelSpec) {
        let this = self.clone();
        std::thread::spawn(move || {
            let _ = this.context(spec);
        });
    }

    /// Turn 16 kHz mono samples into text. Blocking.
    pub fn transcribe(&self, spec: &'static ModelSpec, audio: &[f32], language: Option<&str>, prompt: Option<&str>, abort: Arc<AtomicBool>) -> Result<String, String> {
        let ctx = self.context(spec)?;
        let mut state = ctx.create_state().map_err(|e| format!("Couldn't start Whisper: {e}"))?;
        let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
        params.set_n_threads(threads as i32);
        params.set_language(Some(language.unwrap_or("auto")));
        params.set_translate(false);
        params.set_no_context(true);
        params.set_no_timestamps(true);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if let Some(prompt) = prompt.map(|p| p.replace('\0', "")).filter(|p| !p.trim().is_empty()) {
            params.set_initial_prompt(&prompt);
        }
        params.set_abort_callback_safe(move || abort.load(Ordering::SeqCst));

        state.full(params, audio).map_err(|e| format!("Whisper couldn't transcribe the recording ({e})."))?;

        let mut parts = Vec::new();
        for segment in state.as_iter() {
            if segment.no_speech_probability() > 0.6 {
                continue;
            }
            if let Ok(text) = segment.to_str_lossy() {
                let text = text.trim();
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
        Ok(clean_transcript(&parts.join(" ")))
    }
}

async fn fetch(this: &Whisper, ctx: &egui::Context, http: &reqwest::Client, spec: &'static ModelSpec, cancel: &AtomicBool) -> Result<(), String> {
    let dir = models_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let part = dir.join(format!("{}.part", spec.file));
    let url = format!("{SOURCE}{}", spec.file);

    let response = http.get(&url).send().await.map_err(|e| format!("Couldn't reach Hugging Face: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Hugging Face answered {} for {}.", response.status(), spec.file));
    }
    if let Some(len) = response.content_length() {
        if len != spec.bytes {
            return Err(format!("{} is {len} bytes on the server, expected {}. Palm won't use it.", spec.file, spec.bytes));
        }
    }

    let mut file = tokio::fs::File::create(&part).await.map_err(|e| format!("Couldn't write {}: {e}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    let mut stream = response.bytes_stream();
    let mut last_paint = std::time::Instant::now();
    let outcome: Result<(), String> = async {
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err("Cancelled".into());
            }
            let chunk = match tokio::time::timeout(STALL, stream.next()).await {
                Err(_) => return Err("The download stalled. Try again.".into()),
                Ok(None) => break,
                Ok(Some(Err(e))) => return Err(format!("The download was interrupted: {e}")),
                Ok(Some(Ok(chunk))) => chunk,
            };
            done += chunk.len() as u64;
            if done > spec.bytes {
                return Err(format!("{} is larger than expected. Palm won't use it.", spec.file));
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await.map_err(|e| format!("Couldn't write the model: {e}"))?;
            this.set_state(spec, Some(Download::Running { done, total: spec.bytes }));
            if last_paint.elapsed() >= Duration::from_millis(150) {
                last_paint = std::time::Instant::now();
                ctx.request_repaint();
            }
        }
        file.flush().await.map_err(|e| format!("Couldn't write the model: {e}"))?;
        file.sync_all().await.map_err(|e| format!("Couldn't write the model: {e}"))?;
        if done != spec.bytes {
            return Err(format!("The download ended early ({} of {}).", megabytes(done), megabytes(spec.bytes)));
        }
        let digest = hex(&hasher.finalize());
        if digest != spec.sha256 {
            return Err(format!("{} failed its checksum, so Palm deleted it. Try again.", spec.file));
        }
        Ok(())
    }
    .await;
    drop(file);

    match outcome {
        Ok(()) => tokio::fs::rename(&part, model_path(spec)).await.map_err(|e| format!("Couldn't save the model: {e}")),
        Err(message) => {
            let _ = tokio::fs::remove_file(&part).await;
            Err(message)
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whisper's language code for a setting like `en-US`, `pt_BR` or `auto`.
/// Empty means "follow the Mac".
pub fn language_code(setting: &str, system_locale: &str) -> Option<String> {
    let setting = setting.trim();
    let source = if setting.is_empty() { system_locale.trim() } else { setting };
    if source.eq_ignore_ascii_case("auto") {
        return None;
    }
    let code = source.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    if code.len() < 2 || code.len() > 3 || !code.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    Some(code)
}

/// The languages offered in Settings › Voice, as (Whisper code, name).
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("da", "Danish"),
    ("no", "Norwegian"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("cs", "Czech"),
    ("uk", "Ukrainian"),
    ("ru", "Russian"),
    ("tr", "Turkish"),
    ("el", "Greek"),
    ("ar", "Arabic"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("zh", "Chinese"),
    ("vi", "Vietnamese"),
    ("id", "Indonesian"),
    ("th", "Thai"),
];

/// Tidy what Whisper hands back: collapse whitespace and drop the bracketed
/// sound tags it sometimes emits for non-speech, like `[BLANK_AUDIO]`.
pub fn clean_transcript(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Resample mono audio to 16 kHz. Each output sample averages the input over
/// its own window, which is enough of a low-pass for speech.
pub fn resample_to_16k(input: &[f32], rate: f64) -> Vec<f32> {
    let target = SAMPLE_RATE as f64;
    if input.is_empty() || rate <= 0.0 {
        return Vec::new();
    }
    if (rate - target).abs() < 0.5 {
        return input.to_vec();
    }
    let ratio = rate / target;
    let len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let pos = i as f64 * ratio;
        if ratio > 1.0 {
            let start = pos.floor() as usize;
            let end = ((pos + ratio).ceil() as usize).min(input.len()).max(start + 1);
            let window = &input[start..end];
            out.push(window.iter().sum::<f32>() / window.len() as f32);
        } else {
            let base = pos.floor() as usize;
            let frac = (pos - base as f64) as f32;
            let a = input[base];
            let b = *input.get(base + 1).unwrap_or(&a);
            out.push(a + (b - a) * frac);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_table_is_well_formed() {
        assert!(find(DEFAULT_MODEL).is_some());
        for spec in MODELS {
            assert_eq!(spec.sha256.len(), 64);
            assert!(spec.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert!(spec.file.starts_with("ggml-") && spec.file.ends_with(".bin"));
            assert!(!spec.file.contains(".en"), "{} is English-only", spec.file);
            assert!(spec.bytes > 10_000_000);
        }
    }

    #[test]
    fn locales_become_whisper_languages() {
        assert_eq!(language_code("", "en_US").as_deref(), Some("en"));
        assert_eq!(language_code("de-DE", "en_US").as_deref(), Some("de"));
        assert_eq!(language_code("pt_BR", "en").as_deref(), Some("pt"));
        assert_eq!(language_code("auto", "en_US"), None);
        assert_eq!(language_code("", "auto"), None);
        assert_eq!(language_code("x", "en"), None);
    }

    #[test]
    fn resampling_keeps_duration_and_level() {
        let input = vec![0.5_f32; 48_000];
        let out = resample_to_16k(&input, 48_000.0);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|s| (s - 0.5).abs() < 1e-6));
        let out = resample_to_16k(&vec![0.25_f32; 44_100], 44_100.0);
        assert!((out.len() as i64 - 16_000).abs() <= 1);
        let up = resample_to_16k(&[0.0, 1.0, 0.0, 1.0], 8_000.0);
        assert_eq!(up.len(), 8);
        assert_eq!(resample_to_16k(&[0.1, 0.2], 16_000.0), vec![0.1, 0.2]);
    }

    #[test]
    fn transcripts_lose_sound_tags() {
        assert_eq!(clean_transcript(" [BLANK_AUDIO] "), "");
        assert_eq!(clean_transcript("Hello  [Music] world."), "Hello world.");
    }
}
