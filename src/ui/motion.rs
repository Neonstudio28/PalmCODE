//! Motion for the chat, ported from the web components Palm's replies are
//! modelled on (an AI status line, a streaming response and a web search
//! card, all built on Motion). Here are their building blocks in egui terms:
//! springs given a duration and a bounce, solved the way Motion solves them;
//! cubic-bezier easing; keyframe tracks; mount and change timers; the
//! shimmer that sweeps across a working label; gradients clipped to rounded
//! rects and discs; and OKLCH colours.
//!
//! Every animation honours Palm's motion preference: with reduced motion,
//! springs land at once and loops hold still.

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use egui::emath::GuiRounding;

use crate::theme::Theme;

// ---- springs ----------------------------------------------------------------

/// Motion's `{ type: "spring", duration, bounce }`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub duration: f32,
    pub bounce: f32,
}

impl Spring {
    pub const fn new(duration: f32, bounce: f32) -> Self {
        Self { duration, bounce }
    }

    /// Damping ratio and natural frequency, found the way Motion finds them:
    /// the envelope of the motion falls to 0.001 of the distance by
    /// `duration`.
    fn params(self) -> (f32, f32) {
        let zeta = (1.0 - self.bounce).clamp(0.05, 1.0);
        let d = self.duration.max(0.01);
        let omega = if zeta < 1.0 {
            let ratio = (1.0 - zeta * zeta).sqrt() / zeta;
            -(0.001 * ratio).ln() / (zeta * d)
        } else {
            // Critically damped: e^-x (1 + x) = 0.001.
            9.2335 / d
        };
        (zeta, omega)
    }

    /// Where a spring let go at 0 and pulled to 1 is after `t` seconds.
    pub fn step(self, t: f32) -> f32 {
        if t <= 0.0 {
            return 0.0;
        }
        if t >= self.duration * 1.5 {
            return 1.0;
        }
        let (zeta, omega) = self.params();
        if zeta < 1.0 {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega * t).exp();
            1.0 - decay * ((wd * t).cos() + (zeta * omega / wd) * (wd * t).sin())
        } else {
            1.0 - (-omega * t).exp() * (1.0 + omega * t)
        }
    }
}

/// Advance a spring by `dt` seconds toward `target`.
pub fn integrate(spring: Spring, value: &mut f32, velocity: &mut f32, target: f32, dt: f32) {
    let (zeta, omega) = spring.params();
    let k = omega * omega;
    let c = 2.0 * zeta * omega;
    let steps = (dt * 240.0).ceil().max(1.0) as usize;
    let h = dt / steps as f32;
    for _ in 0..steps {
        let a = -k * (*value - target) - c * *velocity;
        *velocity += a * h;
        *value += *velocity * h;
    }
}

#[derive(Clone, Copy)]
struct SpringValue {
    value: f32,
    velocity: f32,
    target: f32,
    time: f64,
}

/// A value that springs to `target`, and from wherever it is whenever the
/// target moves (Motion's interruptible springs).
pub fn spring_to(ctx: &egui::Context, theme: &Theme, id: egui::Id, target: f32, spring: Spring) -> f32 {
    spring_from(ctx, theme, id, target, target, spring)
}

/// Like [`spring_to`], starting at `initial` the first time `id` is seen.
pub fn spring_from(ctx: &egui::Context, theme: &Theme, id: egui::Id, initial: f32, target: f32, spring: Spring) -> f32 {
    let now = ctx.input(|i| i.time);
    let mut s = ctx.data(|d| d.get_temp::<SpringValue>(id)).unwrap_or(SpringValue { value: initial, velocity: 0.0, target, time: now });
    let eps = 0.001_f32.max(target.abs() * 0.0005);
    let resting = (s.value - s.target).abs() <= eps && s.velocity.abs() <= eps * 10.0;
    let elapsed = (now - s.time) as f32;
    if theme.motion <= 0.0 || (!resting && elapsed > 0.25) {
        // Reduced motion, or it stopped being drawn mid-flight: land.
        s = SpringValue { value: target, velocity: 0.0, target, time: now };
    } else {
        // After a rest the first step is one frame, not the idle gap.
        let dt = elapsed.min(1.0 / 30.0);
        s.target = target;
        integrate(spring, &mut s.value, &mut s.velocity, target, dt);
        s.time = now;
        if (s.value - target).abs() <= eps && s.velocity.abs() <= eps * 10.0 {
            s.value = target;
            s.velocity = 0.0;
        } else {
            ctx.request_repaint();
        }
    }
    ctx.data_mut(|d| d.insert_temp(id, s));
    s.value
}

