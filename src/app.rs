use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::ai::keys;
use crate::ai::permissions::AgentMode;
use crate::ai::types::TokenUsage;
use crate::core::git::GitStatus;
use crate::core::index::WorkspaceIndex;
use crate::settings::{AppearanceSettings, SettingsStore};
use crate::theme::{self, Theme};
use crate::ui::components::{self, ButtonKind, ButtonSpec};
use crate::ui::{home, settings, sidebar};
use crate::ui::workspace::StudioState;
use crate::ui::icon::Icon;
use crate::services::{Outcome, Services};
use crate::ui::accounts::{self, Account, ConnectAction, ConnectForm};
use crate::ui::settings::SettingsTab;

/// Window chrome metrics (Hoplite rhythm).
pub const TITLEBAR_H: f32 = 40.0;
pub const SIDEBAR_W: f32 = 250.0;
pub const CARD_MARGIN: f32 = 8.0;

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Home,
    Threads,
    Automations,
    Settings,
}

#[derive(Clone)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub updated_at: chrono::DateTime<chrono::Local>,
    pub pinned: bool,
    pub messages: Vec<ChatEntry>,
    pub agent_id: String,
    pub provider_id: String,
    pub model: String,
    pub mode: AgentMode,
}

#[derive(Clone)]
pub struct ChatEntry {
    pub role: ChatRole,
    pub text: String,
    pub reasoning: Option<String>,
    pub tool_calls: Vec<ToolActivity>,
    pub created_at: chrono::DateTime<chrono::Local>,
    pub usage: Option<TokenUsage>,
    pub error: Option<String>,
    /// How long the agent worked on this reply, once it finished.
    pub duration: Option<std::time::Duration>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
    System,
    Tool,
}

#[derive(Clone)]
pub struct ToolActivity {
    pub name: String,
    pub summary: String,
    pub status: ToolStatus,
    pub output: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    WaitingApproval,
    Success,
    Failed,
}

pub struct Workspace {
    pub root: PathBuf,
    pub name: String,
    pub branch: Option<String>,
    pub index: WorkspaceIndex,
    pub index_building: Arc<AtomicBool>,
    pub status: GitStatus,
}

/// A wallpaper being drawn off the UI thread, and what it is for.
struct WallpaperJob {
    size: (usize, usize),
    dark: bool,
    variant: u32,
    rx: std::sync::mpsc::Receiver<(egui::ColorImage, Vec<f32>)>,
}

pub struct WallpaperCache {
    pub texture: egui::TextureHandle,
    /// Mean luminance (0..1) on a coarse grid, row-major, `LUM_W × LUM_H`.
    pub lum: Vec<f32>,
    pub size: (usize, usize),
    pub dark: bool,
    pub variant: u32,
}

pub struct Toast {
    pub message: String,
    pub detail: Option<String>,
    pub kind: ToastKind,
    pub created: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Clone)]
pub enum Dialog {
    /// Add a model account. `selected: None` shows the chooser; `back` means
    /// the card was reached from it and can return there.
    ConnectProvider { selected: Option<Account>, back: bool, search: String, form: ConnectForm },
    CloneRepository { url: String, target: String },
    Message { title: String, body: String, detail: Option<String> },
    ConfirmQuit { reason: String },
}

impl Dialog {
    /// The chooser of every account Palm can connect.
    pub fn connect() -> Self {
        Dialog::ConnectProvider { selected: None, back: false, search: String::new(), form: ConnectForm::default() }
    }

    /// Straight to the card for one account.
    pub fn connect_to(account: Account) -> Self {
        Dialog::ConnectProvider { selected: Some(account), back: false, search: String::new(), form: ConnectForm::default() }
    }

    /// Replace the key of a connected provider.
    pub fn replace_key(config: &crate::ai::types::ProviderConfig) -> Self {
        Dialog::ConnectProvider { selected: Some(Account::of(config)), back: false, search: String::new(), form: ConnectForm::editing(config) }
    }
}

pub struct PalmApp {
    pub rt: Arc<tokio::runtime::Runtime>,
    /// Background jobs for accounts, agents, and MCP servers.
    pub services: Services,
    pub ctx: egui::Context,
    pub store: SettingsStore,
    pub theme: Theme,
    pub nav: Nav,
    pub sidebar_collapsed: bool,
    pub workspace: Option<Workspace>,
    pub threads: Vec<Thread>,
    pub active_thread: Option<String>,
    pub composer: String,
    pub wallpaper: Option<WallpaperCache>,
    /// A wallpaper size waiting to settle (and since when) before it is
    /// redrawn, so slides and live resizes stretch the one already drawn.
    wallpaper_pending: Option<((usize, usize), f64)>,
    /// A wallpaper being drawn on another thread.
    wallpaper_job: Option<WallpaperJob>,
    /// Home has played its opening cascade; from now on it shows at once.
    pub home_intro_done: bool,
    home_seen: bool,
    /// The opening sequence, and where it stands this frame.
    pub launch: crate::ui::launch::Launch,
    pub launch_frame: Option<crate::ui::launch::Frame>,
    /// Texture tiles by (choice, physical scale × 100), with their size and scanline period.
    pub grain: Vec<(crate::settings::TextureChoice, u32, egui::TextureHandle, [usize; 2], usize)>,
    /// The texture shown before the last change and when it changed, for the crossfade.
    pub grain_fade: Option<(crate::settings::TextureChoice, f64)>,
    pub grain_shown: Option<crate::settings::TextureChoice>,
    /// The app icon last handed to macOS.
    pub applied_icon: Option<crate::settings::AppIconChoice>,
    dialog_shown: Option<Dialog>,
    dialog_closing: Option<(Dialog, f64)>,
    /// The appearance (minus zoom), code font size and system darkness the
    /// current theme was resolved from.
    pub applied: Option<(AppearanceSettings, f32, bool)>,
    fonts_applied: theme::FontPrefs,
    applied_zoom: f32,
    pub nav_back: Vec<Nav>,
    pub nav_forward: Vec<Nav>,
    last_nav: Nav,
    caffeinate: Option<std::process::Child>,
    /// Whether the window had focus last frame, to notice coming back to it.
    window_focused: Option<bool>,
    quit_confirmed: bool,
    was_running: bool,
    pub toast: Option<Toast>,
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    pub focus_composer: bool,
    pub show_onboarding: bool,
    /// The welcome screen's own state (step, greeting clock, background).
    pub onboarding: crate::ui::onboarding::Onboarding,
    pub pending_dialog: Option<Dialog>,
    index_rx: Option<Receiver<WorkspaceIndex>>,
    git_rx: Option<Receiver<Result<GitStatus, String>>>,
    clone_rx: Option<(PathBuf, Receiver<Result<(), String>>)>,
    pub picker: crate::ui::composer::ModelPicker,
    /// The thread the live agent conversation belongs to.
    pub agent_thread: Option<String>,
    /// Changes, Files, Terminal and Browser beside the conversation.
    pub panel: crate::ui::side_panel::SidePanel,
    pub renaming: Option<(String, String)>,
    pub thread_search: String,
    pub focus_thread_search: bool,
    pub menu: Option<crate::menu::AppMenu>,
    pub settings_ui: settings::SettingsUiState,
    pub studio: StudioState,
    pub voice: crate::voice::Voice,
}

impl PalmApp {
    pub fn new(cc: &eframe::CreationContext<'_>, rt: Arc<tokio::runtime::Runtime>) -> Self {
        let store = SettingsStore::load_default();
        let fonts = theme::FontPrefs::from_settings(&store.settings.appearance);
        theme::install_fonts(&cc.egui_ctx, fonts);
        let mono = store.settings.editor.font_size + 1.0;
        let theme = Theme::resolve_with(&cc.egui_ctx, &store.settings.appearance, mono);
        theme.apply(&cc.egui_ctx);
        crate::native::set_window_appearance(theme.dark);
        let zoom = store.settings.appearance.ui_scale.clamp(0.7, 1.6);
        cc.egui_ctx.set_zoom_factor(zoom);
        let system_dark = cc.egui_ctx.input(|i| i.raw.system_theme) != Some(egui::Theme::Light);
        let applied = Some((appearance_key(&store.settings.appearance), mono, system_dark));

        let mut services = Services::new();
        {
            let handle = rt.handle().clone();
            let providers: Vec<String> = store.settings.providers.iter().map(|p| p.id.clone()).collect();
            let servers: Vec<String> = store.settings.mcp.iter().map(|s| s.id.clone()).collect();
            services.prime_keys(&handle, &cc.egui_ctx, providers, servers);
            services.probe_agents(&handle, &cc.egui_ctx);
        }
        let mut app = Self {
            rt,
            services,
            ctx: cc.egui_ctx.clone(),
            store,
            theme,
            nav: Nav::Home,
            sidebar_collapsed: false,
            workspace: None,
            threads: Vec::new(),
            active_thread: None,
            composer: String::new(),
            wallpaper: None,
            wallpaper_pending: None,
            wallpaper_job: None,
            home_intro_done: false,
            home_seen: false,
            launch: crate::ui::launch::Launch::new(false),
            launch_frame: None,
            grain: Vec::new(),
            grain_fade: None,
            grain_shown: None,
            applied_icon: None,
            dialog_shown: None,
            dialog_closing: None,
            applied,
            fonts_applied: fonts,
            applied_zoom: zoom,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            last_nav: Nav::Home,
            caffeinate: None,
            window_focused: None,
            quit_confirmed: false,
            was_running: false,
            toast: None,
            settings_open: false,
            settings_tab: SettingsTab::General,
            focus_composer: true,
            show_onboarding: false,
            onboarding: Default::default(),
            pending_dialog: None,
            index_rx: None,
            git_rx: None,
            clone_rx: None,
            picker: Default::default(),
            agent_thread: None,
            panel: Default::default(),
            renaming: None,
            thread_search: String::new(),
            focus_thread_search: false,
            menu: None,
            settings_ui: settings::SettingsUiState::default(),
            studio: StudioState::default(),
            voice: crate::voice::Voice::new(cc.egui_ctx.clone()),
        };
        app.menu = crate::menu::install(&cc.egui_ctx);
        // `PALM_ONBOARDING=1` shows the welcome screen even after setup.
        let forced = std::env::var("PALM_ONBOARDING").is_ok_and(|v| v == "1");
        app.show_onboarding = !app.store.settings.onboarding_complete || forced;
        if let Some(render_state) = cc.wgpu_render_state.as_ref() {
            crate::ui::gradient_ascii::install(render_state);
        }
        let restore = app.store.settings.general.restore_workspace;
        if let Some(last) = app.store.settings.last_workspace.clone().filter(|_| restore) {
            if last.is_dir() {
                app.open_workspace_path(last, false);
            }
        }
        // The opening sequence plays over the home page, so Palm opens there.
        // On first run the welcome screen comes first and plays it afterwards.
        if app.store.settings.appearance.launch_animation && app.theme.motion > 0.0 && !app.show_onboarding {
            app.nav = Nav::Home;
            app.last_nav = Nav::Home;
            app.launch = crate::ui::launch::Launch::new(true);
        }
        app
    }

    // ---- identity / models ------------------------------------------------

    pub fn active_provider(&self) -> Option<&crate::ai::types::ProviderConfig> {
        self.store.provider(&self.store.settings.ai.default_provider)
    }

    pub fn active_provider_name(&self) -> String {
        self.active_provider().map(|p| p.name.clone()).unwrap_or_else(|| "No provider".into())
    }

    pub fn active_model_name(&self) -> String {
        let model_id = &self.store.settings.ai.default_model;
        if let Some(p) = self.active_provider() {
            if let Some(m) = p.model(model_id) {
                return m.name.clone();
            }
        }
        if model_id.is_empty() { "Select model".into() } else { model_id.clone() }
    }

    pub fn active_model_id(&self) -> String {
        self.store.settings.ai.default_model.clone()
    }

    /// Whether any connected account can run a thread right now.
    pub fn has_any_key(&self) -> bool {
        self.store.settings.providers.iter().any(|p| self.provider_ready(&p.id))
    }

    /// Whether an account can run: switched on, and holding a key if it
    /// needs one. Subscriptions sign in through their own tool.
    pub fn provider_has_key(&self, id: &str) -> bool {
        self.provider_ready(id)
    }

    pub fn provider_ready(&self, id: &str) -> bool {
        self.store.provider(id).is_some_and(|p| p.enabled && (!p.needs_key() || keys::has_key(&p.id)))
    }

