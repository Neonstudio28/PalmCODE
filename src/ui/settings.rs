//! Settings. A Hoplite / Codex-style page inside the content card: a grouped
//! navigation column on the left (with search) and grouped forms on the
//! right. Credentials stay in the Keychain and never touch the settings file.

mod ai_pages;

use eframe::egui;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::ai::keys;
use crate::ai::permissions::{AgentMode, PermissionLevel, tools_for_mode};
use crate::ai::types::Reasoning;
use crate::app::PalmApp;
use crate::settings::{AgentProfile, AppIconChoice, AppearanceSettings, Density, Personality, TextureChoice, WallpaperChoice};
use crate::theme::{self, Appearance, FontChoice, MotionPref, Theme, ThemePreset};
use crate::ui::components::{self, ButtonKind, ButtonSpec, elided, hover_t, pointer};
use crate::ui::icon::Icon;
use crate::ui::accounts::{self, Account};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Appearance,
    General,
    Personalization,
    Shortcuts,
    AI,
    Voice,
    Providers,
    LocalAgents,
    Agents,
    Extensions,
    Usage,
    Editor,
    Terminal,
    Browser,
    Git,
    Privacy,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 16] = [
        SettingsTab::Appearance,
        SettingsTab::General,
        SettingsTab::Personalization,
        SettingsTab::Shortcuts,
        SettingsTab::AI,
        SettingsTab::Voice,
        SettingsTab::Providers,
        SettingsTab::LocalAgents,
        SettingsTab::Agents,
        SettingsTab::Extensions,
        SettingsTab::Usage,
        SettingsTab::Editor,
        SettingsTab::Terminal,
        SettingsTab::Browser,
        SettingsTab::Git,
        SettingsTab::Privacy,
    ];

    /// Navigation groups, in order.
    const GROUPS: [(&'static str, &'static [SettingsTab]); 3] = [
        ("Palm", &[SettingsTab::Appearance, SettingsTab::General, SettingsTab::Personalization, SettingsTab::Shortcuts]),
        ("Intelligence", &[SettingsTab::AI, SettingsTab::Providers, SettingsTab::LocalAgents, SettingsTab::Extensions, SettingsTab::Agents, SettingsTab::Usage, SettingsTab::Voice]),
        ("Workspace", &[SettingsTab::Editor, SettingsTab::Terminal, SettingsTab::Browser, SettingsTab::Git, SettingsTab::Privacy]),
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Appearance",
            SettingsTab::General => "General",
            SettingsTab::Personalization => "Personalization",
            SettingsTab::Shortcuts => "Keyboard shortcuts",
            SettingsTab::AI => "Models",
            SettingsTab::Voice => "Voice",
            SettingsTab::Providers => "Providers",
            SettingsTab::LocalAgents => "Local agents",
            SettingsTab::Agents => "Agent profiles",
            SettingsTab::Extensions => "MCP servers",
            SettingsTab::Usage => "Usage",
            SettingsTab::Editor => "Code",
            SettingsTab::Terminal => "Terminal",
            SettingsTab::Browser => "Browser",
            SettingsTab::Git => "Git",
            SettingsTab::Privacy => "Data & privacy",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Theme, colours, typography and motion. Changes apply instantly.",
            SettingsTab::General => "How Palm starts, quits and keeps you posted.",
            SettingsTab::Personalization => "How the assistant talks to you, in every thread and agent.",
            SettingsTab::Shortcuts => "Everything Palm does from the keyboard.",
            SettingsTab::AI => "Your accounts, and the model new threads start on.",
            SettingsTab::Voice => "Dictate prompts with Whisper, transcribed on this Mac.",
            SettingsTab::Providers => "Endpoints, models and defaults for each API account. Keys live in the macOS Keychain.",
            SettingsTab::LocalAgents => "Use your Claude, ChatGPT, Grok, GitHub Copilot, Cursor or OpenCode account through its own command-line agent.",
            SettingsTab::Usage => "Tokens, runs and estimated cost, counted on this Mac.",
            SettingsTab::Agents => "Profiles with their own instructions, model and permissions.",
            SettingsTab::Extensions => "Give the agent tools from other services with the Model Context Protocol.",
            SettingsTab::Editor => "Your editor for Open in, and how code reads in Palm.",
            SettingsTab::Terminal => "Your shell, in a real PTY.",
            SettingsTab::Browser => "The built-in WebKit browser.",
            SettingsTab::Git => "Source control behaviour.",
            SettingsTab::Privacy => "What stays on your Mac and what is sent to a provider.",
        }
    }

    /// Extra words the search box matches besides the label.
    fn keywords(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "theme dark light mode colour color accent font typography size scale zoom density motion animation transparency cursor wallpaper texture grain film static dither",
            SettingsTab::General => "startup quit sleep awake notification restore sidebar autosave onboarding",
            SettingsTab::Personalization => "personality tone instructions style custom prompt",
            SettingsTab::Shortcuts => "keyboard keys hotkeys bindings",
            SettingsTab::AI => "model reasoning permission mode context temperature history",
            SettingsTab::Voice => "voice dictation speech microphone transcribe transcription whisper model download on-device local privacy language locale",
            SettingsTab::Providers => "api key keychain openai anthropic google gemini moonshot kimi qwen minimax deepseek openrouter endpoint base url headers models",
            SettingsTab::LocalAgents => "subscription claude code codex chatgpt grok github copilot cursor opencode free sign in login cli",
            SettingsTab::Usage => "tokens cost spend monitor history runs",
            SettingsTab::Agents => "profile instructions tools",
            SettingsTab::Extensions => "mcp server tools oauth linear sentry vercel granola zapier rust-analyzer prettier formatter",
            SettingsTab::Editor => "editor open in cursor vs code zed xcode font line height preview code",
            SettingsTab::Terminal => "shell zsh scrollback pty",
            SettingsTab::Browser => "homepage search cookies webkit",
            SettingsTab::Git => "commit sign fetch push",
            SettingsTab::Privacy => "telemetry crash data index diagnostics",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            SettingsTab::Appearance => Icon::Palette,
            SettingsTab::General => Icon::Settings,
            SettingsTab::Personalization => Icon::UserRound,
            SettingsTab::Shortcuts => Icon::Keyboard,
            SettingsTab::AI => Icon::Brain,
            SettingsTab::Voice => Icon::Mic,
            SettingsTab::Providers => Icon::Key,
            SettingsTab::LocalAgents => Icon::SquareTerminal,
            SettingsTab::Usage => Icon::Zap,
            SettingsTab::Agents => Icon::Bot,
            SettingsTab::Extensions => Icon::Plug,
            SettingsTab::Editor => Icon::Code,
            SettingsTab::Terminal => Icon::SquareTerminal,
            SettingsTab::Browser => Icon::Globe,
            SettingsTab::Git => Icon::GitBranch,
            SettingsTab::Privacy => Icon::ShieldCheck,
        }
    }

    fn matches(self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty() || self.label().to_lowercase().contains(&q) || self.keywords().contains(&q)
    }
}

pub struct SettingsUiState {
    pub selected_provider: Option<String>,
    pub selected_agent: Option<String>,
    pub agent_new: bool,
    pub search: String,
    pub pages: ai_pages::PagesState,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self { selected_provider: None, selected_agent: None, agent_new: false, search: String::new(), pages: ai_pages::PagesState::default() }
    }
}

const NAV_W: f32 = 236.0;