// ---- timers -----------------------------------------------------------------

#[derive(Clone, Copy)]
struct Seen {
    born: f64,
    pass: u64,
}

/// Seconds since `id` was mounted: first drawn, or drawn again after a pass
/// that left it out (a fold reopened, a page revisited).
pub fn mounted_for(ctx: &egui::Context, id: egui::Id) -> f32 {
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    let seen = ctx.data_mut(|d| {
        let seen = match d.get_temp::<Seen>(id) {
            Some(s) if s.pass + 1 >= pass => Seen { born: s.born, pass },
            _ => Seen { born: now, pass },
        };
        d.insert_temp(id, seen);
        seen
    });
    (now - seen.born) as f32
}

/// How far an enter transition is: a spring from 0 to 1 that starts when
/// `id` mounts, after `delay`. Lands at 1 at once with reduced motion.
pub fn enter(ctx: &egui::Context, theme: &Theme, id: egui::Id, spring: Spring, delay: f32) -> f32 {
    if theme.motion <= 0.0 {
        return 1.0;
    }
    let t = mounted_for(ctx, id) - delay;
    if t < spring.duration * 1.5 {
        ctx.request_repaint();
    }
    spring.step(t)
}

#[derive(Clone)]
struct Change<T> {
    current: T,
    previous: Option<T>,
    at: f64,
}

/// The value `id` held before its latest change, and how long ago that
/// change was. The first value seen counts as having been there all along
/// (Motion's `initial={false}`).
pub fn changed<T: Clone + PartialEq + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id, value: &T) -> (Option<T>, f32) {
    let now = ctx.input(|i| i.time);
    let state = ctx.data_mut(|d| {
        let next = match d.get_temp::<Change<T>>(id) {
            Some(s) if s.current == *value => s,
            Some(s) => Change { current: value.clone(), previous: Some(s.current), at: now },
            None => Change { current: value.clone(), previous: None, at: f64::NEG_INFINITY },
        };
        d.insert_temp(id, next.clone());
        next
    });
    let since = (now - state.at).min(1.0e6) as f32;
    (state.previous, since)
}

/// Forget `id`'s change history, so the next value counts as the first.
pub fn reset_changed<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.remove::<Change<T>>(id));
}

#[derive(Clone, Copy)]
struct Intent {
    active: bool,
    hovered: bool,
    since: f64,
}

/// Hover that waits a beat before it counts, so a pointer just passing
/// through never triggers anything, and lingers a beat after it leaves.
pub fn hover_intent(ctx: &egui::Context, id: egui::Id, hovered: bool, enter_delay: f32, leave_delay: f32) -> bool {
    let now = ctx.input(|i| i.time);
    let mut s = ctx.data(|d| d.get_temp::<Intent>(id)).unwrap_or(Intent { active: false, hovered: false, since: now });
    if hovered != s.hovered {
        s.hovered = hovered;
        s.since = now;
    }
    if s.active != hovered {
        let delay = if hovered { enter_delay } else { leave_delay } as f64;
        let waited = now - s.since;
        if waited >= delay {
            s.active = hovered;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((delay - waited).max(0.001)));
        }
    }
    ctx.data_mut(|d| d.insert_temp(id, s));
    s.active
}

/// The phase (0..1) of a loop of `period` seconds, offset by `delay`.
pub fn looping(time: f64, period: f32, delay: f32) -> f32 {
    let t = (time - delay as f64) / period as f64;
    t.rem_euclid(1.0) as f32
}

// ---- easing -------------------------------------------------------------------

/// A CSS `cubic-bezier(x1, y1, x2, y2)` timing curve.
#[derive(Clone, Copy, Debug)]
pub struct Bezier(pub f32, pub f32, pub f32, pub f32);

