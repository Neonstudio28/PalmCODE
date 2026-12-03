//! Provider-agnostic types for Palm's AI layer.
//!
//! Everything the UI knows about models lives here. Providers translate these
//! types into their own wire formats; no provider-specific shape leaks upward.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The wire protocol a provider speaks. Every provider in the catalog maps
/// onto one of these four.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// OpenAI chat completions, the dialect most providers implement.
    #[default]
    Chat,
    /// OpenAI Responses.
    Responses,
    /// Anthropic Messages.
    Anthropic,
    /// Google Gemini `generateContent`.
    Google,
}

impl Protocol {
    pub fn parse(text: &str) -> Self {
        match text {
            "responses" => Protocol::Responses,
            "anthropic" => Protocol::Anthropic,
            "google" => Protocol::Google,
            _ => Protocol::Chat,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Protocol::Chat => "OpenAI chat completions",
            Protocol::Responses => "OpenAI Responses",
            Protocol::Anthropic => "Anthropic Messages",
            Protocol::Google => "Google Gemini",
        }
    }
}

// Settings written by earlier versions stored a provider brand here
// ("open_a_i", "moonshot", …). Anything unrecognised is the chat protocol, so
// an old settings file always loads.
impl<'de> Deserialize<'de> for Protocol {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(Protocol::parse(&text))
    }
}

/// A coding agent Palm drives through its own command-line tool. The tool
/// holds the sign-in; Palm never sees or stores those credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CliAgent {
    ClaudeCode,
    Codex,
    Grok,
    Copilot,
    Cursor,
    OpenCode,
}

impl CliAgent {
    pub const ALL: [CliAgent; 6] =
        [CliAgent::ClaudeCode, CliAgent::Codex, CliAgent::Grok, CliAgent::Copilot, CliAgent::Cursor, CliAgent::OpenCode];

