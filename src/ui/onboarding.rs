//! The welcome screen Palm shows the first time it opens: a greeting that
//! cycles through languages (after opensourceui's Apple "hello" loader) over
//! a full-window GradientASCII field, then a short setup — your name, the
//! look, a model account and a first project — before the app arrives
//! through the usual launch sequence.
//!
//! One light sits behind every step. Its decode-in intro plays once, when
//! the welcome screen first opens; after that it only drifts. All the text
//! is Geist, the face the hello loader uses.

use std::collections::HashSet;

use eframe::egui;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::ai::types::CliAgent;
use crate::app::{Dialog, PalmApp};
use crate::theme::{self, Appearance, Geist, Theme};
use crate::ui::accounts::{self, Account};
use crate::ui::gradient_ascii::{self, GradientAscii, Shape};
use crate::ui::icon::Icon;

/// Greetings, in the order the Apple-style loader cycles them.
const GREETINGS: [&str; 6] = ["Hello", "Bonjour", "Hola", "Ciao", "Olá", "Namaste"];
/// One greeting's time on screen, and the fade between greetings.
const GREETING_INTERVAL: f32 = 3.4;
const GREETING_FADE_IN: f32 = 1.5;
const GREETING_FADE_OUT: f32 = 1.1;
/// The next greeting starts appearing this long before the last is gone.
const GREETING_OVERLAP: f32 = 0.5;
/// The first greeting waits for the light to start coming in.
const GREETING_DELAY: f32 = 0.7;
/// "Get started" arrives after the first greeting has settled.
const CTA_DELAY: f32 = 2.2;
/// The fade to black before the app's launch sequence takes over.
const LEAVE_DURATION: f32 = 0.75;
const UNVEIL_DURATION: f32 = 0.6;
const COLUMN_W: f32 = 560.0;
/// The home wallpaper's navy field, as it reads around the blade.
const FIELD: Color32 = Color32::from_rgb(14, 19, 35);
/// The home wallpaper's light, from the edge of the shadow to the brightest
/// point: navy, deep blue, then the periwinkle blade and its near-white
/// core.
const LIGHT: [Color32; 6] = [
    Color32::from_rgb(0x18, 0x21, 0x3f),
    Color32::from_rgb(0x23, 0x31, 0x5d),
    Color32::from_rgb(0x34, 0x48, 0x8a),
    Color32::from_rgb(0x6f, 0x86, 0xcf),
    Color32::from_rgb(0xa9, 0xbc, 0xf4),
    Color32::from_rgb(0xee, 0xf2, 0xff),
];
/// The light behind every step: a glow rising from the bottom edge.
const SHAPE: Shape = Shape::Rise;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Hello,
    Name,
    Look,
    Model,
    Project,
    Ready,
}

impl Step {
    fn next(self) -> Step {
        match self {
            Step::Hello => Step::Name,
            Step::Name => Step::Look,
            Step::Look => Step::Model,
            Step::Model => Step::Project,
            Step::Project | Step::Ready => Step::Ready,
        }
    }

    fn back(self) -> Step {
        match self {
            Step::Hello | Step::Name => Step::Hello,
            Step::Look => Step::Name,
            Step::Model => Step::Look,
            Step::Project => Step::Model,
            Step::Ready => Step::Project,
        }
    }

    /// Position among the setup steps that show progress dots.
    fn dot(self) -> Option<usize> {
        match self {
            Step::Name => Some(0),
            Step::Look => Some(1),
            Step::Model => Some(2),
            Step::Project => Some(3),
            _ => None,
        }
    }
}

/// What the model step chose.
#[derive(Debug, Clone, PartialEq)]
enum ModelChoice {
    Account(Account),
    /// The full list of everything Palm can connect.
    Browse,
    Later,
}

pub struct Onboarding {
    started: bool,
    bg: GradientAscii,
    step: Step,
    step_at: f64,
    hello_at: f64,
    name: String,
    choice: ModelChoice,
    light: f32,
    leaving: Option<f64>,
    unveil: Option<f64>,
    /// Opened once the app has arrived (the account card chosen above).
    deferred: Option<Dialog>,
    focus_name: bool,
}

impl Default for Onboarding {
    fn default() -> Self {
        Self {
            started: false,
            bg: GradientAscii::new(SHAPE, true),
            step: Step::Hello,
            step_at: 0.0,
            hello_at: 0.0,
            name: String::new(),
            choice: ModelChoice::Later,
            light: 0.0,
            leaving: None,
            unveil: None,
            deferred: None,
            focus_name: false,
        }
    }
}

