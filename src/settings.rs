//! Durable preferences. Non-secret configuration only; API keys live in the
//! Keychain (see `ai::keys`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ai::catalog;
pub use crate::ai::mcp::McpServerConfig;
use crate::ai::permissions::{AgentMode, PermissionLevel};
use crate::ai::types::{CliAgent, ProviderConfig, Reasoning};
use crate::theme::{Appearance, FontChoice, MotionPref, ThemePreset};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: AppearanceSettings,
    pub general: GeneralSettings,
    pub personalization: PersonalizationSettings,
    pub editor: EditorSettings,
    pub ai: AiSettings,
    pub voice: VoiceSettings,
    pub terminal: TerminalSettings,
    pub browser: BrowserSettings,
    pub git: GitSettings,
    pub privacy: PrivacySettings,
    pub providers: Vec<ProviderConfig>,
    pub agents: Vec<AgentProfile>,
    pub mcp: Vec<McpServerConfig>,
    pub local_agents: LocalAgentSettings,
    pub recent_workspaces: Vec<PathBuf>,
    pub last_workspace: Option<PathBuf>,
    pub last_open_files: Vec<PathBuf>,
    pub onboarding_complete: bool,
    pub sidebar_visible: bool,
    pub ai_panel_visible: bool,
    pub terminal_visible: bool,
}

impl Default for Settings {
    fn default() -> Self {
        // Nothing is connected until the user connects it.
        let providers = Vec::new();

        Self {
            appearance: AppearanceSettings::default(),
            general: GeneralSettings::default(),
            personalization: PersonalizationSettings::default(),
            editor: EditorSettings::default(),
            ai: AiSettings::default(),
            voice: VoiceSettings::default(),
            terminal: TerminalSettings::default(),
            browser: BrowserSettings::default(),
            git: GitSettings::default(),
            privacy: PrivacySettings::default(),
            providers,
            agents: AgentProfile::defaults(),
            mcp: Vec::new(),
            local_agents: LocalAgentSettings::default(),
            recent_workspaces: Vec::new(),
            last_workspace: None,
            last_open_files: Vec::new(),
            onboarding_complete: false,
            sidebar_visible: true,
            ai_panel_visible: false,
            terminal_visible: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppearanceSettings {
    pub mode: Appearance,
    /// Interface zoom (1.0 = 100%).
    pub ui_scale: f32,
    pub density: Density,
    pub reduce_transparency: bool,
    /// Colour family for the chrome.
    pub preset: ThemePreset,
    /// Custom colours as `#rrggbb`; empty means "use the preset".
    pub accent_hex: String,
    pub background_hex: String,
    pub foreground_hex: String,
    /// Base size for interface text, in points.
    pub ui_font_size: f32,
    pub motion: MotionPref,
    pub title_font: FontChoice,
    pub display_font: FontChoice,
    pub body_font: FontChoice,
    /// Show a pointing-hand cursor over buttons and links.
    pub pointer_cursors: bool,
    pub wallpaper: WallpaperChoice,
    /// Grain laid over the home wallpaper.
    pub texture: TextureChoice,
    /// Palm's Dock and Finder icon.
    pub app_icon: AppIconChoice,
    /// Play the opening sequence when Palm starts.
    pub launch_animation: bool,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            mode: Appearance::Dark,
            ui_scale: 1.0,
            density: Density::Comfortable,
            reduce_transparency: false,
            preset: ThemePreset::Palm,
            accent_hex: String::new(),
            background_hex: String::new(),
            foreground_hex: String::new(),
            ui_font_size: 13.0,
            motion: MotionPref::System,
            title_font: FontChoice::Redaction,
            display_font: FontChoice::FunnelDisplay,
            body_font: FontChoice::OpenSans,
            pointer_cursors: true,
            wallpaper: WallpaperChoice::Shuffle,
            texture: TextureChoice::Dither,
            app_icon: AppIconChoice::Dark,
            launch_animation: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// A fine texture laid over the home wallpaper.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum TextureChoice {
    Film,
    Static,
    /// Hoplite has no off switch; files saved with the old "Off" open on Dither.
    #[default]
    #[serde(alias = "Off")]
    Dither,
}

impl TextureChoice {
    /// The choices offered in Settings, as in Hoplite.
    pub const ALL: [TextureChoice; 3] = [TextureChoice::Film, TextureChoice::Static, TextureChoice::Dither];

    pub fn label(self) -> &'static str {
        match self {
            TextureChoice::Film => "Film",
            TextureChoice::Static => "Static",
            TextureChoice::Dither => "Dither",
        }
    }
}

/// Palm's app icon: the solid black original, or a see-through glass
/// variant in the style of macOS 26's Clear icons.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum AppIconChoice {
    #[default]
    Dark,
    Clear,
}

impl AppIconChoice {
    pub const ALL: [AppIconChoice; 2] = [AppIconChoice::Dark, AppIconChoice::Clear];

