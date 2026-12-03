//! The settings pages for accounts and tools: providers, MCP servers, local
//! agents, and usage. Secrets never appear here; they go straight to the
//! Keychain, and these pages only ever show whether one is stored.

use std::collections::BTreeMap;

use eframe::egui;
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};

use super::{close_group, group_custom, note, provider_pill, row, section, section_with_action, status_tag, text_setting};
use crate::ai::catalog;
use crate::ai::cli_agent;
use crate::ai::keys;
use crate::ai::mcp::{self, McpAuth, McpServerConfig, McpTransport, Secrets, DIRECTORY};
use crate::ai::types::{CliAgent, Header, Reasoning};
use crate::ai::usage;
use crate::app::{Dialog, PalmApp, ToastKind};
use crate::theme::{self, Theme};
use crate::ui::accounts::{self, Account};
use crate::ui::components::{self, ButtonKind, ButtonSpec};
use crate::ui::icon::Icon;

/// What is being typed into the "add a server" form.
#[derive(Default)]
pub struct McpForm {
    pub transport: McpTransport,
    pub name: String,
    pub url: String,
    pub auth: McpAuth,
    pub token: String,
    pub command: String,
    pub args: String,
    /// `NAME=value`, one per line.
    pub env: String,
    /// `Name: value`, one per line.
    pub headers: String,
    pub search: String,
}

/// Page state that is not a setting.
pub struct PagesState {
    pub model_filter: String,
    pub new_model: String,
    pub header_name: String,
    pub header_value: String,
    pub mcp: McpForm,
    pub usage_days: u32,
    usage_cache: Option<(u64, u32, usage::Summary)>,
}

impl Default for PagesState {
    fn default() -> Self {
        Self {
            model_filter: String::new(),
            new_model: String::new(),
            header_name: String::new(),
            header_value: String::new(),
            mcp: McpForm::default(),
            usage_days: 30,
            usage_cache: None,
        }
    }
}

fn small(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).font(theme::body(12.0)).color(theme.colors.text_tertiary)).wrap());
}

fn value_text(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::body(12.5)).color(theme.colors.text_secondary));
}

/// The outcome of a background check, as a coloured line.
fn result_line(ui: &mut egui::Ui, theme: &Theme, result: &Result<String, String>) {
    let (ok, text) = match result {
        Ok(text) => (true, text),
        Err(text) => (false, text),
    };
    let color = if ok { theme.colors.success } else { theme.colors.danger };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        (if ok { Icon::CheckCircle } else { Icon::Warning }).paint(ui.painter(), r, color, 1.6);
        ui.add(egui::Label::new(egui::RichText::new(text).font(theme::body(12.0)).color(color)).wrap());
    });
}

/// A dropdown over a provider's models. Returns the id picked.
fn model_select(ui: &mut egui::Ui, theme: &Theme, salt: &str, models: &[(String, String)], current: &str, width: f32) -> Option<String> {
    let label = models.iter().find(|(id, _)| id == current).map(|(_, name)| name.as_str()).unwrap_or(if current.is_empty() { "Choose a model" } else { current });
    let response = components::dropdown(ui, theme, label, None, Some(width));
    let id = egui::Id::new(("palm-model-select", salt));
    let mut picked = None;
    components::popup_menu(ui, theme, id, &response, egui::Align2::RIGHT_TOP, width.max(260.0), |ui| {
        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            for (model, name) in models {
                if components::menu_item(ui, theme, None, name, None, model == current).clicked() && model != current {
                    picked = Some(model.clone());
                }
            }
        });
    });
    picked
}

fn price(model: &crate::ai::types::ModelInfo) -> Option<String> {
    match (model.input_price, model.output_price) {
        (Some(i), Some(o)) if i == 0.0 && o == 0.0 => Some("free".to_string()),
        (Some(i), Some(o)) => Some(format!("${i:.2} in · ${o:.2} out per 1M")),
        _ => None,
    }
}

fn context(tokens: u64) -> Option<String> {
    (tokens > 0).then(|| format!("{} context", usage::compact(tokens)))
}

// ───────────────────────── Providers ─────────────────────────