/// Ken Perlin's smootherstep: zero slope and zero curvature at both ends,
/// so a fade starts and settles with no visible kink.
fn smoother(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Onboarding {
    fn start(&mut self, app: &PalmApp, now: f64) {
        *self = Self::default();
        self.started = true;
        self.step_at = now;
        self.hello_at = now;
        self.name = app.store.settings.personalization.name.clone();
        self.light = if app.theme.dark { 0.0 } else { 1.0 };
        self.bg = GradientAscii::new(SHAPE, app.theme.motion > 0.0);
        // `PALM_ONBOARDING_STEP=0..5` opens on one step, for inspecting it.
        let steps = [Step::Hello, Step::Name, Step::Look, Step::Model, Step::Project, Step::Ready];
        if let Some(step) = std::env::var("PALM_ONBOARDING_STEP").ok().and_then(|v| v.parse::<usize>().ok()).and_then(|i| steps.get(i)) {
            self.step = *step;
            self.bg = GradientAscii::new(SHAPE, false);
        }
    }

    fn go(&mut self, step: Step, now: f64) {
        if step == self.step {
            return;
        }
        self.step = step;
        self.step_at = now;
        if step == Step::Hello {
            self.hello_at = now;
        }
        if step == Step::Name {
            self.focus_name = true;
        }
    }

    /// Entrance of the `i`th element of the current step: (opacity, rise).
    fn enter(&self, now: f64, i: usize, motion: bool) -> (f32, f32) {
        if !motion {
            return (1.0, 0.0);
        }
        let t = ((now - self.step_at) as f32 - 0.10 - i as f32 * 0.09) / 0.9;
        (smooth(t), 0.0)
    }

    /// The dialog to open now that the app is up, if one is waiting.
    pub fn take_deferred(&mut self) -> Option<Dialog> {
        self.deferred.take()
    }

    /// After the welcome screen, without a launch sequence: fade the black
    /// back off the app. Paint last.
    pub fn paint_unveil(&mut self, ctx: &egui::Context) {
        let Some(t0) = self.unveil else { return };
        let t = (ctx.input(|i| i.time) - t0) as f32 / UNVEIL_DURATION;
        if t >= 1.0 {
            self.unveil = None;
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("palm-onboarding-unveil")));
        painter.rect_filled(ctx.screen_rect(), CornerRadius::ZERO, Color32::BLACK.gamma_multiply(1.0 - smooth(t)));
        ctx.request_repaint();
    }
}

/// Show the welcome screen over the whole window while `app.show_onboarding`.
pub fn show(app: &mut PalmApp, ctx: &egui::Context) {
    let mut ob = std::mem::take(&mut app.onboarding);
    let now = ctx.input(|i| i.time);
    if !ob.started {
        ob.start(app, now);
    }
    egui::Area::new(egui::Id::new("palm-onboarding"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::Pos2::ZERO)
        .show(ctx, |ui| draw(&mut ob, app, ui, now));

    // Done: hand over to the app.
    if let Some(t0) = ob.leaving {
        if (now - t0) as f32 >= LEAVE_DURATION {
            app.show_onboarding = false;
            ob.started = false;
            ob.leaving = None;
            app.nav = crate::app::Nav::Home;
            if app.store.settings.appearance.launch_animation && app.theme.motion > 0.0 {
                app.launch = crate::ui::launch::Launch::new(true);
            } else {
                ob.unveil = Some(now);
            }
        }
    }
    app.onboarding = ob;
}

fn draw(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, now: f64) {
    let ctx = ui.ctx().clone();
    let theme = app.theme.clone();
    let c = theme.colors.clone();
    let motion = theme.motion > 0.0;
    let full = ctx.screen_rect();
    ui.set_clip_rect(full);
    // Nothing underneath gets the pointer while the welcome screen is up.
    ui.allocate_rect(full, Sense::click());

    // The light. The look crossfades when you pick Light or Dark.
    let target_light = if theme.dark { 0.0 } else { 1.0 };
    let dt = ctx.input(|i| i.stable_dt).min(0.05);
    ob.light = if motion { ob.light + (target_light - ob.light) * (1.0 - (-dt * 5.0).exp()) } else { target_light };
    if (ob.light - target_light).abs() > 0.002 {
        ctx.request_repaint();
    }
    let background = if theme.dark { FIELD } else { c.bg };
    let params = gradient_ascii::Params {
        shape: SHAPE,
        colors: LIGHT.to_vec(),
        // Softer than the component's defaults (0.85 / 0.9 / 0.2) so the
        // light sits behind the setup instead of competing with it.
        // The characters carry the light; the wash under them stays soft.
        glyph_opacity: 0.85,
        gradient_opacity: 0.42,
        glow: 0.16,
        cell_size: 12.0,
        density: 0.62,
        scale: 0.92,
        flicker: 0.12,
        light: ob.light,
        background,
        reduce_motion: !motion,
        ..Default::default()
    };
    ui.painter().rect_filled(full, CornerRadius::ZERO, background);
    ob.bg.show(ui, full, &params);

    // The titlebar still drags the window.
    let drag = ui.interact(Rect::from_min_max(full.min, egui::pos2(full.right(), full.top() + 40.0)), egui::Id::new("palm-onboarding-drag"), Sense::click_and_drag());
    if drag.drag_started() {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }


    let leaving = ob.leaving.map(|t0| smooth((now - t0) as f32 / LEAVE_DURATION));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full).id_salt("palm-onboarding-content"));
    if let Some(l) = leaving {
        ui.set_opacity(1.0 - l);
        ui.disable();
    }

    match ob.step {
        Step::Hello => hello(ob, app, &mut ui, &theme, full, now),
        Step::Ready => ready(ob, app, &mut ui, &theme, full, now),
        _ => setup(ob, app, &mut ui, &theme, full, now),
    }

    if let Some(l) = leaving {
        ui.painter().rect_filled(full, CornerRadius::ZERO, Color32::BLACK.gamma_multiply(l));
        ctx.request_repaint();
    }
}

