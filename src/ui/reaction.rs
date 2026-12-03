//! Reactions to a reply, ported from the EmojiReaction component: a round
//! trigger (a smiling face with a plus, or the reaction picked last) opens
//! a pill of emoji above it (below when there is no room), joined to the
//! trigger by a tail of two dots. Each emoji pops in after the one before,
//! lifts and grows on hover, and pressing one sends a burst of copies
//! floating up — again every 0.55 s while it is held. Pressing the trigger
//! and sliding onto an emoji picks it on release. Escape or a click
//! elsewhere closes the pill; the arrow keys move between emoji.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};

use crate::theme::Theme;
use crate::ui::emoji;
use crate::ui::icon::Icon;
use crate::ui::motion::{self, Bezier, Spring, EASE_IN_OUT, EASE_OUT};

/// The reactions offered, with what each one means.
pub const REACTIONS: [(&str, &str); 5] =
    [("🤩", "Loved it"), ("👍", "Good response"), ("🥲", "Almost there"), ("👎", "Bad response"), ("😣", "Frustrating")];

/// `bg-[#F4F4F9] dark:bg-[#262626]`.
const SURFACE_LIGHT: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF9);
const SURFACE_DARK: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);

// The "sm" size: a 32 px trigger in the component, 28 px here to sit in
// the reply's action row.
const TRIGGER: f32 = 28.0;
const ICON: f32 = 16.0;
const EMOJI: f32 = 26.0;
const ITEM_PAD: f32 = 4.0;
const ITEM: f32 = EMOJI + ITEM_PAD * 2.0;
const PILL_GAP: f32 = 2.0;
const PILL_PAD: f32 = 4.0;
const BURST: f32 = 26.0;

const BURST_COUNT: usize = 5;
const HOLD_INTERVAL: f64 = 0.55;
const MAX_PARTICLES: usize = 60;
const RISE: f32 = 450.0;
const LAUNCH_SPREAD: f32 = 6.0;
const CLIMB_SPREAD: f32 = 78.0;
/// A soft ease out: about 65% of the way by halfway, so it keeps moving.
const CLIMB: Bezier = Bezier(0.4, 0.3, 0.5, 1.0);
const SWAY: [f32; 4] = [0.0, 0.3, 0.65, 1.0];

const GAP: f32 = 16.0;
const EDGE: f32 = 8.0;

/// `{ stiffness: 520, damping: 30 }` as a duration and bounce.
const BAR: Spring = Spring::new(0.45, 0.34);
/// `{ stiffness: 800, damping: 25 }`.
const ITEM_SPRING: Spring = Spring::new(0.5, 0.56);

#[derive(Clone, Copy)]
struct Particle {
    emoji: usize,
    /// Where it starts, relative to the pill's top-left corner.
    origin: Vec2,
    x: f32,
    drift: f32,
    tilt: f32,
    travel: f32,
    scale: f32,
    blur: f32,
    fade_at: f32,
    duration: f32,
    delay: f32,
    born: f64,
}

#[derive(Clone, Default)]
struct State {
    open: bool,
    /// The reaction picked last, shown on the trigger.
    last: Option<usize>,
    particles: Vec<Particle>,
    active: usize,
    /// The arrow keys have been used, so the active emoji shows a ring.
    keyboard: bool,
    /// The emoji being held, and when it fires next.
    hold: Option<(usize, f64)>,
    /// The press that opened the pill is still down.
    just_opened: bool,
    opened_at: f64,
    closed_at: f64,
    seed: u64,
}

impl State {
    fn close(&mut self, now: f64) {
        if self.open {
            self.closed_at = now;
        }
        self.open = false;
        self.hold = None;
        self.just_opened = false;
        self.particles.clear();
    }

    fn random(&mut self, min: f32, max: f32) -> f32 {
        // xorshift64*
        let mut x = self.seed.max(1);
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        let unit = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32;
        min + unit * (max - min)
    }

