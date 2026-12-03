//! The launch sequence. Palm opens on black; the home wallpaper's blade of
//! light streaks in along its own axis, the rest of the field comes up behind
//! it, the palm mark fades in bright, and then the app arrives around it:
//! the chrome fades up while the mark settles into its watermark and the
//! home page cascades in.
//!
//! Nothing here is a separate picture of the wallpaper. The sequence paints a
//! cover over the real home page and opens it, so the last frame *is* the
//! home screen, pixel for pixel.

use eframe::egui;
use egui::{Color32, Rect};

use crate::theme::{self, Theme};

/// Black, before anything moves.
const T_BEAM: f32 = 0.30;
/// How long the blade takes to cross the window.
const BEAM_DUR: f32 = 1.15;
/// The field around the blade starts coming up while it is still travelling.
const T_FIELD: f32 = 0.95;
const FIELD_DUR: f32 = 1.00;
/// The mark fades in once the light has landed.
const T_MARK: f32 = 1.55;
const MARK_DUR: f32 = 0.85;
/// The app arrives: chrome fades up, the home page cascades in.
pub const T_UI: f32 = 2.55;
const CHROME_DUR: f32 = 0.50;
/// The mark eases from bright back to its watermark while the page arrives.
const SETTLE_DUR: f32 = 0.90;
const T_END: f32 = T_UI + SETTLE_DUR;

/// Where the sequence stands at one moment. Every field runs 0 → 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// The blade's travel across the window.
    pub beam: f32,
    /// The rest of the wallpaper coming up.
    pub field: f32,
    /// The mark's opacity.
    pub mark: f32,
    /// How far the mark is lifted above its watermark strength (1 = bright).
    pub boost: f32,
    /// The chrome (sidebar, titlebar) fading up from the cover.
    pub chrome: f32,
    /// The home page may start its entrance.
    pub ui: bool,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// The sequence at `t` seconds, or `None` once it is over.
pub fn frame_at(t: f32) -> Option<Frame> {
    if t >= T_END {
        return None;
    }
    Some(Frame {
        beam: out_cubic((t - T_BEAM) / BEAM_DUR),
        field: smooth((t - T_FIELD) / FIELD_DUR),
        mark: smooth((t - T_MARK) / MARK_DUR),
        boost: 1.0 - smooth((t - T_UI) / SETTLE_DUR),
        chrome: out_cubic((t - T_UI) / CHROME_DUR),
        ui: t >= T_UI,
    })
}

/// How much of the cover is left over the point (`fx`, `fy`) of the home
/// card (both 0..1), and how bright the travelling head of the blade is
/// there. `geometry` is the wallpaper's beam: (entry on the left, slope).
pub fn cover_at(frame: &Frame, geometry: (f32, f32), fx: f32, fy: f32) -> (f32, f32) {
    let (x0, slope) = geometry;
    let dist = fy - (x0 + fx * slope);
    // The head runs from off the left edge to off the right one.
    let head = -0.30 + 1.70 * frame.beam;
    let behind = smooth((head - fx) / 0.30);
    // The opening follows the blade and widens as it lands.
    let width = 0.06 + 0.12 * frame.beam;
    let opened = (-(dist / width).powi(2)).exp() * behind;
    // Until the chrome arrives the card has nothing around it but black, so
    // the light pools toward its middle and never draws the card's outline.
    // The pool opens out to the edges as the chrome comes up.
    let pool = smooth(fx / 0.22) * smooth((1.0 - fx) / 0.22) * smooth(fy / 0.22) * smooth((1.0 - fy) / 0.22);
    let reach = pool + (1.0 - pool) * frame.chrome;
    let cover = (1.0 - opened * reach) * (1.0 - frame.field * reach);

    // A soft bright head on the blade itself, strongest where the blade is,
    // gone by the time it has crossed.
    let strength = theme::beam_strength(fx);
    let on_axis = (-(dist / 0.024).powi(2)).exp();
    let at_head = (-((fx - head + 0.06) / 0.085).powi(2)).exp();
    let fade = 1.0 - smooth((frame.beam - 0.55) / 0.45);
    let glint = strength * strength * on_axis * at_head * fade;
    (cover.clamp(0.0, 1.0), glint.clamp(0.0, 1.0))
}

