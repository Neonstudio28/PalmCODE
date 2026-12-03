//! Adding an account: the chooser of everything Palm can connect, and the
//! card for each kind (an API key, a custom endpoint, or a subscription
//! through its vendor's own command-line agent).

use std::collections::{BTreeMap, HashSet};

use eframe::egui;
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::ai::catalog;
use crate::ai::cli_agent::{self, Status};
use crate::ai::types::{CliAgent, ProviderConfig};
use crate::services::Problem;
use crate::theme::{self, Theme};
use crate::ui::components::{self, ButtonKind, ButtonSpec};
use crate::ui::icon::Icon;

/// Something you can add an account for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Account {
    /// A provider from the catalog, by its id, connected with an API key.
    Api(String),
    /// Any endpoint that speaks the OpenAI chat API.
    Custom,
    /// A subscription, through its vendor's command-line agent.
    Agent(CliAgent),
    /// OpenCode's free models, set up with one click.
    Free,
}

impl Account {
    /// The account a connected provider belongs to.
    pub fn of(config: &ProviderConfig) -> Account {
        if config.id == cli_agent::FREE_ID {
            return Account::Free;
        }
        match config.agent {
            Some(agent) => Account::Agent(agent),
            None if config.catalog.is_empty() => Account::Custom,
            None => Account::Api(config.catalog.clone()),
        }
    }

    pub fn name(&self) -> String {
        match self {
            Account::Api(id) => catalog::provider(id).map(|p| p.name.clone()).unwrap_or_else(|| id.clone()),
            Account::Custom => "Custom endpoint".to_string(),
            Account::Agent(agent) => agent.name().to_string(),
            Account::Free => cli_agent::FREE_NAME.to_string(),
        }
    }

    pub fn icon(&self) -> Icon {
        match self {
            Account::Api(id) => Icon::for_id(id),
            Account::Custom => Icon::Cpu,
            Account::Agent(agent) => Icon::for_id(agent.id()),
            Account::Free => Icon::LogoOpenCode,
        }
    }
}

/// What the user has typed into a connect card.
#[derive(Debug, Clone, Default)]
pub struct ConnectForm {
    pub key: String,
    /// Custom endpoints only.
    pub name: String,
    pub base_url: String,
    /// Values for the catalog entry's extra fields, by their option key.
    pub fields: BTreeMap<String, String>,
    /// Why the last check failed.
    pub error: Option<Problem>,
    /// The provider being edited, when replacing a key rather than adding.
    pub editing: Option<String>,
}

impl ConnectForm {
    /// A form for replacing the key of a connected provider.
    pub fn editing(config: &ProviderConfig) -> Self {
        Self {
            name: config.name.clone(),
            base_url: config.base_url.clone(),
            fields: config.options.clone(),
            editing: Some(config.id.clone()),
            ..Self::default()
        }
    }
}