pub const EASE_IN_OUT: Bezier = Bezier(0.42, 0.0, 0.58, 1.0);
pub const EASE_OUT: Bezier = Bezier(0.0, 0.0, 0.58, 1.0);
/// CSS's plain `ease`.
pub const EASE: Bezier = Bezier(0.25, 0.1, 0.25, 1.0);

impl Bezier {
    pub fn ease(self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let Bezier(x1, y1, x2, y2) = self;
        let curve = |t: f32, a: f32, b: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        // x(t) only rises, so bisection always finds t.
        let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
        let mut t = x;
        for _ in 0..28 {
            let xt = curve(t, x1, x2);
            if (xt - x).abs() < 1.0e-5 {
                break;
            }
            if xt < x {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) * 0.5;
        }
        curve(t, y1, y2)
    }
}

/// Motion keyframes: `values` at `times` (evenly spread when `None`), each
/// segment eased by `ease` (linear when `None`), sampled at `p` in 0..=1.
pub fn keyframes(values: &[f32], times: Option<&[f32]>, p: f32, ease: Option<Bezier>) -> f32 {
    let n = values.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 {
        return values[0];
    }
    let time_at = |i: usize| times.and_then(|t| t.get(i).copied()).unwrap_or(i as f32 / (n - 1) as f32);
    let p = p.clamp(0.0, 1.0);
    let mut i = 0;
    while i + 2 < n && p > time_at(i + 1) {
        i += 1;
    }
    let (t0, t1) = (time_at(i), time_at(i + 1));
    let local = if t1 > t0 { ((p - t0) / (t1 - t0)).clamp(0.0, 1.0) } else { 1.0 };
    let local = ease.map_or(local, |e| e.ease(local));
    values[i] + (values[i + 1] - values[i]) * local
}

// ---- colour -------------------------------------------------------------------

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()), ch(a.a(), b.a()))
}

/// CSS `oklch(l c h)`, clipped into sRGB.
pub fn oklch(l: f32, c: f32, hue: f32) -> Color32 {
    let h = hue.to_radians();
    let (a, b) = (c * h.cos(), c * h.sin());
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    let encode = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(encode(r), encode(g), encode(bl))
}

// ---- painting -----------------------------------------------------------------

/// Paint `galley` at `pos` with a colour that varies across it vertex by
/// vertex, so a gradient can run through the middle of a letter (CSS
/// `background-clip: text`). `color_at` takes x in galley coordinates.
pub fn paint_galley_gradient(painter: &egui::Painter, pos: Pos2, galley: &egui::Galley, color_at: impl Fn(f32) -> Color32) {
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let [w, h] = ctx.fonts(|f| f.font_image_size());
    let norm = Vec2::new(1.0 / w.max(1) as f32, 1.0 / h.max(1) as f32);
    let origin = pos.round_to_pixels(ppp);
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::default());
    for row in &galley.rows {
        let m = &row.visuals.mesh;
        if m.is_empty() {
            continue;
        }
        let base = mesh.vertices.len() as u32;
        mesh.indices.extend(m.indices.iter().map(|i| i + base));
        for (i, v) in m.vertices.iter().enumerate() {
            let glyph = row.visuals.glyph_vertex_range.contains(&i) || v.color == Color32::PLACEHOLDER;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: origin + v.pos.to_vec2(),
                uv: Pos2::new(v.uv.x * norm.x, v.uv.y * norm.y),
                color: if glyph { color_at(v.pos.x) } else { v.color },
            });
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The sweep of light across a working label: `ink` with a band of `shine`
/// passing left to right every 1.6 s, starting and ending off the text.
pub fn paint_shimmer(painter: &egui::Painter, pos: Pos2, galley: &egui::Galley, ink: Color32, shine: Color32, time: f64, opacity: f32) {
    let w = galley.size().x.max(1.0);
    let p = looping(time, 1.6, 0.0);
    // A 250%-wide gradient (ink 40%, shine 50%, ink 60%) slid from 100% to 0%.
    let center = -0.25 * w + 1.5 * w * p;
    let half = 0.25 * w;
    paint_galley_gradient(painter, pos, galley, |x| {
        let k = (1.0 - (x - center).abs() / half).clamp(0.0, 1.0);
        lerp_color(ink, shine, k).gamma_multiply(opacity)
    });
}