/// Launch state: a clock that starts once the window has drawn a couple of
/// frames, so first-frame work (fonts, the wallpaper) never eats the opening.
#[derive(Debug, Default)]
pub struct Launch {
    enabled: bool,
    warm_frames: u8,
    t0: Option<f64>,
    /// Hold the sequence at this many seconds (`PALM_LAUNCH_FREEZE`), for
    /// inspecting a single frame.
    freeze: Option<f32>,
}

impl Launch {
    pub fn new(enabled: bool) -> Self {
        let freeze = std::env::var("PALM_LAUNCH_FREEZE").ok().and_then(|v| v.parse::<f32>().ok());
        Self { enabled, warm_frames: 0, t0: None, freeze }
    }

    /// Advance the clock. Returns this frame's state while the sequence runs.
    /// `on_home` is false once the user is anywhere but the bare home page,
    /// which ends the sequence for good.
    pub fn tick(&mut self, ctx: &egui::Context, on_home: bool) -> Option<Frame> {
        if !self.enabled {
            return None;
        }
        if !on_home {
            self.enabled = false;
            return None;
        }
        let now = ctx.input(|i| i.time);
        let t = match self.t0 {
            Some(t0) => (now - t0) as f32,
            None => {
                self.warm_frames += 1;
                if self.warm_frames > 2 {
                    self.t0 = Some(now);
                }
                0.0
            }
        };
        if let Some(at) = self.freeze {
            return frame_at(at);
        }
        // Any key or click skips straight to the app arriving.
        let pressed = ctx.input(|i| {
            i.pointer.any_pressed()
                || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)))
        });
        let t = if pressed && t < T_UI && self.t0.is_some() {
            self.t0 = Some(now - T_UI as f64);
            T_UI
        } else {
            t
        };
        match frame_at(t) {
            Some(frame) => {
                ctx.request_repaint();
                Some(frame)
            }
            None => {
                self.enabled = false;
                None
            }
        }
    }
}

