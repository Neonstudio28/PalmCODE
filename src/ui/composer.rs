//! The Palm composer and its model + reasoning selector.
//!
//! One rounded translucent box: the text on top, a quiet control row underneath
//! with an attach button and a "Model · Reasoning" pill on the left, and mic
//! plus send / stop controls on the right. The pill opens a Hoplite-style
//! popover: one searchable model list
//! (starred favourites, then one section per provider, each row wearing the
//! provider's mark, the first nine numbered) with a card beside the
//! highlighted model: what it is, how it rates, and its reasoning slider.

use eframe::egui;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::ai::permissions::AgentMode;
use crate::ai::types::{ModelInfo, Reasoning};
use crate::app::{PalmApp, ToastKind};
use crate::theme;
use crate::ui::components;
use crate::ui::icon::Icon;

/// Transient state for the model popover.
#[derive(Default)]
pub struct ModelPicker {
    pub open: bool,
    pub search: String,
    /// The row under the pointer / keyboard cursor: (provider, model).
    pub hover: Option<(String, String)>,
    pub anchor: Option<Rect>,
    pub focus_search: bool,
    /// Where the model card was last drawn.
    pub card: Option<Rect>,
    /// When the card last changed model.
    pub card_since: f64,
    /// Scroll the highlighted row into view (it moved by keyboard).
    pub scroll_to: bool,
    /// Where the highlighted row last showed, to keep its card in place
    /// while the row is scrolled out of view.
    pub card_row: Option<Rect>,
    /// The picker was showing last frame.
    pub shown: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ComposerKind {
    Home,
    Thread,
}

pub fn text_id(kind: ComposerKind) -> egui::Id {
    egui::Id::new(match kind {
        ComposerKind::Home => "palm-composer-home",
        ComposerKind::Thread => "palm-composer-thread",
    })
}

/// Paint the composer into `rect`. Returns true when a prompt was submitted.
pub fn show(app: &mut PalmApp, ui: &mut egui::Ui, rect: Rect, kind: ComposerKind) -> bool {
    let theme = app.theme.clone();
    let c = &theme.colors;
    let text_id = text_id(kind);
    let focused = ui.ctx().memory(|m| m.has_focus(text_id));
    let focus_t = ui.ctx().animate_bool_with_time(text_id.with("focus"), focused, theme.anim(0.16));

    // Body.
    if kind == ComposerKind::Home {
        components::soft_shadow(ui.painter(), &theme, rect, 18.0, 1.0);
    }
    let border = theme.mix(c.border, c.border_strong, focus_t);
    let surface_fill = if kind == ComposerKind::Home && !theme.solid_overlays {
        theme.alpha(c.composer, 216)
    } else {
        c.composer
    };
    ui.painter().rect(rect, CornerRadius::same(18), surface_fill, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
    if ui.interact(rect, text_id.with("body"), Sense::click()).clicked() {
        app.focus_composer = true;
    }

    // Text.
    let mut submit = false;
    let running = app.studio.ai.running;
    let text_rect = Rect::from_min_max(rect.min + Vec2::new(16.0, 14.0), egui::pos2(rect.right() - 16.0, rect.bottom() - 46.0));
    let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
    text_ui.set_clip_rect(text_rect.expand(2.0));
    if focused && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
        let _ = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        submit = true;
    }
    let placeholder = match (kind, running) {
        (_, true) => "Palm is working… type to queue a follow-up",
        (ComposerKind::Home, _) => "Send a message…",
        (ComposerKind::Thread, _) => "Reply…",
    };
    egui::ScrollArea::vertical().id_salt(text_id.with("scroll")).max_height(text_rect.height()).show(&mut text_ui, |ui| {
        let response = ui.add(
            egui::TextEdit::multiline(&mut app.composer)
                .id(text_id)
                .frame(false)
                .desired_width(text_rect.width())
                .desired_rows(2)
                .font(theme::body(14.0))
                .text_color(c.text)
                .hint_text(egui::RichText::new(placeholder).font(theme::body(14.0)).color(c.text_tertiary))
                .margin(egui::Margin::ZERO),
        );
        if app.focus_composer {
            response.request_focus();
            app.focus_composer = false;
        }
    });

    // Control row: "+", the model and the mode on the left; mic and send
    // on the right.
    let row = Rect::from_min_max(egui::pos2(rect.left() + 8.0, rect.bottom() - 42.0), egui::pos2(rect.right() - 8.0, rect.bottom() - 8.0));
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
    left.spacing_mut().item_spacing.x = 4.0;
    let plus = components::icon_button(&mut left, &theme, Icon::Plus, 30.0, false).on_hover_text("Modes and context");
    let attach_id = text_id.with("attach");
    if plus.clicked() {
        left.memory_mut(|m| m.toggle_popup(attach_id));
    }
    let mode = app.store.settings.ai.mode;
    let mut picked_mode = None;
    egui::popup::popup_above_or_below_widget(&left, attach_id, &plus, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(240.0);
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        components::menu_heading(ui, &theme, "Mode");
        for m in [AgentMode::Agent, AgentMode::Ask, AgentMode::Edit, AgentMode::Review, AgentMode::Research] {
            let item = components::menu_item_tinted(ui, &theme, components::mode_icon(m), components::mode_color(&theme, m), m.label(), None, m == mode);
            if item.on_hover_text(m.detail()).clicked() {
                picked_mode = Some(m);
            }
        }
        components::divider(ui, &theme);
        components::menu_heading(ui, &theme, "Context");
        if components::menu_item(ui, &theme, Some(Icon::File), "Mention a file", Some("@"), false).clicked() {
            app.composer.push_str(" @");
            app.focus_composer = true;
        }
        if components::menu_item(ui, &theme, Some(Icon::GitBranch), "Git changes", Some("@git"), false).clicked() {
            app.composer.push_str(" @git ");
            app.focus_composer = true;
        }
        if components::menu_item(ui, &theme, Some(Icon::Terminal), "Terminal output", Some("@terminal"), false).clicked() {
            app.composer.push_str(" @terminal ");
            app.focus_composer = true;
        }
        components::divider(ui, &theme);
        if components::menu_item(ui, &theme, Some(Icon::FolderOpen), "Open project…", Some("⌘O"), false).clicked() {
            app.pick_workspace();
        }
    });
    if let Some(m) = picked_mode {
        app.set_mode(m);
        app.focus_composer = true;
    }

    let mode_reserved = if mode == AgentMode::Agent { 0.0 } else { 96.0 };
    let right_reserved = 42.0 + if app.store.settings.voice.enabled { 36.0 } else { 0.0 } + if running { 22.0 } else { 0.0 };
    let pill_width = (left.available_width() - mode_reserved - right_reserved).clamp(120.0, 276.0);
    let pill = model_pill(&mut left, app, pill_width);
    if pill.clicked() {
        app.picker.open = !app.picker.open;
        app.picker.anchor = Some(pill.rect);
        app.picker.focus_search = true;
        app.picker.hover = None;
        app.picker.search.clear();
    }
    if app.picker.open {
        app.picker.anchor = Some(pill.rect);
    }
    if mode != AgentMode::Agent && mode_chip(&mut left, &theme, mode).on_hover_text(format!("{} mode: {}\nClick to change", mode.label(), mode.detail())).clicked() {
        left.memory_mut(|m| m.open_popup(attach_id));
    }

    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)));
    right.spacing_mut().item_spacing.x = 6.0;
    let enabled = running || !app.composer.trim().is_empty();
    let (send_rect, send) = right.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let t = components::hover_t(&right, &theme, &send);
    let fill = if enabled { theme.mix(c.text, c.text_secondary, t * 0.25) } else { c.hover };
    right.painter().rect_filled(send_rect, CornerRadius::same(15), fill);
    let fg = if enabled { c.bg } else { c.text_disabled };
    if running {
        right.painter().rect_filled(Rect::from_center_size(send_rect.center(), Vec2::splat(10.0)), CornerRadius::same(2), fg);
    } else {
        Icon::ArrowUp.paint(right.painter(), send_rect.shrink(8.0), fg, 1.8);
    }
    let send = components::pointer(send, &theme).on_hover_text(if running { "Stop  ⌘." } else { "Send  ↩" });
    if send.clicked() && enabled {
        if running {
            app.studio.ai.stop();
        } else {
            submit = true;
        }
    }
    if running {
        let (sr, _) = right.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        components::paint_spinner(right.painter(), &theme, sr, right.input(|i| i.time) as f32);
        right.ctx().request_repaint();
    }
    if app.store.settings.voice.enabled {
        let mic = voice_button(&mut right, &theme, app);
        if mic.clicked() {
            app.toggle_voice();
        }
    }
    voice_strip(app, ui, rect);

    if submit && !running && !app.composer.trim().is_empty() {
        submit_prompt(app);
        return true;
    }
    false
}