// ---- steps ------------------------------------------------------------------

fn hello(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, full: Rect, now: f64) {
    let c = &theme.colors;
    let motion = theme.motion > 0.0;
    let t = (now - ob.hello_at) as f32;
    let painter = ui.painter().clone();

    // The greeting, like the Mac's own hello: each word comes up slowly in
    // place, holds, then dissolves as the next one is already appearing.
    // Only opacity changes, on a gentle curve, so nothing steps or moves.
    let cy = full.center().y - 30.0;
    let draw_word = |word: &str, alpha: f32| {
        if alpha <= 0.001 {
            return;
        }
        let galley = tight(&painter, word, 132.0, c.text, f32::INFINITY);
        let pos = egui::pos2(full.center().x - galley.size().x / 2.0, cy - galley.size().y / 2.0);
        painter.galley_with_override_text_color(pos, galley, c.text.gamma_multiply(alpha));
    };
    if motion {
        let shown = t - GREETING_DELAY;
        let current = (shown.max(0.0) / GREETING_INTERVAL) as usize;
        // The word on screen and the one before it, which may still be fading.
        for k in [current.saturating_sub(1), current] {
            let local = shown - k as f32 * GREETING_INTERVAL;
            let fade_in = if k == 0 { GREETING_FADE_IN * 1.4 } else { GREETING_FADE_IN };
            let e_in = smoother(local / fade_in);
            let out_at = GREETING_INTERVAL + GREETING_OVERLAP - GREETING_FADE_OUT;
            let e_out = smoother((local - out_at) / GREETING_FADE_OUT);
            if local < 0.0 || e_out >= 1.0 {
                continue;
            }
            draw_word(GREETINGS[k % GREETINGS.len()], e_in * (1.0 - e_out));
            if k == current {
                break;
            }
        }
    } else {
        draw_word(GREETINGS[0], 1.0);
    }

    // Then the welcome and the way in.
    let cta = if motion { smooth((t - CTA_DELAY) / 1.2) } else { 1.0 };
    let sub = painter.layout_no_wrap("Welcome to Palm. Let's get you set up.".into(), theme::geist(15.0, Geist::Regular), c.text_secondary);
    painter.galley_with_override_text_color(egui::pos2(full.center().x - sub.size().x / 2.0, cy + 86.0), sub, c.text_secondary.gamma_multiply(cta));

    let button = Rect::from_center_size(egui::pos2(full.center().x, cy + 150.0), Vec2::new(168.0, 44.0));
    let go = pill(ui, theme, button, "Get started", Some(Icon::ArrowRight), true, cta > 0.3, cta);
    let hint = painter.layout_no_wrap("or press Return".into(), theme::geist(12.0, Geist::Light), c.text_tertiary);
    painter.galley_with_override_text_color(egui::pos2(full.center().x - hint.size().x / 2.0, button.bottom() + 14.0), hint, c.text_tertiary.gamma_multiply(cta));

    // Skip for people who have done this before.
    let skip = Rect::from_min_size(egui::pos2(full.right() - 96.0, full.top() + 10.0), Vec2::new(80.0, 26.0));
    let skipped = link(ui, theme, skip, "Skip setup", cta);

    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    if go.clicked() || (enter && t > 0.3) {
        ob.go(Step::Name, now);
    } else if skipped.clicked() {
        finish(ob, app, now);
    }
}