/// Paint the cover: solid over the chrome until the app arrives, and over
/// the home `card` a sheet that opens along the wallpaper's blade.
pub fn paint_cover(painter: &egui::Painter, theme: &Theme, frame: &Frame, full: Rect, card: Rect, geometry: (f32, f32)) {
    // Black in the dark; in a light theme the cover is the chrome itself, so
    // the page surfaces out of its own paper rather than out of a black box.
    let base = if theme.dark { Color32::BLACK } else { theme.chrome() };
    let (br, bg, bb) = (base.r() as f32, base.g() as f32, base.b() as f32);
    let tint = |a: f32| Color32::from_rgba_premultiplied((br * a) as u8, (bg * a) as u8, (bb * a) as u8, (255.0 * a).round() as u8);

    // The chrome: everything outside the card.
    let chrome = 1.0 - frame.chrome;
    if chrome > 0.0 {
        let fill = tint(chrome);
        for r in [
            Rect::from_min_max(full.min, egui::pos2(full.right(), card.top())),
            Rect::from_min_max(egui::pos2(full.left(), card.bottom()), full.max),
            Rect::from_min_max(egui::pos2(full.left(), card.top()), egui::pos2(card.left(), card.bottom())),
            Rect::from_min_max(egui::pos2(card.right(), card.top()), egui::pos2(full.right(), card.bottom())),
        ] {
            if r.width() > 0.0 && r.height() > 0.0 {
                painter.rect_filled(r, egui::CornerRadius::ZERO, fill);
            }
        }
    }

    // The card: nothing left to cover once the chrome is fully up.
    if frame.chrome >= 1.0 {
        return;
    }
    const NX: usize = 128;
    const NY: usize = 80;
    // The head of the blade is light added on top of the cover (premultiplied
    // colour above its alpha adds). Only in the dark: paper has no glow.
    let glow = if theme.dark { (150.0, 168.0, 200.0) } else { (0.0, 0.0, 0.0) };
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve((NX + 1) * (NY + 1));
    mesh.indices.reserve(NX * NY * 6);
    for j in 0..=NY {
        let fy = j as f32 / NY as f32;
        for i in 0..=NX {
            let fx = i as f32 / NX as f32;
            let (cover, glint) = cover_at(frame, geometry, fx, fy);
            let color = Color32::from_rgba_premultiplied(
                (br * cover + glow.0 * glint).min(255.0) as u8,
                (bg * cover + glow.1 * glint).min(255.0) as u8,
                (bb * cover + glow.2 * glint).min(255.0) as u8,
                (255.0 * cover).round() as u8,
            );
            mesh.colored_vertex(egui::pos2(card.left() + card.width() * fx, card.top() + card.height() * fy), color);
        }
    }
    let row = (NX + 1) as u32;
    for j in 0..NY as u32 {
        for i in 0..NX as u32 {
            let a = j * row + i;
            mesh.add_triangle(a, a + 1, a + row);
            mesh.add_triangle(a + 1, a + row + 1, a + row);
        }
    }
    painter.with_clip_rect(card).add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEOMETRY: (f32, f32) = (0.04, 0.50);

    #[test]
    fn opens_on_a_full_cover() {
        let f = frame_at(0.0).unwrap();
        assert_eq!((f.beam, f.field, f.mark, f.chrome), (0.0, 0.0, 0.0, 0.0));
        assert!(!f.ui);
        for (fx, fy) in [(0.0, 0.0), (0.4, 0.24), (0.5, 0.5), (1.0, 1.0)] {
            let (cover, glint) = cover_at(&f, GEOMETRY, fx, fy);
            assert!(cover > 0.999, "cover at ({fx},{fy}) was {cover}");
            assert!(glint < 0.002);
        }
    }

    #[test]
    fn the_blade_opens_before_the_field() {
        // Mid-sweep: on the blade, behind the head, the page shows; far from
        // the blade it is still covered.
        let f = frame_at(T_BEAM + BEAM_DUR * 0.5).unwrap();
        let on_blade = cover_at(&f, GEOMETRY, 0.30, 0.04 + 0.30 * 0.50).0;
        let far = cover_at(&f, GEOMETRY, 0.30, 0.95).0;
        assert!(on_blade < 0.2, "on the blade: {on_blade}");
        assert!(far > 0.9, "far from the blade: {far}");
    }

    #[test]
    fn the_cover_is_gone_before_the_app_arrives() {
        let f = frame_at(T_UI).unwrap();
        assert!(f.ui);
        assert_eq!(f.field, 1.0);
        assert_eq!(f.mark, 1.0);
        assert_eq!(f.boost, 1.0);
        assert_eq!(f.chrome, 0.0);
        // The middle is open; the card's edge is still under the cover, so
        // its outline never shows against the black chrome.
        assert_eq!(cover_at(&f, GEOMETRY, 0.5, 0.5), (0.0, 0.0));
        assert_eq!(cover_at(&f, GEOMETRY, 0.0, 0.3).0, 1.0);
        // Once the chrome is up, nothing is covered anywhere.
        let f = frame_at(T_UI + CHROME_DUR).unwrap();
        for (fx, fy) in [(0.0, 0.0), (0.0, 0.3), (0.5, 0.5), (1.0, 1.0)] {
            assert_eq!(cover_at(&f, GEOMETRY, fx, fy), (0.0, 0.0));
        }
    }

    #[test]
    fn every_value_moves_one_way() {
        let mut last = frame_at(0.0).unwrap();
        let mut t = 0.0;
        while let Some(f) = frame_at(t) {
            assert!(f.beam >= last.beam && f.field >= last.field && f.mark >= last.mark && f.chrome >= last.chrome);
            assert!(f.boost <= last.boost);
            // The cover never closes again once it has opened.
            let (now, _) = cover_at(&f, GEOMETRY, 0.42, 0.25);
            let (before, _) = cover_at(&last, GEOMETRY, 0.42, 0.25);
            assert!(now <= before + 1e-5);
            last = f;
            t += 1.0 / 120.0;
        }
        // It ends settled: mark at watermark strength, chrome fully up.
        assert!(last.boost < 0.01 && last.chrome > 0.999);
        assert!(frame_at(T_END).is_none());
    }
}