    /// Apply what background jobs found. Called once a frame.
    fn apply_services(&mut self, ctx: &egui::Context) {
        for outcome in self.services.drain() {
            match outcome {
                Outcome::KeysReady => {}
                Outcome::Agents(found) => {
                    let mut changed = false;
                    for (agent, status) in found {
                        if agent == crate::ai::types::CliAgent::OpenCode {
                            let fresh = crate::ai::cli_agent::free_provider_config(&status);
                            if let Some(provider) = self.store.provider_mut(crate::ai::cli_agent::FREE_ID) {
                                if !fresh.models.is_empty() && !same_models(&fresh.models, &provider.models) {
                                    provider.models = fresh.models;
                                    if provider.model(&provider.default_model).is_none() {
                                        provider.default_model = fresh.default_model;
                                    }
                                    changed = true;
                                }
                            }
                        }
                        if let Some(provider) = self.store.provider_mut(agent.id()) {
                            let models = crate::ai::cli_agent::models_for(agent, &status);
                            if !models.is_empty() && !same_models(&models, &provider.models) {
                                provider.models = models;
                                if provider.model(&provider.default_model).is_none() {
                                    provider.default_model = provider.models.first().map(|m| m.id.clone()).unwrap_or_default();
                                }
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        self.repair_default_model();
                        let _ = self.store.save();
                    }
                }
                Outcome::Verified { provider, key, result } => {
                    // Only act if the dialog that asked is still the one open.
                    let waiting = matches!(&self.pending_dialog, Some(Dialog::ConnectProvider { selected: Some(account), .. }) if *account == Account::of(&provider));
                    if !waiting {
                        continue;
                    }
                    match result {
                        Ok(models) => self.finish_connect(provider, key, models),
                        Err(problem) => {
                            if let Some(Dialog::ConnectProvider { form, .. }) = &mut self.pending_dialog {
                                form.error = Some(problem);
                            }
                        }
                    }
                }
                Outcome::Models { provider, result } => match result {
                    Ok(models) => {
                        let added = self.merge_models(&provider, models);
                        let _ = self.store.save();
                        let text = match added {
                            0 => "Model list is up to date".to_string(),
                            1 => "Added 1 model".to_string(),
                            n => format!("Added {n} models"),
                        };
                        self.show_toast(ToastKind::Success, text, None);
                    }
                    Err(problem) => self.show_toast(ToastKind::Error, problem.title.clone(), problem.detail.clone()),
                },
                Outcome::Tested { .. } | Outcome::McpTested { .. } | Outcome::FreeProgress(_) => {}
                Outcome::FreeReady(Ok(status)) => self.add_free(&status),
                Outcome::FreeReady(Err(_)) => {}
                Outcome::McpSignedIn { server, result } => {
                    let name = self.store.settings.mcp.iter().find(|s| s.id == server).map(|s| s.name.clone()).unwrap_or(server);
                    match result {
                        Ok(()) => self.show_toast(ToastKind::Success, format!("Signed in to {name}"), Some("Tokens stored in Keychain".into())),
                        Err(e) => self.show_toast(ToastKind::Error, format!("Could not sign in to {name}"), Some(e)),
                    }
                }
            }
        }
        let _ = ctx;
    }

    /// Add models a provider reports that Palm does not list yet.
    fn merge_models(&mut self, provider_id: &str, models: Vec<crate::ai::types::ModelInfo>) -> usize {
        let Some(provider) = self.store.provider_mut(provider_id) else { return 0 };
        let mut added = 0;
        for mut model in models {
            if provider.model(&model.id).is_none() {
                model.builtin = false;
                provider.models.push(model);
                added += 1;
            }
        }
        if provider.default_model.is_empty() {
            provider.default_model = provider.effective_model();
        }
        added
    }

    /// Point new threads at an account that can run, if the current one
    /// cannot, and at a model that account actually has.
    pub fn repair_default_model(&mut self) {
        let current = self.store.settings.ai.default_provider.clone();
        if !self.provider_ready(&current) {
            let Some(next) = self.store.settings.providers.iter().find(|p| self.provider_ready(&p.id)).map(|p| p.id.clone()) else { return };
            self.store.settings.ai.default_provider = next;
        }
        let Some(provider) = self.store.provider(&self.store.settings.ai.default_provider) else { return };
        if provider.model(&self.store.settings.ai.default_model).is_none() {
            let model = provider.effective_model();
            if !model.is_empty() {
                self.store.settings.ai.default_model = model;
            }
        }
    }

    /// The provider a connect card describes, built from what was typed.
    fn provider_from_form(&self, account: &Account, form: &ConnectForm) -> Result<crate::ai::types::ProviderConfig, String> {
        use crate::ai::catalog;
        use crate::ai::types::ProviderConfig;
        let existing = form.editing.as_deref().and_then(|id| self.store.provider(id)).cloned();
        let fields: std::collections::BTreeMap<String, String> = form.fields.iter().map(|(k, v)| (k.clone(), v.trim().to_string())).filter(|(_, v)| !v.is_empty()).collect();
        let mut config = match account {
            Account::Api(id) => {
                let entry = catalog::provider(id).ok_or_else(|| format!("Palm does not know the provider \"{id}\"."))?;
                if let Some(reason) = &entry.unsupported {
                    return Err(reason.clone());
                }
                match existing.or_else(|| self.store.provider(id).cloned()) {
                    Some(mut config) => {
                        config.options = fields;
                        catalog::hydrate(&mut config);
                        config
                    }
                    None => entry.config(fields),
                }
            }
            Account::Custom => {
                let name = form.name.trim();
                let url = form.base_url.trim().trim_end_matches('/');
                match existing {
                    Some(mut config) => {
                        config.name = name.to_string();
                        config.base_url = url.to_string();
                        config
                    }
                    None => {
                        let id = format!("custom-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                        ProviderConfig::custom(id, name, url)
                    }
                }
            }
            Account::Agent(_) | Account::Free => return Err("This account signs in through its own tool, not with a key.".into()),
        };
        let missing = catalog::missing_fields(&config.base_url);
        if !missing.is_empty() {
            return Err(format!("Fill in {} first.", missing.join(", ")));
        }
        let key_optional = matches!(account, Account::Custom) || catalog::provider(&config.catalog).is_some_and(|e| e.is_local());
        if key_optional {
            // Without a new key, a keyless server stays keyless; an edit keeps its stored key.
            config.keyless = form.key.trim().is_empty() && !(form.editing.is_some() && keys::has_key(&config.id));
        }
        config.enabled = true;
        Ok(config)
    }

    /// Check a typed key with its provider. Nothing is stored until it passes.
    fn begin_connect(&mut self, ctx: &egui::Context, anyway: bool) {
        let Some(Dialog::ConnectProvider { selected: Some(account), form, .. }) = &self.pending_dialog else { return };
        let (account, form_now) = (account.clone(), form.clone());
        let key = form_now.key.trim().to_string();
        match self.provider_from_form(&account, &form_now) {
            Err(message) => {
                if let Some(Dialog::ConnectProvider { form, .. }) = &mut self.pending_dialog {
                    form.error = Some(crate::services::Problem { title: message, detail: None, rejected: true });
                }
            }
            Ok(config) if anyway => self.finish_connect(config, key, Vec::new()),
            Ok(config) => {
                if let Some(Dialog::ConnectProvider { form, .. }) = &mut self.pending_dialog {
                    form.error = None;
                }
                let handle = self.rt.handle().clone();
                self.services.verify(&handle, ctx, config, key);
            }
        }
    }

    /// Store a checked key in the Keychain and add its provider.
    fn finish_connect(&mut self, mut config: crate::ai::types::ProviderConfig, key: String, models: Vec<crate::ai::types::ModelInfo>) {
        if !key.is_empty() {
            if let Err(e) = keys::store(&config.id, &key) {
                if let Some(Dialog::ConnectProvider { form, .. }) = &mut self.pending_dialog {
                    form.error = Some(crate::services::Problem { title: "The Keychain did not accept the key".into(), detail: Some(e), rejected: false });
                }
                return;
            }
            config.keyless = false;
        }
        let (id, name) = (config.id.clone(), config.name.clone());
        match self.store.provider_mut(&id) {
            Some(existing) => *existing = config,
            None => self.store.settings.providers.push(config),
        }
        let added = self.merge_models(&id, models);
        self.repair_default_model();
        if let Err(e) = self.store.save() {
            self.show_toast(ToastKind::Error, "Could not save settings".into(), Some(e));
        }
        self.pending_dialog = None;
        let detail = match (key.is_empty(), added) {
            (true, _) => "No key needed".to_string(),
            (false, 0) => "Key stored in Keychain".to_string(),
            (false, n) => format!("Key stored in Keychain · {n} more model{} found", if n == 1 { "" } else { "s" }),
        };
        self.show_toast(ToastKind::Success, format!("Connected {name}"), Some(detail));
    }

    /// Add OpenCode's free models as their own account and start new threads
    /// on them if nothing else is set up.
    fn add_free(&mut self, status: &crate::ai::cli_agent::Status) {
        let config = crate::ai::cli_agent::free_provider_config(status);
        if config.models.is_empty() {
            return;
        }
        let count = config.models.len();
        match self.store.provider_mut(crate::ai::cli_agent::FREE_ID) {
            Some(existing) => {
                existing.enabled = true;
                existing.models = config.models;
                if existing.model(&existing.default_model).is_none() {
                    existing.default_model = config.default_model;
                }
            }
            None => self.store.settings.providers.push(config),
        }
        self.repair_default_model();
        if let Err(e) = self.store.save() {
            self.show_toast(ToastKind::Error, "Could not save settings".into(), Some(e));
        }
        if matches!(&self.pending_dialog, Some(Dialog::ConnectProvider { selected: Some(Account::Free), .. })) {
            self.pending_dialog = None;
        }
        self.show_toast(ToastKind::Success, "Free models are ready".into(), Some(format!("{count} models from OpenCode, no key needed")));
    }

    /// Add a subscription's command-line agent as an account.
    fn add_agent(&mut self, agent: crate::ai::types::CliAgent) {
        let status = self.services.agent(agent);
        if !status.ready() {
            return;
        }
        let config = crate::ai::cli_agent::provider_config(agent, &status);
        match self.store.provider_mut(agent.id()) {
            Some(existing) => {
                existing.enabled = true;
                existing.models = config.models;
            }
            None => self.store.settings.providers.push(config),
        }
        self.repair_default_model();
        let _ = self.store.save();
        self.pending_dialog = None;
        self.show_toast(ToastKind::Success, format!("Added {}", agent.name()), Some(format!("Runs with your {}", agent.account().to_lowercase())));
    }

    pub fn open_settings(&mut self, tab: SettingsTab) {
        self.settings_open = true;
        self.settings_tab = tab;
        self.nav = Nav::Settings;
    }

    // ---- navigation history -----------------------------------------------

    pub fn can_go_back(&self) -> bool {
        self.nav_back.iter().any(|n| *n != self.nav)
    }

    pub fn can_go_forward(&self) -> bool {
        self.nav_forward.iter().any(|n| *n != self.nav)
    }

    pub fn go_back(&mut self) {
        while let Some(prev) = self.nav_back.pop() {
            if prev != self.nav {
                self.nav_forward.push(self.nav);
                self.nav = prev;
                self.last_nav = prev;
                return;
            }
        }
    }

    pub fn go_forward(&mut self) {
        while let Some(next) = self.nav_forward.pop() {
            if next != self.nav {
                self.nav_back.push(self.nav);
                self.nav = next;
                self.last_nav = next;
                return;
            }
        }
    }

    /// Record page changes made anywhere during the frame.
    fn track_nav(&mut self) {
        if self.nav != self.last_nav {
            self.nav_back.push(self.last_nav);
            if self.nav_back.len() > 50 {
                self.nav_back.remove(0);
            }
            self.nav_forward.clear();
            self.last_nav = self.nav;
        }
        self.settings_open = self.nav == Nav::Settings;
    }

    /// Leave Settings for wherever you came from.
    pub fn close_settings(&mut self) {
        self.go_back();
        if self.nav == Nav::Settings {
            self.nav = Nav::Home;
        }
        self.settings_open = false;
    }

    // ---- appearance, quitting, background activity --------------------------

    fn sync_appearance(&mut self, ctx: &egui::Context) {
        let fonts = theme::FontPrefs::from_settings(&self.store.settings.appearance);
        if fonts != self.fonts_applied {
            theme::install_fonts(ctx, fonts);
            self.fonts_applied = fonts;
        }
        let mono = self.store.settings.editor.font_size + 1.0;
        let system_dark = ctx.input(|i| i.raw.system_theme) != Some(egui::Theme::Light);
        let key = (appearance_key(&self.store.settings.appearance), mono, system_dark);
        if self.applied.as_ref() != Some(&key) {
            self.theme = Theme::resolve_with(ctx, &self.store.settings.appearance, mono);
            self.theme.apply(ctx);
            crate::native::set_window_appearance(self.theme.dark);
            self.applied = Some(key);
        }
        let icon = self.store.settings.appearance.app_icon;
        if self.applied_icon != Some(icon) {
            crate::native::set_app_icon(icon == crate::settings::AppIconChoice::Clear);
            self.applied_icon = Some(icon);
        }
        // Interface zoom: follow the setting, and remember ⌘+ / ⌘− changes.
        let current = ctx.zoom_factor();
        let wanted = self.store.settings.appearance.ui_scale.clamp(0.7, 1.6);
        if (current - self.applied_zoom).abs() > 0.001 {
            self.applied_zoom = current;
            self.store.settings.appearance.ui_scale = (current * 20.0).round() / 20.0;
            self.store.dirty = true;
        } else if (wanted - self.applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(wanted);
            self.applied_zoom = wanted;
        }
    }

    fn busy_reasons(&self) -> Vec<&'static str> {
        let mut reasons = Vec::new();
        if self.studio.ai.running {
            reasons.push("an agent is still working");
        }
        if self.clone_rx.is_some() {
            reasons.push("a repository is still cloning");
        }
        reasons
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.quit_confirmed || !self.store.settings.general.confirm_before_quit {
            return;
        }
        let reasons = self.busy_reasons();
        if reasons.is_empty() {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        self.pending_dialog = Some(Dialog::ConfirmQuit { reason: reasons.join(", and ") });
    }

    fn sync_background_activity(&mut self, ctx: &egui::Context) {
        let running = self.studio.ai.running;
        let keep_awake = running && self.store.settings.general.prevent_sleep;
        if keep_awake && self.caffeinate.is_none() {
            // `-w` ties the assertion to Palm's lifetime, so it can never leak.
            self.caffeinate = std::process::Command::new("/usr/bin/caffeinate")
                .arg("-i")
                .arg("-w")
                .arg(std::process::id().to_string())
                .spawn()
                .ok();
        } else if !keep_awake {
            if let Some(mut child) = self.caffeinate.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if self.was_running && !running && self.store.settings.general.notify_when_done {
            let focused = ctx.input(|i| i.viewport().focused);
            if focused == Some(false) {
                crate::native::notify("Palm", "Your agent finished its task.");
            }
        }
        self.was_running = running;

        // Back from another app (an editor opened with Open in, a terminal):
        // the working tree may have changed, so look again.
        let focused = ctx.input(|i| i.viewport().focused);
        if focused == Some(true) && self.window_focused == Some(false) {
            self.refresh_git_status();
        }
        if focused.is_some() {
            self.window_focused = focused;
        }
    }

    pub fn new_thread(&mut self) {
        self.voice.cancel();
        self.nav = Nav::Home;
        self.active_thread = None;
        self.composer.clear();
        self.focus_composer = true;
    }

    pub fn open_thread(&mut self, id: String) {
        self.voice.cancel();
        self.active_thread = Some(id);
        self.nav = Nav::Home;
    }

    // ---- workspace --------------------------------------------------------

    pub fn pick_workspace(&mut self) {
        if let Some(path) = rfd::FileDialog::new().set_title("Open a project in Palm").pick_folder() {
            self.open_workspace_path(path, true);
        }
    }

    pub fn open_workspace_path(&mut self, path: PathBuf, announce: bool) {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        self.workspace = Some(Workspace {
            root: path.clone(),
            name: name.clone(),
            branch: None,
            index: Default::default(),
            index_building: Arc::new(AtomicBool::new(false)),
            status: Default::default(),
        });
        self.studio.set_root(&path);
        self.panel.reset();
        self.store.add_recent(&path);
        self.store.dirty = true;
        // A project opens on a fresh thread in it, Cursor-style; whatever is
        // in the composer stays.
        self.nav = Nav::Home;
        self.active_thread = None;
        self.focus_composer = true;
        if announce {
            self.show_toast(ToastKind::Success, format!("Opened {name}"), None);
        }
        self.refresh_git_status();
        self.build_index();
    }

    pub fn close_workspace(&mut self) {
        self.workspace = None;
        self.nav = Nav::Home;
        self.store.settings.last_workspace = None;
        self.store.dirty = true;
        self.studio.terminal.close_all();
        self.studio.diff = None;
        self.studio.git.reset();
        self.studio.explorer.reset();
        self.studio.root = None;
        self.panel.open = false;
        self.panel.reset();
    }

    pub fn refresh_git_status(&mut self) {
        let Some(ws) = &self.workspace else { return };
        let root = ws.root.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let git = crate::core::git::GitService::new();
            let result = if git.is_repo(&root) { git.status(&root).await } else { Ok(GitStatus::default()) };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.git_rx = Some(rx);
    }

    pub fn build_index(&mut self) {
        let Some(ws) = &mut self.workspace else { return };
        ws.index_building.store(true, Ordering::SeqCst);
        let root = ws.root.clone();
        let building = ws.index_building.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        self.rt.spawn_blocking(move || {
            let cancel = AtomicBool::new(false);
            let index = crate::core::index::build_index(&root, &cancel);
            building.store(false, Ordering::SeqCst);
            let _ = tx.send(index);
            ctx.request_repaint();
        });
        self.index_rx = Some(rx);
    }

    fn poll_background(&mut self) {
        if self.voice.is_active() {
            self.ctx.request_repaint_after(Duration::from_millis(33));
        }
        for event in self.voice.poll() {
            match event {
                crate::voice::VoiceEvent::Final { target, text } => {
                    crate::ui::composer::insert_at_caret(self, target, &text);
                    let words = text.split_whitespace().count();
                    let auto = self.store.settings.voice.auto_submit;
                    let threshold = self.store.settings.voice.auto_submit_words.max(1);
                    if auto && words >= threshold && !self.studio.ai.running && target == self.composer_id() {
                        crate::ui::composer::submit_prompt(self);
                    }
                }
                crate::voice::VoiceEvent::Failed { message, detail } => {
                    self.show_toast(ToastKind::Error, message, detail);
                }
            }
        }
        if let Some(rx) = &self.index_rx {
            if let Ok(index) = rx.try_recv() {
                if let Some(ws) = &mut self.workspace {
                    ws.index = index;
                    ws.index_building.store(false, Ordering::SeqCst);
                }
                self.index_rx = None;
            }
        }
        if let Some(rx) = &self.git_rx {
            if let Ok(result) = rx.try_recv() {
                match result {
                    Ok(status) => {
                        if let Some(ws) = &mut self.workspace {
                            ws.branch = status.branch.clone();
                            ws.status = status;
                        }
                    }
                    Err(err) => {
                        if !err.contains("not a git repository") {
                            self.show_toast(ToastKind::Info, "Git unavailable".into(), Some(err));
                        }
                    }
                }
                self.git_rx = None;
            }
        }
        let cloned = self.clone_rx.as_ref().and_then(|(path, rx)| {
            rx.try_recv().ok().map(|result| (path.clone(), result))
        });
        if let Some((path, result)) = cloned {
            self.clone_rx = None;
            match result {
                Ok(()) => self.open_workspace_path(path, true),
                Err(err) => self.show_toast(
                    ToastKind::Error,
                    "Clone failed".into(),
                    Some(err),
                ),
            }
        }
        if let Some(toast) = &self.toast {
            if toast.created.elapsed() > Duration::from_secs(5) {
                self.toast = None;
            }
        }
    }

    // ---- wallpaper --------------------------------------------------------

    /// A chosen scene, or one per launch so the light shifts each session.
    pub fn wallpaper_variant(&self) -> u32 {
        self.store
            .settings
            .appearance
            .wallpaper
            .variant()
            .unwrap_or_else(|| std::process::id().wrapping_mul(2654435761) % 3)
    }

    pub fn paint_wallpaper(&mut self, ui: &egui::Ui, rect: Rect) {
        let dark = self.theme.dark;
        let px = (rect.width() * 0.5).clamp(320.0, 1400.0) as usize;
        let py = (rect.height() * 0.5).clamp(200.0, 900.0) as usize;
        let variant = self.wallpaper_variant();
        let now = ui.input(|i| i.time);

        // A redraw finished in the background takes over.
        if let Some(job) = &self.wallpaper_job {
            match job.rx.try_recv() {
                Ok((image, lum)) => {
                    if job.dark == dark && job.variant == variant {
                        let texture = ui.ctx().load_texture("palm-wallpaper", image, egui::TextureOptions::LINEAR);
                        self.wallpaper = Some(WallpaperCache { texture, lum, size: job.size, dark, variant });
                    }
                    self.wallpaper_job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(16)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.wallpaper_job = None,
            }
        }

        let same_scene = self.wallpaper.as_ref().is_some_and(|w| w.dark == dark && w.variant == variant);
        let current_size = self.wallpaper.as_ref().map(|w| w.size);
        if !same_scene {
            // First paint, or the theme or scene changed: it has to match now.
            let image = theme::wallpaper_image(px, py, dark, variant);
            let lum = luminance_grid(&image);
            let texture = ui.ctx().load_texture("palm-wallpaper", image, egui::TextureOptions::LINEAR);
            self.wallpaper = Some(WallpaperCache { texture, lum, size: (px, py), dark, variant });
            self.wallpaper_pending = None;
            self.wallpaper_job = None;
        } else if current_size != Some((px, py)) {
            // Drawing the scene takes 5–10 ms, too long for a frame of a
            // sidebar slide or a window resize. The current one stretches to
            // fit while the size settles, then a new one is drawn off the UI
            // thread.
            const SETTLE: f64 = 0.1;
            let since = match self.wallpaper_pending {
                Some((size, since)) if size == (px, py) => since,
                _ => {
                    self.wallpaper_pending = Some(((px, py), now));
                    now
                }
            };
            let queued = self.wallpaper_job.as_ref().is_some_and(|j| j.size == (px, py));
            if now - since < SETTLE {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(SETTLE - (now - since) + 0.005));
            } else if !queued {
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let image = theme::wallpaper_image(px, py, dark, variant);
                    let lum = luminance_grid(&image);
                    let _ = tx.send((image, lum));
                    ctx.request_repaint();
                });
                self.wallpaper_job = Some(WallpaperJob { size: (px, py), dark, variant, rx });
            }
        }
        if let Some(w) = &self.wallpaper {
            ui.painter().image(w.texture.id(), rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        self.paint_texture(ui, rect);
    }

    /// The texture over the wallpaper (Hoplite's Film / Static / Dither).
    ///
    /// Each texel maps to one physical pixel. The tile is drawn through a grid
    /// mesh whose vertex alpha follows the wallpaper's local brightness, which
    /// is how each texture's blend is approximated without a custom shader.
    /// Switching texture crossfades over a quarter second.
    fn paint_texture(&mut self, ui: &egui::Ui, rect: Rect) {
        let choice = self.store.settings.appearance.texture;
        let now = ui.input(|i| i.time);
        if self.grain_shown != Some(choice) {
            if let Some(prev) = self.grain_shown {
                if self.theme.motion > 0.0 {
                    self.grain_fade = Some((prev, now));
                }
            }
            self.grain_shown = Some(choice);
        }
        let fade = self.grain_fade.and_then(|(prev, t0)| {
            let k = ((now - t0) as f32 / 0.28).clamp(0.0, 1.0);
            (k < 1.0).then_some((prev, ease_out_cubic(k)))
        });
        if fade.is_none() {
            self.grain_fade = None;
        } else {
            ui.ctx().request_repaint();
        }
        let k_new = fade.map(|(_, k)| k).unwrap_or(1.0);
        if let Some((prev, k)) = fade {
            self.paint_texture_layer(ui, rect, prev, 1.0 - k, now);
        }
        self.paint_texture_layer(ui, rect, choice, k_new, now);
    }

    fn paint_texture_layer(&mut self, ui: &egui::Ui, rect: Rect, choice: crate::settings::TextureChoice, opacity: f32, now: f64) {
        use crate::settings::TextureChoice;
        if opacity <= 0.0 {
            return;
        }
        let ppp = ui.ctx().pixels_per_point();
        let key = (ppp * 100.0).round() as u32;
        if !self.grain.iter().any(|g| g.0 == choice && g.1 == key) {
            let tile = theme::grain_tile(choice, ppp);
            let handle = ui.ctx().load_texture(format!("palm-grain-{}-{key}", choice.label()), tile.image, egui::TextureOptions::NEAREST_REPEAT);
            self.grain.retain(|g| g.1 == key);
            self.grain.push((choice, key, handle, tile.size, tile.y_period));
        }
        let Some((_, _, tex, size, y_period)) = self.grain.iter().find(|g| g.0 == choice && g.1 == key).cloned() else { return };
        // Static re-rolls about 24 times a second: a fresh random offset,
        // snapped to the scanline period so the lines hold still.
        let offset = if choice == TextureChoice::Static && self.theme.motion > 0.0 {
            let frame = (now * 24.0) as u64;
            let h = (frame.wrapping_add(1)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            ui.ctx().request_repaint_after(Duration::from_millis(41));
            let ox = ((h >> 40) % size[0] as u64) as f32;
            let rows = (size[1] / y_period.max(1)).max(1) as u64;
            let oy = (((h >> 16) & 0xFFFF) % rows) as f32 * y_period as f32;
            Vec2::new(ox / size[0] as f32, oy / size[1] as f32)
        } else {
            Vec2::ZERO
        };
        let lum = self.wallpaper.as_ref().map(|w| w.lum.clone()).unwrap_or_default();
        let sample = |u: f32, v: f32| -> f32 {
            if lum.len() != LUM_W * LUM_H {
                return 0.5;
            }
            let x = (u * LUM_W as f32 - 0.5).clamp(0.0, (LUM_W - 1) as f32);
            let y = (v * LUM_H as f32 - 0.5).clamp(0.0, (LUM_H - 1) as f32);
            let (ix, iy) = (x as usize, y as usize);
            let (jx, jy) = ((ix + 1).min(LUM_W - 1), (iy + 1).min(LUM_H - 1));
            let (tx, ty) = (x - ix as f32, y - iy as f32);
            let a = lum[iy * LUM_W + ix] * (1.0 - tx) + lum[iy * LUM_W + jx] * tx;
            let b = lum[jy * LUM_W + ix] * (1.0 - tx) + lum[jy * LUM_W + jx] * tx;
            a * (1.0 - ty) + b * ty
        };
        // Align the tile to the physical pixel grid.
        let origin = egui::pos2((rect.left() * ppp).round() / ppp, (rect.top() * ppp).round() / ppp);
        let tile_pts = Vec2::new(size[0] as f32 / ppp, size[1] as f32 / ppp);
        let (gw, gh) = (LUM_W * 2, LUM_H * 2);
        let mut mesh = egui::Mesh::with_texture(tex.id());
        for gy in 0..=gh {
            for gx in 0..=gw {
                let u = gx as f32 / gw as f32;
                let v = gy as f32 / gh as f32;
                let pos = egui::pos2(rect.left() + u * rect.width(), rect.top() + v * rect.height());
                let uv = egui::pos2((pos.x - origin.x) / tile_pts.x + offset.x, (pos.y - origin.y) / tile_pts.y + offset.y);
                let a = (theme::grain_strength(choice, sample(u, v)) * opacity * 255.0).round().clamp(0.0, 255.0) as u8;
                mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: Color32::from_rgba_premultiplied(a, a, a, a) });
            }
        }
        let stride = (gw + 1) as u32;
        for gy in 0..gh as u32 {
            for gx in 0..gw as u32 {
                let i = gy * stride + gx;
                mesh.add_triangle(i, i + 1, i + stride);
                mesh.add_triangle(i + 1, i + stride + 1, i + stride);
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    }

    // ---- notifications ----------------------------------------------------

    pub fn show_toast(&mut self, kind: ToastKind, message: String, detail: Option<String>) {
        self.toast = Some(Toast { message, detail, kind, created: Instant::now() });
    }

    /// The text edit the composer is currently using.
    pub fn composer_id(&self) -> egui::Id {
        let kind = if self.active_thread.is_some() {
            crate::ui::composer::ComposerKind::Thread
        } else {
            crate::ui::composer::ComposerKind::Home
        };
        crate::ui::composer::text_id(kind)
    }

    /// Mic button / ⌘⇧M: start, stop, or dismiss dictation.
    pub fn toggle_voice(&mut self) {
        match self.voice.state() {
            crate::voice::VoiceState::Idle => self.start_voice(),
            crate::voice::VoiceState::Listening => self.voice.stop(),
            crate::voice::VoiceState::Requesting | crate::voice::VoiceState::Finishing => self.voice.cancel(),
        }
    }

    pub fn start_voice(&mut self) {
        if self.nav != Nav::Home {
            self.show_toast(ToastKind::Info, "Open a conversation to dictate".into(), None);
            return;
        }
        let target = self.composer_id();
        let settings = &self.store.settings.voice;
        let language = crate::whisper::language_code(&settings.locale, &crate::voice::system_locale_identifier());
        let model_id = settings.model.clone();
        let model = crate::whisper::find(&model_id).or_else(|| crate::whisper::find(crate::whisper::DEFAULT_MODEL));
        if let Some(model) = model.filter(|m| !crate::whisper::is_installed(m)) {
            self.show_toast(
                ToastKind::Info,
                "Download a speech model to dictate".into(),
                Some(format!("Whisper {} ({}) runs on this Mac. Downloading starts only when you choose Download.", model.name, crate::whisper::megabytes(model.bytes))),
            );
            self.open_settings(SettingsTab::Voice);
            return;
        }
        let mut hints = Vec::new();
        if self.store.settings.voice.contextual_hints {
            if let Some(ws) = &self.workspace {
                hints.push(ws.name.clone());
                if let Some(branch) = &ws.branch {
                    hints.push(branch.replace(['/', '_'], " "));
                }
            }
            if let Some(preview) = &self.panel.preview {
                if let Some(stem) = preview.path.file_stem() {
                    hints.push(stem.to_string_lossy().to_string());
                }
            }
        }
        match self.voice.start(target, &model_id, language, hints) {
            Ok(()) => self.focus_composer = true,
            Err(message) => self.show_toast(ToastKind::Error, "Can't dictate".into(), Some(message)),
        }
    }

    // ---- shortcuts --------------------------------------------------------

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        use crate::ui::palette::PaletteMode;
        use crate::ui::side_panel::PanelTab;
        use egui::{Key, Modifiers};
        let palette_open = self.studio.palette.open;
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let cmd_alt = Modifiers::COMMAND | Modifiers::ALT;

        // `consume_key` ignores extra Shift / Option, so each plain ⌘ chord
        // checks that they are up, and the longer chords are taken first.
        struct Keys {
            search: bool,
            files: bool,
            actions: bool,
            symbols: bool,
            new_thread: bool,
            close: bool,
            terminal: bool,
            focus_composer: bool,
            panel: bool,
            sidebar: bool,
            settings: bool,
            open_project: bool,
            files_tab: bool,
            changes_tab: bool,
            dictate: bool,
            stop: bool,
            back: bool,
            forward: bool,
            escape: bool,
        }
        let k = ctx.input_mut(|i| {
            let shift = i.modifiers.shift;
            let alt = i.modifiers.alt;
            let plain = !shift && !alt;
            Keys {
                search: (plain && i.consume_key(cmd, Key::K)) || (shift && !alt && i.consume_key(cmd_shift, Key::F)),
                files: plain && i.consume_key(cmd, Key::P),
                actions: shift && !alt && i.consume_key(cmd_shift, Key::P),
                symbols: plain && i.consume_key(cmd, Key::T),
                new_thread: (plain && i.consume_key(cmd, Key::N)) || (shift && !alt && i.consume_key(cmd_shift, Key::N)),
                close: plain && i.consume_key(cmd, Key::W),
                terminal: plain && i.consume_key(cmd, Key::J),
                focus_composer: plain && i.consume_key(cmd, Key::L),
                panel: alt && !shift && i.consume_key(cmd_alt, Key::B),
                sidebar: plain && i.consume_key(cmd, Key::B),
                settings: plain && i.consume_key(cmd, Key::Comma),
                open_project: plain && i.consume_key(cmd, Key::O),
                files_tab: shift && !alt && i.consume_key(cmd_shift, Key::E),
                changes_tab: shift && !alt && i.consume_key(cmd_shift, Key::G),
                dictate: shift && !alt && i.consume_key(cmd_shift, Key::M),
                stop: plain && i.consume_key(cmd, Key::Period),
                back: plain && i.consume_key(cmd, Key::OpenBracket),
                forward: plain && i.consume_key(cmd, Key::CloseBracket),
                escape: i.key_pressed(Key::Escape),
            }
        });

        if k.back && !palette_open {
            self.go_back();
        }
        if k.forward && !palette_open {
            self.go_forward();
        }
        if k.search {
            self.studio.palette.open(PaletteMode::All);
        }
        if k.files {
            self.studio.palette.open(if self.workspace.is_some() { PaletteMode::Files } else { PaletteMode::All });
        }
        if k.actions {
            self.studio.palette.open(PaletteMode::Commands);
        }
        if k.symbols {
            self.studio.palette.open(if self.workspace.is_some() { PaletteMode::Symbols } else { PaletteMode::All });
        }
        if k.new_thread {
            self.new_thread();
        }
        if k.stop && self.studio.ai.running {
            self.studio.ai.stop();
        }
        if k.close {
            self.close_panel_item();
        }
        if k.terminal {
            self.toggle_terminal();
        }
        if k.focus_composer {
            self.focus_composer_now();
        }
        if k.panel {
            self.toggle_panel();
        }
        if k.sidebar {
            self.sidebar_collapsed = !self.sidebar_collapsed;
        }
        if k.settings {
            self.open_settings(SettingsTab::General);
        }
        if k.open_project {
            self.pick_workspace();
        }
        if k.files_tab {
            self.open_panel(PanelTab::Files);
        }
        if k.changes_tab {
            self.open_panel(PanelTab::Changes);
        }
        if k.dictate {
            self.toggle_voice();
        }
        // An open reaction pill takes Escape for itself.
        let k = Keys { escape: k.escape && !crate::ui::reaction::is_open(ctx), ..k };
        if k.escape && self.voice.is_active() {
            self.voice.cancel();
        } else if k.escape && !palette_open {
            if self.pending_dialog.is_some() {
                self.pending_dialog = None;
            } else if self.panel.open && self.studio.diff.is_some() {
                self.studio.diff = None;
            } else if self.nav == Nav::Settings && ctx.memory(|m| m.focused().is_none()) {
                self.close_settings();
            }
        }
    }

    /// ⌘W: step back out of the side panel — a diff, then a file preview,
    /// then the tab, and with no tab left, the panel itself.
    pub fn close_panel_item(&mut self) {
        use crate::ui::side_panel::PanelTab;
        if !self.panel.open {
            return;
        }
        match self.panel.showing() {
            Some(PanelTab::Changes) if self.studio.diff.is_some() => self.studio.diff = None,
            Some(PanelTab::Files) if self.panel.preview.is_some() => self.panel.preview = None,
            Some(tab) => self.panel.close_tab(tab),
            None => self.panel.open = false,
        }
    }

    // ---- chrome -----------------------------------------------------------

    fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else { return };
        let theme = self.theme.clone();
        let c = &theme.colors;
        let elapsed = toast.created.elapsed().as_secs_f32();
        let enter = if theme.motion > 0.0 { ease_out_cubic(elapsed / 0.28) } else { 1.0 };
        let exit = ((5.0 - elapsed) / 0.5).clamp(0.0, 1.0);
        let alpha = enter.min(exit);
        if alpha <= 0.0 {
            return;
        }
        let (icon, tint) = match toast.kind {
            ToastKind::Info => (Icon::Info, c.text_secondary),
            ToastKind::Success => (Icon::CheckCircle, c.success),
            ToastKind::Error => (Icon::Warning, c.danger),
        };
        let screen = ctx.screen_rect();
        let max_w = (screen.width() - 48.0).min(560.0);
        let title = single_line(ctx, &toast.message, theme::display(13.0), c.text, max_w - 64.0);
        let room = max_w - 64.0 - title.size().x - 12.0;
        let detail = toast
            .detail
            .as_deref()
            .filter(|_| room > 48.0)
            .map(|d| single_line(ctx, d, theme::body(12.0), c.text_tertiary, room));
        let width = 16.0 + 16.0 + 10.0 + title.size().x + detail.as_ref().map(|g| g.size().x + 12.0).unwrap_or(0.0) + 18.0;
        let size = Vec2::new(width.max(200.0).ceil(), 40.0);
        let lift = (1.0 - enter) * 14.0;
        let pos = egui::pos2(screen.center().x - size.x / 2.0, screen.bottom() - 32.0 - size.y + lift);
        egui::Area::new(egui::Id::new("palm-toast"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let painter = ui.painter();
                components::soft_shadow(painter, &theme, rect, 12.0, 0.8);
                let fill = if theme.dark && !theme.solid_overlays { theme.mix(c.elevated, Color32::WHITE, 0.03) } else { c.elevated };
                painter.rect(rect, CornerRadius::same(12), fill, Stroke::new(1.0_f32, c.border_strong), egui::StrokeKind::Inside);
                let icon_rect = Rect::from_center_size(egui::pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(16.0));
                icon.paint(painter, icon_rect, tint, 1.7);
                let mut x = icon_rect.right() + 10.0;
                let title_size = title.size();
                painter.galley(egui::pos2(x, rect.center().y - title_size.y / 2.0), title, c.text);
                x += title_size.x + 12.0;
                if let Some(detail) = detail {
                    let h = detail.size().y;
                    painter.galley(egui::pos2(x, rect.center().y - h / 2.0), detail, c.text_tertiary);
                }
            });
        if enter < 1.0 || exit < 1.0 {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn draw_dialog(&mut self, ctx: &egui::Context) {
        let t0_id = egui::Id::new("palm-dialog-t0");
        let height_id = egui::Id::new("palm-dialog-h");
        let theme = self.theme.clone();
        let now = ctx.input(|i| i.time);
        // Remember what was on screen so a dismissed dialog can fade out
        // however it was closed.
        if self.pending_dialog.is_none() {
            if let Some(prev) = self.dialog_shown.take() {
                if theme.motion > 0.0 {
                    self.dialog_closing = Some((prev, now));
                }
            }
        } else {
            self.dialog_closing = None;
            self.dialog_shown = self.pending_dialog.clone();
        }
        let mut closing = false;
        let e;
        if self.pending_dialog.is_none() {
            ctx.data_mut(|d| d.remove::<f64>(t0_id));
            let Some((dialog, t_close)) = self.dialog_closing.clone() else { return };
            let k = 1.0 - ((now - t_close) as f32 / 0.16).clamp(0.0, 1.0);
            if k <= 0.0 {
                self.dialog_closing = None;
                return;
            }
            closing = true;
            e = k * k;
            self.pending_dialog = Some(dialog);
            ctx.request_repaint();
        } else {
            let t0 = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(t0_id, || now));
            let raw = if theme.motion > 0.0 { ((now - t0) as f32 / 0.26).clamp(0.0, 1.0) } else { 1.0 };
            e = ease_out_cubic(raw);
            if raw < 1.0 {
                ctx.request_repaint();
            }
        }

        let mut action = DialogAction::None;
        let connected: std::collections::HashSet<Account> = self.store.settings.providers.iter().filter(|p| self.provider_ready(&p.id)).map(Account::of).collect();
        let checking = self.services.busy.contains("verify");
        let probing = self.services.probing;
        let agents = self.services.agents.clone();
        let free_busy = self.services.busy.contains("free");
        let free_step = self.services.free_step.clone();
        let free_error = self.services.free_error.clone();
        let last_h = ctx.data(|d| d.get_temp::<f32>(height_id)).unwrap_or(260.0);
        let screen = ctx.screen_rect();
        let width = 460.0_f32.min(screen.width() - 48.0);
        let pad = 24.0;
        let inner_w = width - pad * 2.0;

        egui::Area::new(egui::Id::new("palm-dialog"))
            .order(egui::Order::Foreground)
            .interactable(!closing)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let c = &theme.colors;
                let scrim = ui.allocate_rect(screen, Sense::click());
                let scrim_alpha = (if theme.dark { 150.0 } else { 70.0 } * e) as u8;
                ui.painter().rect_filled(screen, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0, 0, 0, scrim_alpha));
                let top = (screen.center().y - last_h / 2.0 - 40.0).max(screen.top() + 60.0) + (1.0 - e) * 16.0;
                let card = Rect::from_min_size(egui::pos2(screen.center().x - width / 2.0, top), Vec2::new(width, last_h));
                // Clicks on the card itself must not reach the scrim.
                let _ = ui.interact(card, egui::Id::new("palm-dialog-card"), Sense::click());
                // Only a click that started and ended outside the card dismisses.
                let outside = ui.input(|i| {
                    let start = i.pointer.press_origin().or(i.pointer.interact_pos());
                    let end = i.pointer.interact_pos();
                    !start.is_some_and(|p| card.contains(p)) && !end.is_some_and(|p| card.contains(p))
                });
                if scrim.clicked() && outside {
                    action = DialogAction::Close;
                }
                let mut inner = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(card.min + Vec2::splat(pad), Vec2::new(inner_w, screen.height())))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                inner.set_opacity(e);
                components::floating_card(&inner, &theme, card, c.elevated);
                inner.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                match &mut self.pending_dialog {
                    Some(Dialog::ConnectProvider { selected, back, search, form }) => {
                        let state = ConnectState {
                            connected: &connected,
                            agents: &agents,
                            checking,
                            probing,
                            free_busy,
                            free_step: free_step.as_deref(),
                            free_error: free_error.as_deref(),
                        };
                        if let Some(a) = connect_provider_body(&mut inner, &theme, inner_w, &state, selected, back, search, form) {
                            action = a;
                        }
                    }
                    Some(Dialog::CloneRepository { url, target }) => {
                        dialog_header(&mut inner, &theme, "Clone a repository", Some("Palm clones into an empty folder, then opens it."));
                        field_label(&mut inner, &theme, "Repository URL");
                        components::text_field(&mut inner, &theme, url, "https://github.com/owner/repo.git", inner_w, true, false);
                        inner.add_space(14.0);
                        field_label(&mut inner, &theme, "Clone into");
                        inner.horizontal(|ui| {
                            components::text_field(ui, &theme, target, "Choose an empty folder", inner_w - 96.0, false, false);
                            if components::button(ui, &theme, ButtonSpec::new("Choose…").height(30.0)).clicked() {
                                if let Some(dir) = rfd::FileDialog::new().set_title("Clone into").pick_folder() {
                                    *target = dir.display().to_string();
                                }
                            }
                        });
                        inner.add_space(22.0);
                        let ready = !url.trim().is_empty() && !target.trim().is_empty();
                        dialog_footer(&mut inner, inner_w, |ui| {
                            let clone = ui.add_enabled_ui(ready, |ui| {
                                components::button(ui, &theme, ButtonSpec::new("Clone").icon(Icon::Download).kind(ButtonKind::Primary).height(30.0))
                            });
                            if clone.inner.clicked() && ready {
                                action = DialogAction::Clone;
                            }
                            if components::button(ui, &theme, ButtonSpec::new("Cancel").kind(ButtonKind::Ghost).height(30.0)).clicked() {
                                action = DialogAction::Close;
                            }
                        });
                    }
                    Some(Dialog::Message { title, body, detail }) => {
                        dialog_header(&mut inner, &theme, title.as_str(), None);
                        inner.add(egui::Label::new(egui::RichText::new(body.as_str()).font(theme::body(13.0)).color(c.text_secondary)).wrap());
                        if let Some(detail) = detail {
                            inner.add_space(12.0);
                            egui::Frame::new()
                                .fill(c.input)
                                .stroke(Stroke::new(1.0_f32, c.border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(10))
                                .show(&mut inner, |ui| {
                                    ui.set_width(ui.available_width());
                                    egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                                        ui.add(egui::Label::new(egui::RichText::new(detail.as_str()).font(theme::mono(11.5)).color(c.text_secondary)).wrap());
                                    });
                                });
                        }
                        inner.add_space(22.0);
                        dialog_footer(&mut inner, inner_w, |ui| {
                            if components::button(ui, &theme, ButtonSpec::new("OK").kind(ButtonKind::Primary).height(30.0)).clicked() {
                                action = DialogAction::Close;
                            }
                        });
                    }
                    Some(Dialog::ConfirmQuit { reason }) => {
                        dialog_header(&mut inner, &theme, "Quit Palm?", None);
                        let text = format!("Palm is still busy: {reason}. Quitting now stops that work.");
                        inner.add(egui::Label::new(egui::RichText::new(text).font(theme::body(13.0)).color(c.text_secondary)).wrap());
                        inner.add_space(22.0);
                        dialog_footer(&mut inner, inner_w, |ui| {
                            if components::button(ui, &theme, ButtonSpec::new("Quit anyway").kind(ButtonKind::Danger).height(30.0)).clicked() {
                                action = DialogAction::Quit;
                            }
                            if components::button(ui, &theme, ButtonSpec::new("Cancel").kind(ButtonKind::Ghost).height(30.0)).clicked() {
                                action = DialogAction::Close;
                            }
                        });
                    }
                    None => {}
                }
                let used = inner.min_rect().height() + pad * 2.0;
                if (used - last_h).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(height_id, used));
                    ui.ctx().request_repaint();
                }
            });

        if closing {
            self.pending_dialog = None;
            return;
        }
        match action {
            DialogAction::Close => self.pending_dialog = None,
            DialogAction::OpenProviders => {
                self.pending_dialog = None;
                self.open_settings(SettingsTab::Providers);
            }
            DialogAction::Clone => {
                if let Some(Dialog::CloneRepository { url, target }) = self.pending_dialog.take() {
                    self.clone_repository(url, target);
                }
            }
            DialogAction::Quit => {
                self.pending_dialog = None;
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            DialogAction::Connect { anyway } => self.begin_connect(ctx, anyway),
            DialogAction::AddAgent(agent) => self.add_agent(agent),
            DialogAction::SetUpFree => {
                let handle = self.rt.handle().clone();
                self.services.set_up_free(&handle, ctx);
            }
            DialogAction::SignIn(agent) => match crate::ai::cli_agent::open_login(agent) {
                Ok(()) => self.show_toast(ToastKind::Info, format!("Sign in to {} in Terminal", agent.name()), Some("Come back and choose Re-check when it finishes.".into())),
                Err(e) => self.show_toast(ToastKind::Error, "Could not open Terminal".into(), Some(e)),
            },
            DialogAction::Recheck => {
                let handle = self.rt.handle().clone();
                self.services.probe_agents(&handle, ctx);
            }
            DialogAction::Copy(text) => {
                ctx.copy_text(text);
                self.show_toast(ToastKind::Info, "Copied".into(), None);
            }
            DialogAction::None => {}
        }
        if self.pending_dialog.is_none() {
            ctx.data_mut(|d| d.remove::<f64>(t0_id));
        }
    }

    pub fn clone_repository(&mut self, url: String, target: String) {
        let url = url.trim().to_string();
        let target_path = PathBuf::from(target.trim());
        if url.is_empty() {
            self.show_toast(ToastKind::Error, "Enter a repository URL".into(), None);
            return;
        }
        if !target_path.is_dir() {
            self.show_toast(ToastKind::Error, "Choose an existing folder".into(), None);
            return;
        }
        let empty = std::fs::read_dir(&target_path)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !empty {
            self.show_toast(
                ToastKind::Error,
                "Choose an empty folder".into(),
                Some("Palm clones into this folder so it must be empty.".into()),
            );
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        let clone_target = target_path.clone();
        let announced_url = url.clone();
        self.rt.spawn(async move {
            let output = tokio::process::Command::new("git")
                .arg("clone")
                .arg("--progress")
                .arg(&url)
                .arg(".")
                .current_dir(&clone_target)
                .output()
                .await;
            let result = match output {
                Ok(output) if output.status.success() => Ok(()),
                Ok(output) => Err(String::from_utf8_lossy(&output.stderr).trim().to_string()),
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.clone_rx = Some((target_path, rx));
        self.show_toast(ToastKind::Info, "Cloning repository…".into(), Some(announced_url));
    }
}

/// The part of the appearance settings the theme depends on. Zoom is applied
/// separately so dragging the scale slider never re-resolves the palette.
fn appearance_key(appearance: &AppearanceSettings) -> AppearanceSettings {
    AppearanceSettings { ui_scale: 1.0, ..appearance.clone() }
}

/// How long a page takes to fade in when you switch to it.
const PAGE_FADE: f32 = 0.14;

impl eframe::App for PalmApp {
    /// egui eases scroll steps of 8 pt or more over a tenth of a second, which
    /// is right for a mouse wheel's notches but makes a fast trackpad flick
    /// trail behind the fingers. Pixel-precise deltas (trackpads, Magic
    /// Mouse) are split into steps egui applies at once.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if !raw_input.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } if delta.length() >= 8.0)) {
            return;
        }
        let events = std::mem::take(&mut raw_input.events);
        for event in events {
            match event {
                egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, modifiers } if delta.length() >= 8.0 => {
                    let pieces = (delta.length() / 7.5).ceil();
                    for _ in 0..pieces as usize {
                        raw_input.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: delta / pieces, modifiers });
                    }
                }
                other => raw_input.events.push(other),
            }
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = self.theme.chrome();
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background();
        self.apply_services(ctx);
        self.sync_appearance(ctx);
        self.handle_close_request(ctx);
        self.poll_menu(ctx);
        if !self.show_onboarding {
            self.handle_shortcuts(ctx);
        }
        // Centre the traffic lights in Palm's 40 pt titlebar (AppKit points,
        // so the egui zoom factor applies).
        let zoom = ctx.zoom_factor() as f64;
        crate::native::position_traffic_lights(TRAFFIC_LIGHTS_X, TITLEBAR_H as f64 * zoom / 2.0);

        let theme = self.theme.clone();
        let chrome = theme.chrome();
        let on_bare_home = self.nav == Nav::Home && self.active_thread.is_none() && self.pending_dialog.is_none();
        self.launch_frame = self.launch.tick(ctx, on_bare_home);
        if on_bare_home {
            self.home_seen = true;
        } else if self.home_seen {
            self.home_intro_done = true;
        }
        let launch_frame = self.launch_frame;
        let open = !self.sidebar_collapsed;
        let duration = theme.anim(0.16);
        let sidebar_w = SIDEBAR_W * ctx.animate_bool_with_time_and_easing(egui::Id::new("palm-sidebar-open"), open, duration, egui::emath::easing::cubic_out);
        // The side panel sits beside the conversation, never over Settings
        // or the list pages.
        self.tick_panels(ctx);
        let panel_on = self.panel.open && self.workspace.is_some() && self.nav == Nav::Home;
        let panel_t = ctx.animate_bool_with_time_and_easing(egui::Id::new("palm-side-panel-open"), panel_on, theme.anim(0.16), egui::emath::easing::cubic_out);

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(chrome))
            .show(ctx, |ui| {
                let full = ctx.screen_rect();
                let c = &theme.colors;
                ui.painter().rect_filled(full, CornerRadius::ZERO, chrome);

                // The whole titlebar right of the traffic lights drags the
                // window; buttons and tabs added later sit on top of it.
                let drag_rect = Rect::from_min_max(
                    egui::pos2(full.left() + 76.0, full.top()),
                    egui::pos2(full.right(), full.top() + TITLEBAR_H),
                );
                let drag = ui.interact(drag_rect, egui::Id::new("palm-window-drag"), Sense::click_and_drag());
                if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }

                // The inset content card.
                let content_left = full.left() + sidebar_w.max(CARD_MARGIN);
                let card = Rect::from_min_max(
                    egui::pos2(content_left, full.top() + TITLEBAR_H),
                    egui::pos2(full.right() - CARD_MARGIN, full.bottom() - CARD_MARGIN),
                );
                let radius = theme.radius_content;
                ui.painter().rect_filled(card, CornerRadius::same(radius), c.panel);

                // Split the card: the page on the left, the side panel on the
                // right. The conversation keeps at least 360 pt.
                let max_panel = (card.width() - 360.0).min(card.width() * 0.62).max(crate::ui::side_panel::MIN_WIDTH);
                if panel_on {
                    self.panel.width = self.panel.width.clamp(crate::ui::side_panel::MIN_WIDTH, max_panel);
                }
                let panel_w = (self.panel.width.clamp(crate::ui::side_panel::MIN_WIDTH, max_panel) * panel_t).round();
                let page_rect = Rect::from_min_max(card.min, egui::pos2(card.right() - panel_w, card.bottom()));
                let panel_rect = Rect::from_min_max(egui::pos2(page_rect.right(), card.top()), card.max);

                // A short fade whenever the page changes.
                let page_key = egui::Id::new(self.nav as u8)
                    .with(&self.active_thread)
                    .with(if self.nav == Nav::Settings { self.settings_tab as u8 } else { 0 });
                let now = ctx.input(|i| i.time);
                let fade_id = egui::Id::new("palm-page-fade");
                let t0 = match ctx.data(|d| d.get_temp::<(egui::Id, f64)>(fade_id)) {
                    Some((key, t0)) if key == page_key => t0,
                    Some(_) => {
                        ctx.data_mut(|d| d.insert_temp(fade_id, (page_key, now)));
                        now
                    }
                    None => {
                        ctx.data_mut(|d| d.insert_temp(fade_id, (page_key, now - 10.0)));
                        now - 10.0
                    }
                };
                // During the opening sequence the page holds its entrance until
                // the app arrives, and the wallpaper under the cover stays solid.
                if launch_frame.is_some_and(|f| !f.ui) {
                    ctx.data_mut(|d| d.insert_temp(fade_id, (page_key, now)));
                }
                let fade = if launch_frame.is_some() {
                    1.0
                } else if theme.motion > 0.0 {
                    ease_out_cubic((now - t0) as f32 / PAGE_FADE)
                } else {
                    1.0
                };
                if fade < 1.0 {
                    ctx.request_repaint();
                }

                // List pages rise into place; Home stages its own entrance.
                let rise = if matches!(self.nav, Nav::Threads | Nav::Automations | Nav::Settings) { (1.0 - fade) * 6.0 } else { 0.0 };
                let mut page = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(page_rect.translate(Vec2::new(0.0, rise)))
                        .id_salt("palm-page")
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                page.set_clip_rect(page_rect);
                if fade < 1.0 {
                    page.set_opacity(fade);
                }
                match self.nav {
                    Nav::Home => home::show(self, &mut page),
                    Nav::Threads => self.show_threads_page(&mut page),
                    Nav::Automations => self.show_automations_page(&mut page),
                    Nav::Settings => settings::show(self, &mut page, page_rect),
                }

                if panel_w > 0.5 {
                    let mut panel_ui = ui.new_child(egui::UiBuilder::new().max_rect(panel_rect).id_salt("palm-side-panel"));
                    panel_ui.set_clip_rect(panel_rect);
                    if panel_t < 1.0 {
                        panel_ui.set_opacity(panel_t);
                    }
                    self.show_side_panel(&mut panel_ui, panel_rect);
                }

                // Round the card: mask its corners with the chrome colour so
                // whatever the page paints (wallpaper, editor) gets the radius.
                let r = radius as f32;
                let w = r * 0.6 + 2.0;
                ui.painter().with_clip_rect(card).rect_stroke(
                    card.expand(w / 2.0),
                    CornerRadius::same((r + w / 2.0).round() as u8),
                    Stroke::new(w, chrome),
                    egui::StrokeKind::Middle,
                );
                ui.painter().rect_stroke(card, CornerRadius::same(radius), Stroke::new(1.0_f32, c.hairline), egui::StrokeKind::Inside);

                // Sidebar (slides with its width).
                let body_top = full.top() + TITLEBAR_H;
                if sidebar_w > 0.5 {
                    let side = Rect::from_min_size(
                        egui::pos2(full.left() + sidebar_w - SIDEBAR_W, body_top),
                        Vec2::new(SIDEBAR_W, full.bottom() - body_top),
                    );
                    let clip = Rect::from_min_max(egui::pos2(full.left(), body_top), egui::pos2(full.left() + sidebar_w, full.bottom()));
                    let mut side_ui = ui.new_child(egui::UiBuilder::new().max_rect(side).id_salt("palm-sidebar"));
                    side_ui.set_clip_rect(clip);
                    if sidebar_w < SIDEBAR_W - 0.5 {
                        side_ui.set_opacity(sidebar_w / SIDEBAR_W);
                    }
                    sidebar::show(self, &mut side_ui, &theme, side);
                }

                self.draw_titlebar(ui, &theme, full, sidebar_w, content_left);

                if let Some(frame) = launch_frame {
                    let geometry = theme::beam_geometry(self.wallpaper_variant());
                    crate::ui::launch::paint_cover(ui.painter(), &theme, &frame, full, card, geometry);
                }
            });

        // While the cover is up, clicks land on it rather than on whatever
        // is underneath (any click or key skips ahead).
        if launch_frame.is_some_and(|f| f.chrome < 0.5) {
            egui::Area::new(egui::Id::new("palm-launch-shield"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.allocate_rect(ctx.screen_rect(), Sense::click());
                });
        }

        self.poll_agent();
        crate::ui::thread::sync_live_thread(self);
        crate::ui::composer::show_model_picker(self, ctx);
        crate::ui::thread::show_rename(self, ctx);
        if self.studio.palette.open {
            // A modal palette owns the screen: drop any menu left open beneath it.
            ctx.memory_mut(|m| m.close_popup());
            self.picker.open = false;
            let theme = self.theme.clone();
            let files = self.palette_files();
            let symbols = self.palette_symbols();
            let chats = self.palette_chats();
            let data = crate::ui::palette::PaletteData {
                files: &files,
                symbols: &symbols,
                chats: &chats,
                mode: self.store.settings.ai.mode,
                has_project: self.workspace.is_some(),
            };
            if let Some(action) = self.studio.palette.show(ctx, &theme, &data) {
                self.handle_palette_action(action);
            }
        }

        self.draw_toast(ctx);
        self.draw_dialog(ctx);
        if self.show_onboarding {
            crate::ui::onboarding::show(self, ctx);
        } else {
            // The account chosen during setup opens once the app has arrived.
            if self.launch_frame.is_none() && self.pending_dialog.is_none() {
                if let Some(dialog) = self.onboarding.take_deferred() {
                    self.pending_dialog = Some(dialog);
                }
            }
            self.onboarding.paint_unveil(ctx);
        }
        self.sync_background_activity(ctx);
        self.track_nav();

        if self.store.dirty {
            let _ = self.store.save();
        }
    }
}

