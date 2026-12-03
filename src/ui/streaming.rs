//! How a reply arrives, ported from the StreamingResponse component. Words
//! land in uneven chunks after uneven gaps, like tokens off a real model;
//! a backlog speeds the pace up so a burst drains fast but never jumps;
//! each new word develops in; a dot glides along after the last word; and
//! once the reply settles, copy, retry and a reaction trigger stagger in.
//!
//! Only replies the agent is writing animate. A reply that is already
//! there (history) shows at once.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Pos2, Rect, Sense, Vec2};

use crate::theme::Theme;
use crate::ui::icon::Icon;
use crate::ui::motion::{self, Bezier, Spring};

/// Words per second at rest.
const SPEED: f64 = 8.0;
const MAX_CHUNK: usize = 3;
/// A backlog this many words long doubles the pace.
const CATCH_UP: f64 = 16.0;
const SENTENCE_PAUSE_MS: f64 = 240.0;
const CLAUSE_PAUSE_MS: f64 = 90.0;
const DEVELOP: f32 = 0.52;
const STAGGER: f64 = 0.016;
const MAX_STAGGER: f64 = 0.06;
const GLIDE: f32 = 0.18;
const COPIED: f32 = 1.6;

const DEVELOP_CURVE: Bezier = Bezier(0.25, 0.6, 0.35, 1.0);
const GLIDE_CURVE: Bezier = Bezier(0.25, 0.8, 0.3, 1.0);
const PULSE_CURVE: Bezier = Bezier(0.4, 0.0, 0.6, 1.0);

const SWAP: Spring = Spring::new(0.35, 0.2);
const SPIN: Spring = Spring::new(0.7, 0.2);