/// The microphone control in the composer's right-hand row.
fn voice_button(ui: &mut egui::Ui, theme: &crate::theme::Theme, app: &PalmApp) -> egui::Response {
    use crate::voice::VoiceState;
    let c = &theme.colors;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let state = app.voice.state();
    let active = state != VoiceState::Idle;
    let t = components::hover_t(ui, theme, &response);
    if active {
        ui.painter().rect_filled(rect, CornerRadius::same(9), theme.alpha(c.danger, (22.0 + 10.0 * t) as u8));
    } else if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(9), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    let color = if active { c.danger } else { theme.mix(c.text_secondary, c.text, t) };
    Icon::Mic.paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(15.0)), color, 1.7);
    if state == VoiceState::Listening {
        let time = ui.input(|i| i.time) as f32;
        let pulse = (time * 1.7).fract();
        ui.painter().circle_stroke(
            rect.center(),
            12.0 + pulse * 3.0,
            Stroke::new(1.0_f32, theme.alpha(c.danger, (70.0 * (1.0 - pulse)) as u8)),
        );
        ui.ctx().request_repaint();
    }
    let tip = match state {
        VoiceState::Idle => "Dictate  ⌘⇧M",
        VoiceState::Requesting => "Waiting for permission… click to cancel",
        VoiceState::Listening => "Stop dictation  ⌘⇧M",
        VoiceState::Finishing => "Transcribing… click to cancel",
    };
    components::pointer(response, theme).on_hover_text(tip)
}

/// A small HUD above the composer with the live, dimmed transcript.
fn voice_strip(app: &PalmApp, ui: &mut egui::Ui, composer: Rect) {
    use crate::voice::VoiceState;
    let state = app.voice.state();
    if state == VoiceState::Idle {
        return;
    }
    let theme = &app.theme;
    let c = &theme.colors;
    let strip = Rect::from_min_size(
        egui::pos2(composer.left(), composer.top() - 42.0),
        Vec2::new(composer.width(), 34.0),
    );
    if strip.top() < 4.0 {
        return;
    }
    let painter = ui.painter();
    let fill = if theme.dark && !theme.solid_overlays { theme.mix(c.elevated, Color32::WHITE, 0.03) } else { c.elevated };
    components::soft_shadow(painter, theme, strip, 10.0, 0.7);
    painter.rect(strip, CornerRadius::same(11), fill, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);

    let left = strip.left() + 14.0;
    let cy = strip.center().y;
    let now = ui.input(|i| i.time) as f32;
    if state == VoiceState::Listening {
        for i in 0..4 {
            let base = [0.35_f32, 0.75, 1.0, 0.55][i];
            let wobble = ((now * 6.0) + i as f32 * 1.7).sin() * 0.12;
            let h = 4.0 + (app.voice.level() * 10.0 * base + wobble * 4.0).max(0.0);
            let bar = Rect::from_center_size(egui::pos2(left + i as f32 * 5.0 + 1.5, cy), Vec2::new(3.0, h));
            painter.rect_filled(bar, CornerRadius::same(2), theme.alpha(c.danger, 220));
        }
        ui.ctx().request_repaint();
    } else {
        components::paint_spinner(painter, theme, Rect::from_center_size(egui::pos2(left + 6.0, cy), Vec2::splat(14.0)), now);
        ui.ctx().request_repaint();
    }

    let text_left = left + 30.0;
    let hint_w = 100.0;
    let elapsed = app.voice.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    let model = app.voice.model().map(|m| m.name).unwrap_or("Whisper");
    let label = match state {
        VoiceState::Requesting => "Waiting for microphone permission…".to_string(),
        VoiceState::Finishing => format!("Transcribing on this Mac with Whisper {model}…"),
        VoiceState::Listening => format!("Listening…  {}:{:02}   Press ⌘⇧M or the mic to finish", elapsed / 60, elapsed % 60),
        VoiceState::Idle => String::new(),
    };
    let label = label.as_str();
    let color = c.text_secondary;
    let room = (strip.width() - 30.0 - 14.0 - hint_w - 12.0).max(40.0);
    let galley = components::elided(ui, label, theme::body(12.5), color, room);
    painter.galley(egui::pos2(text_left, cy - galley.size().y / 2.0), galley, color);

    let hint = if state == VoiceState::Listening { "Esc to cancel" } else { "Esc to dismiss" };
    let hint = painter.layout_no_wrap(hint.to_string(), theme::body(11.0), c.text_tertiary);
    painter.galley(
        egui::pos2(strip.right() - 14.0 - hint.size().x, cy - hint.size().y / 2.0),
        hint,
        c.text_tertiary,
    );
}

/// Insert a finished transcript at the composer's caret, with sensible
/// spacing and sentence casing.
pub fn insert_at_caret(app: &mut PalmApp, target: egui::Id, transcript: &str) {
    let transcript = transcript.trim();
    if transcript.is_empty() {
        return;
    }
    let ctx = app.ctx.clone();
    let mut state = egui::widgets::text_edit::TextEditState::load(&ctx, target).unwrap_or_default();
    let total = app.composer.chars().count();
    let at = state.cursor.char_range().map(|r| r.primary.index.min(total)).unwrap_or(total);
    let byte = byte_index(&app.composer, at);
    let before = app.composer[..byte].chars().next_back();
    let after = app.composer[byte..].chars().next();

    let mut insert = String::new();
    if before.is_some_and(|c| !c.is_whitespace() && !"([{\"'".contains(c)) {
        insert.push(' ');
    }
    let sentence_start = match before {
        None => true,
        Some(c) => c == '\n' || ".!?".contains(c),
    };
    let mut body = transcript.to_string();
    if sentence_start {
        if let Some(first) = body.chars().next() {
            if first.is_alphabetic() {
                let upper = first.to_uppercase().collect::<String>();
                body.replace_range(..first.len_utf8(), &upper);
            }
        }
    }
    insert.push_str(&body);
    if after.is_some_and(|c| !c.is_whitespace() && !",.;:!?)]}\"'".contains(c)) {
        insert.push(' ');
    }

    app.composer.insert_str(byte, &insert);
    let caret = at + insert.chars().count();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(caret))));
    state.store(&ctx, target);
    app.focus_composer = true;
    ctx.request_repaint();
}

fn byte_index(text: &str, char_index: usize) -> usize {
    text.char_indices().nth(char_index).map(|(i, _)| i).unwrap_or(text.len())
}