/// Left edge of the close button, in AppKit points.
const TRAFFIC_LIGHTS_X: f64 = 16.0;

impl PalmApp {
    /// Cursor-style titlebar: the sidebar toggle and search beside the
    /// traffic lights, back / forward at the sidebar's edge, the page as a
    /// tab, and on the right "IDE ↗", thread actions and the panel toggle.
    fn draw_titlebar(&mut self, ui: &mut egui::Ui, theme: &Theme, full: Rect, sidebar_w: f32, content_left: f32) {
        let top = full.top();
        let slot = |x: f32| Rect::from_min_size(egui::pos2(x, top + 8.0), Vec2::splat(24.0));
        let lead = full.left() + 80.0;
        if chrome_button(ui, theme, slot(lead), "palm-sidebar-toggle", Icon::Sidebar, true, false, "Toggle sidebar  ⌘B") {
            self.sidebar_collapsed = !self.sidebar_collapsed;
        }
        if chrome_button(ui, theme, slot(lead + 26.0), "palm-search", Icon::Search, true, self.studio.palette.open, "Search chats, files and actions  ⌘K") {
            self.studio.palette.open(crate::ui::palette::PaletteMode::All);
        }
        let nav_x = (full.left() + sidebar_w - 60.0).max(lead + 60.0);
        if chrome_button(ui, theme, slot(nav_x), "palm-back", Icon::ArrowLeft, self.can_go_back(), false, "Back  ⌘[") {
            self.go_back();
        }
        if chrome_button(ui, theme, slot(nav_x + 26.0), "palm-forward", Icon::ArrowRight, self.can_go_forward(), false, "Forward  ⌘]") {
            self.go_forward();
        }

        // Right: panel toggle, thread actions, "IDE ↗".
        let mut right = full.right() - CARD_MARGIN;
        let has_project = self.workspace.is_some();
        if has_project {
            right -= 28.0;
            let r = Rect::from_min_size(egui::pos2(right, top + 6.0), Vec2::splat(28.0));
            let changes = self.workspace.as_ref().map(|w| w.status.changes.len()).unwrap_or(0);
            let tip = if changes > 0 { format!("Changes, files and terminal ({changes} changed)  ⌥⌘B") } else { "Changes, files and terminal  ⌥⌘B".to_string() };
            if chrome_button(ui, theme, r, "palm-toggle-panel", Icon::PanelRight, true, self.panel.open, &tip) {
                self.toggle_panel();
            }
            if changes > 0 && !self.panel.open {
                // A small dot says there is something to review.
                let dot = egui::pos2(r.right() - 6.0, r.top() + 7.0);
                ui.painter().circle_filled(dot, 3.5, theme.colors.sunset);
                ui.painter().circle_stroke(dot, 4.5, Stroke::new(1.5_f32, theme.chrome()));
            }
        }
        let thread = if self.nav == Nav::Home { self.active_thread.clone() } else { None };
        if let Some(id) = thread {
            right -= 30.0;
            let r = Rect::from_min_size(egui::pos2(right, top + 6.0), Vec2::splat(28.0));
            let resp = ui.interact(r, egui::Id::new("palm-thread-more"), Sense::click());
            components::paint_icon_button(ui, theme, r, &resp, Icon::More, false);
            let resp = components::pointer(resp, theme).on_hover_text("Thread actions");
            let menu_id = egui::Id::new("palm-thread-more-menu");
            if resp.clicked() {
                ui.memory_mut(|m| m.toggle_popup(menu_id));
            }
            egui::popup::popup_below_widget(ui, menu_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| crate::ui::thread::thread_menu(ui, self, &id));
        }
        if has_project {
            right = self.ide_button(ui, theme, right - 6.0, top) - 8.0;
        }

        struct Tab {
            key: &'static str,
            icon: Icon,
            label: String,
            active: bool,
            closable: bool,
        }
        let home_page = matches!(self.nav, Nav::Home | Nav::Threads | Nav::Automations);
        let active_thread = self.active_thread.as_ref().and_then(|id| self.threads.iter().find(|t| &t.id == id)).map(|t| (t.id.clone(), t.title.clone()));
        let (icon, label, closable) = match self.nav {
            Nav::Threads => (Icon::Threads, "Threads".to_string(), false),
            Nav::Automations => (Icon::Automations, "Automations".to_string(), false),
            _ => match &active_thread {
                Some((_, title)) => (Icon::Message, title.clone(), true),
                None => (Icon::SquarePen, "New thread".to_string(), false),
            },
        };
        let mut tabs = vec![Tab { key: "home", icon, label, active: home_page, closable }];
        if self.nav == Nav::Settings {
            tabs.push(Tab { key: "settings", icon: Icon::Settings, label: "Settings".into(), active: true, closable: true });
        }

        let tabs_left = content_left.max(nav_x + 58.0);
        let gap = 4.0;
        let n = tabs.len() as f32;
        let room = (right - 36.0 - tabs_left - gap * n).max(0.0);
        let width = (room / n).clamp(72.0, 220.0);
        let mut x = tabs_left;
        let mut action: Option<(&'static str, bool)> = None;
        let mut rename = false;
        for tab in &tabs {
            let rect = Rect::from_min_size(egui::pos2(x, top + 4.0), Vec2::new(width, 32.0));
            let (response, closed) =
                components::tab_pill(ui, theme, rect, egui::Id::new(("palm-tab", tab.key)), tab.icon, &tab.label, tab.active, tab.closable);
            if closed {
                action = Some((tab.key, true));
            } else if tab.key == "home" && active_thread.is_some() && self.nav == Nav::Home && response.double_clicked() {
                rename = true;
            } else if response.clicked() {
                action = Some((tab.key, false));
            }
            if tab.key == "home" && active_thread.is_some() && self.nav == Nav::Home {
                response.on_hover_text("Double-click to rename");
            }
            x += width + gap;
        }
        let plus = Rect::from_min_size(egui::pos2(x, top + 4.0), Vec2::splat(32.0));
        if chrome_button(ui, theme, plus, "palm-new-tab", Icon::Plus, true, false, "New thread  ⌘N") {
            self.new_thread();
        }

        if rename {
            if let Some((id, title)) = active_thread {
                self.renaming = Some((id, title));
            }
        }
        match action {
            Some(("home", false)) if !home_page => self.nav = Nav::Home,
            Some(("home", true)) => self.new_thread(),
            Some(("settings", true)) => self.close_settings(),
            _ => {}
        }
    }

    /// "IDE ↗" at the right of the titlebar, as in Cursor: opens the
    /// project in Palm IDE, the VS Code–based editor with Palm's agent in
    /// its right-hand side bar. Returns the button's left edge.
    fn ide_button(&mut self, ui: &mut egui::Ui, theme: &Theme, right: f32, top: f32) -> f32 {
        let c = &theme.colors;
        let label = "IDE";
        let label_g = ui.painter().layout_no_wrap(label.to_string(), theme::medium(12.0), c.text_secondary);
        let w = (10.0 + label_g.size().x + 4.0 + 12.0 + 9.0).ceil();
        let rect = Rect::from_min_size(egui::pos2(right - w, top + 7.0), Vec2::new(w, 26.0));
        let resp = ui.interact(rect, egui::Id::new("palm-open-ide"), Sense::click());
        let t = components::hover_t(ui, theme, &resp);
        if t > 0.0 {
            ui.painter().rect_filled(rect, CornerRadius::same(8), theme.alpha(c.hover, (255.0 * t) as u8));
        }
        let fg = theme.mix(c.text_secondary, c.text, t);
        let label_g = ui.painter().layout_no_wrap(label.to_string(), theme::medium(12.0), fg);
        let label_w = label_g.size().x;
        ui.painter().galley(egui::pos2(rect.left() + 10.0, rect.center().y - label_g.size().y / 2.0), label_g, fg);
        // The arrow nudges up and right on hover.
        let nudge = 1.5 * t;
        let arrow = Rect::from_center_size(egui::pos2(rect.left() + 10.0 + label_w + 4.0 + 6.0 + nudge, rect.center().y - nudge), Vec2::splat(12.0));
        Icon::ArrowUpRight.paint(ui.painter(), arrow, fg, 1.8);
        let resp = components::pointer(resp, theme);
        // Where it would open, looked up only while the pointer is on it.
        let resp = if resp.hovered() {
            let tip = if crate::ide::app().is_some() { "Open in Palm IDE" } else { "Palm IDE isn't installed" };
            resp.on_hover_text(tip)
        } else {
            resp
        };
        if resp.clicked() {
            self.open_ide();
        }
        rect.left()
    }

    /// Open the project in Palm IDE (or, until it is built, in an
    /// installed VS Code–style editor with Palm's agent panel).
    pub fn open_ide(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else {
            self.show_toast(ToastKind::Info, "Open a project first".into(), None);
            return;
        };
        match crate::ide::open(&root) {
            Ok(name) => self.show_toast(ToastKind::Success, format!("Opening in {name}"), None),
            Err(e) => self.show_toast(ToastKind::Error, "Couldn't open the IDE".into(), Some(e)),
        }
    }

    fn show_threads_page(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme.clone();
        let c = &theme.colors;
        let mut col = page_column(ui);

        // Header: title + count on the left, New thread on the right.
        col.horizontal(|ui| {
            ui.label(egui::RichText::new("Threads").font(theme::title(30.0)).color(c.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let spec = components::ButtonSpec::new("New thread").icon(Icon::SquarePen).kind(ButtonKind::Primary).height(30.0);
                if components::button(ui, &theme, spec).on_hover_text("⌘N").clicked() {
                    self.new_thread();
                }
            });
        });
        col.add_space(4.0);
        let subtitle = match self.threads.len() {
            0 => "Every conversation with an agent lands here.".to_string(),
            1 => "1 conversation".to_string(),
            n => format!("{n} conversations"),
        };
        col.label(egui::RichText::new(subtitle).font(theme::body(13.0)).color(c.text_secondary));
        col.add_space(18.0);

        if self.threads.is_empty() {
            let start = empty_state(
                &mut col,
                &theme,
                Icon::Message,
                "No threads yet",
                "Describe a task on the home screen and Palm keeps the conversation here.",
                Some(("New thread", Icon::SquarePen, true)),
            );
            if start {
                self.new_thread();
            }
            return;
        }

        // Search.
        let width = col.available_width();
        let search = components::text_field(&mut col, &theme, &mut self.thread_search, "Search threads", width, false, false);
        if self.focus_thread_search {
            search.request_focus();
            self.focus_thread_search = false;
        }
        col.add_space(14.0);

        let query = self.thread_search.trim().to_lowercase();
        let now = chrono::Local::now();
        let today = now.date_naive();
        let mut rows: Vec<_> = self
            .threads
            .iter()
            .filter(|t| {
                query.is_empty()
                    || t.title.to_lowercase().contains(&query)
                    || t.messages.iter().any(|m| m.text.to_lowercase().contains(&query))
            })
            .map(|t| (t.id.clone(), t.title.clone(), t.model.clone(), t.updated_at, t.pinned, t.messages.len()))
            .collect();
        rows.sort_by(|a, b| b.4.cmp(&a.4).then(b.3.cmp(&a.3)));
        let group_of = |pinned: bool, at: chrono::DateTime<chrono::Local>| -> &'static str {
            let days = (today - at.date_naive()).num_days();
            if pinned {
                "Pinned"
            } else if days <= 0 {
                "Today"
            } else if days == 1 {
                "Yesterday"
            } else if days < 7 {
                "This week"
            } else {
                "Earlier"
            }
        };
        let live = if self.studio.ai.running { self.agent_thread.clone() } else { None };

        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut col, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if rows.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(format!("No threads match \u{201c}{}\u{201d}", self.thread_search.trim())).font(theme::body(13.0)).color(c.text_tertiary));
                });
                return;
            }
            let mut last_group = "";
            for (n, (id, title, model, updated, pinned, count)) in rows.into_iter().enumerate() {
                let reveal = stagger(ui.ctx(), &theme, n);
                let group = group_of(pinned, updated);
                if group != last_group {
                    if !last_group.is_empty() {
                        ui.add_space(12.0);
                    }
                    ui.label(egui::RichText::new(group).font(theme::medium(11.5)).color(c.text_tertiary));
                    ui.add_space(4.0);
                    last_group = group;
                }
                let running = live.as_deref() == Some(id.as_str());
                let active = self.active_thread.as_deref() == Some(id.as_str());
                let model = if model.is_empty() { "No model".to_string() } else { model };
                let meta = format!("{model}  ·  {count} message{}", if count == 1 { "" } else { "s" });
                let resp = ui.scope(|ui| {
                    ui.set_opacity(reveal);
                    thread_row(ui, &theme, &title, &meta, &home::human_age(updated), pinned, running, active)
                }).inner;
                resp.context_menu(|ui| crate::ui::thread::thread_menu(ui, self, &id));
                if resp.clicked() {
                    open = Some(id.clone());
                }
            }
            ui.add_space(24.0);
        });
        if let Some(id) = open {
            self.open_thread(id);
        }
    }

    fn show_automations_page(&mut self, ui: &mut egui::Ui) {
        const TEMPLATES: [(Icon, &str, &str, &str); 6] = [
            (Icon::GitBranch, "Review my changes", "Read the working-tree diff and flag bugs before you commit.", "Review the uncommitted changes in this project. Point out bugs, risky edits and missing tests, most important first."),
            (Icon::Search, "Find TODOs", "Collect every TODO / FIXME and rank them by risk.", "Find every TODO, FIXME and HACK comment in this project, group them by area and rank them by how risky they are to leave."),
            (Icon::Terminal, "Fix the build", "Run the build, read the errors and fix them.", "Build this project, read the errors and warnings, and fix them one by one until the build is clean."),
            (Icon::File, "Write a README", "Summarise the project for a new contributor.", "Read this project and write a concise README: what it does, how to build and run it, and how the code is laid out."),
            (Icon::Message, "Explain this codebase", "A guided tour of the architecture.", "Give me a guided tour of this codebase: the main modules, how data flows between them, and where to start reading."),
            (Icon::Clock, "Summarise recent commits", "What changed lately, in plain words.", "Summarise the last 20 commits in this repository in plain language, grouped by feature or area."),
        ];
        let theme = self.theme.clone();
        let c = &theme.colors;
        let mut col = page_column(ui);
        col.label(egui::RichText::new("Automations").font(theme::title(30.0)).color(c.text));
        col.add_space(4.0);
        col.label(
            egui::RichText::new("Ready-made tasks for an agent. Pick one to start a thread in the current project.")
                .font(theme::body(13.0))
                .color(c.text_secondary),
        );
        col.add_space(22.0);
        col.label(egui::RichText::new("Templates").font(theme::medium(11.5)).color(c.text_tertiary));
        col.add_space(4.0);
        let mut chosen: Option<&str> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut col, |ui| {
            let fill = if theme.dark { theme.alpha(Color32::WHITE, 7) } else { Color32::WHITE };
            egui::Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0_f32, c.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (n, (icon, title, blurb, prompt)) in TEMPLATES.into_iter().enumerate() {
                        let reveal = stagger(ui.ctx(), &theme, n);
                        let row = ui.scope(|ui| {
                            ui.set_opacity(reveal);
                            list_row(ui, &theme, icon, title, blurb, false)
                        }).inner;
                        if row.clicked() {
                            chosen = Some(prompt);
                        }
                    }
                });
            ui.add_space(24.0);
        });
        if let Some(prompt) = chosen {
            self.active_thread = None;
            self.nav = Nav::Home;
            self.composer = prompt.to_string();
            self.focus_composer = true;
        }
    }
}