    pub fn label(self) -> &'static str {
        match self {
            AppIconChoice::Dark => "Dark",
            AppIconChoice::Clear => "Clear",
        }
    }
}

/// Which of Palm's home wallpapers to show. `Shuffle` picks one per launch.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum WallpaperChoice {
    #[default]
    Shuffle,
    Dawn,
    Dusk,
    Night,
}

impl WallpaperChoice {
    pub const ALL: [WallpaperChoice; 4] =
        [WallpaperChoice::Shuffle, WallpaperChoice::Dawn, WallpaperChoice::Dusk, WallpaperChoice::Night];

    pub fn label(self) -> &'static str {
        match self {
            WallpaperChoice::Shuffle => "Shuffle",
            WallpaperChoice::Dawn => "Dawn",
            WallpaperChoice::Dusk => "Dusk",
            WallpaperChoice::Night => "Night",
        }
    }

    /// The wallpaper variant index, or `None` to shuffle.
    pub fn variant(self) -> Option<u32> {
        match self {
            WallpaperChoice::Shuffle => None,
            WallpaperChoice::Dawn => Some(0),
            WallpaperChoice::Dusk => Some(1),
            WallpaperChoice::Night => Some(2),
        }
    }
}

/// App-wide behaviour (Codex's "General" page).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GeneralSettings {
    /// Ask before quitting while an agent is working or files are unsaved.
    pub confirm_before_quit: bool,
    /// Keep the Mac awake while an agent is working.
    pub prevent_sleep: bool,
    /// Post a macOS notification when an agent finishes while Palm is in the background.
    pub notify_when_done: bool,
    /// Reopen the last workspace on launch.
    pub restore_workspace: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self { confirm_before_quit: true, prevent_sleep: false, notify_when_done: true, restore_workspace: true }
    }
}

/// How the assistant should talk to you (Codex's "Personalization" page).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PersonalizationSettings {
    /// What Palm calls you (asked on the welcome screen). Empty: unasked.
    pub name: String,
    pub personality: Personality,
    /// Free-form instructions appended to every agent's system prompt.
    pub custom_instructions: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum Personality {
    #[default]
    Pragmatic,
    Friendly,
    Concise,
    Teacher,
}

impl Personality {
    pub const ALL: [Personality; 4] =
        [Personality::Pragmatic, Personality::Friendly, Personality::Concise, Personality::Teacher];

    pub fn label(self) -> &'static str {
        match self {
            Personality::Pragmatic => "Pragmatic",
            Personality::Friendly => "Friendly",
            Personality::Concise => "Concise",
            Personality::Teacher => "Teacher",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Personality::Pragmatic => "Direct, practical answers with just enough explanation.",
            Personality::Friendly => "Warm and collaborative, explains its thinking.",
            Personality::Concise => "As short as possible. Code first, words second.",
            Personality::Teacher => "Explains the why, and points out what to learn.",
        }
    }

    /// Prompt guidance for this personality.
    pub fn guidance(self) -> &'static str {
        match self {
            Personality::Pragmatic => "Be direct and practical. Give just enough explanation to act on.",
            Personality::Friendly => "Be warm and collaborative. Briefly explain your reasoning as you go.",
            Personality::Concise => "Be extremely concise. Lead with code or the answer; skip preamble.",
            Personality::Teacher => "Explain the reasoning behind changes and point out concepts worth learning.",
        }
    }
}