pub(super) fn providers(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let c = theme.colors.clone();
    let listed: Vec<(String, String, bool, Icon)> = app
        .store
        .settings
        .providers
        .iter()
        .filter(|p| p.agent.is_none())
        .map(|p| (p.id.clone(), p.name.clone(), app.provider_ready(&p.id), Icon::for_config(p)))
        .collect();
    let selected = app.settings_ui.selected_provider.clone().filter(|id| listed.iter().any(|(i, ..)| i == id)).or_else(|| listed.first().map(|(id, ..)| id.clone()));

    let mut add = false;
    section_with_action(ui, &theme, "API accounts", Some("Keychain"), |ui| {
        add = accounts::add_account_button(ui, &theme);
    });
    if add {
        app.pending_dialog = Some(Dialog::connect());
    }
    if listed.is_empty() {
        group_custom(ui, &theme, |ui| {
            small(ui, &theme, "No API accounts yet. Add one to choose its endpoint, models, and defaults here. Subscriptions are under Local agents.");
        });
        return;
    }
    let mut choose = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (id, name, ready, icon) in &listed {
            if provider_pill(ui, &theme, *icon, name, *ready, selected.as_deref() == Some(id.as_str())).clicked() {
                choose = Some(id.clone());
            }
        }
    });
    if let Some(id) = choose {
        app.settings_ui.selected_provider = Some(id);
        app.settings_ui.pages.model_filter.clear();
        app.settings_ui.pages.new_model.clear();
    }
    ui.add_space(16.0);

    let Some(pid) = selected else { return };
    let Some(idx) = app.store.settings.providers.iter().position(|p| p.id == pid) else { return };
    let has_key = keys::has_key(&pid);
    let masked = keys::masked(&pid);
    let entry = catalog::provider(&app.store.settings.providers[idx].catalog);
    let testing = app.services.busy.contains(&format!("test:{pid}"));
    let fetching = app.services.busy.contains(&format!("models:{pid}"));
    let test_result = app.services.results.get(&format!("test:{pid}")).cloned();

    let (mut test, mut fetch, mut remove_key, mut replace, mut remove, mut changed) = (false, false, false, false, false, false);
    let mut add_model: Option<String> = None;
    let mut add_header = false;
    {
        let PalmApp { store, settings_ui, .. } = app;
        let pages = &mut settings_ui.pages;
        let provider = &mut store.settings.providers[idx];
        let custom = provider.is_custom();
        let heading = provider.name.clone();
        let tagline = match entry {
            Some(e) if !e.doc.is_empty() => format!("{} · {}", provider.protocol.label(), e.doc),
            _ => provider.protocol.label().to_string(),
        };
        section(ui, &theme, &heading, Some(&tagline));
        row(ui, &theme, "Show in model picker", None, |ui| {
            if components::toggle(ui, &theme, &mut provider.enabled).clicked() {
                changed = true;
            }
        });
        let key_detail = match (&masked, provider.needs_key()) {
            (Some(m), _) => format!("In your Keychain · {m}"),
            (None, false) => "This server takes no key".to_string(),
            (None, true) => "No key stored".to_string(),
        };
        row(ui, &theme, "API key", Some(&key_detail), |ui| {
            if has_key {
                if components::button(ui, &theme, ButtonSpec::new("Remove").kind(ButtonKind::Ghost).height(28.0)).clicked() {
                    remove_key = true;
                }
                if components::button(ui, &theme, ButtonSpec::new("Replace…").height(28.0)).clicked() {
                    replace = true;
                }
            } else if components::button(ui, &theme, ButtonSpec::new("Add key…").icon(Icon::Key).kind(ButtonKind::Primary).height(28.0)).clicked() {
                replace = true;
            }
        });
        if custom {
            row(ui, &theme, "Name", None, |ui| {
                let before = provider.name.clone();
                text_setting(ui, &theme, &mut provider.name, "My server", 280.0, false);
                changed |= before != provider.name;
            });
            row(ui, &theme, "Base URL", Some("The address up to, not including, /chat/completions."), |ui| {
                let before = provider.base_url.clone();
                text_setting(ui, &theme, &mut provider.base_url, "http://localhost:11434/v1", 280.0, false);
                changed |= before != provider.base_url;
            });
        } else {
            if let Some(e) = entry {
                for field in &e.fields {
                    row(ui, &theme, &field.label, Some(&field.env), |ui| {
                        let value = provider.options.entry(field.env.clone()).or_default();
                        let before = value.clone();
                        text_setting(ui, &theme, value, &field.env, 280.0, false);
                        if before != *value {
                            changed = true;
                        }
                    });
                }
                if !e.fields.is_empty() {
                    catalog::hydrate(provider);
                }
            }
            row(ui, &theme, "Endpoint", Some("Set by the provider. Palm sends requests only here."), |ui| {
                let text = components::elided(ui, &provider.base_url, theme::mono(11.5), c.text_secondary, 300.0);
                let (rect, _) = ui.allocate_exact_size(text.size(), Sense::hover());
                ui.painter().galley(rect.min, text, c.text_secondary);
            });
        }
        let choices: Vec<(String, String)> = provider.models.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
        row(ui, &theme, "Default model", Some("Where new threads on this account start."), |ui| {
            if let Some(model) = model_select(ui, &theme, &pid, &choices, &provider.default_model, 280.0) {
                provider.default_model = model;
                changed = true;
            }
        });
        row(ui, &theme, "Default reasoning", None, |ui| {
            let before = provider.default_reasoning;
            let opts: Vec<(Reasoning, &str)> = Reasoning::ALL.iter().map(|r| (*r, r.short())).collect();
            components::segmented(ui, &theme, &mut provider.default_reasoning, &opts);
            changed |= before != provider.default_reasoning;
        });
        group_custom(ui, &theme, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if components::button(ui, &theme, ButtonSpec::new("Test connection").icon(Icon::Zap).height(30.0)).clicked() {
                    test = true;
                }
                if components::button(ui, &theme, ButtonSpec::new("Fetch models").icon(Icon::Refresh).height(30.0)).clicked() {
                    fetch = true;
                }
                if testing || fetching {
                    components::draw_spinner(ui, &theme, 14.0);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if components::button(ui, &theme, ButtonSpec::new("Remove account").icon(Icon::Trash).kind(ButtonKind::Danger).height(30.0)).clicked() {
                        remove = true;
                    }
                });
            });
            if let Some(result) = &test_result {
                ui.add_space(10.0);
                result_line(ui, &theme, result);
            }
        });

        // ---- extra headers ----
        section(ui, &theme, "Extra headers", Some("Sent with every request to this account. These are saved in Palm's settings file, not the Keychain, so do not put a secret here."));
        let mut drop_header = None;
        for (i, header) in provider.custom_headers.iter().enumerate() {
            row(ui, &theme, &header.name, Some(&header.value), |ui| {
                if components::icon_button(ui, &theme, Icon::Close, 26.0, false).on_hover_text("Remove header").clicked() {
                    drop_header = Some(i);
                }
            });
        }
        if let Some(i) = drop_header {
            provider.custom_headers.remove(i);
            changed = true;
        }
        group_custom(ui, &theme, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let w = ((ui.available_width() - 110.0) / 2.0).max(120.0);
                components::text_field(ui, &theme, &mut pages.header_name, "Header name", w, true, false);
                components::text_field(ui, &theme, &mut pages.header_value, "Value", w, true, false);
                let ready = !pages.header_name.trim().is_empty() && !pages.header_value.trim().is_empty();
                if ui.add_enabled_ui(ready, |ui| components::button(ui, &theme, ButtonSpec::new("Add").icon(Icon::Plus).height(30.0))).inner.clicked() {
                    add_header = true;
                }
            });
        });
        if add_header {
            provider.custom_headers.push(Header { name: pages.header_name.trim().to_string(), value: pages.header_value.trim().to_string() });
            pages.header_name.clear();
            pages.header_value.clear();
            changed = true;
        }

        // ---- models ----
        let total = provider.models.len();
        let title = if total == 1 { "1 model".to_string() } else { format!("{total} models") };
        section(ui, &theme, &title, Some("What this account offers in the model picker. Fetch models to add any the provider has released since."));
        group_custom(ui, &theme, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let w = ((ui.available_width() - 150.0) / 2.0).max(120.0);
                components::text_field(ui, &theme, &mut pages.model_filter, "Filter models", w, false, false);
                let r = components::text_field(ui, &theme, &mut pages.new_model, "Add a model by its id", w, true, false);
                let ready = !pages.new_model.trim().is_empty();
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let clicked = ui.add_enabled_ui(ready, |ui| components::button(ui, &theme, ButtonSpec::new("Add model").icon(Icon::Plus).height(30.0))).inner.clicked();
                if ready && (clicked || enter) {
                    add_model = Some(pages.new_model.trim().to_string());
                }
            });
        });
        let filter = pages.model_filter.trim().to_lowercase();
        let shown: Vec<usize> = provider
            .models
            .iter()
            .enumerate()
            .filter(|(_, m)| filter.is_empty() || m.id.to_lowercase().contains(&filter) || m.name.to_lowercase().contains(&filter))
            .map(|(i, _)| i)
            .collect();
        const LIMIT: usize = 40;
        let mut drop_model = None;
        for &i in shown.iter().take(LIMIT) {
            let model = &provider.models[i];
            let mut bits = vec![model.id.clone()];
            bits.extend(context(model.context_window));
            if model.supports_reasoning {
                bits.push("reasoning".to_string());
            }
            if !model.supports_tools {
                bits.push("no tools".to_string());
            }
            bits.extend(price(model));
            let is_default = model.id == provider.default_model;
            let own = !model.builtin;
            let name = model.name.clone();
            row(ui, &theme, &name, Some(&bits.join(" · ")), |ui| {
                if own && components::icon_button(ui, &theme, Icon::Close, 26.0, false).on_hover_text("Remove model").clicked() {
                    drop_model = Some(i);
                }
                if is_default {
                    status_tag(ui, &theme, "Default", true);
                }
            });
        }
        if shown.is_empty() {
            group_custom(ui, &theme, |ui| small(ui, &theme, if total == 0 { "No models yet. Fetch the provider's list, or add one by its id." } else { "No model matches that filter." }));
        } else if shown.len() > LIMIT {
            group_custom(ui, &theme, |ui| small(ui, &theme, &format!("{} more. Filter to find one.", shown.len() - LIMIT)));
        }
        if let Some(i) = drop_model {
            let gone = provider.models.remove(i);
            if provider.default_model == gone.id {
                provider.default_model = provider.models.first().map(|m| m.id.clone()).unwrap_or_default();
            }
            changed = true;
        }
        if let Some(id) = add_model {
            if provider.model(&id).is_none() {
                let mut model = catalog::describe(provider, &id);
                model.builtin = false;
                provider.models.insert(0, model);
            }
            if provider.default_model.is_empty() {
                provider.default_model = id;
            }
            pages.new_model.clear();
            changed = true;
        }
    }

    if changed {
        app.store.dirty = true;
    }
    let config = app.store.settings.providers[idx].clone();
    if replace {
        app.pending_dialog = Some(Dialog::replace_key(&config));
    }
    if remove_key {
        match keys::delete(&pid) {
            Ok(()) => {
                app.repair_default_model();
                app.show_toast(ToastKind::Info, "Key removed from Keychain".into(), None);
            }
            Err(e) => app.show_toast(ToastKind::Error, "Could not remove the key".into(), Some(e)),
        }
    }
    let handle = app.rt.handle().clone();
    if test {
        app.services.test_provider(&handle, ui.ctx(), config.clone());
    }
    if fetch {
        app.services.fetch_models(&handle, ui.ctx(), config.clone());
    }
    if remove {
        remove_provider(app, &pid);
    }
}