/// A centred reading column for list pages.
fn page_column(ui: &mut egui::Ui) -> egui::Ui {
    let rect = ui.max_rect();
    let width = (rect.width() - 64.0).clamp(240.0, 720.0);
    let column = Rect::from_min_max(
        egui::pos2(rect.center().x - width / 2.0, rect.top() + 56.0),
        egui::pos2(rect.center().x + width / 2.0, rect.bottom()),
    );
    ui.new_child(
        egui::UiBuilder::new()
            .max_rect(column)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    )
}

/// A Hoplite-style thread row: status glyph, title, quiet meta, age on the right.
#[allow(clippy::too_many_arguments)]
/// Seconds since the current page appeared (large when it has settled).
pub fn page_age(ctx: &egui::Context) -> f32 {
    let now = ctx.input(|i| i.time);
    ctx.data(|d| d.get_temp::<(egui::Id, f64)>(egui::Id::new("palm-page-fade")))
        .map(|(_, t0)| (now - t0) as f32)
        .unwrap_or(10.0)
}

/// Eased reveal (0 → 1) for the `n`th item of a list that cascades in
/// when its page opens. Requests repaints until it settles.
pub fn stagger(ctx: &egui::Context, theme: &Theme, n: usize) -> f32 {
    stagger_at(ctx, theme, n.min(8) as f32 * 0.012, 0.16)
}