/// A rounded tile holding a provider mark, as in account lists.
pub fn logo_tile(ui: &egui::Ui, theme: &Theme, rect: Rect, icon: Icon) {
    let c = &theme.colors;
    ui.painter().rect(rect, CornerRadius::same(8), theme.alpha(c.text, 12), Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    icon.paint(ui.painter(), rect.shrink(rect.width() * 0.25), c.text, 1.5);
}

/// The "+ Add account" button. Returns true when pressed.
pub fn add_account_button(ui: &mut egui::Ui, theme: &Theme) -> bool {
    components::button(ui, theme, ButtonSpec::new("Add account").icon(Icon::Plus).height(28.0)).clicked()
}

// ───────────────────────── Chooser ─────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum ChooserRow {
    Heading(&'static str),
    Item {
        account: Account,
        name: String,
        detail: String,
        /// Why this cannot be connected, when it cannot.
        unsupported: Option<String>,
        connected: bool,
    },
}

/// Every account, grouped and filtered. Pure, so the list is testable.
pub fn chooser_rows(query: &str, connected: &HashSet<Account>) -> Vec<ChooserRow> {
    let query = query.trim().to_lowercase();
    let matches = |name: &str, id: &str, extra: &str| {
        query.is_empty() || name.to_lowercase().contains(&query) || id.to_lowercase().contains(&query) || extra.to_lowercase().contains(&query)
    };
    let mut rows = Vec::new();
    let mut section = |title: &'static str, items: Vec<ChooserRow>| {
        if !items.is_empty() {
            rows.push(ChooserRow::Heading(title));
            rows.extend(items);
        }
    };

    if matches(cli_agent::FREE_NAME, "free", "opencode quota no key no cost") {
        section(
            "Free",
            vec![ChooserRow::Item {
                connected: connected.contains(&Account::Free),
                account: Account::Free,
                name: cli_agent::FREE_NAME.to_string(),
                detail: "Through OpenCode · no key".to_string(),
                unsupported: None,
            }],
        );
    }

    let subscriptions: Vec<ChooserRow> = CliAgent::ALL
        .into_iter()
        .filter(|agent| {
            let extra = format!("{} subscription account {} {}", agent.account(), agent.binary(), agent.catalog_id().unwrap_or(""));
            matches(agent.name(), agent.id(), &extra)
        })
        .map(|agent| {
            let account = Account::Agent(agent);
            ChooserRow::Item {
                connected: connected.contains(&account),
                account,
                name: agent.name().to_string(),
                detail: match agent {
                    CliAgent::OpenCode => "OpenCode account · free models".to_string(),
                    other => other.account().to_string(),
                },
                unsupported: None,
            }
        })
        .collect();
    section("Subscriptions", subscriptions);

    let item = |p: &catalog::CatalogProvider| {
        let account = Account::Api(p.id.clone());
        ChooserRow::Item {
            connected: connected.contains(&account),
            account,
            name: p.name.clone(),
            detail: match (&p.unsupported, p.models.len()) {
                (Some(_), _) => "Not available yet".to_string(),
                (None, 1) => "1 model".to_string(),
                (None, n) => format!("{n} models"),
            },
            unsupported: p.unsupported.clone(),
        }
    };
    let popular: Vec<ChooserRow> = catalog::popular().into_iter().filter(|p| matches(&p.name, &p.id, "")).map(item).collect();
    section("Popular", popular);

    let mut custom = Vec::new();
    if matches("Custom endpoint", "custom", "openai compatible local ollama lm studio vllm self-hosted") {
        custom.push(ChooserRow::Item {
            connected: false,
            account: Account::Custom,
            name: "Custom endpoint".to_string(),
            detail: "Any OpenAI-compatible server".to_string(),
            unsupported: None,
        });
    }
    section("Your own", custom);

    // A catalog entry Palm reaches only through a subscription's own tool
    // (GitHub Copilot) is offered once, under Subscriptions.
    let through_agent = |p: &catalog::CatalogProvider| CliAgent::ALL.iter().any(|a| a.catalog_id() == Some(p.id.as_str()));
    let mut rest: Vec<&catalog::CatalogProvider> = catalog::providers()
        .iter()
        .filter(|p| p.popular.is_none() && !through_agent(p) && matches(&p.name, &p.id, ""))
        .collect();
    rest.sort_by_key(|p| (p.unsupported.is_some(), p.name.to_lowercase()));
    section("All providers", rest.into_iter().map(item).collect());
    rows
}

const CHOOSER_ROW_H: f32 = 34.0;