fn setup(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, full: Rect, now: f64) {
    let c = theme.colors.clone();
    let motion = theme.motion > 0.0;
    let col_w = COLUMN_W.min(full.width() - 64.0);
    let left = full.center().x - col_w / 2.0;
    let top = full.top() + (full.height() * 0.5 - 170.0).max(70.0);

    let (title, subtitle) = match ob.step {
        Step::Name => ("What should we call you?", "Palm greets you by name, and agents know who they're working with."),
        Step::Look => ("Choose your look.", "Light, dark, or follow macOS. You can change this anytime in Settings."),
        Step::Model => ("Bring a model.", "Connect an account to start working with agents. Keys stay in your Keychain."),
        Step::Project => ("Open a project.", "Pick a folder to work in. Palm indexes it locally for search and context."),
        _ => ("", ""),
    };

    // Title and subtitle.
    let (a, dy) = ob.enter(now, 0, motion);
    let painter = ui.painter().clone();
    let galley = tight(&painter, title, 44.0, c.text, col_w);
    let title_h = galley.size().y;
    painter.galley_with_override_text_color(egui::pos2(left, top + dy), galley, c.text.gamma_multiply(a));
    let (a, dy) = ob.enter(now, 1, motion);
    let galley = painter.layout(subtitle.to_string(), theme::geist(14.5, Geist::Light), c.text_secondary, col_w);
    let sub_h = galley.size().y;
    painter.galley_with_override_text_color(egui::pos2(left, top + title_h + 10.0 + dy), galley, c.text_secondary.gamma_multiply(a));

    let body = Rect::from_min_max(egui::pos2(left, top + title_h + sub_h + 40.0), egui::pos2(left + col_w, full.bottom() - 120.0));
    let can_continue = match ob.step {
        Step::Name => name_step(ob, app, ui, theme, body, now),
        Step::Look => look_step(ob, app, ui, theme, body, now),
        Step::Model => model_step(ob, app, ui, theme, body, now),
        Step::Project => project_step(ob, app, ui, theme, body, now),
        _ => true,
    };

    // Footer: back, progress, continue.
    let (a, dy) = ob.enter(now, 4, motion);
    let footer_y = (body.top() + footer_offset(ob.step)).min(full.bottom() - 80.0) + dy;
    let back = Rect::from_min_size(egui::pos2(left - 12.0, footer_y), Vec2::new(76.0, 40.0));
    let back = link(ui, theme, back, "Back", a);
    let label = match (&ob.step, &ob.choice, app.workspace.is_some()) {
        (Step::Name, _, _) if ob.name.trim().is_empty() => "Skip",
        (Step::Model, ModelChoice::Later, _) => "Not now",
        (Step::Project, _, false) => "Not now",
        _ => "Continue",
    };
    let next = Rect::from_min_size(egui::pos2(left + col_w - 140.0, footer_y), Vec2::new(140.0, 40.0));
    let next = pill(ui, theme, next, label, Some(Icon::ArrowRight), true, can_continue, a);
    dots(ui, theme, egui::pos2(left + col_w / 2.0, footer_y + 20.0), ob.step.dot().unwrap_or(0), a);

    let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if (next.clicked() || enter) && can_continue {
        ob.go(ob.step.next(), now);
    } else if back.clicked() || escape {
        ob.go(ob.step.back(), now);
    }
}

/// How far below the step's body the footer sits.
fn footer_offset(step: Step) -> f32 {
    match step {
        Step::Name => 110.0,
        Step::Look => 196.0,
        Step::Model => 5.0 * 62.0 + 28.0,
        Step::Project => 196.0,
        _ => 120.0,
    }
}

fn name_step(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, body: Rect, now: f64) -> bool {
    let c = &theme.colors;
    let (a, dy) = ob.enter(now, 2, theme.motion > 0.0);
    let field = Rect::from_min_size(body.min + Vec2::new(0.0, dy), Vec2::new(body.width(), 52.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field).id_salt("palm-onboarding-name"));
    child.set_opacity(a);
    child.visuals_mut().extreme_bg_color = Color32::TRANSPARENT;
    child.visuals_mut().selection.bg_fill = theme.alpha(c.accent, 90);
    child.visuals_mut().text_cursor.stroke = Stroke::new(2.0_f32, c.text);
    let response = child.add(
        egui::TextEdit::singleline(&mut ob.name)
            .frame(false)
            .font(theme::geist(30.0, Geist::ExtraLight))
            .text_color(c.text)
            .hint_text(egui::RichText::new("Your name").font(theme::geist(30.0, Geist::ExtraLight)).color(c.text_tertiary))
            .desired_width(field.width())
            .char_limit(40)
            .margin(egui::Margin::symmetric(0, 6)),
    );
    if ob.focus_name || (response.lost_focus() && !ui.input(|i| i.key_pressed(egui::Key::Enter) || i.pointer.any_pressed())) {
        response.request_focus();
        ob.focus_name = false;
    }
    let focus = ui.ctx().animate_bool_with_time(response.id.with("focus"), response.has_focus(), 0.2);
    let line_y = field.bottom() + 2.0;
    ui.painter().line_segment(
        [egui::pos2(field.left(), line_y), egui::pos2(field.right(), line_y)],
        Stroke::new(1.0_f32, theme.alpha(c.text, (40.0 * a) as u8)),
    );
    ui.painter().line_segment(
        [egui::pos2(field.left(), line_y), egui::pos2(field.left() + field.width() * focus, line_y)],
        Stroke::new(1.5_f32, c.text.gamma_multiply(a * 0.85)),
    );
    let name = ob.name.trim().to_string();
    if app.store.settings.personalization.name != name {
        app.store.settings.personalization.name = name;
        app.store.dirty = true;
    }
    true
}