/// Forget an account: its key leaves the Keychain and it leaves the picker.
pub(super) fn remove_provider(app: &mut PalmApp, id: &str) {
    let Some(config) = app.store.provider(id).cloned() else { return };
    if config.agent.is_none() {
        if let Err(e) = keys::delete(id) {
            app.show_toast(ToastKind::Error, "Could not remove the key".into(), Some(e));
            return;
        }
    }
    app.store.settings.providers.retain(|p| p.id != id);
    app.services.results.remove(&format!("test:{id}"));
    if app.settings_ui.selected_provider.as_deref() == Some(id) {
        app.settings_ui.selected_provider = None;
    }
    app.repair_default_model();
    app.store.dirty = true;
    app.show_toast(ToastKind::Info, format!("Removed {}", config.name), None);
}

// ───────────────────────── MCP servers ─────────────────────────

/// A unique, readable id for a new server.
fn server_id(name: &str, taken: &[McpServerConfig]) -> String {
    let mut base: String = name.trim().to_lowercase().chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect();
    while base.contains("--") {
        base = base.replace("--", "-");
    }
    let base = base.trim_matches('-').chars().take(24).collect::<String>();
    let base = if base.is_empty() { "server".to_string() } else { base };
    let mut id = base.clone();
    let mut n = 2;
    while taken.iter().any(|s| s.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// `NAME<sep>value` lines into pairs, skipping blanks. Errors name the line.
pub(super) fn parse_pairs(text: &str, sep: char) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (name, value) = line.split_once(sep).ok_or_else(|| format!("\"{}\" needs a name, then '{sep}', then a value.", line.chars().take(40).collect::<String>()))?;
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() || value.is_empty() || name.contains(char::is_whitespace) {
            return Err(format!("\"{}\" needs a name with no spaces and a value.", line.chars().take(40).collect::<String>()));
        }
        out.insert(name.to_string(), value.to_string());
    }
    Ok(out)
}