pub fn show(app: &mut PalmApp, ui: &mut egui::Ui, rect: Rect) {
    let theme = app.theme.clone();
    let c = &theme.colors;

    // ---- navigation column ------------------------------------------------------
    let nav_rect = Rect::from_min_size(rect.min, Vec2::new(NAV_W.min(rect.width() * 0.4), rect.height()));
    ui.painter().vline(nav_rect.right() - 0.5, nav_rect.y_range(), Stroke::new(1.0_f32, c.hairline));
    let mut nav = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(nav_rect.shrink2(Vec2::new(12.0, 0.0)))
            .id_salt("palm-settings-nav")
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    nav.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    nav.add_space(18.0);
    let search_w = nav.available_width();
    search_field(&mut nav, &theme, &mut app.settings_ui.search, search_w);
    nav.add_space(12.0);
    let query = app.settings_ui.search.clone();
    egui::ScrollArea::vertical()
        .id_salt("palm-settings-nav-scroll")
        .auto_shrink([false, false])
        .show(&mut nav, |ui| {
            let mut any = false;
            for (group, tabs) in SettingsTab::GROUPS {
                let visible: Vec<SettingsTab> = tabs.iter().copied().filter(|t| t.matches(&query)).collect();
                if visible.is_empty() {
                    continue;
                }
                any = true;
                nav_heading(ui, &theme, group);
                for tab in visible {
                    let row = components::nav_row(ui, &theme, tab.icon(), tab.label(), app.settings_tab == tab, None);
                    if components::activated(ui, &row) {
                        app.settings_tab = tab;
                    }
                }
                ui.add_space(10.0);
            }
            if !any {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("No settings match").font(theme::body(12.0)).color(c.text_tertiary));
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(format!("Palm {}", env!("CARGO_PKG_VERSION")))
                        .font(theme::body(11.0))
                        .color(c.text_tertiary),
                );
            });
        });

    // ---- page ---------------------------------------------------------------------
    let content_rect = Rect::from_min_max(egui::pos2(nav_rect.right(), rect.top()), rect.max);
    let form_w = (content_rect.width() - 96.0).clamp(320.0, 720.0);
    let form_left = content_rect.left() + ((content_rect.width() - form_w) / 2.0).max(32.0);
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content_rect)
            .id_salt("palm-settings-content")
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    content.set_clip_rect(content_rect.intersect(ui.clip_rect()));
    let tab = app.settings_tab;
    egui::ScrollArea::vertical()
        .id_salt(("palm-settings-page", tab.label()))
        .auto_shrink([false, false])
        .show(&mut content, |ui| {
            let inner = Rect::from_min_size(egui::pos2(form_left, ui.cursor().top()), Vec2::new(form_w, 100_000.0));
            let mut form = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .id_salt("palm-settings-form")
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            form.set_width(form_w);
            form.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            form.add_space(44.0);
            page_header(&mut form, &theme, app, tab);
            form.add_space(22.0);
            close_group(&mut form, &theme);
            match tab {
                SettingsTab::Appearance => appearance(app, &mut form),
                SettingsTab::General => general(app, &mut form),
                SettingsTab::Personalization => personalization(app, &mut form),
                SettingsTab::Shortcuts => shortcuts(app, &mut form),
                SettingsTab::Editor => editor(app, &mut form),
                SettingsTab::AI => ai(app, &mut form),
                SettingsTab::Voice => voice(app, &mut form),
                SettingsTab::Providers => ai_pages::providers(app, &mut form),
                SettingsTab::LocalAgents => ai_pages::local_agents(app, &mut form),
                SettingsTab::Usage => ai_pages::usage_page(app, &mut form),
                SettingsTab::Agents => agents(app, &mut form),
                SettingsTab::Terminal => terminal(app, &mut form),
                SettingsTab::Browser => browser(app, &mut form),
                SettingsTab::Git => git(app, &mut form),
                SettingsTab::Extensions => ai_pages::mcp_servers(app, &mut form),
                SettingsTab::Privacy => privacy(app, &mut form),
            }
            close_group(&mut form, &theme);
            form.add_space(48.0);
            let used = form.min_rect();
            ui.allocate_rect(Rect::from_min_max(egui::pos2(content_rect.left(), used.top()), egui::pos2(content_rect.right() - 1.0, used.bottom())), Sense::hover());
        });
}

fn page_header(ui: &mut egui::Ui, theme: &Theme, app: &mut PalmApp, tab: SettingsTab) {
    let c = &theme.colors;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
    let title = ui.painter().layout_no_wrap(tab.label().to_string(), theme::title(30.0), c.text);
    ui.painter().galley(egui::pos2(rect.left(), rect.bottom() - title.size().y), title, c.text);
    let done = Rect::from_min_size(egui::pos2(rect.right() - 64.0, rect.center().y - 14.0), Vec2::new(64.0, 28.0));
    let mut done_ui = ui.new_child(egui::UiBuilder::new().max_rect(done).layout(egui::Layout::right_to_left(egui::Align::Center)));
    if components::button(&mut done_ui, theme, ButtonSpec::new("Done").kind(ButtonKind::Secondary).height(28.0))
        .on_hover_text("Close settings (Esc)")
        .clicked()
    {
        app.close_settings();
    }
    ui.add_space(2.0);
    ui.add(egui::Label::new(egui::RichText::new(tab.subtitle()).font(theme::body(13.0)).color(c.text_tertiary)).wrap());
}

fn nav_heading(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::display(11.5), theme.colors.text_tertiary);
    ui.painter().galley(egui::pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0), g, theme.colors.text_tertiary);
}

/// The rounded search field at the top of the navigation column.
fn search_field(ui: &mut egui::Ui, theme: &Theme, value: &mut String, width: f32) {
    let c = &theme.colors;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    let id = egui::Id::new("palm-settings-search");
    let focused = ui.memory(|m| m.has_focus(id));
    let f = ui.ctx().animate_bool_with_time(id.with("focus"), focused, theme.anim(0.14));
    ui.painter().rect(
        rect,
        CornerRadius::same(theme.radius_small),
        theme.mix(c.input, c.elevated, f * 0.5),
        Stroke::new(1.0_f32, theme.mix(c.border, c.border_strong, f)),
        egui::StrokeKind::Inside,
    );
    Icon::Search.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(14.0)), c.text_tertiary, 1.6);
    let field = Rect::from_min_max(egui::pos2(rect.left() + 30.0, rect.top()), egui::pos2(rect.right() - 8.0, rect.bottom()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .frame(false)
            .hint_text(egui::RichText::new("Search settings").font(theme::body(12.5)).color(c.text_tertiary))
            .font(theme::body(12.5))
            .text_color(c.text)
            .desired_width(field.width())
            .margin(egui::Margin::symmetric(0, 6)),
    );
}

// ---- grouped form pieces ----------------------------------------------------------
//
// Pages call `section`, `row` and `note` in sequence. Consecutive rows are
// drawn inside one rounded group (Codex style): the first row reserves a
// shape slot for the group's background, and the next non-row element (or the
// end of the page) fills it in once the group's height is known.

#[derive(Clone, Copy)]
struct OpenGroup {
    shape: egui::layers::ShapeIdx,
    top: f32,
    rows: usize,
}

fn group_key() -> egui::Id {
    egui::Id::new("palm-settings-open-group")
}

fn close_group(ui: &mut egui::Ui, theme: &Theme) {
    let Some(open) = ui.data_mut(|d| {
        let open = d.get_temp::<OpenGroup>(group_key());
        d.remove::<OpenGroup>(group_key());
        open
    }) else {
        return;
    };
    let c = &theme.colors;
    let bottom = ui.cursor().top();
    let x = ui.max_rect().x_range();
    let rect = Rect::from_min_max(egui::pos2(x.min, open.top), egui::pos2(x.max, bottom));
    let fill = if theme.dark { theme.alpha(Color32::WHITE, 7) } else { Color32::WHITE };
    ui.painter().set(
        open.shape,
        egui::epaint::RectShape::new(rect, CornerRadius::same(12), fill, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside),
    );
    ui.add_space(20.0);
}

fn section(ui: &mut egui::Ui, theme: &Theme, title: &str, subtitle: Option<&str>) {
    close_group(ui, theme);
    ui.label(egui::RichText::new(title).font(theme::display(14.5)).color(theme.colors.text));
    if let Some(sub) = subtitle {
        ui.add(egui::Label::new(egui::RichText::new(sub).font(theme::body(12.0)).color(theme.colors.text_tertiary)).wrap());
    }
    ui.add_space(4.0);
}