impl PersonalizationSettings {
    /// The extra system-prompt section, if anything is configured.
    pub fn prompt_section(&self) -> String {
        let mut out = String::from("\n## Response style\n");
        out.push_str(self.personality.guidance());
        out.push('\n');
        let name = self.name.trim();
        if !name.is_empty() {
            out.push_str(&format!("The user's name is {name}.\n"));
        }
        let custom = self.custom_instructions.trim();
        if !custom.is_empty() {
            out.push_str("\n## User instructions\n");
            out.push_str(custom);
            out.push('\n');
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub font_size: f32,
    pub line_height: f32,
    pub tab_size: usize,
    pub word_wrap: bool,
    pub minimap: bool,
    pub line_numbers: bool,
    pub highlight_current_line: bool,
    pub autosave: bool,
    pub format_on_save: bool,
    pub bracket_matching: bool,
    pub show_whitespace: bool,
    pub cursor_blink: bool,
    pub font_family: String,
    /// The editor "Open in" hands projects to ("Cursor", "Zed"…). Empty:
    /// the first one installed.
    pub open_in: String,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_size: 13.0,
            line_height: 1.5,
            tab_size: 4,
            word_wrap: false,
            minimap: false,
            line_numbers: true,
            highlight_current_line: true,
            autosave: false,
            format_on_save: false,
            bracket_matching: true,
            show_whitespace: false,
            cursor_blink: true,
            font_family: "SF Mono".into(),
            open_in: String::new(),
        }
    }
}