fn server_detail(server: &McpServerConfig) -> String {
    let place = match server.transport {
        McpTransport::Http => server.url.clone(),
        McpTransport::Stdio => format!("{} {}", server.command, server.args.join(" ")).trim().to_string(),
    };
    let state = match (server.auth, mcp::signed_in(server)) {
        (McpAuth::None, _) => None,
        (McpAuth::OAuth, true) => Some("signed in"),
        (McpAuth::OAuth, false) => Some("needs sign-in"),
        (McpAuth::Bearer, true) => Some("token stored"),
        (McpAuth::Bearer, false) => Some("no token"),
    };
    match state {
        Some(state) => format!("{place} · {state}"),
        None => place,
    }
}

pub(super) fn mcp_servers(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let c = theme.colors.clone();
    let handle = app.rt.handle().clone();

    // ---- your servers ----
    section(ui, &theme, "Your servers", Some("Tools from these servers are offered to the agent in every thread. Palm asks before the agent uses one."));
    let servers = app.store.settings.mcp.clone();
    if servers.is_empty() {
        group_custom(ui, &theme, |ui| small(ui, &theme, "No servers yet. Add one from the directory below, or enter your own."));
    }
    enum Act {
        Toggle(bool),
        Test,
        SignIn,
        SignOut,
        Remove,
    }
    let mut act: Option<(usize, Act)> = None;
    for (i, server) in servers.iter().enumerate() {
        let key = format!("mcp:{}", server.id);
        let busy = app.services.busy.contains(&key);
        let signed_in = mcp::signed_in(server);
        row(ui, &theme, &server.name, Some(&server_detail(server)), |ui| {
            if components::icon_button(ui, &theme, Icon::Trash, 28.0, false).on_hover_text("Remove server").clicked() {
                act = Some((i, Act::Remove));
            }
            let mut enabled = server.enabled;
            if components::toggle(ui, &theme, &mut enabled).on_hover_text("Offer this server's tools to the agent").clicked() {
                act = Some((i, Act::Toggle(enabled)));
            }
            if busy {
                components::draw_spinner(ui, &theme, 14.0);
            } else {
                if components::button(ui, &theme, ButtonSpec::new("Test").kind(ButtonKind::Ghost).height(28.0)).clicked() {
                    act = Some((i, Act::Test));
                }
                if server.auth == McpAuth::OAuth {
                    let label = if signed_in { "Sign out" } else { "Sign in" };
                    let kind = if signed_in { ButtonKind::Ghost } else { ButtonKind::Primary };
                    if components::button(ui, &theme, ButtonSpec::new(label).kind(kind).height(28.0)).clicked() {
                        act = Some((i, if signed_in { Act::SignOut } else { Act::SignIn }));
                    }
                }
            }
        });
        if let Some(result) = app.services.results.get(&key) {
            group_custom(ui, &theme, |ui| result_line(ui, &theme, result));
        } else if busy && server.auth == McpAuth::OAuth && !signed_in {
            group_custom(ui, &theme, |ui| small(ui, &theme, "Finish signing in in your browser. Palm is waiting for it to come back."));
        }
    }
    if let Some((i, act)) = act {
        let server = servers[i].clone();
        let key = format!("mcp:{}", server.id);
        match act {
            Act::Toggle(on) => {
                app.store.settings.mcp[i].enabled = on;
                app.store.dirty = true;
            }
            Act::Test => app.services.test_mcp(&handle, ui.ctx(), server),
            Act::SignIn => app.services.sign_in_mcp(&handle, ui.ctx(), server),
            Act::SignOut => {
                let mut secrets = Secrets::load(&server.id);
                secrets.oauth = None;
                match secrets.save(&server.id) {
                    Ok(()) => {
                        app.services.results.remove(&key);
                        app.show_toast(ToastKind::Info, format!("Signed out of {}", server.name), Some("Tokens removed from Keychain".into()));
                    }
                    Err(e) => app.show_toast(ToastKind::Error, "Could not sign out".into(), Some(e)),
                }
            }
            Act::Remove => match keys::delete_in(keys::MCP, &server.id) {
                Ok(()) => {
                    app.store.settings.mcp.remove(i);
                    app.services.results.remove(&key);
                    app.store.dirty = true;
                    app.show_toast(ToastKind::Info, format!("Removed {}", server.name), None);
                }
                Err(e) => app.show_toast(ToastKind::Error, "Could not remove its secrets".into(), Some(e)),
            },
        }
    }

    // ---- directory ----
    section(ui, &theme, "Directory", Some("Servers run by the services themselves. Adding one stores only its address; you sign in on the service's own page."));
    close_group(ui, &theme);
    let width = ui.available_width();
    components::text_field(ui, &theme, &mut app.settings_ui.pages.mcp.search, "Search the directory", width, false, false);
    ui.add_space(8.0);
    let query = app.settings_ui.pages.mcp.search.trim().to_lowercase();
    let mut entries: Vec<&mcp::DirectoryEntry> = DIRECTORY.iter().filter(|e| query.is_empty() || e.name.to_lowercase().contains(&query) || e.description.to_lowercase().contains(&query)).collect();
    entries.sort_by_key(|e| !e.featured);
    let mut add_entry = None;
    let gap = 8.0;
    let card_w = (width - gap) / 2.0;
    for pair in entries.chunks(2) {
        let (line, _) = ui.allocate_exact_size(Vec2::new(width, 62.0), Sense::hover());
        for (ci, entry) in pair.iter().enumerate() {
            let rect = Rect::from_min_size(egui::pos2(line.left() + ci as f32 * (card_w + gap), line.top()), Vec2::new(card_w, 62.0));
            let fill = if theme.dark { theme.alpha(egui::Color32::WHITE, 7) } else { egui::Color32::WHITE };
            ui.painter().rect(rect, CornerRadius::same(12), fill, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
            let tile = Rect::from_center_size(egui::pos2(rect.left() + 30.0, rect.center().y), Vec2::splat(32.0));
            accounts::logo_tile(ui, &theme, tile, Icon::for_mcp(entry.id));
            let added = servers.iter().any(|s| s.directory == entry.id);
            let button_w = 64.0;
            let text_w = rect.right() - 12.0 - button_w - 8.0 - (tile.right() + 10.0);
            let name = components::elided(ui, entry.name, theme::display(13.0), c.text, text_w);
            let detail = components::elided(ui, entry.description, theme::body(11.5), c.text_tertiary, text_w);
            let block = name.size().y + 2.0 + detail.size().y;
            let y = rect.center().y - block / 2.0;
            let nh = name.size().y;
            ui.painter().galley(egui::pos2(tile.right() + 10.0, y), name, c.text);
            ui.painter().galley(egui::pos2(tile.right() + 10.0, y + nh + 2.0), detail, c.text_tertiary);
            let slot = Rect::from_min_max(egui::pos2(rect.right() - 12.0 - button_w, rect.top()), egui::pos2(rect.right() - 12.0, rect.bottom()));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot).id_salt(("palm-mcp-dir", entry.id)).layout(egui::Layout::right_to_left(egui::Align::Center)));
            if added {
                status_tag(&mut child, &theme, "Added", true);
            } else if components::button(&mut child, &theme, ButtonSpec::new("Add").height(26.0)).clicked() {
                add_entry = Some(**entry);
            }
        }
        ui.add_space(gap - 6.0);
    }
    if entries.is_empty() {
        small(ui, &theme, "Nothing in the directory matches. You can still add the server by its address below.");
    }
    if let Some(entry) = add_entry {
        let config = entry.config();
        app.store.settings.mcp.push(config.clone());
        app.store.dirty = true;
        match entry.auth {
            McpAuth::OAuth => {
                app.show_toast(ToastKind::Info, format!("Added {}", entry.name), Some("Opening its sign-in page in your browser.".into()));
                app.services.sign_in_mcp(&handle, ui.ctx(), config);
            }
            _ => {
                app.show_toast(ToastKind::Success, format!("Added {}", entry.name), None);
                app.services.test_mcp(&handle, ui.ctx(), config);
            }
        }
    }
    ui.add_space(14.0);

    // ---- add your own ----
    section(ui, &theme, "Add your own", None);
    let form = &mut app.settings_ui.pages.mcp;
    row(ui, &theme, "Kind", Some(match form.transport {
        McpTransport::Http => "A server on the network, reached at an https address.",
        McpTransport::Stdio => "A program on this Mac that Palm starts when a thread needs it.",
    }), |ui| {
        components::segmented(ui, &theme, &mut form.transport, &[(McpTransport::Http, "Remote URL"), (McpTransport::Stdio, "Local command")]);
    });
    row(ui, &theme, "Name", None, |ui| text_setting(ui, &theme, &mut form.name, "Name", 300.0, false));
    match form.transport {
        McpTransport::Http => {
            row(ui, &theme, "Address", Some("Must be https, or a server on this Mac."), |ui| text_setting(ui, &theme, &mut form.url, "https://", 300.0, false));
            row(ui, &theme, "Sign-in", Some(form.auth.description()), |ui| {
                let opts: Vec<(McpAuth, &str)> = [McpAuth::OAuth, McpAuth::Bearer, McpAuth::None].iter().map(|a| (*a, a.label())).collect();
                components::select(ui, &theme, "mcp-auth", &mut form.auth, &opts, 300.0);
            });
            if form.auth == McpAuth::Bearer {
                row(ui, &theme, "Access token", Some("Goes straight to your Keychain."), |ui| text_setting(ui, &theme, &mut form.token, "Token", 300.0, true));
            }
            row(ui, &theme, "Extra headers", Some("Optional. One per line, as Name: value. Values go to your Keychain."), |ui| {
                multiline(ui, &theme, &mut form.headers, "X-Workspace: value", 300.0);
            });
        }
        McpTransport::Stdio => {
            row(ui, &theme, "Command", Some("The program to run."), |ui| text_setting(ui, &theme, &mut form.command, "Command", 300.0, false));
            row(ui, &theme, "Arguments", Some("Separated by spaces."), |ui| text_setting(ui, &theme, &mut form.args, "Arguments", 300.0, false));
            row(ui, &theme, "Environment", Some("Optional. One per line, as NAME=value. Values go to your Keychain."), |ui| {
                multiline(ui, &theme, &mut form.env, "NAME=value", 300.0);
            });
        }
    }
    let ready = !form.name.trim().is_empty()
        && match form.transport {
            McpTransport::Http => !form.url.trim().is_empty() && (form.auth != McpAuth::Bearer || !form.token.trim().is_empty()),
            McpTransport::Stdio => !form.command.trim().is_empty(),
        };
    let mut submit = false;
    group_custom(ui, &theme, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            submit = ui.add_enabled_ui(ready, |ui| components::button(ui, &theme, ButtonSpec::new("Add server").icon(Icon::Plus).kind(ButtonKind::Primary).height(28.0))).inner.clicked();
        });
    });
    if submit && ready {
        match add_custom_server(app) {
            Ok(config) => {
                app.show_toast(ToastKind::Success, format!("Added {}", config.name), None);
                match config.auth {
                    McpAuth::OAuth => app.services.sign_in_mcp(&handle, ui.ctx(), config),
                    _ => app.services.test_mcp(&handle, ui.ctx(), config),
                }
            }
            Err(e) => app.show_toast(ToastKind::Error, "Could not add the server".into(), Some(e)),
        }
    }

    section(ui, &theme, "Language tools", Some("Formatters and language servers Palm found on this Mac."));
    for (name, found) in [
        ("rust-analyzer", crate::native::command_exists("rust-analyzer")),
        ("swift-format", crate::native::command_exists("swift-format")),
        ("prettier", crate::native::command_exists("prettier")),
        ("gofmt", crate::native::command_exists("gofmt")),
        ("black", crate::native::command_exists("black")),
        ("lldb-dap", crate::native::command_exists("lldb-dap") || std::path::Path::new("/usr/bin/lldb-dap").exists()),
    ] {
        row(ui, &theme, name, None, |ui| status_tag(ui, &theme, if found { "Available" } else { "Not found" }, found));
    }
}