/// The searchable list of every account. Returns the one picked.
pub fn chooser(ui: &mut egui::Ui, theme: &Theme, width: f32, search: &mut String, connected: &HashSet<Account>, focus: bool) -> Option<Account> {
    let c = &theme.colors;
    // Search box.
    let (bar, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    ui.painter().rect(bar, CornerRadius::same(8), theme.alpha(c.text, 10), Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    Icon::Search.paint(ui.painter(), Rect::from_center_size(egui::pos2(bar.left() + 16.0, bar.center().y), Vec2::splat(14.0)), c.text_tertiary, 1.6);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(egui::pos2(bar.left() + 32.0, bar.top() + 7.0), egui::pos2(bar.right() - 8.0, bar.bottom() - 5.0))));
    let field = inner.add(
        egui::TextEdit::singleline(search)
            .frame(false)
            .font(theme::body(13.0))
            .text_color(c.text)
            .hint_text(egui::RichText::new("Search providers").font(theme::body(13.0)).color(c.text_tertiary))
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::ZERO),
    );
    if focus {
        field.request_focus();
    }
    ui.add_space(8.0);

    let rows = chooser_rows(search, connected);
    let mut pick = None;
    if rows.is_empty() {
        let (r, _) = ui.allocate_exact_size(Vec2::new(width, 120.0), Sense::hover());
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "No provider matches that search.", theme::body(12.5), c.text_tertiary);
        return None;
    }
    let max_h = (ui.ctx().screen_rect().height() - 330.0).clamp(180.0, 408.0);
    egui::ScrollArea::vertical().id_salt("palm-connect-chooser").max_height(max_h).auto_shrink([false, true]).show_rows(ui, CHOOSER_ROW_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.set_width(width);
        for row in &rows[range] {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, CHOOSER_ROW_H), Sense::hover());
            match row {
                ChooserRow::Heading(title) => {
                    ui.painter().text(egui::pos2(rect.left() + 8.0, rect.bottom() - 10.0), egui::Align2::LEFT_CENTER, *title, theme::medium(11.0), c.text_tertiary);
                }
                ChooserRow::Item { account, name, detail, unsupported, connected } => {
                    let rect = rect.shrink2(Vec2::new(0.0, 1.0));
                    let enabled = unsupported.is_none();
                    let sense = if enabled { Sense::click() } else { Sense::hover() };
                    let response = ui.interact(rect, egui::Id::new(("palm-connect-row", account)), sense);
                    let response = if enabled { components::pointer(response, theme) } else { response };
                    let t = if enabled { components::hover_t(ui, theme, &response) } else { 0.0 };
                    if t > 0.0 {
                        ui.painter().rect_filled(rect, CornerRadius::same(7), theme.alpha(c.hover, (255.0 * t) as u8));
                    }
                    let ink = if enabled { c.text } else { c.text_tertiary };
                    let logo = Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(16.0));
                    account.icon().paint(ui.painter(), logo, if enabled { theme.mix(c.text_secondary, c.text, t) } else { c.text_tertiary }, 1.5);
                    let mut right = rect.right() - 10.0;
                    if *connected {
                        ui.painter().circle_filled(egui::pos2(right - 3.0, rect.center().y), 3.0, c.success);
                        right -= 14.0;
                    }
                    let dg = ui.painter().layout_no_wrap(detail.clone(), theme::body(11.5), c.text_tertiary);
                    let dx = right - dg.size().x;
                    ui.painter().galley(egui::pos2(dx, rect.center().y - dg.size().y / 2.0), dg, c.text_tertiary);
                    let g = components::elided(ui, name, theme::body(13.0), ink, dx - 12.0 - (logo.right() + 10.0));
                    ui.painter().galley(egui::pos2(logo.right() + 10.0, rect.center().y - g.size().y / 2.0), g, ink);
                    let response = match (unsupported, connected) {
                        (Some(reason), _) => response.on_hover_text(reason.as_str()),
                        (None, true) => response.on_hover_text("Connected. Choose to replace its key."),
                        _ => response,
                    };
                    if enabled && response.clicked() {
                        pick = Some(account.clone());
                    }
                }
            }
        }
    });
    pick
}

// ───────────────────────── Cards ─────────────────────────

/// What a card asks its host to do.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectAction {
    Cancel,
    Back,
    /// Check the key with the provider, then save it.
    Connect,
    /// Save without a successful check.
    SaveAnyway,
    SignIn(CliAgent),
    Recheck,
    Copy(String),
    AddAgent(CliAgent),
    /// Install OpenCode if needed and add the free models.
    SetUpFree,
}

fn card_header(ui: &mut egui::Ui, theme: &Theme, icon: Icon, title: &str, subtitle: &str) {
    let c = &theme.colors;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (tile, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
        logo_tile(ui, theme, tile, icon);
        ui.label(egui::RichText::new(title).font(theme::display(16.0)).color(c.text));
    });
    ui.add_space(8.0);
    ui.add(egui::Label::new(egui::RichText::new(subtitle).font(theme::body(12.5)).color(c.text_secondary)).wrap());
    ui.add_space(18.0);
}

fn field_label(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::medium(12.0)).color(theme.colors.text_secondary));
    ui.add_space(6.0);
}