fn model_pill(ui: &mut egui::Ui, app: &PalmApp, max_width: f32) -> egui::Response {
    let theme = &app.theme;
    let c = &theme.colors;
    let reasoning = app.store.settings.ai.reasoning;
    let supports = current_model(app).map(|m| m.supports_reasoning).unwrap_or(false);
    let full_name = app.active_model_name();
    let (name, free) = components::split_free(&full_name);
    let logo = app.active_provider().map(Icon::for_config).unwrap_or(Icon::Cpu);
    let font = theme::display(12.5);
    // Free and reasoning read as their own coloured tags, apart from the name.
    let free_w = if free { components::badge_width(ui.painter(), theme, "Free", 10.0) + 6.0 } else { 0.0 };
    let reason = (supports && reasoning != Reasoning::Off).then(|| reasoning.short());
    let reason_w = reason.map(|r| components::badge_width(ui.painter(), theme, r, 10.0) + 6.0).unwrap_or(0.0);
    let name_cap = (max_width - 56.0 - free_w - reason_w).clamp(56.0, 220.0);
    let galley = components::elided(ui, name, font, c.text_secondary, name_cap);
    let w = (galley.size().x + 56.0 + free_w + reason_w).min(max_width);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::CLICK);
    let t = components::hover_t(ui, theme, &resp).max(if app.picker.open { 1.0 } else { 0.0 });
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(9), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    let fg = theme.mix(c.text_secondary, c.text, t);
    logo.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(14.0)), fg, 1.5);
    let mut x = rect.left() + 30.0;
    let name_w = galley.size().x;
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    x += name_w + 6.0;
    if free {
        x += components::paint_badge(ui.painter(), theme, x, rect.center().y, "Free", c.sage, 10.0) + 6.0;
    }
    if let Some(r) = reason {
        components::paint_badge(ui.painter(), theme, x, rect.center().y, r, components::reasoning_color(theme, reasoning), 10.0);
    }
    Icon::ChevronDown.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.right() - 13.0, rect.center().y), Vec2::splat(12.0)), c.text_tertiary, 1.6);
    let tip = match reason {
        Some(_) => format!("{full_name} · {} reasoning", reasoning.label()),
        None => full_name.clone(),
    };
    components::pointer(resp, theme).on_hover_text(tip)
}

fn current_model(app: &PalmApp) -> Option<&ModelInfo> {
    app.active_provider().and_then(|p| p.model(&app.store.settings.ai.default_model))
}

/// Start a thread (from Home) or continue the open one, and hand the prompt
/// to the agent runtime.
pub fn submit_prompt(app: &mut PalmApp) {
    if !app.has_any_key() {
        app.pending_dialog = Some(crate::app::Dialog::connect());
        app.show_toast(ToastKind::Info, "Connect an AI provider to start a thread".into(), None);
        return;
    }
    if app.workspace.is_none() {
        app.show_toast(ToastKind::Info, "Open a project so Palm has context".into(), None);
        app.pick_workspace();
        if app.workspace.is_none() {
            return;
        }
    }
    let prompt = app.composer.trim().to_string();
    if prompt.is_empty() {
        return;
    }
    let live = app.active_thread.is_some() && app.active_thread == app.agent_thread;
    if !live {
        // A fresh conversation: new thread, clean agent history.
        if app.active_thread.is_none() || app.agent_thread.is_some() {
            app.studio.ai.new_thread();
        }
        let id = app.active_thread.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        if !app.threads.iter().any(|t| t.id == id) {
            let title = prompt.lines().next().unwrap_or("New thread").chars().take(60).collect::<String>();
            app.threads.insert(
                0,
                crate::app::Thread {
                    id: id.clone(),
                    title,
                    updated_at: chrono::Local::now(),
                    pinned: false,
                    messages: Vec::new(),
                    agent_id: "palm-agent".into(),
                    provider_id: app.store.settings.ai.default_provider.clone(),
                    model: app.store.settings.ai.default_model.clone(),
                    mode: app.store.settings.ai.mode,
                },
            );
        }
        app.active_thread = Some(id.clone());
        app.agent_thread = Some(id);
    }
    app.voice.cancel();
    app.composer.clear();
    app.nav = crate::app::Nav::Home;
    app.submit_prompt(prompt);
    crate::ui::thread::sync_live_thread(app);
}

// ---- model popover --------------------------------------------------------

struct Row {
    provider: String,
    provider_name: String,
    icon: Icon,
    model: ModelInfo,
    has_key: bool,
}

/// One line of the picker list.
enum Entry {
    Header(String, bool),
    Separator,
    Model(usize),
}

fn key_of(provider: &str, model: &str) -> String {
    format!("{provider}/{model}")
}

fn human_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0).replace(".0M", "M")
    } else if n >= 1000 {
        format!("{}K", n / 1000)
    } else if n == 0 {
        "—".into()
    } else {
        n.to_string()
    }
}

fn choose(app: &mut PalmApp, provider: &str, model: &str) {
    app.store.settings.ai.default_provider = provider.to_string();
    app.store.settings.ai.default_model = model.to_string();
    let mut account = None;
    let mut info = None;
    if let Some(p) = app.store.provider_mut(provider) {
        p.default_model = model.to_string();
        account = Some(crate::ui::accounts::Account::of(p));
        info = p.model(model).cloned();
    }
    // The level last set for this model comes back with it.
    if let Some(m) = info {
        app.store.settings.ai.reasoning = reasoning_for(&app.store.settings.ai, &key_of(provider, model), &m);
    }
    app.store.dirty = true;
    if !app.provider_has_key(provider) {
        if let Some(account) = account {
            app.pending_dialog = Some(crate::app::Dialog::connect_to(account));
        }
    }
}

/// Hoplite's brand red: favourite stars and the slider at its highest level.
const STAR: Color32 = Color32::from_rgb(240, 88, 62);
/// The pixels that twinkle in the slider at its highest level.
const SPARKLE: Color32 = Color32::from_rgb(255, 196, 182);
/// The model card's width.
const CARD_W: f32 = 256.0;

/// The level a model runs at when picked: the one last set for it, else the
/// current one, moved to the nearest level the model offers.
fn reasoning_for(ai: &crate::settings::AiSettings, key: &str, model: &ModelInfo) -> Reasoning {
    if !model.supports_reasoning {
        return Reasoning::Off;
    }
    let want = match ai.model_reasoning.get(key).copied().unwrap_or(ai.reasoning) {
        Reasoning::Off => Reasoning::Medium,
        level => level,
    };
    let levels = Reasoning::levels_for(model);
    if levels.is_empty() {
        want
    } else {
        want.nearest(&levels)
    }
}

