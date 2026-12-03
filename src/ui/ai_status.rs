//! The status line above a reply, ported from the AiStatus component. Each
//! state has its own animated icon (a turning sparkle while thinking, a
//! circling lens while researching, rising bars while analysing, a pen
//! writing a wave, a check that draws itself, a cross that shakes), the
//! label slides between states with a light sweeping across it while the
//! agent works, and a detail (with a favicon for a site) and a running
//! timer follow it.

use eframe::egui::{self, Color32, Pos2, Sense, Vec2};

use crate::theme::{self, Theme};
use crate::ui::motion::{self, Spring, EASE_IN_OUT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatusKind {
    Thinking,
    Researching,
    Analyzing,
    Writing,
    Done,
    Error,
    /// Any other working state (running a command, waiting): a pulsing dot.
    Other,
}

impl StatusKind {
    pub fn active(self) -> bool {
        !matches!(self, StatusKind::Done | StatusKind::Error)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub kind: StatusKind,
    pub label: String,
    pub detail: Option<String>,
    /// The page (URL or host) whose favicon leads the detail.
    pub site: Option<String>,
    /// Seconds the run has taken so far.
    pub elapsed: Option<u64>,
    /// Sweep a light across the label (on while working).
    pub shimmer: bool,
}

const SWAP: Spring = Spring::new(0.5, 0.15);
const ICON: Spring = Spring::new(0.55, 0.35);
const ROW_H: f32 = 32.0;
const SHIFT: f32 = 8.0;

/// "42s", or "3m 05s" past a minute.
pub fn format_elapsed(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

/// Draw the status line. With `fold` (whether it is open), the line is also
/// the toggle for the reasoning behind it: it highlights on hover and a
/// chevron turns as it opens. Returns the line's response.
pub fn show(ui: &mut egui::Ui, theme: &Theme, id: egui::Id, status: &Status, fold: Option<bool>) -> egui::Response {
    let c = &theme.colors;
    let ctx = ui.ctx().clone();
    let moving = theme.motion > 0.0;
    let time = ctx.input(|i| i.time);
    let sense = if fold.is_some() { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), sense);
    let painter = ui.painter().clone();
    let cy = rect.center().y;

    // Measure the label, detail and timer; the group is clipped to a width
    // that springs as they change.
    let x0 = rect.left() + 28.0;
    let label_font = theme::medium(13.0);
    let quiet = theme.alpha(c.text_tertiary, 179);
    let label = painter.layout_no_wrap(status.label.clone(), label_font.clone(), c.text_tertiary);
    let detail = status.detail.as_ref().map(|d| {
        let max = (rect.right() - x0 - label.size().x - 80.0).clamp(40.0, 224.0);
        crate::ui::components::elided(ui, d, theme::body(13.0), quiet, max)
    });
    let favicon = if status.site.is_some() { 14.0 + 6.0 } else { 0.0 };
    let timer = status.elapsed.filter(|_| status.kind.active()).map(|s| painter.layout_no_wrap(format_elapsed(s), theme::body(13.0), quiet));
    let detail_x = x0 + label.size().x + 6.0;
    let detail_w = detail.as_ref().map_or(0.0, |g| favicon + g.size().x);
    let timer_x = if detail.is_some() { detail_x + detail_w + 6.0 } else { detail_x };
    let total = timer.as_ref().map_or(if detail.is_some() { detail_x + detail_w } else { x0 + label.size().x }, |g| timer_x + g.size().x) - x0;
    let shown_w = motion::spring_to(&ctx, theme, id.with("width"), total, SWAP);

    // As a toggle: a soft highlight on hover, under everything else.
    let hover = if fold.is_some() { crate::ui::components::hover_t(ui, theme, &resp) } else { 0.0 };
    if hover > 0.0 {
        let bg = egui::Rect::from_min_max(Pos2::new(rect.left() - 6.0, rect.top() + 3.0), Pos2::new(x0 + shown_w + 26.0, rect.bottom() - 3.0));
        painter.rect_filled(bg, egui::CornerRadius::same(7), theme.alpha(c.hover, (150.0 * hover) as u8));
    }

    // Icon: the old one spins out as the new one springs in.
    let (previous, since) = motion::changed(&ctx, id.with("kind"), &status.kind);
    let age = since.min(motion::mounted_for(&ctx, id.with("mount")));
    let p = if moving { ICON.step(since) } else { 1.0 };
    if moving && (since < ICON.duration * 1.5 || status.kind.active() || age < 1.0) {
        ctx.request_repaint();
    }
    let center = Pos2::new(rect.left() + 10.0, cy);
    if let Some(old) = previous.filter(|_| p < 1.0) {
        paint_icon(&painter, theme, old, center, 1.0 - 0.5 * p, 30f32.to_radians() * p, 1.0 - p, f32::INFINITY, time, moving);
    }
    paint_icon(&painter, theme, status.kind, center, 0.5 + 0.5 * p, -30f32.to_radians() * (1.0 - p), p.clamp(0.0, 1.0), age, time, moving);

    let clip = egui::Rect::from_min_max(Pos2::new(x0 - 2.0, rect.top() - 6.0), Pos2::new(x0 + shown_w + 2.0, rect.bottom() + 6.0)).intersect(painter.clip_rect());
    let clipped = painter.with_clip_rect(clip);

    let (old_label, label_since) = motion::changed(&ctx, id.with("label"), &status.label);
    let lp = if moving { SWAP.step(label_since) } else { 1.0 };
    if moving && label_since < SWAP.duration * 1.5 {
        ctx.request_repaint();
    }
    if let Some(old) = old_label.filter(|_| lp < 1.0) {
        let g = clipped.layout_no_wrap(old, label_font, c.text_tertiary);
        let pos = Pos2::new(x0, cy - g.size().y / 2.0 - SHIFT * lp);
        clipped.galley_with_override_text_color(pos, g, c.text_tertiary.gamma_multiply(1.0 - lp));
    }
    let pos = Pos2::new(x0, cy - label.size().y / 2.0 + SHIFT * (1.0 - lp));
    let resting = theme.mix(c.text_tertiary, c.text_secondary, hover);
    if status.shimmer && moving {
        motion::paint_shimmer(&clipped, pos, &label, c.text_tertiary, c.text, time, lp);
        ctx.request_repaint();
    } else {
        clipped.galley_with_override_text_color(pos, label, resting.gamma_multiply(lp));
    }

    let (old_detail, detail_since) = motion::changed(&ctx, id.with("detail"), &status.detail);
    let dp = if moving { SWAP.step(detail_since) } else { 1.0 };
    if moving && detail_since < SWAP.duration * 1.5 {
        ctx.request_repaint();
    }
    if let Some(Some(old)) = old_detail.filter(|_| dp < 1.0) {
        let g = crate::ui::components::elided(ui, &old, theme::body(13.0), quiet, 224.0);
        let pos = Pos2::new(detail_x + favicon, cy - g.size().y / 2.0 - SHIFT * dp);
        clipped.galley_with_override_text_color(pos, g, quiet.gamma_multiply(1.0 - dp));
    }
    if let Some(g) = detail {
        let dy = SHIFT * (1.0 - dp);
        if let Some(site) = &status.site {
            let fc = Pos2::new(detail_x + 7.0, cy + dy);
            paint_favicon(&clipped, fc, 7.0, site, dp);
        }
        let pos = Pos2::new(detail_x + favicon, cy - g.size().y / 2.0 + dy);
        clipped.galley_with_override_text_color(pos, g, quiet.gamma_multiply(dp));
    }
    if let Some(g) = timer {
        clipped.galley(Pos2::new(timer_x, cy - g.size().y / 2.0), g, quiet);
        // The timer ticks every second.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    let Some(open) = fold else { return resp };
    // The chevron shows on hover and stays while open, turning down as it opens.
    let turn = motion::spring_to(&ctx, theme, id.with("turn"), if open { 1.0 } else { 0.0 }, Spring::new(0.5, 0.08));
    let shown = hover.max(if open { 0.7 } else { 0.0 });
    if shown > 0.0 {
        let chevron = egui::Rect::from_center_size(Pos2::new(x0 + shown_w + 12.0, cy), Vec2::splat(11.0));
        crate::ui::icon::Icon::ChevronRight.paint_transformed(&painter, chevron, theme.alpha(c.text_tertiary, (255.0 * shown) as u8), 1.6, 1.0, std::f32::consts::FRAC_PI_2 * turn);
    }
    crate::ui::components::pointer(resp, theme).on_hover_text(if open { "Hide thinking" } else { "Show thinking" })
}

/// A site's favicon in a disc, for the page at `url` (a URL or a host). The
/// real icon sits on a light disc so dark marks read on dark themes; until
/// it arrives, or when the site has none, the site's initial on a gradient
/// picked from its name stands in (as the web component falls back).
pub fn paint_favicon(painter: &egui::Painter, center: Pos2, radius: f32, url: &str, opacity: f32) {
    let host = crate::ui::web_search::host_of(url);
    if let Some(texture) = crate::ui::favicons::texture(painter.ctx(), &host) {
        painter.circle_filled(center, radius, Color32::WHITE.gamma_multiply(opacity));
        let [w, h] = texture.size();
        let side = radius * 1.36;
        let k = side / w.max(h).max(1) as f32;
        let rect = egui::Rect::from_center_size(center, Vec2::new(w as f32 * k, h as f32 * k));
        painter.image(texture.id(), rect, egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE.gamma_multiply(opacity));
        return;
    }
    let site = crate::ui::web_search::site_name(url);
    let site = site.as_str();
    let hue = (hash(site) % 360) as f32;
    let from = motion::oklch(0.72, 0.15, hue).gamma_multiply(opacity);
    let to = motion::oklch(0.58, 0.17, (hue + 30.0) % 360.0).gamma_multiply(opacity);
    motion::gradient_disc(painter, center, radius, 135.0, from, to);
    let initial: String = site.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
    painter.text(center, egui::Align2::CENTER_CENTER, initial, theme::medium(radius), Color32::WHITE.gamma_multiply(opacity));
}

/// FNV-1a over the name, as the web component hashes it.
pub fn hash(text: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for unit in text.encode_utf16() {
        h = (h ^ unit as u32).wrapping_mul(16_777_619);
    }
    h
}

// ---- icons ------------------------------------------------------------------

/// Points on the wave the pen writes, eased by arc length so its tip stays
/// on the ink.
const WAVE_X: [f32; 21] = [3.0, 3.05, 3.18, 3.42, 3.78, 4.42, 5.26, 5.83, 6.29, 6.84, 7.76, 8.67, 9.22, 9.68, 10.25, 11.09, 11.72, 12.09, 12.33, 12.46, 12.5];
const WAVE_Y: [f32; 21] = [19.0, 18.88, 18.58, 18.1, 17.51, 17.0, 17.36, 18.25, 19.29, 20.33, 21.02, 20.32, 19.27, 18.24, 17.35, 17.0, 17.52, 18.11, 18.6, 18.9, 19.0];
const WAVE_PROGRESS: [f32; 21] = [0.0, 0.007, 0.028, 0.061, 0.104, 0.156, 0.216, 0.282, 0.352, 0.425, 0.5, 0.575, 0.648, 0.718, 0.784, 0.844, 0.896, 0.939, 0.972, 0.993, 1.0];
const DRAW_END: f32 = 0.7;
const HOLD_END: f32 = 0.85;

fn p(x: f32, y: f32) -> Pos2 {
    Pos2::new(x, y)
}

/// Paint `kind`'s icon (drawn on a 24-unit grid at 18 pt) centred on
/// `center`, scaled, turned and faded by the swap. `age` is how long this
/// icon has been showing, for the ones that animate once.
#[allow(clippy::too_many_arguments)]
fn paint_icon(painter: &egui::Painter, theme: &Theme, kind: StatusKind, center: Pos2, scale: f32, angle: f32, alpha: f32, age: f32, time: f64, moving: bool) {
    if alpha <= 0.0 {
        return;
    }
    let c = &theme.colors;
    let s = 0.75 * scale;
    let rot = egui::emath::Rot2::from_angle(angle);
    let map = |q: Pos2| center + rot * ((q - p(12.0, 12.0)) * s);
    let color = c.text_tertiary.gamma_multiply(alpha);
    match kind {
        StatusKind::Thinking => {
            let phase = motion::looping(time, 2.4, 0.0);
            let (turn, size) = if moving {
                (motion::keyframes(&[0.0, 90.0], None, phase, Some(EASE_IN_OUT)), motion::keyframes(&[1.0, 0.8, 1.0], None, phase, Some(EASE_IN_OUT)))
            } else {
                (0.0, 1.0)
            };
            let spin = egui::emath::Rot2::from_angle(turn.to_radians());
            let star = star_points(p(11.0, 5.0), &[(p(12.0, 12.0), p(19.0, 13.0)), (p(12.0, 14.0), p(11.0, 21.0)), (p(10.0, 14.0), p(3.0, 13.0)), (p(10.0, 12.0), p(11.0, 5.0))]);
            let origin = p(11.0, 13.0);
            let points: Vec<Pos2> = star.iter().map(|&q| map(origin + spin * ((q - origin) * size))).collect();
            motion::fill_star(painter, map(origin), &points, &|_| color);

            let twinkle_phase = motion::looping(time, 1.2, 0.0);
            let (tw, op) = if moving {
                (motion::keyframes(&[0.4, 1.0, 0.4], None, twinkle_phase, Some(EASE_IN_OUT)), motion::keyframes(&[0.3, 1.0, 0.3], None, twinkle_phase, Some(EASE_IN_OUT)))
            } else {
                (1.0, 1.0)
            };
            let small = star_points(p(18.0, 2.0), &[(p(18.4, 4.6), p(21.0, 5.0)), (p(18.4, 5.4), p(18.0, 8.0)), (p(17.6, 5.4), p(15.0, 5.0)), (p(17.6, 4.6), p(18.0, 2.0))]);
            let origin = p(18.0, 5.0);
            let points: Vec<Pos2> = small.iter().map(|&q| map(origin + (q - origin) * tw)).collect();
            let twinkle = color.gamma_multiply(op);
            motion::fill_star(painter, map(origin), &points, &|_| twinkle);
        }
        StatusKind::Researching => {
            let phase = motion::looping(time, 2.0, 0.0);
            let (dx, dy) = if moving {
                (motion::keyframes(&[0.0, 2.0, 0.0, -2.0, 0.0], None, phase, None), motion::keyframes(&[-2.0, 0.0, 2.0, 0.0, -2.0], None, phase, None))
            } else {
                (0.0, 0.0)
            };
            let d = Vec2::new(dx, dy);
            painter.circle_stroke(map(p(10.5, 10.5) + d), 5.5 * s, egui::Stroke::new(2.25 * s, color));
            motion::round_line(painter, &[map(p(14.75, 14.75) + d), map(p(19.0, 19.0) + d)], 2.5 * s, color);
        }
        StatusKind::Analyzing => {
            for (i, x) in [6.0, 12.0, 18.0].into_iter().enumerate() {
                let top = if moving { motion::keyframes(&[15.0, 5.0, 15.0], None, motion::looping(time, 0.9, i as f32 * 0.15), Some(EASE_IN_OUT)) } else { 10.0 };
                motion::round_line(painter, &[map(p(x, top)), map(p(x, 19.0))], 3.0 * s, color);
            }
        }
        StatusKind::Writing => {
            let phase = motion::looping(time, 2.4, 0.0);
            let mut times: Vec<f32> = (0..WAVE_PROGRESS.len()).map(|i| i as f32 / (WAVE_PROGRESS.len() - 1) as f32 * DRAW_END).collect();
            times.extend([HOLD_END, 1.0]);
            let track = |values: &[f32], tail: [f32; 2]| {
                let mut v = values.to_vec();
                v.extend(tail);
                motion::keyframes(&v, Some(&times), phase, None)
            };
            let (drawn, ink, pen) = if moving {
                let ones = [1.0; 21];
                (track(&WAVE_PROGRESS, [1.0, 1.0]), track(&ones, [1.0, 0.0]), p(track(&WAVE_X, [WAVE_X[20], WAVE_X[0]]), track(&WAVE_Y, [WAVE_Y[20], WAVE_Y[0]])))
            } else {
                (1.0, 1.0, p(WAVE_X[20], WAVE_Y[20]))
            };
            let shift = Vec2::new(-1.2, -2.0);
            let mut wave = vec![p(3.0, 19.0)];
            wave.extend(motion::cubic_points(p(3.0, 19.0), p(4.11, 16.3), p(5.06, 16.3), p(6.17, 19.0), 16));
            wave.extend(motion::cubic_points(p(6.17, 19.0), p(7.27, 21.7), p(8.22, 21.7), p(9.33, 19.0), 16));
            wave.extend(motion::cubic_points(p(9.33, 19.0), p(10.44, 16.3), p(11.39, 16.3), p(12.5, 19.0), 16));
            let line: Vec<Pos2> = motion::partial(&wave, drawn).into_iter().map(|q| map(q + shift)).collect();
            if drawn > 0.0 {
                motion::round_line(painter, &line, 2.25 * s, color.gamma_multiply(ink));
            }
            // The pen, its tip on the point being drawn.
            let body = pen_points();
            let points: Vec<Pos2> = body.iter().map(|&q| map(pen + shift + (q - p(3.0, 21.0)) * 0.66)).collect();
            let mid = points.iter().fold(Vec2::ZERO, |acc, q| acc + q.to_vec2()) / points.len() as f32;
            motion::fill_star(painter, mid.to_pos2(), &points, &|_| color);
        }
        StatusKind::Done => {
            let drawn = if moving { Spring::new(0.6, 0.0).step(age - 0.1) } else { 1.0 };
            let check = motion::partial(&[map(p(5.0, 12.5)), map(p(10.0, 17.5)), map(p(19.0, 7.0))], drawn);
            if drawn > 0.0 {
                motion::round_line(painter, &check, 2.5 * s, color);
            }
        }
        StatusKind::Error => {
            let red = c.danger.gamma_multiply(alpha);
            let dx = if moving { motion::keyframes(&[0.0, -3.0, 3.0, -2.0, 2.0, 0.0], None, ((age - 0.1) / 0.45).clamp(0.0, 1.0), Some(EASE_IN_OUT)) } else { 0.0 };
            let d = Vec2::new(dx, 0.0);
            motion::round_line(painter, &[map(p(7.0, 7.0) + d), map(p(17.0, 17.0) + d)], 2.5 * s, red);
            motion::round_line(painter, &[map(p(17.0, 7.0) + d), map(p(7.0, 17.0) + d)], 2.5 * s, red);
        }
        StatusKind::Other => {
            let phase = motion::looping(time, 1.2, 0.0);
            let (k, op) = if moving {
                (motion::keyframes(&[1.0, 0.7, 1.0], None, phase, Some(EASE_IN_OUT)), motion::keyframes(&[1.0, 0.5, 1.0], None, phase, Some(EASE_IN_OUT)))
            } else {
                (1.0, 1.0)
            };
            painter.circle_filled(center, 5.0 * scale * k, color.gamma_multiply(op));
        }
    }
}

/// A closed outline of quadratic curves from `start`, as (control, end) pairs.
fn star_points(start: Pos2, curves: &[(Pos2, Pos2)]) -> Vec<Pos2> {
    let mut points = vec![start];
    let mut from = start;
    for &(ctrl, to) in curves {
        points.extend(motion::quad_points(from, ctrl, to, 8));
        from = to;
    }
    points.pop(); // The outline closes on its start.
    points
}

/// The pen's body on the 24-unit grid, tip at (3, 21).
fn pen_points() -> Vec<Pos2> {
    let mut points = vec![p(3.78181, 16.3092), p(3.0, 21.0), p(7.69086, 20.2182)];
    points.extend(motion::cubic_points(p(7.69086, 20.2182), p(8.50544, 20.0825), p(9.25725, 19.6956), p(9.84119, 19.1116), 6));
    points.push(p(20.4198, 8.53288));
    points.extend(motion::cubic_points(p(20.4198, 8.53288), p(21.1934, 7.75922), p(21.1934, 6.5049), p(20.4197, 5.73126), 6));
    points.push(p(18.2687, 3.58024));
    points.extend(motion::cubic_points(p(18.2687, 3.58024), p(17.495, 2.80658), p(16.2406, 2.80659), p(15.4669, 3.58027), 6));
    points.push(p(4.88841, 14.159));
    points.extend(motion::cubic_points(p(4.88841, 14.159), p(4.30447, 14.7429), p(3.91757, 15.4947), p(3.78181, 16.3092), 6));
    points.pop(); // Back at the start.
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_reads_like_the_component() {
        assert_eq!(format_elapsed(0), "0s");
        assert_eq!(format_elapsed(59), "59s");
        assert_eq!(format_elapsed(65), "1m 05s");
        assert_eq!(format_elapsed(600), "10m 00s");
    }

    #[test]
    fn favicon_hues_match_the_web_hash() {
        // FNV-1a 32-bit of "a" is 0xe40c292c.
        assert_eq!(hash("a"), 0xe40c_292c);
        assert_eq!(hash(""), 2_166_136_261);
    }

    #[test]
    fn outlines_close_without_repeating_their_start() {
        let pen = pen_points();
        assert_ne!(pen.first(), pen.last());
        assert!(pen.len() > 20);
    }
}
