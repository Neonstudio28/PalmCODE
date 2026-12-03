//! The Palm home surface: the wallpaper, the palm watermark and a single
//! composer. Sending from here starts a thread.

use eframe::egui;
use egui::{Color32, CornerRadius, Rect, Sense, Vec2};

use crate::app::{stagger_at, PalmApp};
use crate::theme::{self, Theme};
use crate::ui::components;
use crate::ui::composer::{self, ComposerKind};
use crate::ui::icon::Icon;

pub fn show(app: &mut PalmApp, ui: &mut egui::Ui) {
    let rect = ui.max_rect();

    if let Some(id) = app.active_thread.clone() {
        if app.threads.iter().any(|t| t.id == id) {
            crate::ui::thread::show(app, ui, rect, id);
            return;
        }
        app.active_thread = None;
    }

    app.paint_wallpaper(ui, rect);
    let theme = app.theme.clone();
    let c = &theme.colors;

    // Everything over the wallpaper arrives in a short cascade (mark,
    // greeting, composer, recents) as Palm opens. Coming back to Home later
    // shows it at once.
    let ctx = ui.ctx().clone();
    let intro = !app.home_intro_done;
    let reveal = |delay: f32, dur: f32| if intro { stagger_at(&ctx, &theme, delay, dur) } else { 1.0 };
    let layer = |ui: &mut egui::Ui, a: f32| {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()));
        child.set_opacity(a);
        child
    };

    // Watermark.
    // During the opening sequence the mark fades in bright, then settles.
    let (a_mark, boost) = match app.launch_frame {
        Some(f) => (f.mark, f.boost),
        None => (reveal(0.0, 0.7), 0.0),
    };
    let center = egui::pos2(rect.center().x, rect.top() + rect.height() * 0.33 + (1.0 - a_mark) * 10.0);
    paint_watermark(&mut layer(ui, a_mark), &theme, center, boost);

    let card_width = (rect.width() * 0.6).clamp(460.0, 720.0);
    let greeting_y = rect.top() + rect.height() * 0.44;
    // The project already shows in the composer's chip; folder names can be
    // long or messy, so the headline stays the same everywhere.
    let greeting = "What should we build?".to_string();
    let a_greet = reveal(0.08, 0.5);
    layer(ui, a_greet).painter().text(
        egui::pos2(rect.center().x, greeting_y + (1.0 - a_greet) * 12.0),
        egui::Align2::CENTER_CENTER,
        greeting,
        theme::title(24.0),
        c.text,
    );

    // Where the agent works, then the composer, then the modes.
    let a_comp = reveal(0.16, 0.5);
    let lift = (1.0 - a_comp) * 14.0;
    let context_rect = Rect::from_min_size(egui::pos2(rect.center().x - card_width / 2.0 + 2.0, greeting_y + 28.0 + lift), Vec2::new(card_width - 4.0, composer::CONTEXT_ROW_H));
    let composer_rect = Rect::from_min_size(egui::pos2(rect.center().x - card_width / 2.0, greeting_y + 60.0), Vec2::new(card_width, 124.0));
    {
        let mut comp_ui = layer(ui, a_comp);
        composer::context_row(app, &mut comp_ui, context_rect, ComposerKind::Home);
        composer::show(app, &mut comp_ui, composer_rect.translate(Vec2::new(0.0, lift)), ComposerKind::Home);
    }

    // Modes live in the composer's + menu.
    let actions_y = composer_rect.bottom() + 14.0;

    // Recent threads, Hoplite-style, when there are any.
    let recent: Vec<(String, String, String)> = app
        .threads
        .iter()
        .take(3)
        .map(|t| (t.id.clone(), t.title.clone(), human_age(t.updated_at)))
        .collect();
    if !recent.is_empty() {
        let mut y = actions_y + 46.0;
        layer(ui, reveal(0.3, 0.4)).painter().text(egui::pos2(composer_rect.left() + 8.0, y), egui::Align2::LEFT_CENTER, "Recent", theme::medium(11.5), c.text_tertiary);
        y += 14.0;
        for (n, (id, title, age)) in recent.into_iter().enumerate() {
            let a = reveal(0.32 + n as f32 * 0.06, 0.4);
            let r = Rect::from_min_size(egui::pos2(composer_rect.left(), y + (1.0 - a) * 8.0), Vec2::new(composer_rect.width(), 32.0));
            let mut row_ui = layer(ui, a);
            let ui = &mut row_ui;
            let resp = ui.interact(r, egui::Id::new(("home-recent", &id)), Sense::click());
            let t = components::hover_t(ui, &theme, &resp);
            if t > 0.0 {
                ui.painter().rect_filled(r, CornerRadius::same(9), theme.alpha(c.hover, (255.0 * t) as u8));
            }
            Icon::Message.paint(ui.painter(), Rect::from_center_size(egui::pos2(r.left() + 16.0, r.center().y), Vec2::splat(13.0)), c.text_tertiary, 1.6);
            let g = components::elided(ui, &title, theme::body(13.0), c.text_secondary, r.width() - 90.0);
            ui.painter().galley(egui::pos2(r.left() + 32.0, r.center().y - g.size().y / 2.0), g, theme.mix(c.text_secondary, c.text, t));
            ui.painter().text(egui::pos2(r.right() - 10.0, r.center().y), egui::Align2::RIGHT_CENTER, age, theme::body(12.0), c.text_tertiary);
            if components::pointer(resp, &theme).clicked() {
                app.open_thread(id);
            }
            y += 32.0;
        }
    }

    if let Some(ws) = &app.workspace {
        if ws.index_building.load(std::sync::atomic::Ordering::SeqCst) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
}

/// The palm mark over the wallpaper. `boost` (0..1) lifts it from its quiet
/// watermark strength toward full brightness, for the opening sequence.
fn paint_watermark(ui: &mut egui::Ui, theme: &Theme, center: egui::Pos2, boost: f32) {
    let glow = theme.alpha(Color32::from_rgb(174, 205, 255), 2);
    for i in (0..6).rev() {
        let r = 60.0 + i as f32 * 14.0;
        ui.painter().circle_filled(center, r, glow);
    }
    let size = 74.0;
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    let quiet = if theme.dark { 34.0 } else { 26.0 };
    let alpha = quiet + (232.0 - quiet) * boost.clamp(0.0, 1.0);
    Icon::Palm.paint(ui.painter(), rect, theme.alpha(theme.colors.text, alpha.round() as u8), 1.3);
}

/// "2m", "3d", etc. for thread rows.
pub fn human_age(time: chrono::DateTime<chrono::Local>) -> String {
    let seconds = (chrono::Local::now() - time).num_seconds().max(0);
    if seconds < 60 {
        "now".into()
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h", seconds / 3600)
    } else {
        format!("{}d", seconds / 86_400)
    }
}