/// The model picker: a single searchable list. Favourites come first, then one
/// section per provider, every row wearing its provider's mark. The first nine
/// rows carry number keycaps (press the digit to pick), the current model a
/// check. Beside the highlighted row sits its card: what the model is, how it
/// rates, and its reasoning level.
pub fn show_model_picker(app: &mut PalmApp, ctx: &egui::Context) {
    if !app.picker.open {
        app.picker.shown = false;
        return;
    }
    // It opens at the top of the list, favourites first.
    let opening = !std::mem::replace(&mut app.picker.shown, true);
    if opening {
        app.picker.hover = None;
        app.picker.card_row = None;
    }
    let Some(anchor) = app.picker.anchor else { return };
    let theme = app.theme.clone();
    let c = theme.colors.clone();

    // Read before the search box runs this frame, so a shortcut key typed into
    // an empty box still counts as a shortcut.
    let search_empty = app.picker.search.is_empty();
    let query = app.picker.search.trim().to_lowercase();
    let mut rows: Vec<Row> = Vec::new();
    let mut providers: Vec<&crate::ai::types::ProviderConfig> = app.store.settings.providers.iter().filter(|p| p.enabled).collect();
    // Connected providers first, otherwise in their usual order.
    providers.sort_by_key(|p| !app.provider_has_key(&p.id));
    for p in providers {
        let has_key = app.provider_has_key(&p.id);
        let icon = Icon::for_config(p);
        for m in &p.models {
            if !query.is_empty() && !m.name.to_lowercase().contains(&query) && !m.id.to_lowercase().contains(&query) && !p.name.to_lowercase().contains(&query) {
                continue;
            }
            rows.push(Row { provider: p.id.clone(), provider_name: p.name.clone(), icon, model: m.clone(), has_key });
        }
    }
    let favorites = app.store.settings.ai.favorites.clone();
    let is_fav = |r: &Row| favorites.contains(&key_of(&r.provider, &r.model.id));
    let mut entries: Vec<Entry> = Vec::new();
    let fav_rows: Vec<usize> = favorites
        .iter()
        .filter_map(|f| rows.iter().position(|r| &key_of(&r.provider, &r.model.id) == f))
        .collect();
    for &i in &fav_rows {
        entries.push(Entry::Model(i));
    }
    let mut last = String::new();
    for (i, r) in rows.iter().enumerate() {
        if is_fav(r) {
            continue;
        }
        if r.provider != last {
            if !entries.is_empty() {
                entries.push(Entry::Separator);
            }
            // The free models need no heading: OpenCode's mark and the Free
            // badge on each row say it.
            if r.provider != crate::ai::cli_agent::FREE_ID {
                entries.push(Entry::Header(r.provider_name.clone(), r.has_key));
            }
            last = r.provider.clone();
        }
        entries.push(Entry::Model(i));
    }
    // Display order of models, for numbers and arrow keys.
    let order: Vec<usize> = entries.iter().filter_map(|e| if let Entry::Model(i) = e { Some(*i) } else { None }).collect();
    let selected = (app.store.settings.ai.default_provider.clone(), app.store.settings.ai.default_model.clone());
    // A highlight left over from a search that no longer lists it goes.
    if app.picker.hover.as_ref().is_some_and(|h| !rows.iter().any(|r| r.provider == h.0 && r.model.id == h.1)) {
        app.picker.hover = None;
    }

    const ROW_H: f32 = 30.0;
    const HEAD_H: f32 = 26.0;
    const SEP_H: f32 = 9.0;
    let width = 304.0;
    let content_h: f32 = entries
        .iter()
        .map(|e| match e {
            Entry::Header(..) => HEAD_H,
            Entry::Separator => SEP_H,
            Entry::Model(_) => ROW_H + 1.0,
        })
        .sum::<f32>()
        .max(64.0);
    let search_h = 38.0;
    let screen = ctx.screen_rect();
    let list_h = content_h.min(300.0).min(screen.height() - 220.0).max(80.0);
    let height = search_h + list_h + 10.0;
    let mut x = if anchor.center().x > screen.center().x { anchor.right() + 4.0 - width } else { anchor.left() - 4.0 };
    if x + width > screen.right() - 12.0 {
        x = screen.right() - 12.0 - width;
    }
    x = x.max(screen.left() + 12.0);
    let above = anchor.top() - height - 8.0 > screen.top() + 40.0;
    let y = if above { anchor.top() - height - 8.0 } else { anchor.bottom() + 8.0 };
    let appear = ctx.animate_bool_with_time(egui::Id::new("palm-picker-appear"), true, theme.anim(0.14));
    let y = y + (1.0 - appear) * if above { 6.0 } else { -6.0 };

    // On the way from a row to its card the pointer crosses other rows; while
    // it heads for the card, those rows don't take the card over.
    let heading_for_card = ctx.input(|i| {
        let (Some(pos), Some(card)) = (i.pointer.hover_pos(), app.picker.card) else { return false };
        let delta = i.pointer.delta();
        let edge = if card.center().x > pos.x { card.left() } else { card.right() };
        if delta.x == 0.0 || (edge - pos.x).signum() != delta.x.signum() || card.contains(pos) {
            return false;
        }
        let from = pos - delta;
        in_triangle(pos, from, egui::pos2(edge, card.top()), egui::pos2(edge, card.bottom()))
    });

    let mut pick: Option<(String, String)> = None;
    let mut close = false;
    let mut hovered_row: Option<(String, String)> = None;
    let mut card_row: Option<Rect> = None;
    let scroll_to = std::mem::take(&mut app.picker.scroll_to);

    let area = egui::Area::new(egui::Id::new("palm-model-picker"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(x, y))
        .show(ctx, |ui| {
            ui.set_opacity(appear);
            egui::Frame::new()
                .fill(c.elevated)
                .corner_radius(CornerRadius::same(12))
                .stroke(Stroke::new(1.0_f32, c.border_strong))
                .shadow(egui::epaint::Shadow { offset: [0, 14], blur: 32, spread: 0, color: Color32::from_black_alpha(110) })
                .inner_margin(egui::Margin::same(5))
                .show(ui, |ui| {
                    ui.set_width(width - 10.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                    // Search.
                    let (sr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), search_h - 4.0), Sense::hover());
                    Icon::Search.paint(ui.painter(), Rect::from_center_size(egui::pos2(sr.left() + 15.0, sr.center().y), Vec2::splat(14.0)), c.text_tertiary, 1.6);
                    let mut s = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(egui::pos2(sr.left() + 31.0, sr.top() + 8.0), egui::pos2(sr.right() - 8.0, sr.bottom() - 6.0))));
                    let search = s.add(
                        egui::TextEdit::singleline(&mut app.picker.search)
                            .frame(false)
                            .font(theme::body(13.0))
                            .text_color(c.text)
                            .hint_text(egui::RichText::new("Search models…").font(theme::body(13.0)).color(c.text_tertiary))
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::ZERO),
                    );
                    if app.picker.focus_search {
                        search.request_focus();
                        app.picker.focus_search = false;
                    }
                    ui.add_space(4.0);

                    let mut list = egui::ScrollArea::vertical().id_salt("palm-picker-list").max_height(list_h).auto_shrink([false, true]);
                    if opening {
                        list = list.vertical_scroll_offset(0.0);
                    }
                    list.show(ui, |ui| {
                        let clip = ui.clip_rect();
                        let mut number = 0usize;
                        for e in &entries {
                            match e {
                                Entry::Separator => {
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), SEP_H - 1.0), Sense::hover());
                                    ui.painter().hline((r.left() - 5.0)..=(r.right() + 5.0), r.center().y, Stroke::new(1.0_f32, c.hairline));
                                }
                                Entry::Header(name, has_key) => {
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEAD_H - 1.0), Sense::hover());
                                    let head = if *has_key { c.text_secondary } else { c.text_tertiary };
                                    ui.painter().text(egui::pos2(r.left() + 9.0, r.center().y + 2.0), egui::Align2::LEFT_CENTER, name, theme::medium(11.5), head);
                                    if !has_key {
                                        ui.painter().text(egui::pos2(r.right() - 9.0, r.center().y + 2.0), egui::Align2::RIGHT_CENTER, "Not connected", theme::body(10.5), c.text_disabled);
                                    }
                                }
                                Entry::Model(i) => {
                                    let r = &rows[*i];
                                    let badge = (number < 9).then_some(number + 1);
                                    number += 1;
                                    let key = (r.provider.clone(), r.model.id.clone());
                                    let is_sel = key == selected;
                                    let active = app.picker.hover.as_ref() == Some(&key);
                                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
                                    if active && scroll_to {
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    if resp.hovered() {
                                        hovered_row = Some(key.clone());
                                    }
                                    if active && clip.intersects(rect) {
                                        card_row = Some(rect);
                                    }
                                    // The current model, when the list opens below it.
                                    if opening && is_sel && rect.bottom() > clip.bottom() {
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    // One row is lit at a time: the one whose card is showing.
                                    let t = ui.ctx().animate_bool_with_time(resp.id.with("lit"), active, theme.anim(0.08));
                                    if t > 0.0 {
                                        ui.painter().rect_filled(rect, CornerRadius::same(7), theme.alpha(c.hover, (255.0 * t) as u8));
                                    }
                                    let dim = !r.has_key;
                                    let fg = if dim { c.text_tertiary } else { c.text };
                                    r.icon.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(14.0)), if dim { c.text_disabled } else { c.text_secondary }, 1.5);
                                    let fav = is_fav(r);
                                    let (display, free) = components::split_free(&r.model.name);
                                    let free_w = if free { components::badge_width(ui.painter(), &theme, "Free", 9.5) + 6.0 } else { 0.0 };
                                    let name_x = rect.left() + 32.0;
                                    let trailing = 34.0 + free_w + if fav { 16.0 } else { 0.0 } + if badge.is_some() { 22.0 } else { 0.0 };
                                    let g = components::elided(ui, display, theme::body(13.0), fg, rect.width() - (name_x - rect.left()) - trailing);
                                    let mut tx = name_x + g.size().x;
                                    ui.painter().galley(egui::pos2(name_x, rect.center().y - g.size().y / 2.0), g, fg);
                                    if free {
                                        tx += 6.0 + components::paint_badge(ui.painter(), &theme, tx + 6.0, rect.center().y, "Free", if dim { c.text_tertiary } else { c.sage }, 9.5);
                                    }
                                    if fav {
                                        Icon::Star.paint(ui.painter(), Rect::from_center_size(egui::pos2(tx + 11.0, rect.center().y), Vec2::splat(12.0)), STAR, 1.2);
                                        tx += 18.0;
                                    }
                                    if let Some(n) = badge {
                                        keycap(ui.painter(), &theme, egui::pos2(tx + 6.0, rect.center().y), &n.to_string());
                                    }
                                    if is_sel {
                                        Icon::Check.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(14.0)), c.text, 1.8);
                                    }
                                    if components::pointer(resp, &theme).clicked() {
                                        pick = Some(key);
                                    }
                                }
                            }
                        }
                        if rows.is_empty() {
                            ui.add_space(22.0);
                            ui.vertical_centered(|ui| {
                                ui.label(egui::RichText::new("No models match").font(theme::body(12.5)).color(c.text_tertiary));
                            });
                            ui.add_space(22.0);
                        }
                    });
                });
        });

    if let Some(h) = hovered_row {
        if !heading_for_card && app.picker.hover.as_ref() != Some(&h) {
            app.picker.hover = Some(h);
            app.picker.card_since = ctx.input(|i| i.time);
        }
    }

    // ---- the card
    let mut card_action: Option<(CardAction, String, bool)> = None;
    let card_model = app.picker.hover.clone().and_then(|h| rows.iter().find(|r| r.provider == h.0 && r.model.id == h.1));
    // A row scrolled out of view (say, just favourited to the top) keeps its
    // card where it was.
    let card_row = card_row.or(if card_model.is_some() { app.picker.card_row } else { None });
    app.picker.card_row = card_row;
    match (card_model, card_row) {
        (Some(r), Some(row)) => {
            let key = key_of(&r.provider, &r.model.id);
            let is_current = r.provider == selected.0 && r.model.id == selected.1;
            let levels = Reasoning::levels_for(&r.model);
            let level = if is_current {
                app.store.settings.ai.reasoning
            } else {
                reasoning_for(&app.store.settings.ai, &key, &r.model)
            };
            let card = Card {
                name: components::split_free(&r.model.name).0.to_string(),
                icon: r.icon,
                model: &r.model,
                provider_name: &r.provider_name,
                has_key: r.has_key,
                free: crate::ai::cli_agent::is_free_model(&r.model.id) || components::split_free(&r.model.name).1,
                subscription: crate::ai::types::CliAgent::from_id(&r.provider)
                    .filter(|a| *a != crate::ai::types::CliAgent::OpenCode)
                    .map(|a| a.account()),
                favorite: is_fav(r),
                levels,
                level,
                since: app.picker.card_since,
            };
            let picker = area.response.rect;
            let (rect, action) = show_card(ctx, &theme, &card, picker, row, appear);
            app.picker.card = Some(rect);
            card_action = action.map(|a| (a, key, is_current));
        }
        _ => app.picker.card = None,
    }

    // Keyboard: digits pick the numbered rows, R steps the card's reasoning,
    // arrows move, Enter picks, Esc closes.
    let keys: Vec<(String, String)> = order.iter().map(|&i| (rows[i].provider.clone(), rows[i].model.id.clone())).collect();
    let mut cycle = false;
    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
            close = true;
        }
        if search_empty {
            const DIGITS: [egui::Key; 9] = [
                egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5,
                egui::Key::Num6, egui::Key::Num7, egui::Key::Num8, egui::Key::Num9,
            ];
            for (n, k) in DIGITS.iter().enumerate() {
                if i.key_pressed(*k) {
                    if let Some(&ri) = order.get(n) {
                        pick = Some((rows[ri].provider.clone(), rows[ri].model.id.clone()));
                    }
                }
            }
            cycle = i.key_pressed(egui::Key::R);
        }
        if !keys.is_empty() {
            // The arrows start from the highlighted row, else the current model.
            let from = app.picker.hover.clone().or_else(|| Some(selected.clone()));
            let cur = from.and_then(|h| keys.iter().position(|o| *o == h));
            let mut moved = None;
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                moved = Some(cur.map(|c| (c + 1) % keys.len()).unwrap_or(0));
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                moved = Some(cur.map(|c| (c + keys.len() - 1) % keys.len()).unwrap_or(keys.len() - 1));
            }
            if let Some(m) = moved {
                app.picker.hover = Some(keys[m].clone());
                app.picker.card_since = i.time;
                app.picker.scroll_to = true;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                pick = app.picker.hover.clone().or_else(|| keys.first().cloned());
            }
        }
    });
    // Strip the typed digit / R from the search box (they were shortcuts).
    if search_empty && (app.picker.search.len() == 1) && app.picker.search.chars().all(|ch| ch.is_ascii_digit() || ch == 'r' || ch == 'R') {
        app.picker.search.clear();
    }
    if cycle {
        // The card's model, else the current one.
        let target = app.picker.hover.clone().unwrap_or_else(|| selected.clone());
        if let Some(r) = rows.iter().find(|r| r.provider == target.0 && r.model.id == target.1) {
            let levels = Reasoning::levels_for(&r.model);
            if levels.len() > 1 {
                let key = key_of(&r.provider, &r.model.id);
                let is_current = target == selected;
                let now = if is_current { app.store.settings.ai.reasoning } else { reasoning_for(&app.store.settings.ai, &key, &r.model) };
                let at = levels.iter().position(|l| *l == now.nearest(&levels)).unwrap_or(0);
                card_action = Some((CardAction::Reasoning(levels[(at + 1) % levels.len()]), key, is_current));
            }
        }
    }

    match card_action {
        Some((CardAction::Reasoning(level), key, is_current)) => {
            app.store.settings.ai.model_reasoning.insert(key, level);
            if is_current {
                app.store.settings.ai.reasoning = level;
            }
            app.store.dirty = true;
        }
        Some((CardAction::Favorite, key, _)) => {
            let favs = &mut app.store.settings.ai.favorites;
            if let Some(i) = favs.iter().position(|x| *x == key) {
                favs.remove(i);
            } else {
                favs.push(key);
            }
            app.store.dirty = true;
        }
        None => {}
    }
    if let Some((p, m)) = pick {
        choose(app, &p, &m);
        close = true;
    }
    if ctx.input(|i| i.pointer.any_pressed()) {
        let pos = ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default();
        let on_card = app.picker.card.is_some_and(|r| r.contains(pos));
        if !area.response.rect.contains(pos) && !anchor.contains(pos) && !on_card {
            close = true;
        }
    }
    if close {
        app.picker.open = false;
        app.picker.hover = None;
        app.picker.card = None;
        app.picker.card_row = None;
        app.focus_composer = true;
    }
}