    /// Pick `emoji`, and unless motion is reduced, send a burst up from
    /// `from` (relative to the pill).
    fn react(&mut self, emoji: usize, from: Vec2, now: f64, moving: bool) {
        self.last = Some(emoji);
        if !moving {
            return;
        }
        if self.seed == 0 {
            self.seed = (now.to_bits() ^ 0x9E37_79B9_7F4A_7C15) | 1;
        }
        for i in 0..BURST_COUNT {
            let lane = self.random(-1.0, 1.0);
            let dir = if lane < 0.0 { -1.0 } else { 1.0 };
            let particle = Particle {
                emoji,
                origin: from,
                x: lane * LAUNCH_SPREAD,
                drift: lane * CLIMB_SPREAD,
                tilt: self.random(1.0, 4.0) * dir,
                travel: RISE * self.random(0.86, 1.0),
                scale: self.random(0.78, 1.05),
                blur: self.random(0.18, 0.3),
                fade_at: self.random(0.55, 0.88),
                duration: self.random(1.4, 1.8),
                delay: i as f32 * 0.25,
                born: now,
            };
            self.particles.push(particle);
        }
        let excess = self.particles.len().saturating_sub(MAX_PARTICLES);
        self.particles.drain(..excess);
    }
}

fn surface(theme: &Theme) -> Color32 {
    if theme.dark {
        SURFACE_DARK
    } else {
        SURFACE_LIGHT
    }
}

/// Whether a reaction pill was open last frame, so the app's own Escape
/// handling can leave the key to it.
pub fn is_open(ctx: &egui::Context) -> bool {
    let seen = ctx.data(|d| d.get_temp::<u64>(egui::Id::new("palm-reaction-open")));
    seen.is_some_and(|pass| pass + 1 >= ctx.cumulative_pass_nr())
}

/// The reaction picked for the reply `id`, if any.
pub fn picked(ctx: &egui::Context, id: egui::Id) -> Option<usize> {
    ctx.data(|d| d.get_temp::<State>(id.with("reaction"))).and_then(|s| s.last)
}