/// A label (with optional detail) on the left and a control on the right.
fn row(ui: &mut egui::Ui, theme: &Theme, label: &str, detail: Option<&str>, control: impl FnOnce(&mut egui::Ui)) {
    let c = &theme.colors;
    let saved = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut state = open_group(ui, theme);
    let width = ui.available_width();
    let left = ui.max_rect().left();
    let top = ui.cursor().top();

    // Measure the text first so the row height is known before the control is laid out.
    let label_w = (width * 0.5).max(170.0).min(width - 60.0);
    let title = ui.painter().layout(label.to_string(), theme::display(13.0), c.text, label_w);
    let detail = detail.map(|d| ui.painter().layout(d.to_string(), theme::body(11.5), c.text_tertiary, label_w));
    let text_h = title.size().y + detail.as_ref().map(|g| 2.0 + g.size().y).unwrap_or(0.0);
    let min_h = if detail.is_some() { 58.0 } else { 46.0 };
    let height = (text_h + 24.0).max(min_h);

    // Control column: right-aligned and vertically centred in the row.
    let ctrl_rect = Rect::from_min_max(
        egui::pos2(left + 16.0 + label_w + 12.0, top),
        egui::pos2(left + width - 16.0, top + height),
    );
    let mut ctrl = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(ctrl_rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    ctrl.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
    control(&mut ctrl);
    // A centred layout always fills the row, so only grow when the control overflows it.
    let used = ctrl.min_rect().height();
    let height = if used > height + 0.5 { used + 12.0 } else { height };

    let y = top + (height - text_h) / 2.0;
    let title_h = title.size().y;
    ui.painter().galley(egui::pos2(left + 16.0, y), title, c.text);
    if let Some(detail) = detail {
        ui.painter().galley(egui::pos2(left + 16.0, y + title_h + 2.0), detail, c.text_tertiary);
    }
    ui.advance_cursor_after_rect(Rect::from_min_size(egui::pos2(left, top), Vec2::new(width, height)));
    state.rows += 1;
    ui.data_mut(|d| d.insert_temp(group_key(), state));
    ui.spacing_mut().item_spacing = saved;
}

/// Opens a group (reserving its background) or continues the open one,
/// drawing the hairline between rows.
fn open_group(ui: &mut egui::Ui, theme: &Theme) -> OpenGroup {
    let state = ui
        .data(|d| d.get_temp::<OpenGroup>(group_key()))
        .unwrap_or_else(|| OpenGroup { shape: ui.painter().add(egui::Shape::Noop), top: ui.cursor().top(), rows: 0 });
    if state.rows > 0 {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
        ui.painter().hline((rect.left() + 16.0)..=(rect.right() - 16.0), rect.center().y, Stroke::new(1.0_f32, theme.colors.hairline));
    }
    state
}

/// A full-width row inside the current group for free-form content.
fn group_custom(ui: &mut egui::Ui, theme: &Theme, add: impl FnOnce(&mut egui::Ui)) {
    let saved = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut state = open_group(ui, theme);
    let width = ui.available_width();
    let top = ui.cursor().top();
    let left = ui.max_rect().left();
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(egui::pos2(left + 16.0, top + 14.0), Vec2::new(width - 32.0, 10_000.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    inner.spacing_mut().item_spacing = saved;
    add(&mut inner);
    let used = inner.min_rect().height() + 28.0;
    ui.advance_cursor_after_rect(Rect::from_min_size(egui::pos2(left, top), Vec2::new(width, used)));
    state.rows += 1;
    ui.data_mut(|d| d.insert_temp(group_key(), state));
    ui.spacing_mut().item_spacing = saved;
}

/// A standalone card (closes any open group first).
fn group_frame(ui: &mut egui::Ui, theme: &Theme, add: impl FnOnce(&mut egui::Ui)) {
    close_group(ui, theme);
    let fill = if theme.dark { theme.alpha(Color32::WHITE, 7) } else { Color32::WHITE };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, theme.colors.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(12.0);
}

fn segmented<T: Copy + PartialEq>(ui: &mut egui::Ui, theme: &Theme, value: &mut T, options: &[(T, &str)]) {
    components::segmented(ui, theme, value, options);
}

fn text_setting(ui: &mut egui::Ui, theme: &Theme, value: &mut String, hint: &str, width: f32, password: bool) {
    components::text_field(ui, theme, value, hint, width, true, password);
}

fn note(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    close_group(ui, theme);
    ui.add_space(-12.0);
    ui.add(egui::Label::new(egui::RichText::new(text).font(theme::body(11.5)).color(theme.colors.text_tertiary)).wrap());
    ui.add_space(14.0);
}

/// Mark the settings file dirty when `changed` (tiny helper for toggles).
fn toggle_setting(ui: &mut egui::Ui, theme: &Theme, value: &mut bool) -> bool {
    components::toggle(ui, theme, value).clicked()
}

// ---- pages ----------------------------------------------------------------

fn appearance(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let c = theme.colors.clone();
    let before = app.store.settings.appearance.clone();

    section(ui, &theme, "Theme", Some("Pick a colour family; it adapts to light and dark."));
    row(ui, &theme, "Mode", Some("Follow macOS, or keep Palm light or dark."), |ui| {
        segmented(
            ui,
            &theme,
            &mut app.store.settings.appearance.mode,
            &[(Appearance::System, "System"), (Appearance::Light, "Light"), (Appearance::Dark, "Dark")],
        );
    });
    group_custom(ui, &theme, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(14.0, 14.0);
            for preset in ThemePreset::ALL {
                let (bg, accent) = preset.preview(theme.dark);
                let selected = app.store.settings.appearance.preset == preset;
                if components::theme_tile(ui, &theme, preset.label(), bg, accent, theme.dark, selected).clicked() {
                    let a = &mut app.store.settings.appearance;
                    a.preset = preset;
                    a.accent_hex.clear();
                    a.background_hex.clear();
                    a.foreground_hex.clear();
                }
            }
        });
    });

    section(ui, &theme, "Colours", Some("Override the preset. Leave a colour on Auto to follow the theme."));
    color_row(ui, &theme, "Accent", "Buttons, selection and focus.", c.accent, &mut app.store.settings.appearance.accent_hex);
    color_row(ui, &theme, "Background", "The window chrome and panels.", c.bg, &mut app.store.settings.appearance.background_hex);
    color_row(ui, &theme, "Foreground", "Primary text.", c.text, &mut app.store.settings.appearance.foreground_hex);

    section(ui, &theme, "Typography", Some("Palm ships Redaction 35, Funnel Display and Open Sans."));
    font_row(ui, &theme, "Titles", "Page and dialog headings.", "palm-font-title", &mut app.store.settings.appearance.title_font);
    font_row(ui, &theme, "Display", "Navigation, buttons and labels.", "palm-font-display", &mut app.store.settings.appearance.display_font);
    font_row(ui, &theme, "Body", "Paragraphs, messages and hints.", "palm-font-body", &mut app.store.settings.appearance.body_font);
    row(ui, &theme, "Interface text size", None, |ui| {
        components::slider(ui, &theme, &mut app.store.settings.appearance.ui_font_size, 11.0..=16.0, 0.5, 1, " pt");
    });
    row(ui, &theme, "Code font size", Some("Editor and terminal."), |ui| {
        let mut size = app.store.settings.editor.font_size;
        if components::slider(ui, &theme, &mut size, 10.0..=22.0, 0.5, 1, " pt").changed() {
            app.store.settings.editor.font_size = size;
            app.store.dirty = true;
        }
    });
    group_custom(ui, &theme, |ui| {
        ui.label(egui::RichText::new("The elegant way to code").font(theme::title(26.0)).color(c.text));
        ui.label(egui::RichText::new("Describe the task, review the diff, ship it.").font(theme::display(14.0)).color(c.text_secondary));
        ui.label(
            egui::RichText::new("Palm keeps your keys in the Keychain and your code on your Mac.")
                .font(theme::body(12.5))
                .color(c.text_tertiary),
        );
    });

    section(ui, &theme, "Interface", None);
    row(ui, &theme, "Interface scale", Some("Also ⌘+ and ⌘−."), |ui| {
        let mut pct = app.store.settings.appearance.ui_scale * 100.0;
        if components::slider(ui, &theme, &mut pct, 70.0..=160.0, 5.0, 0, "%").changed() {
            app.store.settings.appearance.ui_scale = (pct / 100.0).clamp(0.7, 1.6);
        }
    });
    row(ui, &theme, "Density", Some("Compact fits more rows on screen."), |ui| {
        segmented(
            ui,
            &theme,
            &mut app.store.settings.appearance.density,
            &[(Density::Comfortable, "Comfortable"), (Density::Compact, "Compact")],
        );
    });
    row(ui, &theme, "Reduce motion", Some("System follows the macOS accessibility setting."), |ui| {
        segmented(
            ui,
            &theme,
            &mut app.store.settings.appearance.motion,
            &[(MotionPref::System, MotionPref::System.label()), (MotionPref::Reduce, MotionPref::Reduce.label()), (MotionPref::Full, MotionPref::Full.label())],
        );
    });
    row(ui, &theme, "Launch animation", Some("Open on the light sweeping in. Off when motion is reduced."), |ui| {
        toggle_setting(ui, &theme, &mut app.store.settings.appearance.launch_animation);
    });
    row(ui, &theme, "Reduce transparency", Some("Solid menus, dialogs and toasts."), |ui| {
        toggle_setting(ui, &theme, &mut app.store.settings.appearance.reduce_transparency);
    });
    row(ui, &theme, "Pointer cursors", Some("Show a hand over buttons and links."), |ui| {
        toggle_setting(ui, &theme, &mut app.store.settings.appearance.pointer_cursors);
    });

    section(ui, &theme, "Home", None);
    row(ui, &theme, "Wallpaper", Some("Shuffle picks a new scene each launch."), |ui| {
        let opts: Vec<(WallpaperChoice, &str)> = WallpaperChoice::ALL.iter().map(|w| (*w, w.label())).collect();
        segmented(ui, &theme, &mut app.store.settings.appearance.wallpaper, &opts);
    });
    row(ui, &theme, "Texture", Some("Laid over your background."), |ui| {
        let opts: Vec<(TextureChoice, &str)> = TextureChoice::ALL.iter().map(|t| (*t, t.label())).collect();
        segmented(ui, &theme, &mut app.store.settings.appearance.texture, &opts);
    });
    row(ui, &theme, "App icon", Some("Clear is a see-through glass version, like macOS's Clear icons."), |ui| {
        let opts: Vec<(AppIconChoice, &str)> = AppIconChoice::ALL.iter().map(|t| (*t, t.label())).collect();
        segmented(ui, &theme, &mut app.store.settings.appearance.app_icon, &opts);
    });

    close_group(ui, &theme);
    if components::button(ui, &theme, ButtonSpec::new("Reset appearance").icon(Icon::RotateCcw).kind(ButtonKind::Ghost)).clicked() {
        app.store.settings.appearance = AppearanceSettings::default();
    }

    if app.store.settings.appearance != before {
        if app.store.settings.appearance.wallpaper != before.wallpaper || app.store.settings.appearance.mode != before.mode {
            app.wallpaper = None;
        }
        app.store.dirty = true;
    }
}