fn in_triangle(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2, c: egui::Pos2) -> bool {
    let side = |p: egui::Pos2, q: egui::Pos2, r: egui::Pos2| (p.x - r.x) * (q.y - r.y) - (q.x - r.x) * (p.y - r.y);
    let (d1, d2, d3) = (side(p, a, b), side(p, b, c), side(p, c, a));
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// A key cap whose left edge is `at.x`, centred on `at.y`. Returns its width.
fn keycap(painter: &egui::Painter, theme: &crate::theme::Theme, at: egui::Pos2, label: &str) -> f32 {
    let c = &theme.colors;
    let g = painter.layout_no_wrap(label.to_string(), theme::medium(10.5), c.text_secondary);
    let w = (g.size().x + 8.0).max(16.0).round();
    let r = Rect::from_min_size(egui::pos2(at.x, at.y - 8.0), Vec2::new(w, 16.0));
    painter.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0_f32, theme.alpha(c.text, if theme.dark { 46 } else { 40 })), egui::StrokeKind::Inside);
    painter.galley(egui::pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0), g, c.text_secondary);
    w
}

// ---- model card -------------------------------------------------------------

enum CardAction {
    Reasoning(Reasoning),
    Favorite,
}

struct Card<'a> {
    name: String,
    icon: Icon,
    model: &'a ModelInfo,
    provider_name: &'a str,
    has_key: bool,
    free: bool,
    /// The subscription a vendor's own tool bills, instead of API prices.
    subscription: Option<&'static str>,
    favorite: bool,
    /// The levels the model offers, lowest first.
    levels: Vec<Reasoning>,
    /// The level it runs at.
    level: Reasoning,
    /// When the card last changed model, for the meters' fill-in.
    since: f64,
}