impl EditorSettings {
    pub fn line_px(&self) -> f32 {
        (self.font_size * self.line_height).round()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub default_provider: String,
    pub default_model: String,
    pub reasoning: Reasoning,
    pub permission: PermissionLevel,
    pub mode: AgentMode,
    pub max_context_chars: usize,
    pub keep_conversations: bool,
    pub stream: bool,
    pub web_tools: bool,
    pub browser_inspection: bool,
    pub send_diagnostics: bool,
    pub temperature: f32,
    /// Send `temperature` with requests. Off leaves sampling to the provider,
    /// which newer reasoning models require.
    pub custom_temperature: bool,
    /// Favourite models as "provider/model", in badge order (1–9).
    pub favorites: Vec<String>,
    /// The reasoning level last set for each model, as "provider/model".
    /// Picking a model brings its level back.
    pub model_reasoning: std::collections::BTreeMap<String, Reasoning>,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            // Empty until a provider is connected.
            default_provider: String::new(),
            default_model: String::new(),
            reasoning: Reasoning::Medium,
            permission: PermissionLevel::AskForDestructive,
            mode: AgentMode::Agent,
            max_context_chars: 120_000,
            keep_conversations: true,
            stream: true,
            web_tools: true,
            browser_inspection: true,
            send_diagnostics: false,
            temperature: 0.2,
            custom_temperature: false,
            favorites: Vec::new(),
            model_reasoning: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VoiceSettings {
    /// Show the microphone in the composer.
    pub enabled: bool,
    /// Send the prompt as soon as a transcript is inserted.
    pub auto_submit: bool,
    /// Only auto-send when the transcript has at least this many words.
    pub auto_submit_words: usize,
    /// Give Whisper the project name, branch and open file as spelling hints.
    pub contextual_hints: bool,
    /// Spoken language: a code like `en` or `de-DE`, `auto` to detect it, or
    /// empty to follow the Mac's language.
    pub locale: String,
    /// Which Whisper model to transcribe with (`crate::whisper::MODELS`).
    pub model: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_submit: false,
            auto_submit_words: 3,
            contextual_hints: true,
            locale: String::new(),
            model: crate::whisper::DEFAULT_MODEL.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalSettings {
    pub shell: String,
    pub font_size: f32,
    pub scrollback: usize,
    pub env: Vec<(String, String)>,
    pub confirm_kill: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            shell: crate::native::login_shell(),
            font_size: 12.0,
            scrollback: 4000,
            env: Vec::new(),
            confirm_kill: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    pub homepage: String,
    pub search_engine: String,
    pub allow_agent_inspection: bool,
    pub block_third_party_cookies: bool,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            homepage: "about:blank".into(),
            search_engine: "https://duckduckgo.com/?q=%s".into(),
            allow_agent_inspection: true,
            block_third_party_cookies: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSettings {
    pub executable: String,
    pub sign_commits: bool,
    pub confirm_forced_actions: bool,
    pub auto_fetch: bool,
}

impl Default for GitSettings {
    fn default() -> Self {
        Self { executable: "git".into(), sign_commits: false, confirm_forced_actions: true, auto_fetch: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    pub telemetry: bool,
    pub crash_reports: bool,
    pub send_code_to_providers: bool,
    pub index_locally: bool,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self { telemetry: false, crash_reports: false, send_code_to_providers: true, index_locally: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentProfile {
    pub id: String,
    pub name: String,
    pub role: String,
    pub instructions: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub mode: AgentMode,
    pub permission: PermissionLevel,
    pub reasoning: Option<Reasoning>,
    pub temperature: Option<f32>,
    pub allowed_tools: Vec<String>,
    pub working_directory: Option<PathBuf>,
    #[serde(default)]
    pub builtin: bool,
}

impl AgentProfile {
    pub fn defaults() -> Vec<AgentProfile> {
        vec![
            AgentProfile {
                id: "palm-agent".into(),
                name: "Palm Agent".into(),
                role: "General-purpose engineer".into(),
                instructions: "You are a senior software engineer. Move carefully, keep changes focused, and verify with tests. Match the existing architecture and naming.".into(),
                provider_id: None,
                model: None,
                mode: AgentMode::Agent,
                permission: PermissionLevel::AskForDestructive,
                reasoning: None,
                temperature: Some(0.2),
                allowed_tools: Vec::new(),
                working_directory: None,
                builtin: true,
            },
            AgentProfile {
                id: "reviewer".into(),
                name: "Reviewer".into(),
                role: "Code review and risk".into(),
                instructions: "Review like a staff engineer. Prioritize correctness, security, concurrency, and data loss. Cite exact lines. Be direct and skip praise.".into(),
                provider_id: None,
                model: None,
                mode: AgentMode::Review,
                permission: PermissionLevel::AskForDestructive,
                reasoning: Some(Reasoning::High),
                temperature: Some(0.1),
                allowed_tools: vec!["read_file".into(), "search_files".into(), "git_diff".into(), "search_symbols".into()],
                working_directory: None,
                builtin: true,
            },
            AgentProfile {
                id: "researcher".into(),
                name: "Researcher".into(),
                role: "Docs and API research".into(),
                instructions: "Research the codebase and the web. Prefer primary sources and exact API versions. Clearly separate verified facts from inference.".into(),
                provider_id: None,
                model: None,
                mode: AgentMode::Research,
                permission: PermissionLevel::AskForDestructive,
                reasoning: Some(Reasoning::High),
                temperature: Some(0.3),
                allowed_tools: vec!["read_file".into(), "search_files".into(), "fetch_url".into(), "search_symbols".into()],
                working_directory: None,
                builtin: true,
            },
            AgentProfile {
                id: "debugger".into(),
                name: "Debugger".into(),
                role: "Failure analysis".into(),
                instructions: "Find the root cause. Start from the failure, form candidates, and test them. Do not paper over errors. Add a regression test when possible.".into(),
                provider_id: None,
                model: None,
                mode: AgentMode::Agent,
                permission: PermissionLevel::AskForDestructive,
                reasoning: Some(Reasoning::High),
                temperature: Some(0.1),
                allowed_tools: Vec::new(),
                working_directory: None,
                builtin: true,
            },
        ]
    }
}

/// How new threads with a local agent are set up.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LocalAgentSettings {
    /// The agent new local threads start with.
    pub default_agent: Option<CliAgent>,
    /// The model each agent starts with, by agent id.
    pub models: std::collections::BTreeMap<String, String>,
    pub workspace: WorkspaceMode,
    /// Folders local agents may be pointed at.
    pub folders: Vec<LocalFolder>,
}

impl Default for LocalAgentSettings {
    fn default() -> Self {
        Self { default_agent: None, models: Default::default(), workspace: WorkspaceMode::Direct, folders: Vec::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMode {
    /// Work in the folder itself.
    #[default]
    Direct,
    /// Work in a separate Git worktree, when the folder is a repository.
    Worktree,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct LocalFolder {
    pub path: PathBuf,
    /// A command run once in each new worktree (install dependencies, say).
    #[serde(default)]
    pub worktree_setup: String,
}

/// Ids providers were saved under before the catalog, and what they are now.
const RENAMED: &[(&str, &str)] = &[
    ("moonshot", "moonshotai"),
    ("qwen", "alibaba"),
    ("zhipu", "zai"),
    ("vercel-ai-gateway", "vercel"),
    ("cloudflare-ai-gateway", "cloudflare-ai-gateway"),
];

/// Bring providers saved by an earlier version up to date.
///
/// Earlier versions listed every provider whether or not it had a key. Now the
/// list holds only what the user connected, so an entry survives if it has a
/// key in the Keychain, or is a custom endpoint the user filled in.
fn migrate_providers(settings: &mut Settings) {
    let old = std::mem::take(&mut settings.providers);
    let mut renamed: Vec<(String, String)> = Vec::new();
    for mut provider in old {
        if provider.agent.is_some() {
            settings.providers.push(provider);
            continue;
        }
        if provider.catalog.is_empty() {
            let new_id = RENAMED.iter().find(|(from, _)| *from == provider.id).map(|(_, to)| *to).unwrap_or(provider.id.as_str()).to_string();
            if let Some(entry) = catalog::provider(&new_id) {
                // A built-in from before the catalog.
                crate::ai::keys::rename(crate::ai::keys::PROVIDERS, &provider.id, &new_id);
                if crate::ai::keys::load(&new_id).is_none() {
                    continue;
                }
                let mut fresh = entry.config(Default::default());
                fresh.enabled = provider.enabled;
                fresh.custom_headers = provider.custom_headers;
                fresh.default_reasoning = provider.default_reasoning;
                if provider.id != new_id {
                    renamed.push((provider.id.clone(), new_id));
                }
                settings.providers.push(fresh);
                continue;
            }
            // A custom endpoint: keep it only if it was ever set up.
            if provider.base_url.trim().is_empty() {
                continue;
            }
            for model in &mut provider.models {
                model.builtin = false;
            }
            settings.providers.push(provider);
            continue;
        }
        catalog::hydrate(&mut provider);
        settings.providers.push(provider);
    }
    for (from, to) in renamed {
        if settings.ai.default_provider == from {
            settings.ai.default_provider = to.clone();
        }
        for favorite in &mut settings.ai.favorites {
            if let Some(rest) = favorite.strip_prefix(&format!("{from}/")) {
                *favorite = format!("{to}/{rest}");
            }
        }
    }
    // The default must point at something connected, or at nothing.
    let default_ok = settings
        .providers
        .iter()
        .any(|p| p.id == settings.ai.default_provider && p.model(&settings.ai.default_model).is_some());
    if !default_ok {
        match settings.providers.iter().find(|p| p.id == settings.ai.default_provider).or(settings.providers.first()) {
            Some(provider) => {
                settings.ai.default_provider = provider.id.clone();
                settings.ai.default_model = provider.effective_model();
            }
            None => {
                settings.ai.default_provider.clear();
                settings.ai.default_model.clear();
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    pub path: PathBuf,
    pub settings: Settings,
    pub dirty: bool,
}

impl SettingsStore {
    pub fn load_default() -> Self {
        let base = dirs::data_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Library/Application Support"))
            .join("Palm");
        Self::load(base.join("settings.json"))
    }

    pub fn load(path: PathBuf) -> Self {
        let mut settings = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .unwrap_or_default();
        migrate_providers(&mut settings);
        for profile in AgentProfile::defaults() {
            if !settings.agents.iter().any(|a| a.id == profile.id) {
                settings.agents.push(profile);
            }
        }
        Self { path, settings, dirty: false }
    }

    pub fn save(&mut self) -> Result<(), String> {
        let dir = self.path.parent().ok_or("Invalid settings path")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not create settings folder: {e}"))?;
        let text = serde_json::to_string_pretty(&self.settings).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("Could not write settings: {e}"))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("Could not save settings: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        }
        self.dirty = false;
        Ok(())
    }

    pub fn maybe_save(&mut self) {
        if self.dirty {
            let _ = self.save();
        }
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.settings.providers.iter().find(|p| p.id == id)
    }

    pub fn provider_mut(&mut self, id: &str) -> Option<&mut ProviderConfig> {
        self.settings.providers.iter_mut().find(|p| p.id == id)
    }

    pub fn agent(&self, id: &str) -> Option<&AgentProfile> {
        self.settings.agents.iter().find(|a| a.id == id)
    }

    pub fn add_recent(&mut self, path: &Path) {
        let path = path.to_path_buf();
        self.settings.recent_workspaces.retain(|p| p != &path);
        self.settings.recent_workspaces.insert(0, path.clone());
        self.settings.recent_workspaces.truncate(8);
        self.settings.last_workspace = Some(path);
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = SettingsStore::load(path.clone());
        assert!(store.settings.providers.is_empty(), "nothing is connected on a fresh install");
        assert!(store.settings.ai.default_provider.is_empty());
        assert!(store.settings.agents.iter().any(|a| a.id == "palm-agent"));
        store.settings.editor.font_size = 15.0;
        store.dirty = true;
        store.save().unwrap();
        let loaded = SettingsStore::load(path);
        assert_eq!(loaded.settings.editor.font_size, 15.0);
    }

    #[test]
    fn settings_from_before_the_catalog_still_load() {
        // The exact shape earlier versions wrote: brand names as `kind`, every
        // provider listed whether or not it was ever connected.
        let old = r#"{
          "appearance": {"mode": "Light"},
          "editor": {"font_size": 15.0},
          "ai": {"default_provider": "openai", "default_model": "gpt-5-mini", "reasoning": "maximum", "temperature": 0.2, "favorites": ["moonshot/kimi-k2-thinking"]},
          "providers": [
            {"id": "openai", "kind": "open_a_i", "name": "OpenAI", "base_url": "https://api.openai.com/v1", "default_model": "gpt-5-mini", "enabled": true, "custom_headers": [],
             "models": [{"id": "gpt-5.1", "name": "GPT-5.1", "context_window": 400000, "max_output": 8192, "supports_tools": true, "supports_reasoning": true, "supports_vision": true, "input_price": 1.25, "output_price": 10.0, "reasoning_style": "effort"}], "default_reasoning": "medium"},
            {"id": "minimax", "kind": "mini_max", "name": "MiniMax", "base_url": "https://api.minimax.io/v1", "default_model": "MiniMax-M2", "enabled": true, "custom_headers": [], "models": [], "default_reasoning": "medium"},
            {"id": "groq", "kind": "groq", "name": "Groq", "base_url": "https://api.groq.com/openai/v1", "default_model": "x", "enabled": true, "custom_headers": [], "models": [], "default_reasoning": "medium"},
            {"id": "custom", "kind": "custom", "name": "Custom endpoint", "base_url": "", "default_model": "", "enabled": true, "custom_headers": [], "models": [], "default_reasoning": "medium"},
            {"id": "custom-2", "kind": "custom", "name": "My server", "base_url": "http://localhost:1234/v1", "default_model": "local", "enabled": true, "custom_headers": [],
             "models": [{"id": "local", "name": "Local", "context_window": 8192, "max_output": 2048, "supports_tools": true, "supports_reasoning": false, "supports_vision": false, "input_price": null, "output_price": null}], "default_reasoning": "medium"}
          ],
          "mcp": [{"id": "mcp-1", "name": "GitHub", "command": "npx", "args": ["-y", "server"], "env": [], "enabled": true}]
        }"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, old).unwrap();
        let mut store = SettingsStore::load(path.clone());

        // The rest of the file survives: a parse failure would reset it all.
        assert_eq!(store.settings.appearance.mode, Appearance::Light);
        assert_eq!(store.settings.editor.font_size, 15.0);
        assert_eq!(store.settings.ai.reasoning, Reasoning::Maximum);
        assert_eq!(store.settings.mcp.len(), 1);
        assert_eq!(store.settings.mcp[0].command, "npx");

        // Never-connected built-ins are gone (no key in the Keychain for any of
        // them here); the custom endpoint the user set up stays, as theirs.
        let ids: Vec<&str> = store.settings.providers.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["custom-2"]);
        let custom = &store.settings.providers[0];
        assert!(custom.is_custom());
        assert_eq!(custom.protocol, crate::ai::types::Protocol::Chat);
        assert_eq!(custom.models.len(), 1);
        assert_eq!(store.settings.ai.default_provider, "custom-2");
        assert_eq!(store.settings.ai.default_model, "local");

        // And it round-trips, keeping the user's own model.
        store.dirty = true;
        store.save().unwrap();
        let again = SettingsStore::load(path);
        assert_eq!(again.settings.providers[0].models.len(), 1);
        assert_eq!(again.settings.providers[0].models[0].id, "local");
    }

    #[test]
    fn connected_catalog_providers_reload_with_current_models() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = SettingsStore::load(path.clone());
        let mut deepseek = catalog::provider("deepseek").unwrap().config(Default::default());
        deepseek.default_model = deepseek.models[1].id.clone();
        let chosen = deepseek.default_model.clone();
        store.settings.providers.push(deepseek);
        store.settings.providers.push(crate::ai::cli_agent::provider_config(CliAgent::Codex, &Default::default()));
        store.dirty = true;
        store.save().unwrap();

        // Catalog models are not written out; they come from the catalog.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("\"context_window\": 1048576"));
        let loaded = SettingsStore::load(path);
        let deepseek = loaded.provider("deepseek").unwrap();
        assert!(deepseek.models.len() >= 2);
        assert!(deepseek.models.iter().all(|m| m.builtin));
        assert_eq!(deepseek.default_model, chosen);
        assert_eq!(deepseek.base_url, "https://api.deepseek.com");
        let codex = loaded.provider("codex").unwrap();
        assert_eq!(codex.agent, Some(CliAgent::Codex));
        assert!(!codex.models.is_empty());
    }

    #[test]
    fn recent_workspaces_deduplicate() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::load(dir.path().join("s.json"));
        store.add_recent(Path::new("/tmp/a"));
        store.add_recent(Path::new("/tmp/b"));
        store.add_recent(Path::new("/tmp/a"));
        assert_eq!(store.settings.recent_workspaces, vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")]);
    }

    #[test]
    fn older_settings_files_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"appearance":{"mode":"Light","ui_scale":1.0,"density":"Compact","reduce_transparency":false}}"#).unwrap();
        let store = SettingsStore::load(path);
        let a = &store.settings.appearance;
        assert_eq!(a.mode, Appearance::Light);
        assert_eq!(a.density, Density::Compact);
        assert_eq!(a.preset, ThemePreset::Palm);
        assert_eq!(a.title_font, FontChoice::Redaction);
        assert_eq!(a.ui_font_size, 13.0);
        assert!(store.settings.general.confirm_before_quit);
    }

    #[test]
    fn appearance_customisation_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = SettingsStore::load(path.clone());
        store.settings.appearance.preset = ThemePreset::Navy;
        store.settings.appearance.accent_hex = "#3366ff".into();
        store.settings.appearance.motion = MotionPref::Reduce;
        store.settings.personalization.custom_instructions = "Use British English.".into();
        store.dirty = true;
        store.save().unwrap();
        let loaded = SettingsStore::load(path);
        assert_eq!(loaded.settings.appearance, store.settings.appearance);
        assert!(loaded.settings.personalization.prompt_section().contains("British English"));
    }

    #[test]
    fn secrets_are_not_in_settings_shape() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::load(dir.path().join("s.json"));
        store.save().unwrap();
        let text = std::fs::read_to_string(&store.path).unwrap();
        assert!(!text.contains("api_key"));
        assert!(!text.contains("sk-"));
    }
}