fn multiline(ui: &mut egui::Ui, theme: &Theme, value: &mut String, hint: &str, width: f32) {
    let c = &theme.colors;
    egui::Frame::new()
        .fill(c.input)
        .stroke(Stroke::new(1.0_f32, c.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(value)
                    .frame(false)
                    .font(theme::mono(12.0))
                    .text_color(c.text)
                    .hint_text(egui::RichText::new(hint).font(theme::mono(12.0)).color(c.text_tertiary))
                    .desired_rows(2)
                    .desired_width(width - 18.0),
            );
        });
}

/// Build a server from the form. Secret values go to the Keychain first; the
/// settings file gets only their names.
fn add_custom_server(app: &mut PalmApp) -> Result<McpServerConfig, String> {
    let form = &app.settings_ui.pages.mcp;
    let name = form.name.trim().to_string();
    let mut config = McpServerConfig { id: server_id(&name, &app.store.settings.mcp), name, transport: form.transport, enabled: true, ..McpServerConfig::default() };
    let mut secrets = Secrets::default();
    match form.transport {
        McpTransport::Http => {
            let url = form.url.trim().to_string();
            let parsed = url::Url::parse(&url).map_err(|_| "That address is not a valid URL.".to_string())?;
            let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]" | "::1"));
            if parsed.scheme() != "https" && !(parsed.scheme() == "http" && local) {
                return Err("Use an https address, or a server on this Mac. Palm does not send sign-ins over plain http.".into());
            }
            config.url = url;
            config.auth = form.auth;
            if form.auth == McpAuth::Bearer {
                secrets.bearer = form.token.trim().to_string();
            }
            secrets.headers = parse_pairs(&form.headers, ':')?;
            config.header_names = secrets.headers.keys().cloned().collect();
        }
        McpTransport::Stdio => {
            config.command = form.command.trim().to_string();
            config.args = form.args.split_whitespace().map(str::to_string).collect();
            secrets.env = parse_pairs(&form.env, '=')?;
            config.env_names = secrets.env.keys().cloned().collect();
        }
    }
    if !secrets.is_empty() {
        secrets.save(&config.id)?;
    }
    app.store.settings.mcp.push(config.clone());
    app.store.dirty = true;
    app.settings_ui.pages.mcp = McpForm { transport: config.transport, auth: config.auth, ..McpForm::default() };
    Ok(config)
}