fn rule(ui: &mut egui::Ui, theme: &Theme, width: f32) {
    ui.add_space(18.0);
    let (rule, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().hline(rule.x_range(), rule.center().y, Stroke::new(1.0_f32, theme.colors.hairline));
    ui.add_space(14.0);
}

/// A secret field with a show/hide eye inside its right edge.
fn secret_field(ui: &mut egui::Ui, theme: &Theme, width: f32, value: &mut String, hint: &str, salt: egui::Id) -> egui::Response {
    let c = &theme.colors;
    let mut reveal = ui.data(|d| d.get_temp::<bool>(salt)).unwrap_or(false);
    let (field_rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    let mut field_ui = ui.new_child(egui::UiBuilder::new().max_rect(field_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let field = components::text_field(&mut field_ui, theme, value, hint, width, true, !reveal);
    let eye_rect = Rect::from_center_size(egui::pos2(field_rect.right() - 16.0, field_rect.center().y), Vec2::splat(22.0));
    let eye = components::pointer(ui.interact(eye_rect, salt.with("eye"), Sense::click()), theme);
    let eye_col = if eye.hovered() { c.text } else { c.text_tertiary };
    (if reveal { Icon::EyeOff } else { Icon::Eye }).paint(ui.painter(), eye_rect.shrink(4.0), eye_col, 1.5);
    if eye.on_hover_text(if reveal { "Hide" } else { "Show" }).clicked() {
        reveal = !reveal;
        ui.data_mut(|d| d.insert_temp(salt, reveal));
    }
    field
}

/// The host a URL points at, for telling the user where their key goes.
fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default()
}

/// The card for an API key (a catalog provider) or a custom endpoint.
pub fn key_card(ui: &mut egui::Ui, theme: &Theme, width: f32, account: &Account, form: &mut ConnectForm, back: bool, checking: bool) -> Option<ConnectAction> {
    let c = &theme.colors;
    let entry = match account {
        Account::Api(id) => catalog::provider(id),
        _ => None,
    };
    let custom = *account == Account::Custom;
    let local = entry.is_some_and(|e| e.is_local());
    let name = account.name();
    let salt = egui::Id::new(("palm-connect-card", account));
    let mut out = None;
    let mut submit = false;

    let subtitle = match entry {
        _ if custom => "Any server that speaks the OpenAI chat API: Ollama, LM Studio, vLLM, or your own.".to_string(),
        Some(e) if local => format!("{} runs on this Mac at {}. No key is needed.", e.name, host_of(&e.url)),
        Some(e) => {
            let filled = catalog::fill_template(&e.url, &form.fields);
            let host = host_of(&filled);
            if host.is_empty() || host.contains("${") || !catalog::missing_fields(&filled).is_empty() {
                format!("Threads on {name} models run on this account, billed by {name}.")
            } else {
                format!("Threads on {name} models run on this account. Palm sends requests straight to {host}.")
            }
        }
        None => String::new(),
    };
    card_header(ui, theme, account.icon(), &format!("{} {name}", if form.editing.is_some() { "Update" } else { "Connect" }), &subtitle);

    let first_frame = ui.data(|d| d.get_temp::<bool>(salt.with("focused")).is_none());
    let mut focus_next = first_frame;
    let mut focus = |r: &egui::Response| {
        if focus_next {
            r.request_focus();
            focus_next = false;
        }
    };
    let entered = |ui: &egui::Ui, r: &egui::Response| r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

    if custom {
        field_label(ui, theme, "Name");
        let r = components::text_field(ui, theme, &mut form.name, "My server", width, false, false);
        focus(&r);
        submit |= entered(ui, &r);
        ui.add_space(14.0);
        field_label(ui, theme, "Base URL");
        let r = components::text_field(ui, theme, &mut form.base_url, "http://localhost:11434/v1", width, true, false);
        submit |= entered(ui, &r);
        ui.add_space(14.0);
    }
    if let Some(e) = entry {
        for f in &e.fields {
            field_label(ui, theme, &f.label);
            let value = form.fields.entry(f.env.clone()).or_default();
            let r = components::text_field(ui, theme, value, &f.env, width, true, false);
            focus(&r);
            submit |= entered(ui, &r);
            ui.add_space(14.0);
        }
    }

    let key_optional = custom || local;
    field_label(ui, theme, if key_optional { "API key (optional)" } else { "API key" });
    let hint = entry.map(|e| e.env.as_str()).filter(|e| !e.is_empty()).unwrap_or("Paste the key");
    let r = secret_field(ui, theme, width, &mut form.key, hint, salt.with("reveal"));
    focus(&r);
    submit |= entered(ui, &r);
    if first_frame {
        ui.data_mut(|d| d.insert_temp(salt.with("focused"), true));
    }

    ui.add_space(10.0);
    let helper = if key_optional {
        "If you enter a key, it is encrypted in your macOS Keychain. Palm never writes it to a file or a log."
    } else {
        "Checked with the provider, then encrypted in your macOS Keychain. Palm never writes it to a file or a log, and never shows it again."
    };
    ui.add(egui::Label::new(egui::RichText::new(helper).font(theme::body(11.5)).color(c.text_tertiary)).wrap());

    if let Some(problem) = &form.error {
        ui.add_space(12.0);
        egui::Frame::new()
            .fill(theme.alpha(c.danger, 20))
            .stroke(Stroke::new(1.0_f32, theme.alpha(c.danger, 70)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(11, 9))
            .show(ui, |ui| {
                ui.set_width(width - 22.0);
                ui.add(egui::Label::new(egui::RichText::new(&problem.title).font(theme::medium(12.5)).color(c.danger)).wrap());
                if let Some(detail) = problem.detail.as_ref().filter(|d| !d.trim().is_empty()) {
                    ui.add_space(3.0);
                    ui.add(egui::Label::new(egui::RichText::new(detail).font(theme::body(11.5)).color(c.text_secondary)).wrap());
                }
                ui.add_space(4.0);
                let advice = if problem.rejected {
                    "Check that the key is complete and belongs to this provider. Nothing was saved."
                } else {
                    "Nothing was saved. You can try again, or save the key without the check."
                };
                ui.add(egui::Label::new(egui::RichText::new(advice).font(theme::body(11.5)).color(c.text_tertiary)).wrap());
            });
    }

    rule(ui, theme, width);
    let fields_ready = entry.is_none_or(|e| e.fields.iter().all(|f| form.fields.get(&f.env).is_some_and(|v| !v.trim().is_empty())));
    let ready = !checking
        && fields_ready
        && (key_optional || !form.key.trim().is_empty())
        && (!custom || (!form.base_url.trim().is_empty() && !form.name.trim().is_empty()));
    ui.allocate_ui_with_layout(Vec2::new(width, 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let label = if checking { "Checking…" } else if form.editing.is_some() { "Update" } else { "Connect" };
        let save = ui.add_enabled_ui(ready, |ui| components::button(ui, theme, ButtonSpec::new(label).kind(ButtonKind::Primary).height(30.0)));
        if save.inner.clicked() {
            out = Some(ConnectAction::Connect);
        }
        if checking {
            components::draw_spinner(ui, theme, 14.0);
        } else if form.error.is_some() && ready && components::button(ui, theme, ButtonSpec::new("Save anyway").kind(ButtonKind::Ghost).height(30.0)).clicked() {
            out = Some(ConnectAction::SaveAnyway);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let label = if back { "Back" } else { "Cancel" };
            if components::button(ui, theme, ButtonSpec::new(label).kind(ButtonKind::Ghost).height(30.0)).clicked() {
                out = Some(if back { ConnectAction::Back } else { ConnectAction::Cancel });
            }
        });
    });
    if submit && ready && out.is_none() {
        out = Some(ConnectAction::Connect);
    }
    if matches!(out, Some(ConnectAction::Back | ConnectAction::Cancel)) {
        ui.data_mut(|d| {
            d.remove::<bool>(salt.with("reveal"));
            d.remove::<bool>(salt.with("focused"));
        });
    }
    out
}

/// One line of an agent's status: a label, and what Palm found.
fn status_line(ui: &mut egui::Ui, theme: &Theme, width: f32, label: &str, value: &str, good: Option<bool>) {
    let c = &theme.colors;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
    ui.painter().text(egui::pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, label, theme::body(12.5), c.text_secondary);
    let color = match good {
        Some(true) => c.success,
        Some(false) => c.warning,
        None => c.text_tertiary,
    };
    let g = components::elided(ui, value, theme::body(12.5), c.text, width - 130.0);
    let x = rect.right() - g.size().x;
    ui.painter().circle_filled(egui::pos2(x - 10.0, rect.center().y), 3.0, color);
    ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, c.text);
}

/// A command the user can copy, in a quiet box.
fn command_box(ui: &mut egui::Ui, theme: &Theme, width: f32, command: &str) -> bool {
    let c = &theme.colors;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(8), theme.alpha(c.text, 10), Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    let g = components::elided(ui, command, theme::mono(12.0), c.text, width - 54.0);
    ui.painter().galley(egui::pos2(rect.left() + 11.0, rect.center().y - g.size().y / 2.0), g, c.text);
    let copy = Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.center().y), Vec2::splat(24.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(copy).layout(egui::Layout::left_to_right(egui::Align::Center)));
    components::icon_button(&mut child, theme, Icon::Copy, 24.0, false).on_hover_text("Copy").clicked()
}

/// The card for a subscription, used through its vendor's own tool.
pub fn agent_card(ui: &mut egui::Ui, theme: &Theme, width: f32, agent: CliAgent, status: &Status, probing: bool, connected: bool, back: bool) -> Option<ConnectAction> {
    let c = &theme.colors;
    let mut out = None;
    let name = agent.name();
    let subtitle = match agent {
        CliAgent::OpenCode => "Use OpenCode's models in Palm, including the free ones it offers. Palm runs OpenCode on this Mac with the sign-in it already holds; your password and tokens never pass through Palm.".to_string(),
        _ => format!(
            "Use your {} in Palm. Palm runs {name} on this Mac with the sign-in it already holds; your password and tokens never pass through Palm.",
            agent.account().to_lowercase()
        ),
    };
    card_header(ui, theme, Icon::for_id(agent.id()), name, &subtitle);

    let installed = status.installed();
    let version = match (&status.version, installed) {
        (Some(v), true) => format!("Version {v}"),
        (None, true) => "Installed".to_string(),
        _ if probing => "Looking…".to_string(),
        _ => "Not installed".to_string(),
    };
    status_line(ui, theme, width, name, &version, if probing && !installed { None } else { Some(installed) });
    if installed {
        let (text, good) = match (status.signed_in, &status.account) {
            (Some(true), Some(account)) => (account.clone(), Some(true)),
            (Some(true), None) => ("Signed in".to_string(), Some(true)),
            (Some(false), _) => ("Signed out".to_string(), Some(false)),
            (None, _) => ("Sign-in not reported".to_string(), None),
        };
        status_line(ui, theme, width, "Account", &text, good);
    }
    ui.add_space(10.0);

    let note = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).font(theme::body(12.0)).color(c.text_tertiary)).wrap());
        ui.add_space(8.0);
    };
    if !installed && !probing {
        match cli_agent::install_command(agent) {
            Some(command) => {
                note(ui, &format!("Install {name} with its own installer, then choose Re-check."));
                if command_box(ui, theme, width, command) {
                    out = Some(ConnectAction::Copy(command.to_string()));
                }
            }
            None => note(ui, &format!("Install {name}, then choose Re-check. Palm looks for the `{}` command.", agent.binary())),
        }
    } else if installed {
        let command = cli_agent::login_command(agent);
        match (agent, status.signed_in) {
            (_, Some(false)) => note(ui, &format!("Sign in with {name} itself. Palm opens it in Terminal and checks again when you come back.")),
            (CliAgent::OpenCode, _) => note(ui, "The free models work without signing in. Sign in to add the models from your OpenCode account and any providers you connect there."),
            (CliAgent::Copilot, None) => note(ui, "Copilot keeps its sign-in in your keychain, where Palm does not look. If you have not run `copilot login` on this Mac, sign in first."),
            (_, None) => note(ui, &format!("{name} does not report whether it is signed in. If a run fails, sign in first.")),
            _ => {}
        }
        if status.signed_in != Some(true) || agent == CliAgent::OpenCode {
            if command_box(ui, theme, width, command) {
                out = Some(ConnectAction::Copy(command.to_string()));
            }
        }
    }

    rule(ui, theme, width);
    ui.allocate_ui_with_layout(Vec2::new(width, 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let signed_out = installed && status.signed_in == Some(false);
        if signed_out {
            if components::button(ui, theme, ButtonSpec::new("Login").kind(ButtonKind::Primary).height(30.0)).clicked() {
                out = Some(ConnectAction::SignIn(agent));
            }
        } else {
            let label = if connected { "Done" } else { "Add" };
            let add = ui.add_enabled_ui(status.ready(), |ui| components::button(ui, theme, ButtonSpec::new(label).kind(ButtonKind::Primary).height(30.0)));
            if add.inner.clicked() {
                out = Some(if connected { ConnectAction::Cancel } else { ConnectAction::AddAgent(agent) });
            }
            let optional_sign_in = installed && (status.signed_in.is_none() || agent == CliAgent::OpenCode);
            if optional_sign_in && components::button(ui, theme, ButtonSpec::new("Login").kind(ButtonKind::Secondary).height(30.0)).clicked() {
                out = Some(ConnectAction::SignIn(agent));
            }
        }
        if probing {
            components::draw_spinner(ui, theme, 14.0);
        } else if components::button(ui, theme, ButtonSpec::new("Re-check").kind(ButtonKind::Ghost).height(30.0)).clicked() {
            out = Some(ConnectAction::Recheck);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let label = if back { "Back" } else { "Cancel" };
            if components::button(ui, theme, ButtonSpec::new(label).kind(ButtonKind::Ghost).height(30.0)).clicked() {
                out = Some(if back { ConnectAction::Back } else { ConnectAction::Cancel });
            }
        });
    });
    out
}