fn look_step(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, body: Rect, now: f64) -> bool {
    let c = &theme.colors;
    let options = [(Appearance::System, Icon::Monitor), (Appearance::Light, Icon::Sun), (Appearance::Dark, Icon::Moon)];
    let gap = 14.0;
    let w = (body.width() - gap * 2.0) / 3.0;
    let current = app.store.settings.appearance.mode;
    for (i, (mode, icon)) in options.into_iter().enumerate() {
        let (a, dy) = ob.enter(now, 2 + i, theme.motion > 0.0);
        let tile = Rect::from_min_size(egui::pos2(body.left() + i as f32 * (w + gap), body.top() + dy), Vec2::new(w, 160.0));
        let id = ui.id().with(("palm-look", i));
        let response = ui.interact(tile, id, Sense::click());
        let selected = current == mode;
        let hover = ui.ctx().animate_bool_with_time(id.with("h"), response.hovered(), 0.15);
        let sel = ui.ctx().animate_bool_with_time(id.with("s"), selected, 0.2);
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let painter = ui.painter();
        painter.rect(
            tile,
            CornerRadius::same(14),
            theme.alpha(c.text, (10.0 + hover * 8.0) as u8).gamma_multiply(a),
            Stroke::new(1.0_f32 + sel, theme.mix(theme.alpha(c.text, 36), c.text, sel).gamma_multiply(a)),
            egui::StrokeKind::Inside,
        );
        let preview = Rect::from_min_size(tile.min + Vec2::splat(12.0), Vec2::new(tile.width() - 24.0, 98.0));
        let ctx_dark = ui.ctx().style().visuals.dark_mode;
        let dark = match mode {
            Appearance::System => None,
            Appearance::Light => Some(false),
            Appearance::Dark => Some(true),
        };
        match dark {
            Some(d) => mini_window(painter, preview, d, a),
            None => {
                // Half and half: macOS decides.
                let split = preview.center().x;
                mini_window(&painter.with_clip_rect(Rect::from_min_max(preview.min, egui::pos2(split, preview.bottom()))), preview, ctx_dark, a);
                mini_window(&painter.with_clip_rect(Rect::from_min_max(egui::pos2(split, preview.top()), preview.max)), preview, !ctx_dark, a);
            }
        }
        icon.paint(painter, Rect::from_min_size(egui::pos2(tile.left() + 14.0, tile.bottom() - 34.0), Vec2::splat(16.0)), c.text.gamma_multiply(a), 1.5);
        painter.text(
            egui::pos2(tile.left() + 38.0, tile.bottom() - 26.0),
            egui::Align2::LEFT_CENTER,
            mode.label(),
            theme::geist(13.5, Geist::Regular),
            c.text.gamma_multiply(a),
        );
        if sel > 0.01 {
            let dot = egui::pos2(tile.right() - 22.0, tile.bottom() - 26.0);
            painter.circle_filled(dot, 9.0 * sel, c.text.gamma_multiply(a));
            Icon::Check.paint(painter, Rect::from_center_size(dot, Vec2::splat(11.0 * sel)), if theme.dark { Color32::BLACK } else { Color32::WHITE }, 2.0);
        }
        if response.clicked() && !selected {
            app.store.settings.appearance.mode = mode;
            app.store.dirty = true;
        }
    }
    // Number keys pick a tile.
    for (key, mode) in [(egui::Key::Num1, Appearance::System), (egui::Key::Num2, Appearance::Light), (egui::Key::Num3, Appearance::Dark)] {
        if ui.input(|i| i.key_pressed(key)) {
            app.store.settings.appearance.mode = mode;
            app.store.dirty = true;
        }
    }
    true
}

/// A tiny Palm window: chrome, sidebar, a card with a few lines.
fn mini_window(painter: &egui::Painter, rect: Rect, dark: bool, a: f32) {
    let (chrome, card, line, accent) = if dark {
        (Color32::from_rgb(14, 15, 18), Color32::from_rgb(28, 30, 36), Color32::from_rgb(70, 74, 84), Color32::from_rgb(72, 110, 240))
    } else {
        (Color32::from_rgb(236, 236, 232), Color32::from_rgb(252, 252, 250), Color32::from_rgb(206, 206, 200), Color32::from_rgb(40, 80, 220))
    };
    painter.rect_filled(rect, CornerRadius::same(8), chrome.gamma_multiply(a));
    for (i, color) in [Color32::from_rgb(255, 95, 87), Color32::from_rgb(254, 188, 46), Color32::from_rgb(40, 200, 64)].into_iter().enumerate() {
        painter.circle_filled(egui::pos2(rect.left() + 9.0 + i as f32 * 7.0, rect.top() + 8.0), 2.2, color.gamma_multiply(a));
    }
    for i in 0..4 {
        let y = rect.top() + 22.0 + i as f32 * 9.0;
        painter.rect_filled(Rect::from_min_size(egui::pos2(rect.left() + 7.0, y), Vec2::new(if i == 0 { 22.0 } else { 18.0 }, 3.5)), CornerRadius::same(2), line.gamma_multiply(a));
    }
    let inner = Rect::from_min_max(egui::pos2(rect.left() + 36.0, rect.top() + 16.0), rect.max - Vec2::splat(5.0));
    painter.rect_filled(inner, CornerRadius::same(5), card.gamma_multiply(a));
    painter.rect_filled(Rect::from_min_size(inner.min + Vec2::new(8.0, 10.0), Vec2::new(inner.width() * 0.45, 5.0)), CornerRadius::same(2), line.gamma_multiply(a));
    painter.rect_filled(Rect::from_min_size(inner.min + Vec2::new(8.0, 20.0), Vec2::new(inner.width() * 0.7, 3.5)), CornerRadius::same(2), line.gamma_multiply(a * 0.7));
    let composer = Rect::from_min_size(egui::pos2(inner.left() + 8.0, inner.bottom() - 18.0), Vec2::new(inner.width() - 16.0, 11.0));
    painter.rect_filled(composer, CornerRadius::same(4), chrome.gamma_multiply(a));
    painter.circle_filled(egui::pos2(composer.right() - 6.0, composer.center().y), 3.0, accent.gamma_multiply(a));
}