/// Byte ranges of the words (runs of non-space) in `text`.
pub fn words(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, ch) in text.char_indices() {
        match (ch.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

/// When each shown word arrived, for fading it in.
#[derive(Clone, Default)]
pub struct Reveal {
    starts: Vec<usize>,
    times: Vec<f64>,
    now: f64,
}

impl Reveal {
    /// How developed the text at byte `offset` is (0 = not yet, 1 = settled).
    pub fn alpha(&self, offset: usize) -> f32 {
        let k = self.starts.partition_point(|&s| s <= offset);
        if k == 0 {
            return 1.0;
        }
        let t = ((self.now - self.times[k - 1]) as f32 / DEVELOP).clamp(0.0, 1.0);
        DEVELOP_CURVE.ease(t)
    }

    fn busy(&self) -> bool {
        self.times.last().is_some_and(|&t| self.now - t < DEVELOP as f64 + MAX_STAGGER)
    }
}

/// One reply's pacing.
pub struct Stream {
    /// Words shown so far.
    count: usize,
    /// Milliseconds before the next chunk may land.
    wait: f64,
    last: f64,
    /// What was shown last frame; anything but an append starts over.
    seen: String,
    reveal: Reveal,
    rng: u64,
    caret: Option<Caret>,
}

#[derive(Clone, Copy)]
struct Caret {
    at: Pos2,
    /// Where the dot visibly was when it started gliding to `at`.
    from_x: f32,
    since: f64,
}

pub struct Frame {
    /// The bytes of the reply to show.
    pub visible: usize,
    /// Everything is shown (the caret goes, the actions come).
    pub settled: bool,
    pub reveal: Option<Reveal>,
}

type Shared = Arc<Mutex<Stream>>;

/// Pace `text` for the reply `id`. `streaming` is whether the agent is still
/// writing it. A reply first seen finished is shown whole.
pub fn pace(ctx: &egui::Context, theme: &Theme, id: egui::Id, text: &str, streaming: bool) -> Frame {
    let now = ctx.input(|i| i.time);
    let existing = ctx.data(|d| d.get_temp::<Shared>(id));
    let shared = match existing {
        Some(s) => s,
        None if streaming => {
            let seed = id.value() | 1;
            let s: Shared = Arc::new(Mutex::new(Stream { count: 0, wait: 0.0, last: now, seen: String::new(), reveal: Reveal::default(), rng: seed, caret: None }));
            ctx.data_mut(|d| d.insert_temp(id, s.clone()));
            s
        }
        None => return Frame { visible: text.len(), settled: true, reveal: None },
    };
    let Ok(mut guard) = shared.lock() else { return Frame { visible: text.len(), settled: true, reveal: None } };
    let s = &mut *guard;

    // A regenerated answer starts over.
    if !text.starts_with(s.seen.as_str()) {
        s.count = 0;
        s.wait = 0.0;
        s.reveal = Reveal::default();
    }
    let all = words(text);
    // While streaming, a word touching the end may still be growing.
    let ends: Vec<(usize, usize)> = all.into_iter().filter(|&(_, e)| e < text.len() || !streaming).collect();
    s.wait -= ((now - s.last) * 1000.0).min(100.0);
    s.last = now;
    let before = s.count;
    if theme.motion <= 0.0 {
        s.count = ends.len();
        s.wait = 0.0;
    }
    while s.wait <= 0.0 && s.count < ends.len() {
        let backlog = (ends.len() - s.count) as f64;
        let chunk = 1 + (next_random(&mut s.rng) * MAX_CHUNK as f64) as usize + (backlog / CATCH_UP) as usize;
        s.count = (s.count + chunk).min(ends.len());
        let tail = text[..ends[s.count - 1].1].chars().last().unwrap_or(' ');
        let pause = if ".!?".contains(tail) {
            SENTENCE_PAUSE_MS
        } else if ",;:".contains(tail) {
            CLAUSE_PAUSE_MS
        } else {
            0.0
        };
        let gap = (chunk as f64 * 1000.0 / SPEED) * (0.5 + next_random(&mut s.rng));
        s.wait += (gap + pause) / (1.0 + backlog / CATCH_UP);
    }
    s.count = s.count.min(ends.len());
    // Words that land in the same frame develop in reading order.
    let moving = theme.motion > 0.0;
    for (n, k) in (before.min(s.count)..s.count).enumerate() {
        s.reveal.starts.push(ends[k].0);
        s.reveal.times.push(if moving { now + (n as f64 * STAGGER).min(MAX_STAGGER) } else { f64::NEG_INFINITY });
    }
    s.reveal.starts.truncate(s.count);
    s.reveal.times.truncate(s.count);
    s.reveal.now = now;

    let visible = if !streaming && s.count >= ends.len() { text.len() } else { s.count.checked_sub(1).map_or(0, |k| ends[k].1) };
    if s.seen.len() != visible {
        s.seen = text[..visible].to_string();
    }
    let settled = !streaming && visible >= text.len();
    let busy = s.reveal.busy();
    if !settled || busy {
        ctx.request_repaint();
    }
    let reveal = Some(s.reveal.clone());
    drop(guard);
    if settled && !busy {
        // Done: from here the reply renders like any other.
        ctx.data_mut(|d| d.remove::<Shared>(id));
    }
    Frame { visible, settled, reveal }
}

/// Whether reply `id` is still pacing its words in.
pub fn pacing(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<Shared>(id)).is_some()
}

fn next_random(state: &mut u64) -> f64 {
    // xorshift64*
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
}

/// The dot after the last word: it slides along the line to each new word,
/// from wherever it visibly is, and jumps to a new line. `end` is the end of
/// the last glyph (x, baseline) and its font size.
pub fn caret(ui: &egui::Ui, theme: &Theme, id: egui::Id, end: Option<(Pos2, f32)>) {
    let Some((end, size)) = end else { return };
    let Some(shared) = ui.ctx().data(|d| d.get_temp::<Shared>(id)) else { return };
    let Ok(mut s) = shared.lock() else { return };
    let now = ui.input(|i| i.time);
    let at = Pos2::new(end.x + size * 0.4, end.y);
    let glide = |c: &Caret| {
        let t = ((now - c.since) as f32 / GLIDE).clamp(0.0, 1.0);
        c.from_x + (c.at.x - c.from_x) * GLIDE_CURVE.ease(t)
    };
    let next = match s.caret {
        Some(c) if (c.at.x - at.x).abs() < 0.01 && (c.at.y - at.y).abs() < 0.01 => c,
        Some(c) if (c.at.y - at.y).abs() <= 2.0 && at.x > glide(&c) && theme.motion > 0.0 => Caret { at, from_x: glide(&c), since: now },
        _ => Caret { at, from_x: at.x, since: now },
    };
    s.caret = Some(next);
    let x = glide(&next);
    drop(s);
    // 0.4em, 60% strong, pulsing; it sits 0.05em above the baseline.
    let r = size * 0.2;
    let pulse = if theme.motion > 0.0 {
        let phase = motion::looping(now, 2.0, 0.0);
        motion::keyframes(&[1.0, 0.5, 1.0], None, phase, Some(PULSE_CURVE))
    } else {
        1.0
    };
    let color = theme.colors.text.gamma_multiply(0.6 * pulse);
    ui.painter().circle_filled(Pos2::new(x + r, at.y - size * 0.05 - r), r, color);
}

// ---- actions ------------------------------------------------------------------

/// What the reply's buttons asked for.
#[derive(Default)]
pub struct Actions {
    pub copy: Option<String>,
    pub retry: bool,
}

/// Copy, retry and reactions under a settled reply, staggering in.
pub fn actions(ui: &mut egui::Ui, theme: &Theme, id: egui::Id, text: &str, can_retry: bool) -> Actions {
    let mut out = Actions::default();
    let ctx = ui.ctx().clone();
    let size = 28.0;
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), size), Sense::hover());
    let mut x = row.left() - 6.0;
    let mut slot = 0;
    let mut next = || {
        let p = motion::enter(&ctx, theme, id.with("row"), SWAP, 0.05 * slot as f32);
        slot += 1;
        let rect = Rect::from_min_size(Pos2::new(x, row.top() + 4.0 * (1.0 - p)), Vec2::splat(size));
        x += size;
        (rect, p)
    };

    // Copy: the icon turns into a check for a moment.
    let (rect, p) = next();
    let copied_at = ctx.data(|d| d.get_temp::<f64>(id.with("copied")));
    let now = ctx.input(|i| i.time);
    let copied = copied_at.is_some_and(|t| now - t < COPIED as f64);
    let resp = button(ui, theme, id.with("copy"), rect, p, if copied { "Copied" } else { "Copy" });
    swap_icon(ui, theme, id.with("copy-icon"), rect.center(), copied, Icon::Check, Icon::Copy, icon_color(ui, theme, &resp, false, p));
    if copied {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    if resp.clicked() {
        out.copy = Some(text.to_string());
        ctx.data_mut(|d| d.insert_temp(id.with("copied"), now));
    }

    // Retry: the arrow spins round once per press.
    if can_retry {
        let (rect, p) = next();
        let resp = button(ui, theme, id.with("retry"), rect, p, "Retry");
        let pressed = ctx.data(|d| d.get_temp::<f64>(id.with("spun")));
        let turn = match pressed {
            Some(t) if theme.motion > 0.0 => {
                let k = SPIN.step((now - t) as f32);
                if k < 1.0 || now - t < SPIN.duration as f64 * 1.5 {
                    ctx.request_repaint();
                }
                -std::f32::consts::TAU * k
            }
            _ => 0.0,
        };
        Icon::RotateCcw.paint_transformed(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(15.0)), icon_color(ui, theme, &resp, false, p), 1.5, 1.0, turn);
        if resp.clicked() {
            out.retry = true;
            ctx.data_mut(|d| d.insert_temp(id.with("spun"), now));
        }
    }

    // Reactions: the emoji pill from the EmojiReaction component.
    let (rect, p) = next();
    let _ = crate::ui::reaction::show(ui, theme, id, rect, p);
    out
}