/// Eased reveal for something that starts `delay` s into the page and
/// takes `dur` s.
pub fn stagger_at(ctx: &egui::Context, theme: &Theme, delay: f32, dur: f32) -> f32 {
    if theme.motion <= 0.0 {
        return 1.0;
    }
    let t = ((page_age(ctx) - delay) / dur).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    ease_out_cubic(t)
}

fn thread_row(ui: &mut egui::Ui, theme: &Theme, title: &str, meta: &str, age: &str, pinned: bool, running: bool, active: bool) -> egui::Response {
    let c = &theme.colors;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let t = components::hover_t(ui, theme, &response);
    let fill = (t * 160.0).max(if active { 255.0 } else { 0.0 });
    if fill > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(10), theme.alpha(c.hover, fill as u8));
    }
    // Status glyph.
    let glyph = Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(14.0));
    if running {
        ui.put(glyph, egui::Spinner::new().size(12.0).color(c.accent));
    } else if pinned {
        Icon::Pin.paint(ui.painter(), glyph, c.text_tertiary, 1.5);
    } else {
        Icon::Message.paint(ui.painter(), glyph, theme.mix(c.text_tertiary, c.text_secondary, t), 1.5);
    }
    let text_x = rect.left() + 36.0;
    let age_g = ui.painter().layout_no_wrap(age.to_string(), theme::body(12.0), c.text_tertiary);
    let max_w = rect.right() - text_x - age_g.size().x - 24.0;
    let title_g = components::elided(ui, title, theme::display(13.5), c.text, max_w);
    let meta_g = components::elided(ui, meta, theme::body(11.5), c.text_tertiary, max_w);
    let total = title_g.size().y + 2.0 + meta_g.size().y;
    let y = rect.center().y - total / 2.0;
    let title_h = title_g.size().y;
    ui.painter().galley(egui::pos2(text_x, y), title_g, c.text);
    ui.painter().galley(egui::pos2(text_x, y + title_h + 2.0), meta_g, c.text_tertiary);
    let age_color = if running { c.accent } else { c.text_tertiary };
    let age_text = if running { "Running".to_string() } else { age.to_string() };
    ui.painter().text(egui::pos2(rect.right() - 12.0, rect.center().y), egui::Align2::RIGHT_CENTER, age_text, theme::body(12.0), age_color);
    if running {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    }
    components::pointer(response, theme)
}