fn model_step(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, body: Rect, now: f64) -> bool {
    let c = &theme.colors;
    let connected: HashSet<Account> = app.store.settings.providers.iter().map(Account::of).collect();
    let rows: [(ModelChoice, &str); 5] = [
        (ModelChoice::Account(Account::Free), "Free models from OpenCode, set up in one click."),
        (ModelChoice::Account(Account::Agent(CliAgent::ClaudeCode)), "Use your Claude subscription through Claude Code."),
        (ModelChoice::Account(Account::Agent(CliAgent::Codex)), "Use your ChatGPT subscription through Codex."),
        (ModelChoice::Account(Account::Api("anthropic".into())), "Bring an API key. Pay per use."),
        (ModelChoice::Browse, "OpenAI, Google, OpenRouter, local servers and more."),
    ];
    let h = 54.0;
    let gap = 8.0;
    for (i, (choice, detail)) in rows.into_iter().enumerate() {
        let (a, dy) = ob.enter(now, 2 + i.min(3), theme.motion > 0.0);
        let row = Rect::from_min_size(egui::pos2(body.left(), body.top() + i as f32 * (h + gap) + dy), Vec2::new(body.width(), h));
        let id = ui.id().with(("palm-model", i));
        let response = ui.interact(row, id, Sense::click());
        let selected = ob.choice == choice;
        let hover = ui.ctx().animate_bool_with_time(id.with("h"), response.hovered(), 0.15);
        let sel = ui.ctx().animate_bool_with_time(id.with("s"), selected, 0.2);
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(row).id_salt(("palm-model-row", i)));
        child.set_opacity(a);
        let painter = child.painter().clone();
        painter.rect(
            row,
            CornerRadius::same(12),
            theme.alpha(c.text, (8.0 + hover * 7.0 + sel * 6.0) as u8),
            Stroke::new(1.0_f32, theme.mix(theme.alpha(c.text, 28), c.text, sel * 0.9)),
            egui::StrokeKind::Inside,
        );
        let (name, icon, is_connected) = match &choice {
            ModelChoice::Account(account) => (account.name(), account.icon(), connected.contains(account)),
            _ => ("More providers".to_string(), Icon::ChevronRight, false),
        };
        accounts::logo_tile(&child, theme, Rect::from_min_size(egui::pos2(row.left() + 12.0, row.center().y - 15.0), Vec2::splat(30.0)), icon);
        painter.text(egui::pos2(row.left() + 56.0, row.center().y - 9.0), egui::Align2::LEFT_CENTER, &name, theme::geist(13.5, Geist::Regular), c.text);
        painter.text(egui::pos2(row.left() + 56.0, row.center().y + 10.0), egui::Align2::LEFT_CENTER, detail, theme::geist(12.0, Geist::Light), c.text_secondary);
        let mark = egui::pos2(row.right() - 22.0, row.center().y);
        if is_connected {
            painter.text(mark - Vec2::new(12.0, 0.0), egui::Align2::RIGHT_CENTER, "Connected", theme::geist(11.5, Geist::Light), c.success);
            Icon::Check.paint(&painter, Rect::from_center_size(mark, Vec2::splat(14.0)), c.success, 2.0);
        } else {
            painter.circle_stroke(mark, 8.0, Stroke::new(1.5_f32, theme.mix(theme.alpha(c.text, 60), c.text, sel)));
            if sel > 0.01 {
                painter.circle_filled(mark, 4.5 * sel, c.text);
            }
        }
        if response.clicked() && !is_connected {
            ob.choice = if selected { ModelChoice::Later } else { choice };
        }
    }
    let note = match &ob.choice {
        ModelChoice::Later if !connected.is_empty() => "You're already connected. Add more anytime in Settings → Accounts.",
        ModelChoice::Later => "You can skip this and connect from Settings → Accounts later.",
        _ => "Palm opens the connection right after setup.",
    };
    let (a, _) = ob.enter(now, 5, theme.motion > 0.0);
    ui.painter().text(
        egui::pos2(body.left(), body.top() + 5.0 * (h + gap) + 6.0),
        egui::Align2::LEFT_TOP,
        note,
        theme::geist(12.0, Geist::Light),
        c.text_tertiary.gamma_multiply(a),
    );
    true
}