/// A round, quiet icon button that fades in with its row.
fn button(ui: &egui::Ui, theme: &Theme, id: egui::Id, rect: Rect, appear: f32, label: &str) -> egui::Response {
    let resp = ui.interact(rect, id, Sense::click());
    let t = crate::ui::components::hover_t(ui, theme, &resp);
    if t > 0.0 {
        ui.painter().circle_filled(rect.center(), rect.width() / 2.0, theme.alpha(theme.colors.hover, (255.0 * t * appear) as u8));
    }
    crate::ui::components::pointer(resp, theme).on_hover_text(label)
}

fn icon_color(ui: &egui::Ui, theme: &Theme, resp: &egui::Response, active: bool, appear: f32) -> egui::Color32 {
    let t = crate::ui::components::hover_t(ui, theme, resp);
    let c = &theme.colors;
    let base = if active { c.text } else { theme.mix(c.text_tertiary, c.text, t) };
    base.gamma_multiply(appear)
}

/// Two icons that trade places: the leaving one shrinks and fades as the
/// arriving one grows in.
pub fn swap_icon(ui: &egui::Ui, theme: &Theme, id: egui::Id, center: Pos2, on: bool, on_icon: Icon, off_icon: Icon, color: egui::Color32) {
    let ctx = ui.ctx();
    let (previous, since) = motion::changed(ctx, id, &on);
    let p = if theme.motion > 0.0 && previous.is_some() { SWAP.step(since) } else { 1.0 };
    if p < 1.0 {
        ctx.request_repaint();
    }
    let side = 15.0;
    let draw = |icon: Icon, k: f32, alpha: f32| {
        if alpha > 0.0 {
            icon.paint_transformed(ui.painter(), Rect::from_center_size(center, Vec2::splat(side)), color.gamma_multiply(alpha), 1.5, k, 0.0);
        }
    };
    let (now_icon, old_icon) = if on { (on_icon, off_icon) } else { (off_icon, on_icon) };
    if p < 1.0 {
        draw(old_icon, 1.0 - 0.5 * p, 1.0 - p);
    }
    draw(now_icon, 0.5 + 0.5 * p, p);
}