/// A two-line list row (title over a quiet subtitle).
fn list_row(ui: &mut egui::Ui, theme: &Theme, icon: Icon, title: &str, subtitle: &str, active: bool) -> egui::Response {
    let c = &theme.colors;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let t = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered(), theme.anim(0.12));
    let fill = (t * 150.0).max(if active { 255.0 } else { 0.0 });
    if fill > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_medium), theme.alpha(c.hover, fill as u8));
    }
    let badge = Rect::from_center_size(egui::pos2(rect.left() + 26.0, rect.center().y), Vec2::splat(30.0));
    ui.painter().rect(badge, CornerRadius::same(8), c.elevated, Stroke::new(1.0_f32, c.hairline), egui::StrokeKind::Inside);
    icon.paint(ui.painter(), badge.shrink(8.0), c.text_secondary, 1.6);
    let text_x = badge.right() + 12.0;
    let max_w = rect.right() - text_x - 36.0;
    let title_g = components::elided(ui, title, theme::display(13.5), c.text, max_w);
    let sub_g = components::elided(ui, subtitle, theme::body(12.0), c.text_tertiary, max_w);
    let total = title_g.size().y + 3.0 + sub_g.size().y;
    let y = rect.center().y - total / 2.0;
    let title_h = title_g.size().y;
    ui.painter().galley(egui::pos2(text_x, y), title_g, c.text);
    ui.painter().galley(egui::pos2(text_x, y + title_h + 3.0), sub_g, c.text_tertiary);
    if t > 0.0 {
        let chevron = Rect::from_center_size(egui::pos2(rect.right() - 20.0 + (1.0 - t) * -4.0, rect.center().y), Vec2::splat(14.0));
        Icon::ChevronRight.paint(ui.painter(), chevron, theme.alpha(c.text_tertiary, (255.0 * t) as u8), 1.6);
    }
    if theme.pointer_cursors {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A quiet card explaining an empty page, with an optional call to action.
fn empty_state(ui: &mut egui::Ui, theme: &Theme, icon: Icon, title: &str, body: &str, action: Option<(&str, Icon, bool)>) -> bool {
    let c = &theme.colors;
    let height = if action.is_some() { 236.0 } else { 188.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(theme.radius_card),
        theme.alpha(c.hover, 70),
        Stroke::new(1.0_f32, c.hairline),
        egui::StrokeKind::Inside,
    );
    let badge = Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 50.0), Vec2::splat(44.0));
    ui.painter().rect(badge, CornerRadius::same(12), c.elevated, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    icon.paint(ui.painter(), badge.shrink(12.0), c.text_secondary, 1.6);
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                egui::pos2(rect.left() + 32.0, badge.bottom() + 16.0),
                egui::pos2(rect.right() - 32.0, rect.bottom() - 16.0),
            ))
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    inner.label(egui::RichText::new(title).font(theme::display(15.0)).color(c.text));
    inner.add_space(4.0);
    inner.add(
        egui::Label::new(egui::RichText::new(body).font(theme::body(12.5)).color(c.text_secondary))
            .wrap()
            .halign(egui::Align::Center),
    );
    let mut clicked = false;
    if let Some((label, ic, enabled)) = action {
        inner.add_space(18.0);
        let response = inner.add_enabled_ui(enabled, |ui| {
            components::button(ui, theme, ButtonSpec::new(label).icon(ic).kind(ButtonKind::Primary).height(30.0))
        });
        clicked = enabled && response.inner.clicked();
    }
    clicked
}