fn project_step(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, body: Rect, now: f64) -> bool {
    let c = &theme.colors;
    let (a, dy) = ob.enter(now, 2, theme.motion > 0.0);
    let card = Rect::from_min_size(body.min + Vec2::new(0.0, dy), Vec2::new(body.width(), 150.0));
    let id = ui.id().with("palm-project");
    let response = ui.interact(card, id, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(id.with("h"), response.hovered(), 0.15);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    let chosen = app.workspace.as_ref().map(|w| (w.name.clone(), w.root.display().to_string()));
    painter.rect_filled(card, CornerRadius::same(16), theme.alpha(c.text, (8.0 + hover * 8.0) as u8).gamma_multiply(a));
    dashed_rect(painter, card.shrink(0.5), 16.0, theme.alpha(c.text, (50.0 + hover * 40.0) as u8).gamma_multiply(a));

    let icon_rect = Rect::from_center_size(egui::pos2(card.center().x, card.top() + 48.0), Vec2::splat(26.0));
    match &chosen {
        Some((name, path)) => {
            painter.circle_filled(icon_rect.center(), 18.0, c.success.gamma_multiply(a * 0.2));
            Icon::Check.paint(painter, icon_rect.shrink(4.0), c.success.gamma_multiply(a), 2.0);
            painter.text(egui::pos2(card.center().x, card.top() + 90.0), egui::Align2::CENTER_CENTER, name, theme::geist(15.0, Geist::Regular), c.text.gamma_multiply(a));
            painter.text(egui::pos2(card.center().x, card.top() + 112.0), egui::Align2::CENTER_CENTER, shorten_home(path), theme::geist(12.0, Geist::Light), c.text_tertiary.gamma_multiply(a));
        }
        None => {
            Icon::Folder.paint(painter, icon_rect, c.text.gamma_multiply(a), 1.5);
            painter.text(egui::pos2(card.center().x, card.top() + 90.0), egui::Align2::CENTER_CENTER, "Choose a folder…", theme::geist(15.0, Geist::Regular), c.text.gamma_multiply(a));
            painter.text(egui::pos2(card.center().x, card.top() + 112.0), egui::Align2::CENTER_CENTER, "or press ⌘O", theme::geist(12.0, Geist::Light), c.text_tertiary.gamma_multiply(a));
        }
    }
    let shortcut = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
    if response.clicked() || shortcut {
        app.pick_workspace();
    }
    true
}

fn ready(ob: &mut Onboarding, app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, full: Rect, now: f64) {
    let c = &theme.colors;
    let motion = theme.motion > 0.0;
    let name = ob.name.trim();
    let title = if name.is_empty() { "You're all set.".to_string() } else { format!("You're all set, {name}.") };
    let cy = full.center().y - 30.0;
    let painter = ui.painter().clone();
    let (a, dy) = ob.enter(now, 0, motion);
    let galley = tight(&painter, &title, 64.0, c.text, full.width() - 120.0);
    painter.galley_with_override_text_color(egui::pos2(full.center().x - galley.size().x / 2.0, cy - galley.size().y / 2.0 + dy), galley, c.text.gamma_multiply(a));

    let mut summary: Vec<String> = Vec::new();
    summary.push(format!("{} look", app.store.settings.appearance.mode.label().to_lowercase()));
    match &ob.choice {
        ModelChoice::Account(account) => summary.push(format!("{} next", account.name())),
        ModelChoice::Browse => summary.push("pick a provider next".into()),
        ModelChoice::Later => {}
    }
    if let Some(w) = &app.workspace {
        summary.push(w.name.clone());
    }
    let (a, dy) = ob.enter(now, 1, motion);
    let sub = painter.layout_no_wrap(summary.join("  ·  "), theme::geist(14.5, Geist::Regular), c.text_secondary);
    painter.galley_with_override_text_color(egui::pos2(full.center().x - sub.size().x / 2.0, cy + 58.0 + dy), sub, c.text_secondary.gamma_multiply(a));

    let (a, dy) = ob.enter(now, 2, motion);
    let button = Rect::from_center_size(egui::pos2(full.center().x, cy + 130.0 + dy), Vec2::new(168.0, 44.0));
    let go = pill(ui, theme, button, "Enter Palm", Some(Icon::ArrowRight), true, true, a);
    let back = link(ui, theme, Rect::from_center_size(egui::pos2(full.center().x, button.bottom() + 30.0), Vec2::new(80.0, 26.0)), "Back", a);

    let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if go.clicked() || enter {
        finish(ob, app, now);
    } else if back.clicked() || escape {
        ob.go(Step::Project, now);
    }
}

/// Save what was chosen and start handing over to the app.
fn finish(ob: &mut Onboarding, app: &mut PalmApp, now: f64) {
    if ob.leaving.is_some() {
        return;
    }
    let settings = &mut app.store.settings;
    settings.onboarding_complete = true;
    settings.personalization.name = ob.name.trim().to_string();
    app.store.dirty = true;
    ob.deferred = match &ob.choice {
        ModelChoice::Account(account) => Some(Dialog::connect_to(account.clone())),
        ModelChoice::Browse => Some(Dialog::connect()),
        ModelChoice::Later => None,
    };
    ob.leaving = Some(if app.theme.motion > 0.0 { now } else { now - LEAVE_DURATION as f64 });
}

// ---- pieces -----------------------------------------------------------------

/// Geist ExtraLight with tight tracking, like the hello loader's lettering.
fn tight(painter: &egui::Painter, text: &str, size: f32, color: Color32, wrap: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat { font_id: theme::geist(size, Geist::ExtraLight), color, extra_letter_spacing: -0.025 * size, ..Default::default() },
    );
    job.wrap.max_width = wrap;
    painter.layout_job(job)
}