/// A small copy button (for code blocks) whose icon turns into a check.
pub fn copy_button(ui: &mut egui::Ui, theme: &Theme, id: egui::Id, size: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    let t = crate::ui::components::hover_t(ui, theme, &resp);
    if t > 0.0 {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), theme.alpha(theme.colors.hover, (255.0 * t) as u8));
    }
    let now = ui.input(|i| i.time);
    let copied = ui.ctx().data(|d| d.get_temp::<f64>(id.with("copied"))).is_some_and(|at| now - at < COPIED as f64);
    if copied {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    let color = theme.mix(theme.colors.text_tertiary, theme.colors.text, t);
    let clicked = crate::ui::components::pointer(resp, theme).on_hover_text(if copied { "Copied" } else { "Copy code" }).clicked();
    if clicked {
        ui.ctx().data_mut(|d| d.insert_temp(id.with("copied"), now));
    }
    let side = (size * 0.6).round();
    let (previous, since) = motion::changed(ui.ctx(), id.with("swap"), &copied);
    let p = if theme.motion > 0.0 && previous.is_some() { SWAP.step(since) } else { 1.0 };
    if p < 1.0 {
        ui.ctx().request_repaint();
    }
    let (now_icon, old_icon) = if copied { (Icon::Check, Icon::Copy) } else { (Icon::Copy, Icon::Check) };
    let r = Rect::from_center_size(rect.center(), Vec2::splat(side));
    if p < 1.0 {
        old_icon.paint_transformed(ui.painter(), r, color.gamma_multiply(1.0 - p), 1.5, 1.0 - 0.5 * p, 0.0);
    }
    now_icon.paint_transformed(ui.painter(), r, color.gamma_multiply(p), 1.5, 0.5 + 0.5 * p, 0.0);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_runs_of_non_space() {
        assert_eq!(words("Hi there,  you"), vec![(0, 2), (3, 9), (11, 14)]);
        assert_eq!(words("  "), Vec::<(usize, usize)>::new());
        assert_eq!(words("naïve café"), vec![(0, 6), (7, 12)]);
    }

    #[test]
    fn new_words_develop_and_old_ones_stay_solid() {
        let reveal = Reveal { starts: vec![0, 6], times: vec![f64::NEG_INFINITY, 10.0], now: 10.0 };
        assert_eq!(reveal.alpha(0), 1.0);
        assert_eq!(reveal.alpha(3), 1.0);
        assert_eq!(reveal.alpha(6), 0.0);
        let later = Reveal { now: 10.0 + DEVELOP as f64, ..reveal };
        assert_eq!(later.alpha(7), 1.0);
    }

    #[test]
    fn the_pace_is_random_but_stays_in_range() {
        let mut state = 42;
        for _ in 0..1000 {
            let x = next_random(&mut state);
            assert!((0.0..1.0).contains(&x));
        }
    }
}