/// A colour override row: swatch picker, hex field and an Auto reset.
fn color_row(ui: &mut egui::Ui, theme: &Theme, label: &str, detail: &str, current: Color32, hex: &mut String) {
    row(ui, theme, label, Some(detail), |ui| {
        let custom = !hex.trim().is_empty();
        if custom {
            if components::button(ui, theme, ButtonSpec::new("Auto").kind(ButtonKind::Ghost).height(26.0)).on_hover_text("Use the theme's colour").clicked() {
                hex.clear();
            }
        }
        let mut field = if custom { hex.clone() } else { String::new() };
        let resp = components::text_field(ui, theme, &mut field, &theme::to_hex(current), 96.0, true, false);
        if resp.changed() {
            *hex = field.trim().to_string();
        }
        let mut rgb = [current.r(), current.g(), current.b()];
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
            *hex = theme::to_hex(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        }
    });
}

fn font_row(ui: &mut egui::Ui, theme: &Theme, label: &str, detail: &str, salt: &str, value: &mut FontChoice) {
    row(ui, theme, label, Some(detail), |ui| {
        let opts: Vec<(FontChoice, &str)> = FontChoice::ALL.iter().map(|f| (*f, f.label())).collect();
        components::select(ui, theme, salt, value, &opts, 200.0);
    });
}