/// The trigger at `rect` and, when open, its pill. Returns the reaction
/// picked this frame.
pub fn show(ui: &mut egui::Ui, theme: &Theme, id: egui::Id, rect: Rect, appear: f32) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let key = id.with("reaction");
    let mut s: State = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    let now = ctx.input(|i| i.time);
    let moving = theme.motion > 0.0;
    let c = &theme.colors;
    let mut picked = None;

    // ---- trigger
    let trigger = Rect::from_center_size(rect.center(), Vec2::splat(TRIGGER));
    let resp = ui.interact(trigger, id.with("reaction-trigger"), Sense::click());
    let t = crate::ui::components::hover_t(ui, theme, &resp);
    let pointer = ctx.input(|i| i.pointer.interact_pos());
    let pressed = ctx.input(|i| i.pointer.primary_pressed());
    let released = ctx.input(|i| i.pointer.primary_released());
    let down = ctx.input(|i| i.pointer.primary_down());

    if pressed && !s.open && pointer.is_some_and(|p| trigger.contains(p)) && ui.is_enabled() {
        s.open = true;
        s.just_opened = true;
        s.opened_at = now;
        s.active = 0;
        s.keyboard = false;
        // The pill takes the keys, as focus moves to its first emoji.
        if let Some(focused) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(focused));
        }
    }

    // ---- the pill's place: centred over the trigger, kept on screen
    let pill_w = PILL_PAD * 2.0 + ITEM * REACTIONS.len() as f32 + PILL_GAP * (REACTIONS.len() - 1) as f32;
    let pill_h = PILL_PAD * 2.0 + ITEM;
    let screen = ctx.screen_rect();
    let top_limit = ui.clip_rect().top().max(screen.top());
    let anchored = trigger.center().x - pill_w / 2.0;
    let over_left = screen.left() + EDGE - anchored;
    let over_right = anchored + pill_w - (screen.right() - EDGE);
    let shift = if over_left > 0.0 {
        over_left
    } else if over_right > 0.0 {
        -over_right
    } else {
        0.0
    };
    let above = trigger.top() - pill_h - GAP >= top_limit + EDGE;
    let left = anchored + shift;
    let pill = if above {
        Rect::from_min_size(Pos2::new(left, trigger.top() - GAP - pill_h), Vec2::new(pill_w, pill_h))
    } else {
        Rect::from_min_size(Pos2::new(left, trigger.bottom() + GAP), Vec2::new(pill_w, pill_h))
    };
    let item_rect = |i: usize| {
        Rect::from_min_size(Pos2::new(pill.left() + PILL_PAD + i as f32 * (ITEM + PILL_GAP), pill.top() + PILL_PAD), Vec2::splat(ITEM))
    };
    let item_at = |p: Pos2| (0..REACTIONS.len()).find(|&i| item_rect(i).contains(p));

    // Releasing the press that opened the pill over an emoji picks it.
    if s.just_opened && released {
        if let Some(i) = pointer.and_then(item_at) {
            let from = item_rect(i).center() - pill.min;
            s.react(i, from, now, moving);
            picked = Some(i);
        }
        if !pointer.is_some_and(|p| trigger.contains(p)) {
            s.just_opened = false;
        }
    }
    if resp.clicked() {
        if s.just_opened {
            s.just_opened = false;
        } else if s.open {
            s.close(now);
        }
    }

    // Escape, or a press anywhere else, closes it.
    if s.open {
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let outside = pressed && pointer.is_some_and(|p| !trigger.contains(p) && !pill.expand(4.0).contains(p)) && !s.just_opened;
        if escape || outside {
            s.close(now);
        }
    }

    // Keys while open: arrows, Home and End move; Enter or Space picks.
    if s.open {
        let (right, left_key, home, end, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Home),
                i.consume_key(egui::Modifiers::NONE, egui::Key::End),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || i.consume_key(egui::Modifiers::NONE, egui::Key::Space),
            )
        });
        let n = REACTIONS.len();
        let next = if right {
            Some((s.active + 1) % n)
        } else if left_key {
            Some((s.active + n - 1) % n)
        } else if home {
            Some(0)
        } else if end {
            Some(n - 1)
        } else {
            None
        };
        if let Some(next) = next {
            s.active = next;
            s.keyboard = true;
        }
        if enter {
            let i = s.active;
            s.react(i, item_rect(i).center() - pill.min, now, moving);
            picked = Some(i);
        }
    }

    // Pressing an emoji reacts, and holding it keeps reacting.
    if s.open && !s.just_opened {
        if pressed {
            if let Some(i) = pointer.and_then(item_at) {
                s.react(i, item_rect(i).center() - pill.min, now, moving);
                s.active = i;
                s.hold = Some((i, now + HOLD_INTERVAL));
                picked = Some(i);
            }
        }
        if let Some((i, next)) = s.hold {
            let still = down && pointer.is_some_and(|p| item_rect(i).contains(p));
            if !still {
                s.hold = None;
            } else if now >= next {
                s.react(i, item_rect(i).center() - pill.min, now, moving);
                s.hold = Some((i, next + HOLD_INTERVAL));
                picked = Some(i);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - now).max(0.0)));
            }
        }
    }

    // Particles that have landed leave.
    s.particles.retain(|p| ((now - p.born) as f32) < p.delay + p.duration);

    // ---- paint the trigger
    let fill = surface(theme);
    ui.painter().circle_filled(trigger.center(), TRIGGER / 2.0, fill.gamma_multiply(appear));
    let ink = theme.mix(c.text.gamma_multiply(0.6), c.text, t).gamma_multiply(appear);
    let (_, since_open) = motion::changed(&ctx, id.with("reaction-face"), &(s.open, s.last));
    let swap = if moving { Spring::new(0.4, 0.3).step(since_open) } else { 1.0 };
    if moving && swap < 1.0 {
        ctx.request_repaint();
    }
    let k = 0.6 + 0.4 * swap;
    let face = Rect::from_center_size(trigger.center(), Vec2::splat(ICON));
    if s.open {
        Icon::Close.paint_transformed(ui.painter(), face, ink, 2.0, k, 0.0);
    } else if let Some(last) = s.last {
        emoji::paint(ui.painter(), REACTIONS[last].0, trigger.center(), EMOJI * 0.72 * k, 0.0, appear);
    } else {
        Icon::SmilePlus.paint_transformed(ui.painter(), face, ink, 1.7, k, 0.0);
    }
    let tip = if s.open {
        "Close reactions".to_string()
    } else if let Some(last) = s.last {
        format!("Reacted: {}", REACTIONS[last].1.to_lowercase())
    } else {
        "Add a reaction".to_string()
    };
    if !s.open {
        crate::ui::components::pointer(resp, theme).on_hover_text(tip);
    } else if theme.pointer_cursors && resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // ---- the pill, opening and closing on a spring from its tail end
    let v = motion::spring_to(&ctx, theme, id.with("reaction-open"), if s.open { 1.0 } else { 0.0 }, BAR);
    if v > 0.002 || s.open {
        // (Read the pass number first: asking for it inside `data_mut` would
        // wait on the lock `data_mut` holds.)
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("palm-reaction-open"), pass));
        let closing = !s.open;
        let opacity = v.clamp(0.0, 1.0);
        let (scale, lift) = if closing { (0.9 + 0.1 * v, 6.0 * (1.0 - v)) } else { (0.85 + 0.15 * v, 10.0 * (1.0 - v)) };
        let dy = if above { lift } else { -lift };
        let origin = Pos2::new(pill.center().x, if above { pill.bottom() } else { pill.top() });
        let map = |p: Pos2| origin + (p - origin) * scale + Vec2::new(0.0, dy);
        let map_rect = |r: Rect| Rect::from_min_max(map(r.min), map(r.max));

        let layer = egui::LayerId::new(egui::Order::Foreground, id.with("reaction-layer"));
        let painter = ctx.layer_painter(layer).with_clip_rect(screen);
        // Hits on the pill land on it, not on the reply underneath.
        egui::Area::new(id.with("reaction-area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pill.min)
            .interactable(true)
            .show(&ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(pill.size(), Sense::hover());
            });

        // Surface and tail.
        let fill = surface(theme).gamma_multiply(opacity);
        let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(if theme.dark { 70 } else { 22 }) };
        painter.add(shadow.as_shape(map_rect(pill), CornerRadius::same((pill_h * scale / 2.0) as u8)));
        painter.rect_filled(map_rect(pill), CornerRadius::same((pill_h * scale / 2.0).round() as u8), fill);
        if !theme.dark {
            painter.rect_stroke(map_rect(pill), CornerRadius::same((pill_h * scale / 2.0).round() as u8), Stroke::new(1.0_f32, Color32::from_black_alpha((10.0 * opacity) as u8)), egui::StrokeKind::Outside);
        }
        let tail_x = trigger.center().x;
        let (big, small) = if above {
            (Pos2::new(tail_x, pill.bottom() - 2.0), Pos2::new(tail_x + 6.0, pill.bottom() + 13.0))
        } else {
            (Pos2::new(tail_x, pill.top() + 2.0), Pos2::new(tail_x + 6.0, pill.top() - 13.0))
        };
        painter.circle_filled(map(big), 6.0 * scale, fill);
        painter.circle_filled(map(small), 3.0 * scale, fill);

        // The burst rises behind the emoji.
        for p in &s.particles {
            let local = (now - p.born) as f32 - p.delay;
            if local < 0.0 {
                continue;
            }
            let k = (local / p.duration).clamp(0.0, 1.0);
            let climb = CLIMB.ease(k);
            let x = p.x + p.drift * climb;
            let y = -p.travel * climb;
            let size = motion::keyframes(&[0.6, p.scale * 1.15, p.scale, p.scale * 0.75], Some(&[0.0, 0.1, 0.22, 1.0]), k, Some(EASE_OUT));
            let turn = motion::keyframes(&[0.0, p.tilt, -p.tilt * 0.65, p.tilt * 0.35], Some(&SWAY), k, Some(EASE_IN_OUT));
            let alpha = motion::keyframes(&[0.0, 1.0, 1.0, 0.0], Some(&[0.0, 0.03, p.fade_at, 1.0]), k, None);
            let blur = motion::keyframes(&[0.0, 0.0, p.blur * BURST], Some(&[0.0, 0.12, 1.0]), k, Some(CLIMB));
            let center = map(pill.min + p.origin) + Vec2::new(x, y);
            paint_blurred(&painter, REACTIONS[p.emoji].0, center, BURST * size, turn.to_radians(), alpha * opacity, blur);
        }
        if !s.particles.is_empty() {
            ctx.request_repaint();
        }

        // The emoji: each pops in after the one before, and lifts on hover.
        let hover = pointer.filter(|_| s.open).and_then(item_at);
        for (i, (glyph, _)) in REACTIONS.iter().enumerate() {
            let r = item_rect(i);
            let pop = if moving && !closing { ITEM_SPRING.step((now - s.opened_at) as f32 - (0.04 + i as f32 * 0.035)) } else { 1.0 };
            let held = s.hold.is_some_and(|(h, _)| h == i) || (down && hover == Some(i) && !s.just_opened);
            let target = if held {
                0.92
            } else if hover == Some(i) && moving {
                1.28
            } else {
                1.0
            };
            let gesture = motion::spring_to(&ctx, theme, id.with(("reaction-item", i)), target, ITEM_SPRING);
            let up = motion::spring_to(&ctx, theme, id.with(("reaction-lift", i)), if hover == Some(i) && !held && moving { -4.0 } else { 0.0 }, ITEM_SPRING);
            let size = EMOJI * (0.4 + 0.6 * pop) * gesture * scale;
            let center = map(r.center()) + Vec2::new(0.0, up * scale);
            if s.keyboard && s.active == i && s.open {
                painter.circle_stroke(map(r.center()), ITEM / 2.0 * scale, Stroke::new(2.0_f32, c.sky.gamma_multiply(opacity)));
            }
            emoji::paint(&painter, glyph, center, size, 0.0, pop.clamp(0.0, 1.0) * opacity);
        }
        if s.open {
            if let Some(i) = hover {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                egui::show_tooltip_at_pointer(&ctx, egui::LayerId::new(egui::Order::Tooltip, id.with("reaction-tip")), id.with(("reaction-tip", i)), |ui| {
                    ui.label(REACTIONS[i].1);
                });
            }
        }
        if moving && (now - s.opened_at) < 1.0 {
            ctx.request_repaint();
        }
    } else if !s.particles.is_empty() {
        s.particles.clear();
    }

    let _ = s.closed_at;
    ctx.data_mut(|d| d.insert_temp(key, s));
    picked
}