/// A titlebar icon button at a fixed rect.
#[allow(clippy::too_many_arguments)]
fn chrome_button(ui: &mut egui::Ui, theme: &Theme, rect: Rect, id: &str, icon: Icon, enabled: bool, selected: bool, tip: &str) -> bool {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id));
    if !enabled {
        child.disable();
    }
    let response = child.interact(rect, egui::Id::new(id), Sense::click());
    components::paint_icon_button(&child, theme, rect, &response, icon, selected);
    let response = response.on_hover_text(tip);
    let response = if enabled && theme.pointer_cursors { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    enabled && response.clicked()
}

/// One line of text, ending in an ellipsis when it does not fit.
fn single_line(ctx: &egui::Context, text: &str, font: egui::FontId, color: Color32, max_width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat { font_id: font, color, ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ctx.fonts(|f| f.layout_job(job))
}

pub const LUM_W: usize = 48;
pub const LUM_H: usize = 30;

/// Mean luminance of `image` on a `LUM_W × LUM_H` grid, 0..1.
fn luminance_grid(image: &egui::ColorImage) -> Vec<f32> {
    let [w, h] = image.size;
    let mut sum = vec![0.0f32; LUM_W * LUM_H];
    let mut count = vec![0u32; LUM_W * LUM_H];
    for y in 0..h {
        let gy = (y * LUM_H / h.max(1)).min(LUM_H - 1);
        for x in 0..w {
            let gx = (x * LUM_W / w.max(1)).min(LUM_W - 1);
            let p = image.pixels[y * w + x];
            let l = (0.2126 * p.r() as f32 + 0.7152 * p.g() as f32 + 0.0722 * p.b() as f32) / 255.0;
            sum[gy * LUM_W + gx] += l;
            count[gy * LUM_W + gx] += 1;
        }
    }
    sum.iter().zip(&count).map(|(s, c)| if *c > 0 { s / *c as f32 } else { 0.5 }).collect()
}

#[derive(PartialEq)]
enum DialogAction {
    None,
    Close,
    Clone,
    OpenProviders,
    Quit,
    Connect { anyway: bool },
    AddAgent(crate::ai::types::CliAgent),
    SetUpFree,
    SignIn(crate::ai::types::CliAgent),
    Recheck,
    Copy(String),
}

/// What the Connect dialog needs to know about the rest of the app.
struct ConnectState<'a> {
    connected: &'a std::collections::HashSet<Account>,
    agents: &'a std::collections::HashMap<crate::ai::types::CliAgent, crate::ai::cli_agent::Status>,
    checking: bool,
    probing: bool,
    /// The free-models setup: in progress, its current step, its last error.
    free_busy: bool,
    free_step: Option<&'a str>,
    free_error: Option<&'a str>,
}