fn general(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let before = app.store.settings.general.clone();
    section(ui, &theme, "Startup and quitting", None);
    row(ui, &theme, "Reopen last project", Some("Restore your previous workspace on launch."), |ui| {
        toggle_setting(ui, &theme, &mut app.store.settings.general.restore_workspace);
    });
    row(ui, &theme, "Confirm before quitting", Some("Ask first while an agent is working or files are unsaved."), |ui| {
        toggle_setting(ui, &theme, &mut app.store.settings.general.confirm_before_quit);
    });

    section(ui, &theme, "While agents work", None);
    row(ui, &theme, "Keep the Mac awake", Some("Prevent idle sleep until the agent finishes."), |ui| {
        toggle_setting(ui, &theme, &mut app.store.settings.general.prevent_sleep);
    });
    row(ui, &theme, "Notify when done", Some("A macOS notification when Palm is in the background."), |ui| {
        toggle_setting(ui, &theme, &mut app.store.settings.general.notify_when_done);
    });
    if app.store.settings.general != before {
        app.store.dirty = true;
    }

    section(ui, &theme, "Workspace", None);
    row(ui, &theme, "Show sidebar", Some("Also ⌘B."), |ui| {
        let mut visible = !app.sidebar_collapsed;
        if toggle_setting(ui, &theme, &mut visible) {
            app.sidebar_collapsed = !visible;
        }
    });
    row(ui, &theme, "Autosave edited files", Some("Save after a short pause instead of requiring ⌘S."), |ui| {
        if toggle_setting(ui, &theme, &mut app.store.settings.editor.autosave) {
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Confirm destructive actions", Some("Deleting files, force-pushing, discarding changes."), |ui| {
        if toggle_setting(ui, &theme, &mut app.store.settings.git.confirm_forced_actions) {
            app.store.dirty = true;
        }
    });

    section(ui, &theme, "Onboarding", None);
    row(ui, &theme, "Welcome screen", Some("Show the project and provider setup again."), |ui| {
        if components::button(ui, &theme, ButtonSpec::new("Show").height(28.0)).clicked() {
            app.show_onboarding = true;
            app.onboarding = Default::default();
            app.close_settings();
        }
    });
}

fn personalization(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let c = theme.colors.clone();
    let before = app.store.settings.personalization.clone();
    section(ui, &theme, "Personality", Some("Applies to every thread and agent."));
    for personality in Personality::ALL {
        let selected = app.store.settings.personalization.personality == personality;
        group_custom(ui, &theme, |ui| {
            let width = ui.available_width();
            let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
            let t = hover_t(ui, &theme, &response);
            let radio = Rect::from_center_size(egui::pos2(rect.left() + 9.0, rect.center().y), Vec2::splat(18.0));
            ui.painter().circle_stroke(radio.center(), 8.0, Stroke::new(1.5_f32, if selected { c.accent } else { theme.mix(c.border_strong, c.text_tertiary, t) }));
            if selected {
                ui.painter().circle_filled(radio.center(), 4.5, c.accent);
            }
            let x = rect.left() + 30.0;
            let title = ui.painter().layout_no_wrap(personality.label().to_string(), theme::display(13.0), c.text);
            ui.painter().galley(egui::pos2(x, rect.top() + 2.0), title, c.text);
            let desc = elided(ui, personality.description(), theme::body(12.0), c.text_tertiary, width - 40.0);
            ui.painter().galley(egui::pos2(x, rect.top() + 21.0), desc, c.text_tertiary);
            if pointer(response, &theme).clicked() {
                app.store.settings.personalization.personality = personality;
            }
        });
    }

    section(ui, &theme, "Custom instructions", Some("Added to the system prompt of every request. Keep it short and specific."));
    group_custom(ui, &theme, |ui| {
        components::text_area(
            ui,
            &theme,
            &mut app.store.settings.personalization.custom_instructions,
            "e.g. Prefer small, focused commits. Use British spelling. Explain shell commands before running them.",
            6,
            false,
        );
        ui.add_space(6.0);
        let chars = app.store.settings.personalization.custom_instructions.chars().count();
        ui.label(egui::RichText::new(format!("{chars} characters")).font(theme::body(11.0)).color(c.text_tertiary));
    });
    if app.store.settings.personalization != before {
        app.store.dirty = true;
    }
}

fn shortcuts(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let groups: [(&str, &[(&str, &str)]); 4] = [
        (
            "General",
            &[
                ("New thread", "⌘N"),
                ("Search chats, files and actions", "⌘K"),
                ("Open project", "⌘O"),
                ("Settings", "⌘,"),
                ("Go back", "⌘["),
                ("Go forward", "⌘]"),
                ("Toggle sidebar", "⌘B"),
                ("Zoom in / out", "⌘+  ⌘−"),
            ],
        ),
        (
            "Agent",
            &[
                ("Focus the composer", "⌘L"),
                ("Send", "↩"),
                ("New line", "⇧↩"),
                ("Stop the agent", "⌘."),
                ("Dictate", "⇧⌘M"),
                ("Cycle reasoning (model menu open)", "R"),
            ],
        ),
        (
            "Find",
            &[("Go to file", "⌘P"), ("Actions", "⇧⌘P"), ("Go to symbol", "⌘T"), ("Search threads", "⇧⌘K")],
        ),
        (
            "Side panel",
            &[
                ("Show or hide the panel", "⌥⌘B"),
                ("Changes", "⇧⌘G"),
                ("Files", "⇧⌘E"),
                ("Terminal", "⌘J"),
                ("Close a diff, file or the panel", "⌘W"),
                ("Close dialog / settings", "Esc"),
            ],
        ),
    ];
    for (title, items) in groups {
        section(ui, &theme, title, None);
        for (label, keys) in items {
            row(ui, &theme, label, None, |ui| {
                for (i, chord) in keys.split("  ").collect::<Vec<_>>().into_iter().rev().enumerate() {
                    if i > 0 {
                        ui.add_space(6.0);
                    }
                    components::key_shortcut(ui, &theme, chord);
                }
            });
        }
    }
}

fn editor(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    section(ui, &theme, "Open in", None);
    row(ui, &theme, "Editor", Some("Where Open in sends a project or file. Palm itself stays agent-first."), |ui| {
        let installed = crate::native::installed_editors();
        if installed.is_empty() {
            ui.label(egui::RichText::new("No editors found").font(theme::body(12.5)).color(theme.colors.text_tertiary));
            return;
        }
        let saved = app.store.settings.editor.open_in.clone();
        let mut index = installed.iter().position(|e| *e == saved).unwrap_or(0);
        let options: Vec<(usize, &str)> = installed.iter().enumerate().map(|(i, e)| (i, *e)).collect();
        if components::select(ui, &theme, "code-open-in", &mut index, &options, 200.0) {
            app.store.settings.editor.open_in = installed[index].to_string();
            app.store.dirty = true;
        }
    });
    note(ui, &theme, "Palm looks for Cursor, Visual Studio Code, Zed, Windsurf, Antigravity, Sublime Text, Nova and Xcode in Applications.");

    section(ui, &theme, "Code text", Some("File previews, diffs, the terminal and code in replies."));
    row(ui, &theme, "Font size", None, |ui| {
        let mut v = app.store.settings.editor.font_size;
        if components::slider(ui, &theme, &mut v, 10.0..=22.0, 0.5, 1, " pt").changed() {
            app.store.settings.editor.font_size = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Line height", None, |ui| {
        let mut v = app.store.settings.editor.line_height;
        if components::slider(ui, &theme, &mut v, 1.1..=2.1, 0.05, 2, "").changed() {
            app.store.settings.editor.line_height = v;
            app.store.dirty = true;
        }
    });
}

fn ai(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let c = theme.colors.clone();

    // ---- Your accounts -----------------------------------------------------------
    let mut add = false;
    section_with_action(ui, &theme, "Your accounts", Some("Keychain"), |ui| {
        add = accounts::add_account_button(ui, &theme);
    });
    let connected: Vec<(String, Account, String, String)> = app
        .store
        .settings
        .providers
        .iter()
        .map(|p| {
            let mut detail = match (p.agent, keys::masked(&p.id)) {
                (Some(agent), _) => {
                    let status = app.services.agent(agent);
                    match (status.installed(), status.signed_in, status.account) {
                        (false, ..) if app.services.probing => agent.account().to_string(),
                        (false, ..) => format!("{} is not installed", agent.name()),
                        (true, Some(false), _) => "Signed out".to_string(),
                        (true, _, Some(account)) => format!("{} · {account}", agent.account()),
                        (true, _, None) => agent.account().to_string(),
                    }
                }
                (None, Some(masked)) => format!("API key · {masked}"),
                (None, None) if !p.needs_key() => "No key needed".to_string(),
                (None, None) if !app.services.keys_ready => "API key".to_string(),
                (None, None) => "No key stored".to_string(),
            };
            let models = p.models.len();
            detail.push_str(&format!(" · {models} model{}", if models == 1 { "" } else { "s" }));
            if !p.enabled {
                detail.push_str(" · hidden from picker");
            }
            (p.id.clone(), Account::of(p), p.name.clone(), detail)
        })
        .collect();
    let mut row_action: Option<(String, Account, AccountMenu)> = None;
    if connected.is_empty() {
        group_custom(ui, &theme, |ui| {
            ui.add(egui::Label::new(
                egui::RichText::new("No accounts yet. Add a subscription or an API key; new threads run on the first one you connect.")
                    .font(theme::body(12.5))
                    .color(c.text_tertiary),
            ).wrap());
        });
    }
    for (i, (id, account, name, detail)) in connected.iter().enumerate() {
        let icon = app.store.provider(id).map(Icon::for_config).unwrap_or_else(|| account.icon());
        if let Some(menu) = account_row(ui, &theme, i + 1, icon, name, detail, id, matches!(account, Account::Agent(_) | Account::Free)) {
            row_action = Some((id.clone(), account.clone(), menu));
        }
    }
    if add {
        app.pending_dialog = Some(crate::app::Dialog::connect());
    }
    if let Some((id, account, menu)) = row_action {
        match menu {
            AccountMenu::Replace => match (&account, app.store.provider(&id)) {
                (Account::Agent(_) | Account::Free, _) | (_, None) => app.pending_dialog = Some(crate::app::Dialog::connect_to(account)),
                (_, Some(config)) => app.pending_dialog = Some(crate::app::Dialog::replace_key(config)),
            },
            AccountMenu::Manage => {
                if matches!(account, Account::Agent(_) | Account::Free) {
                    app.settings_tab = SettingsTab::LocalAgents;
                } else {
                    app.settings_tab = SettingsTab::Providers;
                    app.settings_ui.selected_provider = Some(id);
                }
            }
            AccountMenu::Remove => ai_pages::remove_provider(app, &id),
        }
    }

    // ---- New threads --------------------------------------------------------------
    section_with_action(ui, &theme, "New threads", Some("Default"), |_| {});
    let current = app.active_provider().and_then(|p| p.model(&app.store.settings.ai.default_model).map(|m| (Icon::for_config(p), m.name.clone(), m.supports_reasoning)));
    row(ui, &theme, "Model", None, |ui| {
        let (icon, label) = match &current {
            Some((icon, name, _)) => (*icon, name.clone()),
            None => (Icon::Cpu, "Choose a model".to_string()),
        };
        let resp = components::dropdown(ui, &theme, &label, Some(icon), Some(240.0));
        if resp.clicked() {
            app.picker.open = !app.picker.open;
            app.picker.anchor = Some(resp.rect);
            app.picker.search.clear();
            app.picker.focus_search = true;
        }
    });
    let supports = current.as_ref().map(|c| c.2).unwrap_or(false);
    row(ui, &theme, "Reasoning effort", Some(if supports { "Mapped to each provider's native control." } else { "This model doesn't think before answering." }), |ui| {
        let now = app.store.settings.ai.reasoning;
        let label = if supports { now.label() } else { "Off" };
        let resp = ui.add_enabled_ui(supports, |ui| components::dropdown(ui, &theme, label, None, Some(240.0))).inner;
        let popup_id = egui::Id::new("palm-reasoning-effort");
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        egui::popup::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_width(228.0);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
            for r in Reasoning::ALL {
                if components::menu_item(ui, &theme, None, r.label(), None, r == now).clicked() {
                    app.store.settings.ai.reasoning = r;
                    app.store.dirty = true;
                }
            }
        });
    });

    section(ui, &theme, "Agent behavior", None);
    row(ui, &theme, "Permission level", Some(app.store.settings.ai.permission.detail()), |ui| {
        let opts: Vec<(PermissionLevel, &str)> = PermissionLevel::ALL.iter().map(|p| (*p, p.label())).collect();
        if components::select(ui, &theme, "ai-permission", &mut app.store.settings.ai.permission, &opts, 200.0) {
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Default mode", Some(app.store.settings.ai.mode.detail()), |ui| {
        let opts: Vec<(AgentMode, &str)> = AgentMode::ALL.iter().map(|m| (*m, m.label())).collect();
        if components::select(ui, &theme, "ai-mode", &mut app.store.settings.ai.mode, &opts, 200.0) {
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Context budget", Some("Characters of project context per request."), |ui| {
        let mut v = app.store.settings.ai.max_context_chars as f32 / 1000.0;
        if components::slider(ui, &theme, &mut v, 16.0..=400.0, 4.0, 0, "k").changed() {
            app.store.settings.ai.max_context_chars = (v * 1000.0) as usize;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Set temperature", Some("Off lets each provider choose, which current reasoning models require."), |ui| {
        let mut v = app.store.settings.ai.custom_temperature;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.ai.custom_temperature = v;
            app.store.dirty = true;
        }
    });
    if app.store.settings.ai.custom_temperature {
        row(ui, &theme, "Temperature", Some("Lower is more deterministic. Some models reject a custom value."), |ui| {
            let mut v = app.store.settings.ai.temperature;
            if components::slider(ui, &theme, &mut v, 0.0..=1.5, 0.05, 2, "").changed() {
                app.store.settings.ai.temperature = v;
                app.store.dirty = true;
            }
        });
    }
    row(ui, &theme, "Keep conversation history", Some("Stored locally in Application Support."), |ui| {
        let mut v = app.store.settings.ai.keep_conversations;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.ai.keep_conversations = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Allow browser inspection", Some("The agent may read the page in Palm's browser after asking."), |ui| {
        let mut v = app.store.settings.browser.allow_agent_inspection;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.browser.allow_agent_inspection = v;
            app.store.dirty = true;
        }
    });
}

/// Settings → Voice. Dictation is transcribed on this Mac by Whisper
/// (whisper.cpp); this page picks and downloads the model and shapes the
/// composer's mic button.
fn voice(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let before = app.store.settings.voice.clone();
    let whisper = app.voice.whisper().clone();
    let busy = app.voice.is_active();

    section(ui, &theme, "Speech model", Some("Whisper runs on this Mac's GPU. Audio never leaves your computer; the model is downloaded once from the whisper.cpp project on Hugging Face and checked against its SHA-256."));
    let mut chosen = app.store.settings.voice.model.clone();
    if crate::whisper::find(&chosen).is_none() {
        chosen = crate::whisper::DEFAULT_MODEL.to_string();
    }
    for spec in crate::whisper::MODELS {
        let installed = crate::whisper::is_installed(spec);
        let state = whisper.download_state(spec);
        let selected = chosen == spec.id;
        let size = crate::whisper::megabytes(spec.bytes);
        let mut detail = format!("{}  ·  {size}", spec.blurb);
        match &state {
            Some(crate::whisper::Download::Running { done, total }) => {
                let pct = if *total > 0 { *done as f64 / *total as f64 * 100.0 } else { 0.0 };
                detail = format!("Downloading…  {pct:.0}%  ({} of {size})", crate::whisper::megabytes(*done));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
            Some(crate::whisper::Download::Failed(error)) => detail = format!("Download failed: {error}"),
            None if installed && selected => detail = format!("In use  ·  {size} on disk"),
            None if installed => detail = format!("Downloaded  ·  {size} on disk"),
            None => {}
        }
        let title = if spec.id == crate::whisper::DEFAULT_MODEL { format!("{}  (recommended)", spec.name) } else { spec.name.to_string() };
        row(ui, &theme, &title, Some(&detail), |ui| {
            match &state {
                Some(crate::whisper::Download::Running { .. }) => {
                    if components::button(ui, &theme, ButtonSpec::new("Cancel").kind(ButtonKind::Ghost).height(28.0)).clicked() {
                        whisper.cancel_download(spec);
                    }
                }
                _ if installed => {
                    let remove = components::button(ui, &theme, ButtonSpec::new("Delete").kind(ButtonKind::Ghost).height(28.0))
                        .on_hover_text(format!("Remove {} from this Mac", spec.file));
                    if remove.clicked() && !(busy && selected) {
                        if let Err(error) = whisper.remove(spec) {
                            app.show_toast(crate::app::ToastKind::Error, "Couldn't delete the model".into(), Some(error));
                        }
                    }
                    if selected {
                        components::button(ui, &theme, ButtonSpec::new("In use").kind(ButtonKind::Secondary).height(28.0));
                    } else if components::button(ui, &theme, ButtonSpec::new("Use").kind(ButtonKind::Primary).height(28.0)).clicked() {
                        app.store.settings.voice.model = spec.id.to_string();
                    }
                }
                _ => {
                    let label = if matches!(state, Some(crate::whisper::Download::Failed(_))) { "Retry" } else { "Download" };
                    let click = components::button(ui, &theme, ButtonSpec::new(label).kind(ButtonKind::Primary).height(28.0))
                        .on_hover_text(format!("Download {} ({size}) from huggingface.co", spec.file));
                    if click.clicked() {
                        whisper.dismiss_error(spec);
                        let handle = app.rt.handle().clone();
                        whisper.download(&handle, ui.ctx(), app.services.http(), spec);
                        // Downloading the model you'll use next is the common case.
                        if !crate::whisper::is_installed(crate::whisper::find(&chosen).unwrap_or(spec)) {
                            app.store.settings.voice.model = spec.id.to_string();
                        }
                    }
                }
            }
        });
    }
    note(ui, &theme, &format!("Models are stored in {}.", crate::whisper::models_dir().display()));

    section(ui, &theme, "Dictation", Some("The microphone button in the composer. Press it (or ⌘⇧M) to start, and again to transcribe."));
    row(ui, &theme, "Microphone button", Some("Dictate into the composer with ⌘⇧M or the mic icon."), |ui| {
        let mut v = app.store.settings.voice.enabled;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.voice.enabled = v;
        }
    });
    row(ui, &theme, "Language", Some("What you'll speak. Auto-detect works for short phrases but is less reliable."), |ui| {
        let system = crate::voice::system_locale_identifier();
        let system_label = match crate::whisper::language_code("", &system) {
            Some(code) => {
                let name = crate::whisper::LANGUAGES.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or(code);
                format!("System ({name})")
            }
            None => "System".to_string(),
        };
        let mut options: Vec<(String, String)> = vec![(String::new(), system_label), ("auto".into(), "Auto-detect".into())];
        options.extend(crate::whisper::LANGUAGES.iter().map(|(code, name)| (code.to_string(), name.to_string())));
        let current = app.store.settings.voice.locale.trim().to_string();
        let current_code = match current.as_str() {
            "" => String::new(),
            other if other.eq_ignore_ascii_case("auto") => "auto".into(),
            other => crate::whisper::language_code(other, "").unwrap_or_default(),
        };
        if !current_code.is_empty() && !options.iter().any(|(c, _)| *c == current_code) {
            options.push((current_code.clone(), current_code.clone()));
        }
        let mut index = options.iter().position(|(c, _)| *c == current_code).unwrap_or(0);
        let labels: Vec<(usize, &str)> = options.iter().enumerate().map(|(i, (_, label))| (i, label.as_str())).collect();
        if components::select(ui, &theme, "voice-language", &mut index, &labels, 190.0) {
            app.store.settings.voice.locale = options[index].0.clone();
        }
    });
    row(ui, &theme, "Auto-send after dictation", Some("Insert the transcript and send it right away."), |ui| {
        let mut v = app.store.settings.voice.auto_submit;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.voice.auto_submit = v;
        }
    });
    row(ui, &theme, "Auto-send word threshold", Some("Only auto-send transcripts of at least this many words."), |ui| {
        let opts: Vec<(usize, String)> = [1usize, 2, 3, 5, 8].iter().map(|n| (*n, format!("{n} words"))).collect();
        let labels: Vec<(usize, &str)> = opts.iter().map(|(n, label)| (*n, label.as_str())).collect();
        components::select(ui, &theme, "voice-auto-submit-words", &mut app.store.settings.voice.auto_submit_words, &labels, 170.0);
    });
    row(ui, &theme, "Project vocabulary hints", Some("Help Whisper spell the project name, git branch and open file."), |ui| {
        let mut v = app.store.settings.voice.contextual_hints;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.voice.contextual_hints = v;
        }
    });

    if before != app.store.settings.voice {
        app.store.dirty = true;
    }
}