/// Fill a rounded rect with a colour that varies from left (0) to right (1).
pub fn rounded_gradient(painter: &egui::Painter, rect: Rect, radius: f32, color_at: impl Fn(f32) -> Color32) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let mut xs: Vec<f32> = Vec::new();
    let corner_steps = 8;
    for i in 0..=corner_steps {
        xs.push(rect.left() + r * i as f32 / corner_steps as f32);
    }
    let middle = 28;
    for i in 1..middle {
        xs.push(rect.left() + r + (rect.width() - 2.0 * r) * i as f32 / middle as f32);
    }
    for i in 0..=corner_steps {
        xs.push(rect.right() - r + r * i as f32 / corner_steps as f32);
    }
    let inset = |x: f32| {
        let d = (x - rect.left()).min(rect.right() - x);
        if d >= r || r <= 0.0 {
            0.0
        } else {
            let k = r - d;
            r - (r * r - k * k).max(0.0).sqrt()
        }
    };
    let mut mesh = egui::Mesh::default();
    for (i, &x) in xs.iter().enumerate() {
        let dy = inset(x);
        let color = color_at(((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0));
        mesh.colored_vertex(Pos2::new(x, rect.top() + dy), color);
        mesh.colored_vertex(Pos2::new(x, rect.bottom() - dy), color);
        if i > 0 {
            let b = (i as u32) * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b + 1, b);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A disc filled with a linear gradient running at `degrees` the CSS way
/// (135° runs from the top-left to the bottom-right), with soft edges.
pub fn gradient_disc(painter: &egui::Painter, center: Pos2, radius: f32, degrees: f32, from: Color32, to: Color32) {
    let a = degrees.to_radians();
    // CSS angles point up at 0° and turn clockwise.
    let dir = Vec2::new(a.sin(), -a.cos());
    let side = radius * 2.0;
    let length = side * (a.sin().abs() + a.cos().abs());
    let color_at = |p: Pos2| lerp_color(from, to, 0.5 + (p - center).dot(dir) / length);
    fill_star(painter, center, &circle_points(center, radius, 48), &color_at);
}

pub fn circle_points(center: Pos2, radius: f32, n: usize) -> Vec<Pos2> {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect()
}

/// Fill a polygon every point of which can see `center` (a star, a disc, any
/// convex shape), with anti-aliased edges and a colour per point.
pub fn fill_star(painter: &egui::Painter, center: Pos2, points: &[Pos2], color_at: &dyn Fn(Pos2) -> Color32) {
    let n = points.len();
    if n < 3 {
        return;
    }
    let feather = 1.0 / painter.ctx().pixels_per_point();
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color_at(center));
    for i in 0..n {
        let prev = points[(i + n - 1) % n];
        let p = points[i];
        let next = points[(i + 1) % n];
        let n1 = (p - prev).rot90().normalized();
        let n2 = (next - p).rot90().normalized();
        let mut normal = (n1 + n2).normalized();
        if !normal.is_finite() || normal == Vec2::ZERO {
            normal = (p - center).normalized();
        }
        if normal.dot(p - center) < 0.0 {
            normal = -normal;
        }
        let color = color_at(p);
        mesh.colored_vertex(p - normal * feather * 0.5, color);
        mesh.colored_vertex(p + normal * feather * 0.5, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (inner_i, outer_i) = (1 + i * 2, 2 + i * 2);
        let (inner_j, outer_j) = (1 + j * 2, 2 + j * 2);
        mesh.add_triangle(0, inner_i, inner_j);
        mesh.add_triangle(inner_i, outer_i, outer_j);
        mesh.add_triangle(inner_i, outer_j, inner_j);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A polyline with round caps and joins, like an SVG stroke with
/// `stroke-linecap: round`.
pub fn round_line(painter: &egui::Painter, points: &[Pos2], width: f32, color: Color32) {
    if points.is_empty() || width <= 0.0 || color.a() == 0 {
        return;
    }
    if points.len() > 1 {
        painter.add(egui::Shape::line(points.to_vec(), egui::Stroke::new(width, color)));
    }
    // Caps at both ends and discs at the joins round them off.
    let r = width / 2.0;
    painter.circle_filled(points[0], r, color);
    painter.circle_filled(*points.last().unwrap_or(&points[0]), r, color);
    for p in points.iter().skip(1).take(points.len().saturating_sub(2)) {
        painter.circle_filled(*p, r, color);
    }
}

/// Points along a polyline up to `fraction` of its length (SVG `pathLength`).
pub fn partial(points: &[Pos2], fraction: f32) -> Vec<Pos2> {
    if points.len() < 2 || fraction >= 1.0 {
        return points.to_vec();
    }
    if fraction <= 0.0 {
        return Vec::new();
    }
    let total: f32 = points.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let mut left = total * fraction;
    let mut out = vec![points[0]];
    for w in points.windows(2) {
        let len = (w[1] - w[0]).length();
        if len >= left {
            out.push(w[0] + (w[1] - w[0]) * (left / len.max(1.0e-6)));
            return out;
        }
        left -= len;
        out.push(w[1]);
    }
    out
}

pub fn quad_points(p0: Pos2, p1: Pos2, p2: Pos2, n: usize) -> Vec<Pos2> {
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            Pos2::new(u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x, u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y)
        })
        .collect()
}

pub fn cubic_points(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, n: usize) -> Vec<Pos2> {
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            Pos2::new(a * p0.x + b * p1.x + c * p2.x + d * p3.x, a * p0.y + b * p1.y + c * p2.y + d * p3.y)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_settle_by_their_duration() {
        for spring in [Spring::new(0.5, 0.15), Spring::new(0.6, 0.0), Spring::new(0.4, 0.45)] {
            assert_eq!(spring.step(0.0), 0.0);
            assert!((spring.step(spring.duration) - 1.0).abs() < 0.01, "{spring:?}");
        }
        // A bouncy spring overshoots; a critically damped one never does.
        let bouncy = Spring::new(0.4, 0.45);
        assert!((0..400).map(|i| bouncy.step(i as f32 / 1000.0)).fold(0.0_f32, f32::max) > 1.05);
        let flat = Spring::new(0.6, 0.0);
        assert!((0..600).all(|i| flat.step(i as f32 / 1000.0) <= 1.0 + 1.0e-4));
    }

    #[test]
    fn easing_and_keyframes_match_css() {
        assert!((EASE_IN_OUT.ease(0.5) - 0.5).abs() < 1.0e-3);
        assert!(EASE_OUT.ease(0.25) > 0.25);
        assert_eq!(keyframes(&[15.0, 5.0, 15.0], None, 0.5, Some(EASE_IN_OUT)), 5.0);
        assert_eq!(keyframes(&[0.0, 2.0, 0.0, -2.0, 0.0], None, 0.125, None), 1.0);
        // Uneven times hold the value between two equal keyframes.
        assert_eq!(keyframes(&[0.0, 1.0, 1.0, 0.0], Some(&[0.0, 0.7, 0.85, 1.0]), 0.8, None), 1.0);
    }

    #[test]
    fn oklch_lands_on_known_colours() {
        assert_eq!(oklch(1.0, 0.0, 0.0), Color32::from_rgb(255, 255, 255));
        assert_eq!(oklch(0.0, 0.0, 0.0), Color32::from_rgb(0, 0, 0));
        // CSS red is oklch(0.628 0.2577 29.23).
        let red = oklch(0.627_955, 0.257_683, 29.233_885);
        assert!(red.r() >= 254 && red.g() <= 4 && red.b() <= 4, "{red:?}");
    }

    #[test]
    fn partial_paths_follow_arc_length() {
        let line = [Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(10.0, 10.0)];
        let half = partial(&line, 0.5);
        assert_eq!(*half.last().unwrap(), Pos2::new(10.0, 0.0));
        let quarter = partial(&line, 0.25);
        assert_eq!(*quarter.last().unwrap(), Pos2::new(5.0, 0.0));
    }
}