/// What the free-models card needs to know about the setup in progress.
pub struct FreeSetup<'a> {
    pub status: &'a Status,
    pub probing: bool,
    pub busy: bool,
    pub step: Option<&'a str>,
    pub error: Option<&'a str>,
    pub connected: bool,
}

/// The card for OpenCode's free models: one button installs OpenCode when
/// needed, checks it, and adds the free models. They need no key or sign-in.
pub fn free_card(ui: &mut egui::Ui, theme: &Theme, width: f32, setup: &FreeSetup, back: bool) -> Option<ConnectAction> {
    let c = &theme.colors;
    let mut out = None;
    card_header(
        ui,
        theme,
        Icon::LogoOpenCode,
        cli_agent::FREE_NAME,
        "Frontier-class models at no cost, served by OpenCode within its daily free quota. No API key and no account: Palm installs OpenCode, checks it, and adds the models.",
    );

    let status = setup.status;
    let free: Vec<String> = cli_agent::free_provider_config(status)
        .models
        .into_iter()
        .map(|m| m.name.trim_end_matches(" (free)").trim_end_matches(" (Free)").to_string())
        .collect();
    let installed = status.installed();
    let old_major = installed && status.version.as_deref().is_some_and(|v| v.starts_with("0.") || v.starts_with("1."));
    let version = match (&status.version, installed) {
        (Some(v), true) => format!("Version {v}"),
        (None, true) => "Installed".to_string(),
        _ if setup.probing => "Looking…".to_string(),
        _ => "Installed when you click Install".to_string(),
    };
    status_line(ui, theme, width, "OpenCode", &version, if installed { Some(!old_major) } else { None });
    let models_text = match (installed, free.len()) {
        (false, _) => "Listed after setup".to_string(),
        (true, 0) => "None listed right now".to_string(),
        (true, 1) => "1 free model".to_string(),
        (true, n) => format!("{n} free models"),
    };
    status_line(ui, theme, width, "Models", &models_text, if installed { Some(!free.is_empty()) } else { None });
    status_line(ui, theme, width, "Sign-in", "Not needed", Some(true));
    ui.add_space(10.0);

    let note = |ui: &mut egui::Ui, text: &str, color| {
        ui.add(egui::Label::new(egui::RichText::new(text).font(theme::body(12.0)).color(color)).wrap());
        ui.add_space(8.0);
    };
    if !free.is_empty() {
        let shown: Vec<&str> = free.iter().take(6).map(String::as_str).collect();
        let more = free.len().saturating_sub(shown.len());
        let list = if more > 0 { format!("{} and {more} more.", shown.join(", ")) } else { format!("{}.", shown.join(", ")) };
        note(ui, &list, c.text_secondary);
    }
    if old_major {
        note(ui, "This is OpenCode 1. Palm needs OpenCode 2: run `opencode upgrade --major` in Terminal, then choose Re-check.", c.warning);
    }
    if let Some(step) = setup.step.filter(|_| setup.busy) {
        ui.horizontal(|ui| {
            components::draw_spinner(ui, theme, 14.0);
            ui.label(egui::RichText::new(step).font(theme::body(12.0)).color(c.text_secondary));
        });
        ui.add_space(8.0);
    }
    if let Some(error) = setup.error.filter(|_| !setup.busy) {
        note(ui, error, c.danger);
    }
    note(
        ui,
        "OpenCode sets the daily quota. When a model reaches it, switch to another free model or try again later. Prompts go to OpenCode's servers; see opencode.ai for their terms.",
        c.text_tertiary,
    );

    rule(ui, theme, width);
    ui.allocate_ui_with_layout(Vec2::new(width, 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (label, action) = match (setup.connected, installed) {
            (true, _) => ("Done", ConnectAction::Cancel),
            (false, false) => ("Install", ConnectAction::SetUpFree),
            (false, true) => ("Add", ConnectAction::SetUpFree),
        };
        let ready = !setup.busy && !setup.probing && !old_major;
        let primary = ui.add_enabled_ui(ready, |ui| {
            let spec = ButtonSpec::new(label).kind(ButtonKind::Primary).height(30.0);
            components::button(ui, theme, if label == "Install" { spec.icon(Icon::Download) } else { spec })
        });
        if primary.inner.clicked() {
            out = Some(action);
        }
        if setup.probing {
            components::draw_spinner(ui, theme, 14.0);
        } else if !setup.busy && components::button(ui, theme, ButtonSpec::new("Re-check").kind(ButtonKind::Ghost).height(30.0)).clicked() {
            out = Some(ConnectAction::Recheck);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let label = if back { "Back" } else { "Cancel" };
            if components::button(ui, theme, ButtonSpec::new(label).kind(ButtonKind::Ghost).height(30.0)).clicked() {
                out = Some(if back { ConnectAction::Back } else { ConnectAction::Cancel });
            }
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(rows: &[ChooserRow]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                ChooserRow::Heading(h) => format!("# {h}"),
                ChooserRow::Item { name, .. } => name.clone(),
            })
            .collect()
    }

    #[test]
    fn the_chooser_leads_with_free_models_subscriptions_then_the_requested_providers() {
        let rows = chooser_rows("", &HashSet::new());
        let list = names(&rows);
        assert_eq!(&list[..2], ["# Free", "Free frontier models"]);
        assert_eq!(&list[2..9], ["# Subscriptions", "Claude Code", "Codex", "Grok Build", "GitHub Copilot", "Cursor", "OpenCode"]);
        assert_eq!(list[9], "# Popular");
        // The seven the user asked for, in that order, lead the popular list.
        let popular: Vec<&ChooserRow> = rows.iter().skip(10).take(7).collect();
        let ids: Vec<&str> = popular
            .iter()
            .map(|r| match r {
                ChooserRow::Item { account: Account::Api(id), .. } => id.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(ids, ["openai", "anthropic", "google", "moonshotai", "alibaba", "minimax", "deepseek"]);
        assert!(list.contains(&"# All providers".to_string()));
        assert!(list.contains(&"Custom endpoint".to_string()));
        // Every catalog provider is offered exactly once: GitHub Copilot as
        // its subscription, every other one as an API account.
        let apis = rows.iter().filter(|r| matches!(r, ChooserRow::Item { account: Account::Api(_), .. })).count();
        assert_eq!(apis, catalog::providers().len() - 1);
        assert!(!rows.iter().any(|r| matches!(r, ChooserRow::Item { account: Account::Api(id), .. } if id == "github-copilot")));
        let found = names(&chooser_rows("copilot", &HashSet::new()));
        assert_eq!(found, ["# Subscriptions", "GitHub Copilot"]);
        let found = names(&chooser_rows("cursor", &HashSet::new()));
        assert_eq!(found, ["# Subscriptions", "Cursor"]);
    }

    #[test]
    fn groq_is_only_in_the_full_list_and_search_finds_things() {
        let rows = chooser_rows("", &HashSet::new());
        let all_at = rows.iter().position(|r| *r == ChooserRow::Heading("All providers")).unwrap();
        let groq_at = rows.iter().position(|r| matches!(r, ChooserRow::Item { account: Account::Api(id), .. } if id == "groq")).unwrap();
        assert!(groq_at > all_at);

        assert_eq!(names(&chooser_rows("deepseek", &HashSet::new()))[..2], ["# Popular", "DeepSeek"]);
        assert_eq!(names(&chooser_rows("chatgpt", &HashSet::new())), ["# Subscriptions", "Codex"]);
        assert_eq!(names(&chooser_rows("ollama", &HashSet::new()))[..2], ["# Your own", "Custom endpoint"]);
        assert!(chooser_rows("no-such-provider-xyz", &HashSet::new()).is_empty());
    }

    #[test]
    fn unsupported_providers_are_listed_last_with_their_reason() {
        let rows = chooser_rows("bedrock", &HashSet::new());
        let bedrock = rows.iter().find(|r| matches!(r, ChooserRow::Item { account: Account::Api(id), .. } if id == "amazon-bedrock")).unwrap();
        match bedrock {
            ChooserRow::Item { unsupported: Some(reason), detail, .. } => {
                assert!(reason.contains("AWS"));
                assert_eq!(detail, "Not available yet");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn accounts_round_trip_through_their_configs() {
        let api = catalog::provider("anthropic").unwrap().config(Default::default());
        assert_eq!(Account::of(&api), Account::Api("anthropic".into()));
        assert_eq!(Account::of(&ProviderConfig::custom("c", "C", "http://localhost:1/v1")), Account::Custom);
        let agent = cli_agent::provider_config(CliAgent::Codex, &Status::default());
        assert_eq!(Account::of(&agent), Account::Agent(CliAgent::Codex));
        let connected: HashSet<Account> = [Account::Api("anthropic".into())].into();
        let rows = chooser_rows("anthropic", &connected);
        assert!(rows.iter().any(|r| matches!(r, ChooserRow::Item { account: Account::Api(id), connected: true, .. } if id == "anthropic")));
    }
}