enum AccountMenu {
    Replace,
    Manage,
    Remove,
}

/// A section title with an optional badge and a control on the right (Hoplite's
/// "Your accounts  You            + Add account").
fn section_with_action(ui: &mut egui::Ui, theme: &Theme, title: &str, badge: Option<&str>, action: impl FnOnce(&mut egui::Ui)) {
    close_group(ui, theme);
    let c = &theme.colors;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(title.to_string(), theme::display(14.5), c.text);
    let title_right = rect.left() + g.size().x;
    ui.painter().galley(egui::pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, c.text);
    if let Some(b) = badge {
        let bg = ui.painter().layout_no_wrap(b.to_string(), theme::medium(10.5), c.text_secondary);
        let br = Rect::from_min_size(egui::pos2(title_right + 8.0, rect.center().y - 9.0), Vec2::new(bg.size().x + 12.0, 18.0));
        ui.painter().rect_filled(br, CornerRadius::same(5), theme.alpha(c.text, 16));
        ui.painter().galley(br.center() - bg.size() / 2.0, bg, c.text_secondary);
    }
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    action(&mut right);
    ui.add_space(6.0);
}

/// One connected account: its place in the fallback order, the provider's
/// mark, name and key, and a "…" menu.
fn account_row(ui: &mut egui::Ui, theme: &Theme, index: usize, icon: Icon, name: &str, detail: &str, id: &str, agent: bool) -> Option<AccountMenu> {
    let c = &theme.colors;
    let saved = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut state = open_group(ui, theme);
    let width = ui.available_width();
    let left = ui.max_rect().left();
    let top = ui.cursor().top();
    let rect = Rect::from_min_size(egui::pos2(left, top), Vec2::new(width, 60.0));
    ui.painter().text(egui::pos2(rect.left() + 24.0, rect.center().y), egui::Align2::CENTER_CENTER, index.to_string(), theme::body(11.5), c.text_tertiary);
    let tile = Rect::from_center_size(egui::pos2(rect.left() + 58.0, rect.center().y), Vec2::splat(32.0));
    accounts::logo_tile(ui, theme, tile, icon);
    let text_x = tile.right() + 12.0;
    let title = components::elided(ui, name, theme::display(13.0), c.text, width - 160.0);
    let sub = components::elided(ui, detail, theme::body(11.5), c.text_tertiary, width - 160.0);
    let block = title.size().y + 2.0 + sub.size().y;
    let y = rect.center().y - block / 2.0;
    let th = title.size().y;
    ui.painter().galley(egui::pos2(text_x, y), title, c.text);
    ui.painter().galley(egui::pos2(text_x, y + th + 2.0), sub, c.text_tertiary);

    let mut out = None;
    let more_rect = Rect::from_center_size(egui::pos2(rect.right() - 30.0, rect.center().y), Vec2::splat(28.0));
    let mut more_ui = ui.new_child(egui::UiBuilder::new().max_rect(more_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let more = components::icon_button(&mut more_ui, theme, Icon::Dots, 28.0, false).on_hover_text("Account options");
    let popup_id = egui::Id::new(("palm-account-menu", id));
    if more.clicked() {
        more_ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_below_widget(&more_ui, popup_id, &more, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_width(190.0);
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
        if components::menu_item(ui, theme, Some(Icon::Key), if agent { "Account & sign-in…" } else { "Replace key…" }, None, false).clicked() {
            out = Some(AccountMenu::Replace);
        }
        if components::menu_item(ui, theme, Some(Icon::Sliders), if agent { "Agent settings…" } else { "Endpoint & models…" }, None, false).clicked() {
            out = Some(AccountMenu::Manage);
        }
        if components::menu_item(ui, theme, Some(Icon::Trash), "Remove", None, false).clicked() {
            out = Some(AccountMenu::Remove);
        }
    });
    ui.advance_cursor_after_rect(rect);
    state.rows += 1;
    ui.data_mut(|d| d.insert_temp(group_key(), state));
    ui.spacing_mut().item_spacing = saved;
    out
}

/// A selectable provider pill with a key-status dot.
fn provider_pill(ui: &mut egui::Ui, theme: &Theme, icon: Icon, name: &str, has_key: bool, selected: bool) -> egui::Response {
    let c = &theme.colors;
    let font = theme::display(12.5);
    let galley = ui.painter().layout_no_wrap(name.to_string(), font, c.text);
    let size = Vec2::new((galley.size().x + 12.0 + 8.0 + 22.0 + if has_key { 14.0 } else { 0.0 }).ceil(), 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let t = hover_t(ui, theme, &response);
    let s = ui.ctx().animate_bool_with_time(response.id.with("sel"), selected, theme.anim(0.16));
    let fill = if s > 0.0 { theme.alpha(c.elevated, (255.0 * s) as u8) } else { theme.alpha(c.hover, (255.0 * t) as u8) };
    let stroke = theme.mix(theme.mix(c.border, c.border_strong, t), c.text_tertiary, s * 0.6);
    ui.painter().rect(rect, CornerRadius::same(15), fill, Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside);
    let color = theme.mix(c.text_secondary, c.text, s.max(t));
    icon.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(13.0)), color, 1.5);
    if has_key {
        ui.painter().circle_filled(egui::pos2(rect.right() - 13.0, rect.center().y), 3.0, c.success);
    }
    ui.painter().galley(egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, color);
    pointer(response, theme)
}

fn agents(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let mut add = false;
    section_with_action(ui, &theme, "Agent profiles", None, |ui| {
        add = components::button(ui, &theme, ButtonSpec::new("New agent").icon(Icon::Plus).height(28.0)).clicked();
    });
    let profiles: Vec<(String, String, String, bool)> = app
        .store
        .settings
        .agents
        .iter()
        .map(|a| (a.id.clone(), a.name.clone(), a.role.clone(), a.builtin))
        .collect();
    let mut choose: Option<String> = None;
    for (id, name, role, builtin) in &profiles {
        let is = app.settings_ui.selected_agent.as_deref() == Some(id.as_str());
        let detail = if *builtin { format!("{role} · Built in") } else { role.clone() };
        if list_row(ui, &theme, Icon::Bot, name, &detail, is).clicked() {
            choose = Some(if is { String::new() } else { id.clone() });
        }
    }
    if let Some(id) = choose {
        app.settings_ui.selected_agent = (!id.is_empty()).then_some(id);
    }
    if add {
        let id = format!("agent-{}", app.store.settings.agents.len() + 1);
        app.store.settings.agents.push(AgentProfile {
            id: id.clone(),
            name: "New agent".into(),
            role: "Custom".into(),
            instructions: "You are a focused coding agent.".into(),
            provider_id: None,
            model: None,
            mode: AgentMode::Agent,
            permission: PermissionLevel::AskForDestructive,
            reasoning: None,
            temperature: Some(0.2),
            allowed_tools: Vec::new(),
            working_directory: None,
            builtin: false,
        });
        app.settings_ui.selected_agent = Some(id);
        app.store.dirty = true;
    }
    let Some(aid) = app.settings_ui.selected_agent.clone() else { return };
    let Some(idx) = app.store.settings.agents.iter().position(|a| a.id == aid) else { return };
    let mut delete = false;
    let before = app.store.settings.agents[idx].clone();
    {
        let agent = &mut app.store.settings.agents[idx];
        let title = agent.name.clone();
        section(ui, &theme, &title, Some("Changes save as you type."));
        row(ui, &theme, "Name", None, |ui| {
            text_setting(ui, &theme, &mut agent.name, "Agent name", 240.0, false);
        });
        row(ui, &theme, "Role", Some("A few words shown under the name."), |ui| {
            text_setting(ui, &theme, &mut agent.role, "e.g. Code review", 240.0, false);
        });
        row(ui, &theme, "Mode", Some(agent.mode.detail()), |ui| {
            let opts: Vec<(AgentMode, &str)> = AgentMode::ALL.iter().map(|m| (*m, m.label())).collect();
            components::select(ui, &theme, ("agent-mode", aid.clone()), &mut agent.mode, &opts, 200.0);
        });
        row(ui, &theme, "Permission", Some(agent.permission.detail()), |ui| {
            let opts: Vec<(PermissionLevel, &str)> = PermissionLevel::ALL.iter().map(|p| (*p, p.label())).collect();
            components::select(ui, &theme, ("agent-permission", aid.clone()), &mut agent.permission, &opts, 200.0);
        });
        let tools = tools_for_mode(agent.mode).join(", ");
        row(ui, &theme, "Tools", Some(&tools), |_| {});
        group_custom(ui, &theme, |ui| {
            ui.label(egui::RichText::new("System instructions").font(theme::display(13.0)).color(theme.colors.text));
            ui.add_space(8.0);
            components::text_area(ui, &theme, &mut agent.instructions, "How this agent should work", 6, true);
        });
        if !agent.builtin {
            group_custom(ui, &theme, |ui| {
                if components::button(ui, &theme, ButtonSpec::new("Delete agent").icon(Icon::Trash).kind(ButtonKind::Danger).height(28.0)).clicked() {
                    delete = true;
                }
            });
        }
    }
    if app.store.settings.agents[idx] != before {
        app.store.dirty = true;
    }
    if delete {
        app.store.settings.agents.remove(idx);
        app.settings_ui.selected_agent = None;
        app.store.dirty = true;
    }
}

/// A small status pill: a dot and a word, green when `ok`.
fn status_tag(ui: &mut egui::Ui, theme: &Theme, text: &str, ok: bool) {
    let c = &theme.colors;
    let color = if ok { c.success } else { c.text_tertiary };
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::medium(11.0), color);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(g.size().x + 26.0, 22.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(11), theme.alpha(color, 22));
    ui.painter().circle_filled(egui::pos2(rect.left() + 10.0, rect.center().y), 3.0, color);
    ui.painter().galley(egui::pos2(rect.left() + 18.0, rect.center().y - g.size().y / 2.0), g, color);
}