fn price_text(model: &ModelInfo, free: bool, subscription: Option<&str>) -> Option<String> {
    // Through a vendor's own tool the account's plan pays, not the API's
    // per-token prices; showing those would be wrong.
    if let (Some(plan), false) = (subscription, free) {
        return Some(format!("Uses your {plan}"));
    }
    let money = |v: f64| {
        if v >= 10.0 || v.fract() == 0.0 {
            format!("${v:.0}")
        } else if (v * 10.0).fract().abs() < 1e-9 {
            format!("${v:.1}")
        } else {
            format!("${v:.2}")
        }
    };
    match (model.input_price, model.output_price) {
        _ if free => Some("Free".into()),
        (Some(i), Some(o)) if i == 0.0 && o == 0.0 => Some("Free".into()),
        (Some(i), Some(o)) => Some(format!("{} in · {} out per million tokens", money(i), money(o))),
        _ => None,
    }
}

/// The card beside the picker for one model: name, class and a line about
/// it; intelligence and speed as ten-pixel meters; context and price; the
/// reasoning slider; and a Favorite button. Returns where it was drawn.
fn show_card(ctx: &egui::Context, theme: &crate::theme::Theme, card: &Card, picker: Rect, row: Rect, appear: f32) -> (Rect, Option<CardAction>) {
    let c = &theme.colors;
    const PAD: f32 = 12.0;
    const GAP: f32 = 12.0;
    const LINE: f32 = 16.0;
    let inner = CARD_W - PAD * 2.0;
    let profile = crate::ai::profile::of(&card.model.id);

    // Measure first, so the card can sit centred on its row.
    let description = profile.map(|p| ctx.fonts(|f| f.layout(p.description.to_string(), theme::body(12.0), c.text_tertiary, inner)));
    let note = (!card.has_key).then(|| ctx.fonts(|f| f.layout(format!("Not connected. Choose it to connect {}.", card.provider_name), theme::body(12.0), c.text_tertiary, inner)));
    let price = price_text(card.model, card.free, card.subscription);
    let reasoning = card.model.supports_reasoning;
    let mut facts = 0;
    if profile.is_some() {
        facts += 2;
    }
    if card.model.context_window > 0 {
        facts += 1;
    }
    let mut h = PAD + 18.0;
    if profile.is_some() {
        h += 2.0 + LINE;
    }
    if let Some(d) = &description {
        h += 2.0 + d.size().y;
    }
    if facts > 0 {
        h += GAP + facts as f32 * LINE + (facts - 1) as f32 * 8.0;
    }
    if price.is_some() {
        h += GAP + LINE;
    }
    if let Some(n) = &note {
        h += GAP + n.size().y;
    }
    if reasoning {
        h += GAP + GAP + LINE;
        if !card.levels.is_empty() {
            h += 6.0 + 20.0;
        }
    }
    h += GAP + 30.0 + 4.0;

    let screen = ctx.screen_rect();
    let x = if picker.right() + 8.0 + CARD_W <= screen.right() - 12.0 { picker.right() + 8.0 } else { picker.left() - 8.0 - CARD_W };
    let y = (row.center().y - h / 2.0).clamp(screen.top() + 12.0, (screen.bottom() - 12.0 - h).max(screen.top() + 12.0));
    let rect = Rect::from_min_size(egui::pos2(x, y), Vec2::new(CARD_W, h));
    let now = ctx.input(|i| i.time);
    let mut action = None;

    egui::Area::new(egui::Id::new("palm-model-card"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.set_opacity(appear);
            let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            let painter = ui.painter();
            painter.add(egui::epaint::Shadow { offset: [0, 14], blur: 32, spread: 0, color: Color32::from_black_alpha(110) }.as_shape(rect, CornerRadius::same(12)));
            painter.rect(rect, CornerRadius::same(12), c.elevated, Stroke::new(1.0_f32, c.border_strong), egui::StrokeKind::Inside);
            let left = rect.left() + PAD;
            let right = rect.right() - PAD;
            let mut y = rect.top() + PAD;

            // Name.
            card.icon.paint(painter, Rect::from_center_size(egui::pos2(left + 7.0, y + 9.0), Vec2::splat(14.0)), c.text, 1.5);
            let name = components::elided(ui, &card.name, theme::medium(13.0), c.text, inner - 20.0);
            painter.galley(egui::pos2(left + 20.0, y + 9.0 - name.size().y / 2.0), name, c.text);
            y += 18.0;
            if let Some(p) = profile {
                y += 2.0;
                painter.text(egui::pos2(left, y + LINE / 2.0), egui::Align2::LEFT_CENTER, p.class, theme::body(12.0), c.text_tertiary);
                y += LINE;
            }
            if let Some(d) = description {
                y += 2.0;
                let dh = d.size().y;
                painter.galley(egui::pos2(left, y), d, c.text_tertiary);
                y += dh;
            }

            // Intelligence, speed, context.
            if facts > 0 {
                y += GAP;
                let mut first = true;
                let mut fact = |y: &mut f32| {
                    if !first {
                        *y += 8.0;
                    }
                    first = false;
                    let cy = *y + LINE / 2.0;
                    *y += LINE;
                    cy
                };
                if let Some(p) = profile {
                    for (i, (label, value)) in [("Intelligence", p.intelligence), ("Speed", p.speed)].into_iter().enumerate() {
                        let cy = fact(&mut y);
                        painter.text(egui::pos2(left, cy), egui::Align2::LEFT_CENTER, label, theme::body(12.0), c.text_secondary);
                        meter(painter, theme, egui::pos2(right, cy), value, now - card.since - i as f64 * 0.03);
                    }
                }
                if card.model.context_window > 0 {
                    let cy = fact(&mut y);
                    painter.text(egui::pos2(left, cy), egui::Align2::LEFT_CENTER, "Context length", theme::body(12.0), c.text_secondary);
                    painter.text(egui::pos2(right, cy), egui::Align2::RIGHT_CENTER, human_tokens(card.model.context_window), theme::body(12.0), c.text);
                }
            }
            if let Some(p) = &price {
                y += GAP;
                painter.text(egui::pos2(left, y + LINE / 2.0), egui::Align2::LEFT_CENTER, p, theme::body(12.0), c.text_tertiary);
                y += LINE;
            }
            if let Some(n) = note {
                y += GAP;
                let nh = n.size().y;
                painter.galley(egui::pos2(left, y), n, c.text_tertiary);
                y += nh;
            }

            // Reasoning.
            if reasoning {
                y += GAP;
                painter.hline(rect.left()..=rect.right(), y.round() + 0.5, Stroke::new(1.0_f32, c.hairline));
                y += GAP;
                let cy = y + LINE / 2.0;
                painter.text(egui::pos2(left, cy), egui::Align2::LEFT_CENTER, "Reasoning", theme::body(12.0), c.text_secondary);
                let value = if card.levels.is_empty() {
                    "Automatic"
                } else if card.level == Reasoning::Off {
                    "Off"
                } else {
                    card.level.nearest(&card.levels).label()
                };
                if card.levels.len() > 1 {
                    let label_w = ui.fonts(|f| f.layout_no_wrap("Reasoning".into(), theme::body(12.0), c.text).size().x);
                    keycap(painter, theme, egui::pos2(left + label_w + 6.0, cy), "R");
                }
                painter.text(egui::pos2(right, cy), egui::Align2::RIGHT_CENTER, value, theme::body(12.0), c.text);
                y += LINE;
                if !card.levels.is_empty() {
                    y += 6.0;
                    let track = Rect::from_min_size(egui::pos2(left, y), Vec2::new(inner, 20.0));
                    if let Some(level) = slider(ui, theme, track, &card.levels, card.level) {
                        action = Some(CardAction::Reasoning(level));
                    }
                    y += 20.0;
                }
            }

            // Favorite.
            y += GAP;
            let button = Rect::from_min_max(egui::pos2(rect.left() + 4.0, y), egui::pos2(rect.right() - 4.0, y + 30.0));
            let resp = ui.interact(button, egui::Id::new("palm-model-card-favorite"), Sense::click());
            let t = components::hover_t(ui, theme, &resp);
            let fill = blend(theme.alpha(c.text, if theme.dark { 16 } else { 10 }), theme.alpha(c.text, if theme.dark { 26 } else { 18 }), t);
            let painter = ui.painter();
            painter.rect(button, CornerRadius::same(8), fill, Stroke::new(1.0_f32, theme.alpha(c.text, if theme.dark { 20 } else { 26 })), egui::StrokeKind::Inside);
            let label = painter.layout_no_wrap("Favorite".into(), theme::medium(13.0), c.text);
            let total = 14.0 + 6.0 + label.size().x;
            let sx = button.center().x - total / 2.0;
            Icon::Star.paint(painter, Rect::from_center_size(egui::pos2(sx + 7.0, button.center().y), Vec2::splat(14.0)), if card.favorite { STAR } else { c.text_tertiary }, 1.2);
            painter.galley(egui::pos2(sx + 20.0, button.center().y - label.size().y / 2.0), label, c.text);
            if components::pointer(resp, theme).clicked() {
                action = Some(CardAction::Favorite);
            }
        });
    if now - card.since < 0.5 {
        ctx.request_repaint();
    }
    (rect, action)
}