// ───────────────────────── Local agents ─────────────────────────

pub(super) fn local_agents(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let handle = app.rt.handle().clone();
    let probing = app.services.probing;

    let mut recheck = false;
    section_with_action(ui, &theme, "On this Mac", None, |ui| {
        if probing {
            components::draw_spinner(ui, &theme, 14.0);
        } else if components::button(ui, &theme, ButtonSpec::new("Re-check").icon(Icon::Refresh).kind(ButtonKind::Ghost).height(28.0)).clicked() {
            recheck = true;
        }
    });
    enum Act {
        Open,
        Toggle(bool),
        Remove,
    }
    let mut act: Option<(CliAgent, Act)> = None;
    for agent in CliAgent::ALL {
        let status = app.services.agent(agent);
        let added = app.store.provider(agent.id()).map(|p| p.enabled);
        let detail = match (&status.version, status.installed(), status.signed_in, &status.account) {
            (_, false, ..) if probing => "Looking…".to_string(),
            (_, false, ..) => format!("Not installed · Palm looks for the {} command", agent.binary()),
            (v, true, Some(false), _) => format!("{} · signed out", v.as_deref().map(|v| format!("Version {v}")).unwrap_or_else(|| "Installed".into())),
            (v, true, _, account) => {
                let mut parts = vec![v.as_deref().map(|v| format!("Version {v}")).unwrap_or_else(|| "Installed".into())];
                parts.extend(account.clone());
                parts.join(" · ")
            }
        };
        row(ui, &theme, agent.name(), Some(&detail), |ui| {
            match (status.installed(), status.signed_in, added) {
                // One word a button; the line under the name says the state.
                (false, ..) => {
                    if components::button(ui, &theme, ButtonSpec::new("Install").kind(ButtonKind::Ghost).height(28.0)).clicked() {
                        act = Some((agent, Act::Open));
                    }
                }
                (true, Some(false), _) => {
                    if components::button(ui, &theme, ButtonSpec::new("Login").kind(ButtonKind::Primary).height(28.0)).clicked() {
                        act = Some((agent, Act::Open));
                    }
                }
                (true, _, None) => {
                    if components::button(ui, &theme, ButtonSpec::new("Add").kind(ButtonKind::Primary).height(28.0)).clicked() {
                        act = Some((agent, Act::Open));
                    }
                }
                (true, _, Some(enabled)) => {
                    if components::icon_button(ui, &theme, Icon::Trash, 28.0, false).on_hover_text("Remove from Palm. The tool and its sign-in stay as they are.").clicked() {
                        act = Some((agent, Act::Remove));
                    }
                    let mut on = enabled;
                    if components::toggle(ui, &theme, &mut on).on_hover_text("Show in the model picker").clicked() {
                        act = Some((agent, Act::Toggle(on)));
                    }
                    if components::button(ui, &theme, ButtonSpec::new("Account").kind(ButtonKind::Ghost).height(28.0)).clicked() {
                        act = Some((agent, Act::Open));
                    }
                }
            }
        });
    }
    note(ui, &theme, "Palm runs each tool with the sign-in it already holds. Signing in and out happens in the tool itself; Palm never reads or stores those tokens.");

    let connected: Vec<(CliAgent, Vec<(String, String)>, String, Reasoning)> = CliAgent::ALL
        .into_iter()
        .filter_map(|agent| {
            let p = app.store.provider(agent.id())?;
            Some((agent, p.models.iter().map(|m| (m.id.clone(), m.name.clone())).collect(), p.default_model.clone(), p.default_reasoning))
        })
        .collect();
    if !connected.is_empty() {
        section(ui, &theme, "Defaults", Some("The model each agent starts on. Its own choice lets the tool decide."));
        for (agent, models, current, _) in &connected {
            row(ui, &theme, agent.name(), Some(match models.len() {
                1 => "1 model".to_string(),
                n => format!("{n} models"),
            }.as_str()), |ui| {
                if let Some(model) = model_select(ui, &theme, agent.id(), models, current, 280.0) {
                    if let Some(p) = app.store.provider_mut(agent.id()) {
                        p.default_model = model.clone();
                    }
                    if app.store.settings.ai.default_provider == agent.id() {
                        app.store.settings.ai.default_model = model;
                    }
                    app.store.dirty = true;
                }
            });
        }
    }

    section(ui, &theme, "Signing out", Some("To switch accounts, sign out in the tool, then sign in again. Copy the command and run it in Terminal."));
    let mut copy = None;
    for agent in CliAgent::ALL {
        if !app.services.agent(agent).installed() {
            continue;
        }
        let command = cli_agent::logout_command(agent);
        let detail = match cli_agent::logout_note(agent) {
            Some(note) => format!("{command}, {note}"),
            None => command.to_string(),
        };
        row(ui, &theme, agent.name(), Some(&detail), |ui| {
            if components::button(ui, &theme, ButtonSpec::new("Copy").icon(Icon::Copy).kind(ButtonKind::Ghost).height(28.0)).clicked() {
                copy = Some(command.to_string());
            }
        });
    }
    if let Some(command) = copy {
        ui.ctx().copy_text(command);
        app.show_toast(ToastKind::Info, "Copied".into(), None);
    }

    if recheck {
        app.services.probe_agents(&handle, ui.ctx());
    }
    match act {
        Some((agent, Act::Open)) => app.pending_dialog = Some(Dialog::connect_to(Account::Agent(agent))),
        Some((agent, Act::Toggle(on))) => {
            if let Some(p) = app.store.provider_mut(agent.id()) {
                p.enabled = on;
            }
            app.repair_default_model();
            app.store.dirty = true;
        }
        Some((agent, Act::Remove)) => remove_provider(app, agent.id()),
        None => {}
    }
}