/// A selectable list row inside a settings group: icon tile, title, detail
/// and a chevron that turns when the row is open.
fn list_row(ui: &mut egui::Ui, theme: &Theme, icon: Icon, title: &str, detail: &str, open: bool) -> egui::Response {
    let c = &theme.colors;
    let saved = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut state = open_group(ui, theme);
    let width = ui.available_width();
    let left = ui.max_rect().left();
    let top = ui.cursor().top();
    let rect = Rect::from_min_size(egui::pos2(left, top), Vec2::new(width, 54.0));
    let response = ui.interact(rect, egui::Id::new(("palm-list-row", title, detail)), Sense::click());
    let t = hover_t(ui, theme, &response).max(if open { 1.0 } else { 0.0 });
    if t > 0.0 {
        ui.painter().rect_filled(rect.shrink(1.0), CornerRadius::same(10), theme.alpha(c.text, (8.0 * t) as u8));
    }
    let tile = Rect::from_center_size(egui::pos2(rect.left() + 32.0, rect.center().y), Vec2::splat(30.0));
    ui.painter().rect(tile, CornerRadius::same(8), theme.alpha(c.text, 12), Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    icon.paint(ui.painter(), tile.shrink(8.0), c.text, 1.5);
    let tx = tile.right() + 12.0;
    let tg = elided(ui, title, theme::display(13.0), c.text, width - 120.0);
    let dg = elided(ui, detail, theme::body(11.5), c.text_tertiary, width - 120.0);
    let block = tg.size().y + 2.0 + dg.size().y;
    let y = rect.center().y - block / 2.0;
    let th = tg.size().y;
    ui.painter().galley(egui::pos2(tx, y), tg, c.text);
    ui.painter().galley(egui::pos2(tx, y + th + 2.0), dg, c.text_tertiary);
    let chev = Rect::from_center_size(egui::pos2(rect.right() - 24.0, rect.center().y), Vec2::splat(14.0));
    (if open { Icon::ChevronDown } else { Icon::ChevronRight }).paint(ui.painter(), chev, theme.mix(c.text_tertiary, c.text, t), 1.6);
    ui.advance_cursor_after_rect(rect);
    state.rows += 1;
    ui.data_mut(|d| d.insert_temp(group_key(), state));
    ui.spacing_mut().item_spacing = saved;
    pointer(response, theme)
}

fn terminal(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    section(ui, &theme, "Shell", None);
    row(ui, &theme, "Login shell", Some("Palm uses a real PTY, not a simulated console."), |ui| {
        text_setting(ui, &theme, &mut app.store.settings.terminal.shell, "/bin/zsh", 200.0, false);
    });
    row(ui, &theme, "Font size", None, |ui| {
        let mut v = app.store.settings.terminal.font_size;
        if components::slider(ui, &theme, &mut v, 9.0..=18.0, 0.5, 1, " pt").changed() {
            app.store.settings.terminal.font_size = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Scrollback", Some("Lines kept in memory per terminal."), |ui| {
        let mut v = app.store.settings.terminal.scrollback as f32;
        if components::slider(ui, &theme, &mut v, 1000.0..=20000.0, 1000.0, 0, "").changed() {
            app.store.settings.terminal.scrollback = v as usize;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Confirm on kill", None, |ui| {
        let mut v = app.store.settings.terminal.confirm_kill;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.terminal.confirm_kill = v;
            app.store.dirty = true;
        }
    });
    if !crate::native::command_exists(std::path::Path::new(&app.store.settings.terminal.shell).file_name().and_then(|s| s.to_str()).unwrap_or("zsh")) {
        note(ui, &theme, "That shell wasn't found on PATH. Palm will fall back to /bin/zsh.");
    }
}

fn browser(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    section(ui, &theme, "Start page", None);
    row(ui, &theme, "Homepage", None, |ui| {
        text_setting(ui, &theme, &mut app.store.settings.browser.homepage, "about:blank", 280.0, false);
    });
    row(ui, &theme, "Search", Some("The %s is replaced with your query."), |ui| {
        text_setting(ui, &theme, &mut app.store.settings.browser.search_engine, "https://duckduckgo.com/?q=%s", 320.0, false);
    });
    section(ui, &theme, "Privacy", None);
    row(ui, &theme, "Allow agent inspection", Some("Reads visible text and console errors from the active page, only when you approve."), |ui| {
        let mut v = app.store.settings.browser.allow_agent_inspection;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.browser.allow_agent_inspection = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Block third-party cookies", None, |ui| {
        let mut v = app.store.settings.browser.block_third_party_cookies;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.browser.block_third_party_cookies = v;
            app.store.dirty = true;
        }
    });
    note(ui, &theme, "Palm's browser is backed by Apple's WebKit. It shares no profile with Safari or your other apps.");
}

fn git(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    section(ui, &theme, "Git", None);
    row(ui, &theme, "Executable", Some("Palm uses your installed git for full compatibility."), |ui| {
        text_setting(ui, &theme, &mut app.store.settings.git.executable, "git", 160.0, false);
    });
    row(ui, &theme, "Sign commits", Some("Uses your configured GPG / SSH signing key."), |ui| {
        let mut v = app.store.settings.git.sign_commits;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.git.sign_commits = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Confirm destructive actions", Some("Force push, hard reset, discard changes."), |ui| {
        let mut v = app.store.settings.git.confirm_forced_actions;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.git.confirm_forced_actions = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Fetch in background", None, |ui| {
        let mut v = app.store.settings.git.auto_fetch;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.git.auto_fetch = v;
            app.store.dirty = true;
        }
    });
    let git = crate::native::command_exists("git");
    let version = std::process::Command::new("git").arg("--version").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    note(ui, &theme, &format!("{}", version.unwrap_or_else(|| if git { "git found".into() } else { "git not found on PATH".into() })));
}