/// Blur by stacking soft copies: as `blur` grows, more of the emoji moves
/// from the sharp centre copy into a ring of offset ones.
fn paint_blurred(painter: &egui::Painter, glyph: &str, center: Pos2, size: f32, angle: f32, alpha: f32, blur: f32) {
    if alpha <= 0.0 {
        return;
    }
    if blur < 0.5 {
        emoji::paint(painter, glyph, center, size, angle, alpha);
        return;
    }
    let spread = (blur / 8.0).clamp(0.0, 0.8);
    emoji::paint(painter, glyph, center, size, angle, alpha * (1.0 - spread));
    let ring = 8;
    for k in 0..ring {
        let a = std::f32::consts::TAU * k as f32 / ring as f32;
        let offset = Vec2::new(a.cos(), a.sin()) * blur * 0.5;
        emoji::paint(painter, glyph, center + offset, size, angle, alpha * spread / ring as f32 * 2.2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_is_five_and_the_crowd_stays_bounded() {
        let mut s = State::default();
        s.react(1, Vec2::new(20.0, 20.0), 1.0, true);
        assert_eq!(s.particles.len(), BURST_COUNT);
        assert_eq!(s.last, Some(1));
        for k in 0..30 {
            s.react(k % 5, Vec2::ZERO, 2.0 + k as f64, true);
        }
        assert_eq!(s.particles.len(), MAX_PARTICLES);
        let p = s.particles[0];
        assert!(p.travel <= RISE && p.travel >= RISE * 0.86 - 0.01);
        assert!(p.drift.abs() <= CLIMB_SPREAD && p.duration >= 1.4 && p.duration <= 1.8);
    }

    #[test]
    fn reduced_motion_picks_without_a_burst() {
        let mut s = State::default();
        s.react(3, Vec2::ZERO, 1.0, false);
        assert_eq!(s.last, Some(3));
        assert!(s.particles.is_empty());
    }

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>, picks: &mut Vec<usize>) {
        let theme = Theme::resolve_with(ctx, &crate::settings::AppearanceSettings::default(), 13.0);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), events, ..Default::default() };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let trigger = Rect::from_min_size(Pos2::new(400.0, 400.0), Vec2::splat(TRIGGER));
                if let Some(i) = show(ui, &theme, egui::Id::new("reply"), trigger, 1.0) {
                    picks.push(i);
                }
            });
        });
    }

    fn click(ctx: &egui::Context, pos: Pos2, picks: &mut Vec<usize>) {
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(ctx, vec![egui::Event::PointerMoved(pos)], picks);
        frame(ctx, vec![button(true)], picks);
        frame(ctx, vec![button(false)], picks);
        frame(ctx, vec![], picks);
    }

    fn open(ctx: &egui::Context) -> bool {
        ctx.data(|d| d.get_temp::<State>(egui::Id::new("reply").with("reaction"))).is_some_and(|s| s.open)
    }

    #[test]
    fn the_pill_opens_picks_and_closes_like_the_component() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx, crate::theme::FontPrefs::from_settings(&crate::settings::AppearanceSettings::default()));
        let mut picks = Vec::new();
        frame(&ctx, vec![], &mut picks);
        let trigger = Pos2::new(400.0 + TRIGGER / 2.0, 400.0 + TRIGGER / 2.0);

        click(&ctx, trigger, &mut picks);
        assert!(open(&ctx), "a click on the trigger opens the pill");

        // The pill sits centred above the trigger, 16 px up.
        let pill_w = PILL_PAD * 2.0 + ITEM * 5.0 + PILL_GAP * 4.0;
        let left = trigger.x - pill_w / 2.0;
        let top = 400.0 - GAP - (PILL_PAD * 2.0 + ITEM);
        let item = |i: usize| Pos2::new(left + PILL_PAD + i as f32 * (ITEM + PILL_GAP) + ITEM / 2.0, top + PILL_PAD + ITEM / 2.0);
        click(&ctx, item(1), &mut picks);
        assert_eq!(picks, vec![1], "pressing 👍 reacts once");
        assert!(open(&ctx), "reacting keeps the pill open for more");
        assert_eq!(picked(&ctx, egui::Id::new("reply")), Some(1), "the trigger now shows 👍");

        let escape = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        frame(&ctx, vec![escape], &mut picks);
        assert!(!open(&ctx), "Escape closes it");

        click(&ctx, trigger, &mut picks);
        assert!(open(&ctx));
        click(&ctx, Pos2::new(100.0, 650.0), &mut picks);
        assert!(!open(&ctx), "a click elsewhere closes it");

        // Pressing the trigger and releasing over an emoji picks it.
        let down = egui::Event::PointerButton { pos: trigger, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        let up = egui::Event::PointerButton { pos: item(4), button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
        frame(&ctx, vec![egui::Event::PointerMoved(trigger)], &mut picks);
        frame(&ctx, vec![down], &mut picks);
        frame(&ctx, vec![egui::Event::PointerMoved(item(4))], &mut picks);
        frame(&ctx, vec![up], &mut picks);
        assert_eq!(picks, vec![1, 4], "sliding from the trigger to 😣 picks it on release");
        assert_eq!(picked(&ctx, egui::Id::new("reply")), Some(4));
    }

    #[test]
    fn closing_drops_the_flight() {
        let mut s = State { open: true, ..Default::default() };
        s.react(0, Vec2::ZERO, 1.0, true);
        s.close(2.0);
        assert!(!s.open && s.particles.is_empty() && s.hold.is_none());
        assert_eq!(s.last, Some(0));
    }
}