/// A rating out of five as ten pixels, filled left to right; `right` is the
/// meter's right edge. `age` is how long it has shown, for the fill-in.
fn meter(painter: &egui::Painter, theme: &crate::theme::Theme, right: egui::Pos2, value: u8, age: f64) {
    let c = &theme.colors;
    const PX: f32 = 6.0;
    const GAP: f32 = 1.5;
    let filled = value as usize * 2;
    let width = 10.0 * PX + 9.0 * GAP;
    let empty = theme.alpha(c.text, if theme.dark { 26 } else { 20 });
    for i in 0..10 {
        let x = right.x - width + i as f32 * (PX + GAP);
        let r = Rect::from_min_size(egui::pos2(x, right.y - PX / 2.0), Vec2::splat(PX));
        painter.rect_filled(r, CornerRadius::same(1), empty);
        if i < filled {
            // Each pixel lights 30 ms after the one before, over 100 ms.
            let t = if theme.motion == 0.0 { 1.0 } else { ((age - i as f64 * 0.03) / 0.1).clamp(0.0, 1.0) as f32 };
            if t > 0.0 {
                painter.rect_filled(r, CornerRadius::same(1), theme.alpha(c.text, (255.0 * t) as u8));
            }
        }
    }
}

/// The stepped reasoning slider: one stop per level, ticks at the stops, the
/// filled part tracking the thumb, red with twinkling pixels at the top
/// level. Click or drag to choose; returns a newly chosen level.
fn slider(ui: &mut egui::Ui, theme: &crate::theme::Theme, rect: Rect, levels: &[Reasoning], level: Reasoning) -> Option<Reasoning> {
    let c = &theme.colors;
    let n = levels.len();
    let enabled = n > 1;
    let index = levels.iter().position(|l| *l == level.nearest(levels)).unwrap_or(0);
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 16.0));
    let stop_x = |i: usize| if n > 1 { track.left() + 8.0 + (track.width() - 16.0) * i as f32 / (n - 1) as f32 } else { track.left() + 8.0 };
    let resp = ui.interact(rect, egui::Id::new("palm-model-card-reasoning"), if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let mut chosen = None;
    if enabled && (resp.clicked() || resp.dragged()) {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track.left() - 8.0) / (track.width() - 16.0)).clamp(0.0, 1.0);
            let i = (t * (n - 1) as f32).round() as usize;
            if i != index {
                chosen = Some(levels[i]);
            }
        }
    }
    if enabled {
        components::pointer(resp, theme);
    }
    let shown = chosen.map(|l| levels.iter().position(|x| *x == l).unwrap_or(index)).unwrap_or(index);
    let top = enabled && shown == n - 1;
    let thumb_x = ui.ctx().animate_value_with_time(egui::Id::new("palm-model-card-thumb"), stop_x(shown), theme.anim(0.2));
    let red = ui.ctx().animate_bool_with_time(egui::Id::new("palm-model-card-top"), top, theme.anim(0.2));

    let painter = ui.painter();
    let fade = |col: Color32| if enabled { col } else { theme.alpha(col, 128) };
    let control = theme.alpha(c.text, if theme.dark { 20 } else { 16 });
    let tick = theme.alpha(c.text, if theme.dark { 46 } else { 40 });
    let filled = theme.alpha(c.text, if theme.dark { 52 } else { 46 });
    painter.rect_filled(track, CornerRadius::same(4), fade(control));
    if n > 1 {
        for i in 0..n {
            let x = stop_x(i);
            painter.vline(x, (track.center().y - 4.0)..=(track.center().y + 4.0), Stroke::new(1.0_f32, fade(tick)));
        }
    }
    let fill = Rect::from_min_max(track.min, egui::pos2(thumb_x + 8.0, track.bottom()));
    painter.rect_filled(fill, CornerRadius::same(4), fade(blend(filled, STAR, red)));
    if red > 0.0 {
        // 3 px pixels on a 4 px grid across the fill, each twinkling on its
        // own slow cycle.
        let pixels = painter.with_clip_rect(fill.shrink(1.0).intersect(painter.clip_rect()));
        let now = ui.input(|i| i.time) as f32;
        let cols = (fill.width() / 4.0).ceil() as usize;
        let rows = ((track.height() + 1.0) / 4.0).floor().max(1.0) as usize;
        let top_y = track.top() + (track.height() - (rows as f32 * 4.0 - 1.0)) / 2.0;
        for col in 0..cols {
            for row in 0..rows {
                let k = (col * rows + row) as u32;
                let period = 2.4 + hash(k, 7) * 2.4;
                let phase = (now / period + hash(k, 13)).fract();
                let pulse = if phase < 0.4 && theme.motion > 0.0 { (0.5 - 0.5 * (std::f32::consts::TAU * phase / 0.4).cos()) * (0.7 + hash(k, 29) * 0.3) } else { 0.0 };
                let a = (0.24 + 0.76 * pulse) * red;
                let p = Rect::from_min_size(egui::pos2(track.left() + 0.5 + col as f32 * 4.0, top_y + row as f32 * 4.0), Vec2::splat(3.0));
                pixels.rect_filled(p, CornerRadius::same(1), theme.alpha(SPARKLE, (255.0 * a) as u8));
            }
        }
        ui.ctx().request_repaint();
    }
    let thumb = Rect::from_center_size(egui::pos2(thumb_x, track.center().y), Vec2::splat(16.0));
    painter.rect(thumb, CornerRadius::same(4), fade(Color32::WHITE), Stroke::new(0.5_f32, Color32::from_black_alpha(if theme.dark { 60 } else { 40 })), egui::StrokeKind::Outside);
    chosen
}