    /// The provider id an agent is stored under.
    pub fn id(self) -> &'static str {
        match self {
            CliAgent::ClaudeCode => "claude-code",
            CliAgent::Codex => "codex",
            CliAgent::Grok => "grok-build",
            CliAgent::Copilot => "copilot-cli",
            CliAgent::Cursor => "cursor-agent",
            CliAgent::OpenCode => "opencode-cli",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            CliAgent::ClaudeCode => "Claude Code",
            CliAgent::Codex => "Codex",
            CliAgent::Grok => "Grok Build",
            CliAgent::Copilot => "GitHub Copilot",
            CliAgent::Cursor => "Cursor",
            CliAgent::OpenCode => "OpenCode",
        }
    }

    /// The executable Palm looks for. (Cursor's installer also links it as
    /// `agent`, a name too generic to trust on its own; see `locate`.)
    pub fn binary(self) -> &'static str {
        match self {
            CliAgent::ClaudeCode => "claude",
            CliAgent::Codex => "codex",
            CliAgent::Grok => "grok",
            CliAgent::Copilot => "copilot",
            CliAgent::Cursor => "cursor-agent",
            CliAgent::OpenCode => "opencode",
        }
    }

    /// What the sign-in is, in the account's own words.
    pub fn account(self) -> &'static str {
        match self {
            CliAgent::ClaudeCode => "Claude subscription",
            CliAgent::Codex => "ChatGPT subscription",
            CliAgent::Grok => "Grok subscription",
            CliAgent::Copilot => "Copilot subscription",
            CliAgent::Cursor => "Cursor subscription",
            CliAgent::OpenCode => "OpenCode account",
        }
    }

    /// The catalog provider this agent's subscription stands in for, when
    /// the catalog lists one that Palm cannot reach directly.
    pub fn catalog_id(self) -> Option<&'static str> {
        match self {
            CliAgent::Copilot => Some("github-copilot"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Reasoning {
    /// Do not request reasoning.
    Off,
    Low,
    #[default]
    Medium,
    High,
    /// OpenAI's and Anthropic's "xhigh": above High, below the model's most.
    #[serde(alias = "xhigh")]
    ExtraHigh,
    Maximum,
}

impl Reasoning {
    pub const ALL: [Reasoning; 6] = [
        Reasoning::Off,
        Reasoning::Low,
        Reasoning::Medium,
        Reasoning::High,
        Reasoning::ExtraHigh,
        Reasoning::Maximum,
    ];

    /// The levels that think, lowest first.
    pub const THINKING: [Reasoning; 5] =
        [Reasoning::Low, Reasoning::Medium, Reasoning::High, Reasoning::ExtraHigh, Reasoning::Maximum];

    /// The levels a model offers, lowest first: one per effort it accepts,
    /// or Low to Maximum when it takes a thinking budget instead. Empty when
    /// it doesn't reason, or reasons on its own with nothing to set.
    pub fn levels_for(model: &ModelInfo) -> Vec<Reasoning> {
        if !model.supports_reasoning {
            return Vec::new();
        }
        let mut levels: Vec<Reasoning> = model
            .efforts
            .iter()
            .filter_map(|e| match e.as_str() {
                "low" => Some(Reasoning::Low),
                "medium" => Some(Reasoning::Medium),
                "high" => Some(Reasoning::High),
                "xhigh" => Some(Reasoning::ExtraHigh),
                "max" => Some(Reasoning::Maximum),
                _ => None,
            })
            .collect();
        levels.sort();
        levels.dedup();
        if levels.is_empty() {
            match model.reasoning_style {
                // The model decides how long to think: nothing to choose.
                ReasoningStyle::Native => Vec::new(),
                _ => vec![Reasoning::Low, Reasoning::Medium, Reasoning::High, Reasoning::Maximum],
            }
        } else {
            levels
        }
    }

    /// The level among `levels` closest to this one.
    pub fn nearest(self, levels: &[Reasoning]) -> Reasoning {
        levels
            .iter()
            .copied()
            .min_by_key(|l| ((l.level() as i32 - self.level() as i32).abs(), l.level()))
            .unwrap_or(self)
    }

    pub fn label(self) -> &'static str {
        match self {
            Reasoning::Off => "Off",
            Reasoning::Low => "Low",
            Reasoning::Medium => "Medium",
            Reasoning::High => "High",
            Reasoning::ExtraHigh => "Extra high",
            Reasoning::Maximum => "Maximum",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Reasoning::Off => "Off",
            Reasoning::Low => "Low",
            Reasoning::Medium => "Med",
            Reasoning::High => "High",
            Reasoning::ExtraHigh => "XHigh",
            Reasoning::Maximum => "Max",
        }
    }

    /// The level's rank, Off = 0 to Maximum = 5.
    pub fn level(self) -> u8 {
        match self {
            Reasoning::Off => 0,
            Reasoning::Low => 1,
            Reasoning::Medium => 2,
            Reasoning::High => 3,
            Reasoning::ExtraHigh => 4,
            Reasoning::Maximum => 5,
        }
    }

    pub fn from_level(level: u8) -> Self {
        match level {
            0 => Reasoning::Off,
            1 => Reasoning::Low,
            2 => Reasoning::Medium,
            3 => Reasoning::High,
            4 => Reasoning::ExtraHigh,
            _ => Reasoning::Maximum,
        }
    }

    /// OpenAI / OpenRouter style effort string.
    pub fn openai_effort(self) -> Option<&'static str> {
        match self {
            Reasoning::Off => None,
            Reasoning::Low => Some("low"),
            Reasoning::Medium => Some("medium"),
            Reasoning::High => Some("high"),
            Reasoning::ExtraHigh => Some("high"),
            Reasoning::Maximum => Some("high"),
        }
    }

    /// The closest effort this model accepts. `allowed` comes from the
    /// catalog; an empty list means the usual low / medium / high.
    pub fn effort_for(self, allowed: &[String]) -> Option<String> {
        const ORDER: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];
        let rank = |name: &str| ORDER.iter().position(|o| *o == name);
        if self == Reasoning::Off {
            return None;
        }
        if allowed.is_empty() {
            return self.openai_effort().map(str::to_string);
        }
        let mut known: Vec<(usize, &String)> =
            allowed.iter().filter_map(|a| rank(a).map(|r| (r, a))).collect();
        if known.is_empty() {
            return allowed.first().cloned();
        }
        known.sort_by_key(|(r, _)| *r);
        if self == Reasoning::Maximum {
            return known.last().map(|(_, a)| (*a).clone());
        }
        let want = match self {
            Reasoning::Low => 1,
            Reasoning::Medium => 2,
            Reasoning::ExtraHigh => 4,
            _ => 3,
        };
        known
            .iter()
            .min_by_key(|(r, _)| ((*r as i32 - want as i32).abs(), *r))
            .map(|(_, a)| (*a).clone())
    }

    /// Approximate thinking token budget for Anthropic / Gemini.
    pub fn token_budget(self) -> u32 {
        match self {
            Reasoning::Off => 0,
            Reasoning::Low => 2_048,
            Reasoning::Medium => 6_000,
            Reasoning::High => 12_000,
            Reasoning::ExtraHigh => 18_000,
            Reasoning::Maximum => 24_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub context_window: u64,
    pub max_output: u64,
    pub supports_tools: bool,
    pub supports_reasoning: bool,
    pub supports_vision: bool,
    /// USD per million input tokens. `None` when unknown.
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    #[serde(default)]
    pub reasoning_style: ReasoningStyle,
    /// Effort values this model accepts, when it takes an effort setting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// Set when this model speaks a different protocol than its provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<Protocol>,
    /// Set when this model lives at a different endpoint than its provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// From the built-in catalog, so not written to settings.
    #[serde(skip)]
    pub builtin: bool,
}

impl ModelInfo {
    pub fn simple(id: &str, name: &str) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            context_window: 128_000,
            max_output: 8_192,
            supports_tools: true,
            supports_reasoning: false,
            supports_vision: false,
            input_price: None,
            output_price: None,
            reasoning_style: ReasoningStyle::None,
            efforts: Vec::new(),
            protocol: None,
            url: None,
            builtin: false,
        }
    }

    pub fn with_context(mut self, ctx: u64) -> Self {
        self.context_window = ctx;
        self
    }

    pub fn with_reasoning(mut self, style: ReasoningStyle) -> Self {
        self.supports_reasoning = true;
        self.reasoning_style = style;
        self
    }

    pub fn with_pricing(mut self, input: f64, output: f64) -> Self {
        self.input_price = Some(input);
        self.output_price = Some(output);
        self
    }

    pub fn with_vision(mut self) -> Self {
        self.supports_vision = true;
        self
    }

    /// Reasoning tokens are billed as output.
    pub fn cost_estimate(&self, usage: &TokenUsage) -> Option<f64> {
        Some(
            usage.input_tokens as f64 / 1_000_000.0 * self.input_price?
                + (usage.output_tokens + usage.reasoning_tokens) as f64 / 1_000_000.0 * self.output_price?,
        )
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningStyle {
    #[default]
    None,
    Effort,
    /// The model reasons on its own; there is nothing to request.
    Native,
    AnthropicThinking,
    GeminiThinking,
    DeepSeekReasoning,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// Unique among connected providers; also the Keychain account name.
    pub id: String,
    /// The catalog entry this came from. Empty for a custom endpoint.
    #[serde(default)]
    pub catalog: String,
    #[serde(default, alias = "kind")]
    pub protocol: Protocol,
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub default_model: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub custom_headers: Vec<Header>,
    /// Catalog models plus any the user added. Only the user's own are saved.
    #[serde(default, serialize_with = "own_models")]
    pub models: Vec<ModelInfo>,
    #[serde(default)]
    pub default_reasoning: Reasoning,
    /// How the key is sent when it is not the protocol's usual header:
    /// `"api-key"` sends it bare, `"x-header Bearer"` prefixes it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auth_header: String,
    /// Non-secret values the endpoint needs, such as an Azure resource name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, String>,
    /// Set when this is a command-line agent rather than an API endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<CliAgent>,
    /// A local server that takes no key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keyless: bool,
}

fn yes() -> bool {
    true
}

fn own_models<S: serde::Serializer>(models: &[ModelInfo], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(models.iter().filter(|m| !m.builtin))
}

impl ProviderConfig {
    /// A custom endpoint that speaks the OpenAI chat API.
    pub fn custom(id: impl Into<String>, name: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            catalog: String::new(),
            protocol: Protocol::Chat,
            name: name.into(),
            base_url: base_url.into(),
            default_model: String::new(),
            enabled: true,
            custom_headers: Vec::new(),
            models: Vec::new(),
            default_reasoning: Reasoning::Medium,
            auth_header: String::new(),
            options: BTreeMap::new(),
            agent: None,
            keyless: false,
        }
    }

    pub fn is_custom(&self) -> bool {
        self.catalog.is_empty() && self.agent.is_none()
    }

    /// Whether a run needs a key from the Keychain.
    pub fn needs_key(&self) -> bool {
        self.agent.is_none() && !self.keyless
    }

    pub fn model(&self, id: &str) -> Option<&ModelInfo> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn effective_model(&self) -> String {
        if !self.default_model.is_empty() {
            self.default_model.clone()
        } else {
            self.models.first().map(|m| m.id.clone()).unwrap_or_default()
        }
    }

    /// The protocol and endpoint for one model, which may differ from the
    /// provider's own.
    pub fn route(&self, model: &str) -> (Protocol, String) {
        let info = self.model(model);
        let protocol = info.and_then(|m| m.protocol).unwrap_or(self.protocol);
        let url = info
            .and_then(|m| m.url.as_deref())
            .map(|u| crate::ai::catalog::fill_template(u, &self.options))
            .unwrap_or_else(|| self.base_url.clone());
        (protocol, url.trim().trim_end_matches('/').to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// JSON object string as emitted by the model.
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    #[serde(default)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// Provider-specific blocks that must be sent back unchanged while a tool
    /// loop is running (thinking signatures, encrypted reasoning). Never shown.
    #[serde(skip)]
    pub state: Option<serde_json::Value>,
}

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self { role: Role::System, content: text.into(), reasoning: None, tool_calls: vec![], tool_call_id: None, name: None, state: None }
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self { role: Role::User, content: text.into(), reasoning: None, tool_calls: vec![], tool_call_id: None, name: None, state: None }
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Self { role: Role::Assistant, content: text.into(), reasoning: None, tool_calls: vec![], tool_call_id: None, name: None, state: None }
    }
    pub fn tool(call_id: impl Into<String>, name: impl Into<String>, text: impl Into<String>) -> Self {
        Self { role: Role::Tool, content: text.into(), reasoning: None, tool_calls: vec![], tool_call_id: Some(call_id.into()), name: Some(name.into()), state: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct AIRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub reasoning: Reasoning,
    /// `None` leaves sampling to the provider, which is what most reasoning
    /// models require.
    pub temperature: Option<f32>,
    pub max_tokens: u32,
}

impl AIRequest {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            system: String::new(),
            messages: Vec::new(),
            tools: Vec::new(),
            reasoning: Reasoning::Medium,
            temperature: None,
            max_tokens: 8_192,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    /// Input tokens served from the provider's prompt cache.
    #[serde(default)]
    pub cached_tokens: u64,
}

impl TokenUsage {
    pub fn total(&self) -> u64 {
        self.input_tokens + self.output_tokens + self.reasoning_tokens
    }

    pub fn add(&mut self, other: &TokenUsage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.reasoning_tokens += other.reasoning_tokens;
        self.cached_tokens += other.cached_tokens;
    }
}

/// Events emitted by a provider while a response streams in.
#[derive(Debug, Clone)]
pub enum AIEvent {
    TextDelta(String),
    ReasoningDelta(String),
    /// A fully assembled tool call (providers may batch these at the end).
    ToolCall(ToolCall),
    Usage(TokenUsage),
    /// Opaque blocks to attach to the assistant message and replay as-is.
    State(serde_json::Value),
    Done,
    /// Non-fatal diagnostic, e.g. a malformed SSE chunk.
    Warning(String),
}

pub type EventSink = tokio::sync::mpsc::UnboundedSender<AIEvent>;

#[derive(Debug, thiserror::Error)]
pub enum AIError {
    #[error("No API key is stored for {provider}.")]
    MissingKey { provider: String },
    #[error("Unable to reach {provider}.")]
    Network { provider: String, detail: String },
    #[error("{provider} rejected the request (HTTP {status}).")]
    Http {
        provider: String,
        status: u16,
        detail: String,
    },
    #[error("{provider} returned an unexpected response: {detail}")]
    Protocol { provider: String, detail: String },
    #[error("The request was cancelled.")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

impl AIError {
    /// A short, actionable title for the error banner.
    pub fn title(&self) -> String {
        match self {
            AIError::MissingKey { provider } => format!("Connect {provider}"),
            AIError::Network { provider, .. } => format!("Unable to connect to {provider}"),
            AIError::Http { provider, status, .. } if *status == 401 || *status == 403 => {
                format!("{provider} rejected your API key")
            }
            AIError::Http { provider, status, .. } if *status == 429 => {
                format!("{provider} rate limit reached")
            }
            AIError::Http { provider, status, .. } => format!("{provider} returned HTTP {status}"),
            AIError::Protocol { provider, .. } => format!("{provider} sent an unexpected response"),
            AIError::Cancelled => "Request cancelled".to_string(),
            AIError::Other(msg) => msg.clone(),
        }
    }

    pub fn action_hint(&self) -> String {
        match self {
            AIError::MissingKey { .. } => "Add an API key in Settings → Providers.".to_string(),
            AIError::Network { .. } => "Check your network connection, then retry.".to_string(),
            AIError::Http { status: 401 | 403, .. } => {
                "Check your API key and base URL in Settings → Providers.".to_string()
            }
            AIError::Http { status: 429, .. } => {
                "Wait a moment, or switch models, then retry.".to_string()
            }
            AIError::Http { .. } => "Inspect the provider configuration, then retry.".to_string(),
            AIError::Protocol { .. } => "Verify the base URL and model name.".to_string(),
            AIError::Cancelled => String::new(),
            AIError::Other(_) => String::new(),
        }
    }

    pub fn detail(&self) -> Option<String> {
        match self {
            AIError::Network { detail, .. } | AIError::Protocol { detail, .. } => Some(detail.clone()),
            AIError::Http { detail, .. } => {
                let d = detail.trim();
                if d.is_empty() { None } else { Some(d.chars().take(900).collect()) }
            }
            _ => None,
        }
    }
}

/// Estimate tokens for contexts where the provider has not reported usage.
/// This is intentionally conservative: ~3.7 characters per token for code.
pub fn estimate_tokens(text: &str) -> u64 {
    ((text.chars().count() as f64) / 3.7).ceil() as u64
}