/// A right-aligned button row that takes only its own height.
fn dialog_footer(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(width, 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui)
    });
}

/// The Connect dialog. With nothing selected it lists every account Palm can
/// connect; choosing one slides to that account's card.
#[allow(clippy::too_many_arguments)]
fn connect_provider_body(
    ui: &mut egui::Ui,
    theme: &Theme,
    width: f32,
    state: &ConnectState,
    selected: &mut Option<Account>,
    back: &mut bool,
    search: &mut String,
    form: &mut ConnectForm,
) -> Option<DialogAction> {
    let c = &theme.colors;
    // Slide between the two stages.
    let stage = ui.ctx().animate_bool_with_time(egui::Id::new("palm-connect-stage"), selected.is_some(), theme.anim(0.2));
    if stage > 0.0 && stage < 1.0 {
        ui.ctx().request_repaint();
    }

    if let Some(account) = selected.clone() {
        let k = ease_out_cubic(stage);
        ui.set_opacity(k);
        ui.add_space((1.0 - k) * 10.0);
        let action = match &account {
            Account::Agent(agent) => {
                let status = state.agents.get(agent).cloned().unwrap_or_default();
                accounts::agent_card(ui, theme, width, *agent, &status, state.probing, state.connected.contains(&account), *back)?
            }
            Account::Free => {
                let status = state.agents.get(&crate::ai::types::CliAgent::OpenCode).cloned().unwrap_or_default();
                let setup = accounts::FreeSetup {
                    status: &status,
                    probing: state.probing,
                    busy: state.free_busy,
                    step: state.free_step,
                    error: state.free_error,
                    connected: state.connected.contains(&Account::Free),
                };
                accounts::free_card(ui, theme, width, &setup, *back)?
            }
            _ => accounts::key_card(ui, theme, width, &account, form, *back, state.checking)?,
        };
        return match action {
            ConnectAction::Connect => Some(DialogAction::Connect { anyway: false }),
            ConnectAction::SaveAnyway => Some(DialogAction::Connect { anyway: true }),
            ConnectAction::Back => {
                *selected = None;
                *back = false;
                *form = ConnectForm::default();
                None
            }
            ConnectAction::Cancel => Some(DialogAction::Close),
            ConnectAction::SignIn(agent) => Some(DialogAction::SignIn(agent)),
            ConnectAction::Recheck => Some(DialogAction::Recheck),
            ConnectAction::Copy(text) => Some(DialogAction::Copy(text)),
            ConnectAction::AddAgent(agent) => Some(DialogAction::AddAgent(agent)),
            ConnectAction::SetUpFree => Some(DialogAction::SetUpFree),
        };
    }

    ui.label(egui::RichText::new("Add an account").font(theme::display(16.0)).color(c.text));
    ui.add_space(6.0);
    ui.add(egui::Label::new(
        egui::RichText::new("Use a subscription you already pay for, or bring an API key. Palm talks to each provider directly.")
            .font(theme::body(12.5))
            .color(c.text_secondary),
    ).wrap());
    ui.add_space(12.0);

    let first = ui.ctx().data_mut(|d| {
        let id = egui::Id::new("palm-connect-search-focused");
        let seen = d.get_temp::<bool>(id).unwrap_or(false);
        d.insert_temp(id, true);
        !seen
    });
    if let Some(account) = accounts::chooser(ui, theme, width, search, state.connected, first) {
        *selected = Some(account);
        *back = true;
        *form = ConnectForm::default();
    }

    ui.add_space(12.0);
    let (rule, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().hline(rule.x_range(), rule.center().y, Stroke::new(1.0_f32, c.hairline));
    ui.add_space(14.0);
    let mut out = None;
    ui.allocate_ui_with_layout(Vec2::new(width, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        Icon::Lock.paint(ui.painter(), r, c.text_tertiary, 1.5);
        ui.label(egui::RichText::new("Keys stay in your Keychain").font(theme::body(11.5)).color(c.text_tertiary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if components::button(ui, theme, ButtonSpec::new("Done").kind(ButtonKind::Secondary).height(30.0)).clicked() {
                out = Some(DialogAction::Close);
            }
            if components::button(ui, theme, ButtonSpec::new("Model settings").kind(ButtonKind::Ghost).height(30.0)).clicked() {
                out = Some(DialogAction::OpenProviders);
            }
        });
    });
    out
}

fn dialog_header(ui: &mut egui::Ui, theme: &Theme, title: &str, subtitle: Option<&str>) {
    ui.label(egui::RichText::new(title).font(theme::title(22.0)).color(theme.colors.text));
    if let Some(subtitle) = subtitle {
        ui.add_space(6.0);
        ui.add(egui::Label::new(egui::RichText::new(subtitle).font(theme::body(12.5)).color(theme.colors.text_secondary)).wrap());
        ui.add_space(18.0);
    } else {
        ui.add_space(10.0);
    }
}

fn field_label(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::medium(12.0)).color(theme.colors.text_secondary));
    ui.add_space(6.0);
}

#[cfg(test)]
mod dialog_tests {
    use super::*;

    /// Drives real pointer events through the same scrim → card → row stack
    /// `draw_dialog` builds, and checks a row click opens the row instead of
    /// dismissing the dialog; a click on the scrim still dismisses.
    fn run(ctx: &egui::Context, events: Vec<egui::Event>, selected: &mut Option<Account>, closed: &mut bool) {
        let theme = Theme::resolve_with(ctx, &crate::settings::AppearanceSettings::default(), 13.0);
        let (connected, agents) = (Default::default(), Default::default());
        let state = ConnectState { connected: &connected, agents: &agents, checking: false, probing: false, free_busy: false, free_step: None, free_error: None };
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400.0, 900.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("palm-dialog")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
                let scrim = ui.allocate_rect(screen, Sense::click());
                let card = Rect::from_min_size(egui::pos2(470.0, 100.0), Vec2::new(460.0, 640.0));
                let _ = ui.interact(card, egui::Id::new("palm-dialog-card"), Sense::click());
                let outside = ui.input(|i| {
                    let start = i.pointer.press_origin().or(i.pointer.interact_pos());
                    let end = i.pointer.interact_pos();
                    !start.is_some_and(|p| card.contains(p)) && !end.is_some_and(|p| card.contains(p))
                });
                if scrim.clicked() && outside {
                    *closed = true;
                }
                let mut inner = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(card.min + Vec2::splat(24.0), Vec2::new(412.0, screen.height())))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let (mut back, mut search, mut form) = (false, String::new(), ConnectForm::default());
                let _ = connect_provider_body(&mut inner, &theme, 412.0, &state, selected, &mut back, &mut search, &mut form);
            });
        });
    }

    fn click(ctx: &egui::Context, pos: egui::Pos2, selected: &mut Option<Account>, closed: &mut bool) {
        let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        run(ctx, vec![egui::Event::PointerMoved(pos)], selected, closed);
        run(ctx, vec![btn(true)], selected, closed);
        run(ctx, vec![btn(false)], selected, closed);
        run(ctx, vec![], selected, closed);
    }

    #[test]
    fn an_agent_card_stays_open_until_asked() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, theme::FontPrefs::from_settings(&crate::settings::AppearanceSettings::default()));
        let theme = Theme::resolve_with(&ctx, &crate::settings::AppearanceSettings::default(), 13.0);
        let connected = Default::default();
        let mut agents = std::collections::HashMap::new();
        for agent in crate::ai::types::CliAgent::ALL {
            let status = crate::ai::cli_agent::Status { path: Some("/usr/bin/true".into()), version: Some("1.0".into()), signed_in: Some(true), account: Some("ChatGPT".into()), models: vec![], ..Default::default() };
            agents.insert(agent, status);
        }
        let state = ConnectState { connected: &connected, agents: &agents, checking: false, probing: false, free_busy: false, free_step: None, free_error: None };
        for agent in crate::ai::types::CliAgent::ALL {
            let mut selected = Some(Account::Agent(agent));
            for _ in 0..4 {
                let mut action = None;
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400.0, 900.0))), ..Default::default() };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (mut back, mut search, mut form) = (true, String::new(), ConnectForm::default());
                        action = connect_provider_body(ui, &theme, 412.0, &state, &mut selected, &mut back, &mut search, &mut form);
                    });
                });
                assert!(action.is_none(), "{agent:?} card acted on its own");
                assert_eq!(selected, Some(Account::Agent(agent)));
            }
        }
    }

    #[test]
    fn row_click_opens_row_and_scrim_click_closes() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, theme::FontPrefs::from_settings(&crate::settings::AppearanceSettings::default()));
        let (mut selected, mut closed) = (None, false);
        run(&ctx, vec![], &mut selected, &mut closed);
        run(&ctx, vec![], &mut selected, &mut closed);
        let anthropic = Account::Api("anthropic".into());
        let row = ctx.read_response(egui::Id::new(("palm-connect-row", &anthropic))).expect("row drawn").rect;

        click(&ctx, row.center(), &mut selected, &mut closed);
        assert!(!closed, "a row click must not dismiss the dialog");
        assert_eq!(selected, Some(anthropic));

        click(&ctx, egui::pos2(100.0, 100.0), &mut selected, &mut closed);
        assert!(closed, "a scrim click dismisses the dialog");
    }
}

/// Whether a fresh model list says anything new: ids, names, limits, or what
/// reasoning each model takes.
fn same_models(fresh: &[crate::ai::types::ModelInfo], saved: &[crate::ai::types::ModelInfo]) -> bool {
    fresh.len() == saved.len()
        && fresh.iter().zip(saved).all(|(a, b)| {
            a.id == b.id
                && a.name == b.name
                && a.supports_reasoning == b.supports_reasoning
                && a.efforts == b.efforts
                && a.context_window == b.context_window
                && a.max_output == b.max_output
        })
}