/// A pill button drawn straight onto the painter at `rect`.
#[allow(clippy::too_many_arguments)]
fn pill(ui: &mut egui::Ui, theme: &Theme, rect: Rect, label: &str, icon: Option<Icon>, primary: bool, enabled: bool, alpha: f32) -> egui::Response {
    let c = &theme.colors;
    let id = ui.id().with(("palm-pill", label));
    let response = ui.interact(rect, id, if enabled && alpha > 0.05 { Sense::click() } else { Sense::hover() });
    let hover = ui.ctx().animate_bool_with_time(id.with("h"), response.hovered() && enabled, 0.15);
    let press = ui.ctx().animate_bool_with_time(id.with("p"), response.is_pointer_button_down_on(), 0.08);
    if response.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let a = alpha * if enabled { 1.0 } else { 0.4 };
    let ink = if theme.dark { Color32::from_gray(10) } else { Color32::WHITE };
    let (fill, text) = if primary { (c.text, ink) } else { (theme.alpha(c.text, 22), c.text) };
    let r = rect.expand(hover * 1.5 - press * 1.5);
    let painter = ui.painter();
    if primary && hover > 0.0 {
        // A faint halo on hover.
        painter.rect_filled(r.expand(6.0 * hover), CornerRadius::same(255), theme.alpha(c.text, (18.0 * hover * a) as u8));
    }
    painter.rect_filled(r, CornerRadius::same(255), fill.gamma_multiply(a));
    let galley = painter.layout_no_wrap(label.to_string(), theme::geist(14.0, Geist::Regular), text);
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let x = r.center().x - (galley.size().x + icon_w) / 2.0;
    painter.galley_with_override_text_color(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley.clone(), text.gamma_multiply(a));
    if let Some(icon) = icon {
        let nudge = hover * 3.0;
        icon.paint(painter, Rect::from_center_size(egui::pos2(x + galley.size().x + 12.0 + nudge, r.center().y), Vec2::splat(15.0)), text.gamma_multiply(a), 1.8);
    }
    response
}

/// Quiet text button.
fn link(ui: &mut egui::Ui, theme: &Theme, rect: Rect, label: &str, alpha: f32) -> egui::Response {
    let c = &theme.colors;
    let id = ui.id().with(("palm-link", label));
    let response = ui.interact(rect, id, if alpha > 0.05 { Sense::click() } else { Sense::hover() });
    let hover = ui.ctx().animate_bool_with_time(id.with("h"), response.hovered(), 0.15);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let color = theme.mix(c.text_secondary, c.text, hover).gamma_multiply(alpha);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::geist(13.5, Geist::Regular), color);
    response
}

/// Progress through the four setup steps; the current one is a wider pill.
fn dots(ui: &egui::Ui, theme: &Theme, center: egui::Pos2, current: usize, alpha: f32) {
    let c = &theme.colors;
    let ctx = ui.ctx();
    let widths: Vec<f32> = (0..4)
        .map(|i| ctx.animate_value_with_time(egui::Id::new(("palm-onboarding-dot", i)), if i == current { 22.0 } else { 6.0 }, 0.3))
        .collect();
    let gap = 6.0;
    let total: f32 = widths.iter().sum::<f32>() + gap * 3.0;
    let mut x = center.x - total / 2.0;
    for (i, w) in widths.iter().enumerate() {
        let color = if i <= current { c.text } else { theme.alpha(c.text, 60) };
        ui.painter().rect_filled(Rect::from_min_size(egui::pos2(x, center.y - 3.0), Vec2::new(*w, 6.0)), CornerRadius::same(3), color.gamma_multiply(alpha));
        x += w + gap;
    }
}

fn dashed_rect(painter: &egui::Painter, rect: Rect, radius: f32, color: Color32) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let mut points: Vec<egui::Pos2> = Vec::new();
    let corners = [
        (egui::pos2(rect.right() - r, rect.top() + r), -90.0f32),
        (egui::pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (egui::pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (egui::pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    for (center, start) in corners {
        for k in 0..=8 {
            let angle = (start + k as f32 * 90.0 / 8.0).to_radians();
            points.push(center + Vec2::new(angle.cos(), angle.sin()) * r);
        }
    }
    points.push(points[0]);
    painter.extend(egui::Shape::dashed_line(&points, Stroke::new(1.2_f32, color), 6.0, 5.0));
}

fn shorten_home(path: &str) -> String {
    match dirs::home_dir().map(|h| h.display().to_string()) {
        Some(home) if path.starts_with(&home) => format!("~{}", &path[home.len()..]),
        _ => path.to_string(),
    }
}