/// `a` towards `b`; both may be translucent (premultiplied), unlike `Theme::mix`.
fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    (egui::Rgba::from(a) * (1.0 - t) + egui::Rgba::from(b) * t).into()
}

/// A stable pseudo-random value in 0…1 for a pixel and a salt.
fn hash(k: u32, salt: u32) -> f32 {
    let mut n = (k.wrapping_add(1)).wrapping_mul(374_761_393).wrapping_add(salt.wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) as f64 / u32::MAX as f64) as f32
}

// ---- context row ------------------------------------------------------------

/// Height of the project / branch / machine row beside the composer.
pub const CONTEXT_ROW_H: f32 = 26.0;

/// The agent mode as a tinted chip in the composer, shown when it is not
/// the default Agent mode.
fn mode_chip(ui: &mut egui::Ui, theme: &crate::theme::Theme, mode: AgentMode) -> egui::Response {
    let color = components::mode_color(theme, mode);
    let galley = ui.painter().layout_no_wrap(mode.label().to_string(), theme::medium(12.0), color);
    let (rect, response) = ui.allocate_exact_size(Vec2::new((galley.size().x + 36.0).ceil(), 26.0), Sense::click());
    let t = components::hover_t(ui, theme, &response);
    let fill = theme.alpha(color, if theme.dark { (30.0 + 18.0 * t) as u8 } else { (24.0 + 14.0 * t) as u8 });
    ui.painter().rect(rect, CornerRadius::same(13), fill, Stroke::new(1.0_f32, theme.alpha(color, 70)), egui::StrokeKind::Inside);
    components::mode_icon(mode).paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(13.0)), color, 1.6);
    ui.painter().galley(egui::pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0), galley, color);
    components::pointer(response, theme)
}

/// Where the agent works, as in Cursor: the project (a menu of recent
/// projects), its git branch, and the machine. Above the composer on Home,
/// under it in a thread.
pub fn context_row(app: &mut PalmApp, ui: &mut egui::Ui, rect: Rect, kind: ComposerKind) {
    let theme = app.theme.clone();
    let c = &theme.colors;
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    row.spacing_mut().item_spacing.x = 2.0;
    let menu_id = egui::Id::new(("palm-project-menu", kind == ComposerKind::Home));
    let open = row.memory(|m| m.is_popup_open(menu_id));
    let (icon, label, tip) = match &app.workspace {
        // Just the folder name: full paths (and long names) crowd the row.
        Some(ws) => (Icon::FolderGit, ws.name.clone(), format!("Project: {}", ws.root.display())),
        None => (Icon::FolderOpen, "Choose a project".to_string(), "The agent works inside a project folder".to_string()),
    };
    let max_label = (rect.width() * 0.3).clamp(80.0, 180.0);
    let chip = components::menu_chip(&mut row, &theme, Some(icon), &label, open, max_label).on_hover_text(tip);
    if chip.clicked() {
        row.memory_mut(|m| m.toggle_popup(menu_id));
    }
    enum Pick {
        Open(std::path::PathBuf),
        Browse,
        Clone,
        Close,
    }
    let mut pick = None;
    let current = app.workspace.as_ref().map(|w| w.root.clone());
    let recents = app.store.settings.recent_workspaces.clone();
    let above = if kind == ComposerKind::Thread { egui::AboveOrBelow::Above } else { egui::AboveOrBelow::Below };
    egui::popup::popup_above_or_below_widget(&row, menu_id, &chip, above, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(260.0);
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        if !recents.is_empty() {
            components::menu_heading(ui, &theme, "Recent projects");
            for path in recents.iter().take(8) {
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
                let item = components::menu_item(ui, &theme, Some(Icon::Folder), &name, None, current.as_ref() == Some(path));
                if item.on_hover_text(path.display().to_string()).clicked() {
                    pick = Some(Pick::Open(path.clone()));
                }
            }
            components::divider(ui, &theme);
        }
        if components::menu_item(ui, &theme, Some(Icon::FolderOpen), "Open project…", Some("⌘O"), false).clicked() {
            pick = Some(Pick::Browse);
        }
        if components::menu_item(ui, &theme, Some(Icon::GitPull), "Clone repository…", None, false).clicked() {
            pick = Some(Pick::Clone);
        }
        if current.is_some() && components::menu_item(ui, &theme, Some(Icon::Close), "Close project", None, false).clicked() {
            pick = Some(Pick::Close);
        }
    });

    if let Some(branch) = app.workspace.as_ref().and_then(|w| w.branch.clone()) {
        let changes = app.workspace.as_ref().map(|w| w.status.changes.len()).unwrap_or(0);
        let resp = quiet_label(&mut row, &theme, Icon::GitBranch, &branch, 140.0, true);
        let tip = if changes > 0 { format!("Branch {branch} · {changes} changed. Click to review.") } else { format!("Branch {branch}. Click for changes.") };
        if resp.on_hover_text(tip).clicked() {
            app.open_panel(crate::ui::side_panel::PanelTab::Changes);
        }
        if changes > 0 {
            let (r, _) = row.allocate_exact_size(Vec2::new(components::badge_width(row.painter(), &theme, &changes.to_string(), 9.5) + 2.0, 20.0), Sense::hover());
            components::paint_badge(row.painter(), &theme, r.left(), r.center().y, &changes.to_string(), c.sunset, 9.5);
        }
    }
    quiet_label(&mut row, &theme, Icon::Monitor, "This Mac", 100.0, false).on_hover_text("Palm runs the agent on this Mac");

    match pick {
        Some(Pick::Open(path)) if current.as_ref() == Some(&path) => {}
        Some(Pick::Open(path)) => {
            if path.is_dir() {
                app.open_workspace_path(path, true);
            } else {
                app.store.settings.recent_workspaces.retain(|p| p != &path);
                app.store.dirty = true;
                app.show_toast(ToastKind::Error, "That folder no longer exists".into(), Some(path.display().to_string()));
            }
        }
        Some(Pick::Browse) => app.pick_workspace(),
        Some(Pick::Clone) => {
            app.pending_dialog = Some(crate::app::Dialog::CloneRepository {
                url: String::new(),
                target: std::env::var("HOME").unwrap_or_else(|_| "~".into()),
            })
        }
        Some(Pick::Close) => app.close_workspace(),
        None => {}
    }
}

/// An icon and a short label in grey. Clickable ones fill on hover.
fn quiet_label(ui: &mut egui::Ui, theme: &crate::theme::Theme, icon: Icon, label: &str, max: f32, clickable: bool) -> egui::Response {
    let c = &theme.colors;
    let galley = components::elided(ui, label, theme::display(12.0), c.text_tertiary, max);
    let (rect, response) = ui.allocate_exact_size(Vec2::new((galley.size().x + 34.0).ceil(), 24.0), if clickable { Sense::click() } else { Sense::hover() });
    let t = if clickable { components::hover_t(ui, theme, &response) } else { 0.0 };
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    let fg = theme.mix(c.text_tertiary, c.text_secondary, t);
    icon.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(13.0)), fg, 1.5);
    let galley = components::elided(ui, label, theme::display(12.0), fg, max);
    ui.painter().galley(egui::pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0), galley, fg);
    if clickable {
        components::pointer(response, theme)
    } else {
        response
    }
}