fn privacy(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    section(ui, &theme, "Your data", Some("Palm is local-first. AI features are the only time code leaves your Mac."));
    group_frame(ui, &theme, |ui| {
        for (title, body) in [
            ("Sent to your AI provider", "The prompt, the files and snippets the agent reads, tool results, and the conversation history needed for the current turn. Palm sends only what the task needs."),
            ("Stays on your Mac", "Your project index, settings, terminal history, browser session, and every conversation unless you send it to a provider."),
            ("Never sent", "API keys, files outside the workspace, Keychain contents, and data from other apps."),
        ] {
            ui.label(egui::RichText::new(title).size(11.5).color(theme.colors.text));
            ui.add_space(2.0);
            ui.label(egui::RichText::new(body).size(12.0).color(theme.colors.text_secondary));
            ui.add_space(8.0);
        }
    });
    row(ui, &theme, "Send code to AI providers", Some("Required for agent and chat features."), |ui| {
        let mut v = app.store.settings.privacy.send_code_to_providers;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.privacy.send_code_to_providers = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Index project locally", Some("Symbols and file names. No upload."), |ui| {
        let mut v = app.store.settings.privacy.index_locally;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.privacy.index_locally = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Send diagnostics to the agent", Some("Compiler and build output. Off by default."), |ui| {
        let mut v = app.store.settings.ai.send_diagnostics;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.ai.send_diagnostics = v;
            app.store.dirty = true;
        }
    });
    section(ui, &theme, "Telemetry", None);
    row(ui, &theme, "Product telemetry", Some("Anonymous. Off by default."), |ui| {
        let mut v = app.store.settings.privacy.telemetry;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.privacy.telemetry = v;
            app.store.dirty = true;
        }
    });
    row(ui, &theme, "Crash reports", Some("Local log files in ~/Library/Logs/Palm."), |ui| {
        let mut v = app.store.settings.privacy.crash_reports;
        if components::toggle(ui, &theme, &mut v).clicked() {
            app.store.settings.privacy.crash_reports = v;
            app.store.dirty = true;
        }
    });
    note(ui, &theme, "Palm has no analytics endpoint configured. These switches are enforced in the build.");
}