// ───────────────────────── Usage ─────────────────────────

pub(super) fn usage_page(app: &mut PalmApp, ui: &mut egui::Ui) {
    let theme = app.theme.clone();
    let c = theme.colors.clone();
    let pages = &mut app.settings_ui.pages;

    let revision = usage::revision();
    let fresh = matches!(&pages.usage_cache, Some((r, d, _)) if *r == revision && *d == pages.usage_days);
    if !fresh {
        let summary = usage::summarise(&usage::entries(), pages.usage_days, chrono::Local::now().date_naive());
        pages.usage_cache = Some((revision, pages.usage_days, summary));
    }
    let summary = pages.usage_cache.as_ref().map(|(_, _, s)| s.clone()).unwrap_or_default();
    let totals = &summary.totals;

    section_with_action(ui, &theme, "Totals", None, |ui| {
        components::segmented(ui, &theme, &mut pages.usage_days, &[(7, "7 days"), (30, "30 days"), (90, "90 days")]);
    });
    let breakdown = format!(
        "{} in · {} out · {} reasoning · {} read from cache",
        usage::compact(totals.input),
        usage::compact(totals.output),
        usage::compact(totals.reasoning),
        usage::compact(totals.cached)
    );
    row(ui, &theme, "Tokens", Some(&breakdown), |ui| value_text(ui, &theme, &usage::compact(totals.tokens())));
    let cost_detail = match totals.unpriced {
        0 => "From each provider's published prices. Your invoice is the final word.".to_string(),
        1 => "1 run had no published price and is not counted. Subscription runs are covered by your plan.".to_string(),
        n => format!("{n} runs had no published price and are not counted. Subscription runs are covered by your plan."),
    };
    let cost = if totals.unpriced > 0 && totals.cost > 0.0 { format!("{} or more", usage::dollars(totals.cost)) } else { usage::dollars(totals.cost) };
    row(ui, &theme, "Estimated cost", Some(&cost_detail), |ui| value_text(ui, &theme, &cost));
    let time = match totals.seconds {
        s if s >= 3600.0 => format!("{:.1} hours of agent time", s / 3600.0),
        s if s >= 60.0 => format!("{:.0} minutes of agent time", s / 60.0),
        s => format!("{s:.0} seconds of agent time"),
    };
    row(ui, &theme, "Runs", Some(&time), |ui| value_text(ui, &theme, &totals.runs.to_string()));

    section(ui, &theme, "By day", None);
    group_custom(ui, &theme, |ui| {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 132.0), Sense::hover());
        let peak = summary.days.iter().map(|(_, t)| t.tokens()).max().unwrap_or(0);
        let plot = Rect::from_min_max(egui::pos2(rect.left(), rect.top() + 6.0), egui::pos2(rect.right(), rect.bottom() - 20.0));
        ui.painter().hline(plot.x_range(), plot.bottom(), Stroke::new(1.0_f32, c.hairline));
        if peak == 0 {
            ui.painter().text(plot.center(), egui::Align2::CENTER_CENTER, "No runs in this range yet.", theme::body(12.0), c.text_tertiary);
            return;
        }
        let n = summary.days.len().max(1) as f32;
        let slot = plot.width() / n;
        let bar_w = (slot - 2.0).clamp(1.5, 18.0);
        for (i, (day, t)) in summary.days.iter().enumerate() {
            let x = plot.left() + slot * (i as f32 + 0.5);
            let column = Rect::from_min_max(egui::pos2(x - slot / 2.0, plot.top()), egui::pos2(x + slot / 2.0, plot.bottom()));
            let response = ui.interact(column, ui.id().with(("palm-usage-day", i)), Sense::hover());
            if t.tokens() > 0 {
                let h = (t.tokens() as f32 / peak as f32 * plot.height()).max(2.0);
                let bar = Rect::from_min_max(egui::pos2(x - bar_w / 2.0, plot.bottom() - h), egui::pos2(x + bar_w / 2.0, plot.bottom()));
                let color = if response.hovered() { c.text } else { theme.alpha(c.text, 150) };
                ui.painter().rect_filled(bar, CornerRadius { nw: 2, ne: 2, sw: 0, se: 0 }, color);
            }
            response.on_hover_text(format!(
                "{}\n{} tokens · {} run{} · {}",
                day.format("%a %-d %b"),
                usage::compact(t.tokens()),
                t.runs,
                if t.runs == 1 { "" } else { "s" },
                usage::dollars(t.cost)
            ));
        }
        if let (Some((first, _)), Some((last, _))) = (summary.days.first(), summary.days.last()) {
            ui.painter().text(egui::pos2(plot.left(), rect.bottom() - 7.0), egui::Align2::LEFT_CENTER, first.format("%-d %b").to_string(), theme::body(11.0), c.text_tertiary);
            ui.painter().text(egui::pos2(plot.right(), rect.bottom() - 7.0), egui::Align2::RIGHT_CENTER, last.format("%-d %b").to_string(), theme::body(11.0), c.text_tertiary);
            ui.painter().text(egui::pos2(plot.center().x, rect.bottom() - 7.0), egui::Align2::CENTER_CENTER, format!("Peak {} tokens", usage::compact(peak)), theme::body(11.0), c.text_tertiary);
        }
    });

    section(ui, &theme, "By model", None);
    if summary.models.is_empty() {
        group_custom(ui, &theme, |ui| small(ui, &theme, "Nothing yet. Each agent run is counted here once it finishes."));
    }
    for model in &summary.models {
        let t = &model.totals;
        let detail = format!("{} · {} run{} · {} in · {} out", model.provider_name, t.runs, if t.runs == 1 { "" } else { "s" }, usage::compact(t.input), usage::compact(t.output + t.reasoning));
        let value = if t.unpriced == t.runs { usage::compact(t.tokens()) } else { format!("{} · {}", usage::compact(t.tokens()), usage::dollars(t.cost)) };
        row(ui, &theme, &model.model, Some(&detail), |ui| value_text(ui, &theme, &value));
    }

    section(ui, &theme, "History", Some("Kept on this Mac in Application Support. It holds counts and model names only, never your messages."));
    let mut clear = false;
    row(ui, &theme, "Clear usage history", Some("Removes every recorded run. This cannot be undone."), |ui| {
        let empty = summary.models.is_empty() && usage::entries().is_empty();
        clear = ui.add_enabled_ui(!empty, |ui| components::button(ui, &theme, ButtonSpec::new("Clear…").kind(ButtonKind::Danger).height(28.0))).inner.clicked();
    });
    if clear {
        match usage::clear() {
            Ok(()) => app.show_toast(ToastKind::Info, "Usage history cleared".into(), None),
            Err(e) => app.show_toast(ToastKind::Error, e, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_parse_and_reject_malformed_lines() {
        let env = parse_pairs("GITHUB_TOKEN=abc=def\n\n  REGION = eu \n", '=').unwrap();
        assert_eq!(env.get("GITHUB_TOKEN").map(String::as_str), Some("abc=def"));
        assert_eq!(env.get("REGION").map(String::as_str), Some("eu"));
        let headers = parse_pairs("X-Workspace: team: one", ':').unwrap();
        assert_eq!(headers.get("X-Workspace").map(String::as_str), Some("team: one"));
        assert!(parse_pairs("no separator", '=').is_err());
        assert!(parse_pairs("=value", '=').is_err());
        assert!(parse_pairs("two words=value", '=').is_err());
        assert!(parse_pairs("", '=').unwrap().is_empty());
    }

    #[test]
    fn server_ids_are_readable_and_unique() {
        let taken = vec![McpServerConfig { id: "my-server".into(), ..McpServerConfig::default() }];
        assert_eq!(server_id("My  Server!", &taken), "my-server-2");
        assert_eq!(server_id("GitHub", &taken), "github");
        assert_eq!(server_id("***", &taken), "server");
    }
}
