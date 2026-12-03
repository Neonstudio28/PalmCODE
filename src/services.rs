//! Background work for accounts: checking keys against their provider,
//! probing the command-line agents, and talking to MCP servers.
//!
//! Everything here runs off the UI thread and reports back over one channel,
//! which the app drains once a frame. The UI never blocks on the network, a
//! subprocess, or the Keychain.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use eframe::egui;

use crate::ai::cli_agent::{self, Status};
use crate::ai::mcp::{self, McpServerConfig};
use crate::ai::types::{AIError, CliAgent, ModelInfo, ProviderConfig};
use crate::ai::{keys, providers};

/// What a background job found.
pub enum Outcome {
    /// The Keychain has been read; key indicators are now accurate.
    KeysReady,
    Agents(Vec<(CliAgent, Status)>),
    /// A key was tried against its provider before being saved.
    Verified { provider: ProviderConfig, key: String, result: Result<Vec<ModelInfo>, Problem> },
    Models { provider: String, result: Result<Vec<ModelInfo>, Problem> },
    Tested { provider: String, result: Result<String, Problem> },
    McpTested { server: String, result: Result<String, String> },
    McpSignedIn { server: String, result: Result<(), String> },
    /// A step of setting up the free models.
    FreeProgress(String),
    /// OpenCode is installed and probed, or why not.
    FreeReady(Result<Status, String>),
}

/// A failure in words the user can act on.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub title: String,
    pub detail: Option<String>,
    /// The provider refused the key itself, so saving it would not help.
    pub rejected: bool,
}

impl From<AIError> for Problem {
    fn from(error: AIError) -> Self {
        Problem {
            title: error.title(),
            detail: error.detail().map(|d| d.chars().take(400).collect()),
            rejected: matches!(error, AIError::Http { status: 401 | 403, .. }),
        }
    }
}

impl Problem {
    pub fn text(&self) -> String {
        match &self.detail {
            Some(detail) if !detail.trim().is_empty() => format!("{}. {}", self.title.trim_end_matches('.'), detail.trim()),
            _ => self.title.clone(),
        }
    }
}

pub struct Services {
    tx: Sender<Outcome>,
    rx: Receiver<Outcome>,
    http: reqwest::Client,
    /// The latest probe of each command-line agent.
    pub agents: HashMap<CliAgent, Status>,
    pub probing: bool,
    /// False until the Keychain has been read once.
    pub keys_ready: bool,
    /// Jobs in flight, by a name the UI picks (`"test:openai"`, `"mcp:linear"`).
    pub busy: HashSet<String>,
    /// The last result of a test or sign-in, by the same names.
    pub results: HashMap<String, Result<String, String>>,
    /// What the free-models setup is doing right now.
    pub free_step: Option<String>,
    /// Why the last free-models setup failed.
    pub free_error: Option<String>,
}

impl Services {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .user_agent(concat!("Palm/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            tx,
            rx,
            http,
            agents: HashMap::new(),
            probing: false,
            keys_ready: false,
            busy: HashSet::new(),
            results: HashMap::new(),
            free_step: None,
            free_error: None,
        }
    }

    /// The shared HTTP client. No overall timeout: streams run long.
    pub fn http(&self) -> reqwest::Client {
        self.http.clone()
    }

    pub fn agent(&self, agent: CliAgent) -> Status {
        self.agents.get(&agent).cloned().unwrap_or_default()
    }

    pub fn drain(&mut self) -> Vec<Outcome> {
        let outcomes: Vec<Outcome> = self.rx.try_iter().collect();
        for outcome in &outcomes {
            match outcome {
                Outcome::KeysReady => self.keys_ready = true,
                Outcome::Agents(found) => {
                    self.probing = false;
                    for (agent, status) in found {
                        self.agents.insert(*agent, status.clone());
                    }
                }
                Outcome::Verified { .. } => {
                    self.busy.remove("verify");
                }
                Outcome::Models { provider, .. } => {
                    self.busy.remove(&format!("models:{provider}"));
                }
                Outcome::Tested { provider, result } => {
                    let name = format!("test:{provider}");
                    self.busy.remove(&name);
                    self.results.insert(name, result.clone().map_err(|p| p.text()));
                }
                Outcome::McpTested { server, result } => {
                    let name = format!("mcp:{server}");
                    self.busy.remove(&name);
                    self.results.insert(name, result.clone());
                }
                Outcome::FreeProgress(step) => self.free_step = Some(step.clone()),
                Outcome::FreeReady(result) => {
                    self.busy.remove("free");
                    self.free_step = None;
                    match result {
                        Ok(status) => {
                            self.free_error = None;
                            self.agents.insert(CliAgent::OpenCode, status.clone());
                        }
                        Err(e) => self.free_error = Some(e.clone()),
                    }
                }
                Outcome::McpSignedIn { server, result } => {
                    let name = format!("mcp:{server}");
                    self.busy.remove(&name);
                    self.results.insert(name, result.clone().map(|()| "Signed in".to_string()));
                }
            }
        }
        outcomes
    }

    /// Read the Keychain once, so the UI can show which accounts have a key
    /// without touching it again.
    pub fn prime_keys(&self, rt: &tokio::runtime::Handle, ctx: &egui::Context, providers: Vec<String>, servers: Vec<String>) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        rt.spawn_blocking(move || {
            keys::prime(keys::PROVIDERS, &providers);
            keys::prime(keys::MCP, &servers);
            let _ = tx.send(Outcome::KeysReady);
            ctx.request_repaint();
        });
    }

    /// Look for each command-line agent and ask whether it is signed in.
    pub fn probe_agents(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context) {
        if self.probing {
            return;
        }
        self.probing = true;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        rt.spawn_blocking(move || {
            let found: Vec<(CliAgent, Status)> = std::thread::scope(|scope| {
                let handles: Vec<_> = CliAgent::ALL.into_iter().map(|agent| scope.spawn(move || (agent, cli_agent::probe(agent)))).collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            let _ = tx.send(Outcome::Agents(found));
            ctx.request_repaint();
        });
    }

    /// Install OpenCode if it is missing, then check it and list its models.
    /// The free models need no sign-in, so this is all the setup they need.
    pub fn set_up_free(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context) {
        if !self.busy.insert("free".to_string()) {
            return;
        }
        self.free_error = None;
        self.free_step = Some("Looking for OpenCode…".to_string());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        rt.spawn_blocking(move || {
            let step = |text: &str| {
                let _ = tx.send(Outcome::FreeProgress(text.to_string()));
                ctx.request_repaint();
            };
            let result = cli_agent::install_opencode(&step).and_then(|_| {
                step("Checking OpenCode and its free models…");
                let status = cli_agent::probe(CliAgent::OpenCode);
                if !status.installed() {
                    return Err("OpenCode is installed but did not start. Choose Re-check.".to_string());
                }
                if !status.models.iter().any(|m| cli_agent::is_free_model(m)) {
                    return Err("OpenCode is ready, but it did not list any free models right now. Try again in a minute.".to_string());
                }
                Ok(status)
            });
            let _ = tx.send(Outcome::FreeReady(result));
            ctx.request_repaint();
        });
    }

    /// Try a key against its provider. Nothing is saved here; the result
    /// carries the key back so it is stored only once it is known to work.
    pub fn verify(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context, provider: ProviderConfig, key: String) {
        self.busy.insert("verify".to_string());
        let (tx, ctx, http) = (self.tx.clone(), ctx.clone(), self.http.clone());
        rt.spawn(async move {
            let result = list_models(&provider, key.clone(), http).await;
            let _ = tx.send(Outcome::Verified { provider, key, result });
            ctx.request_repaint();
        });
    }

    /// Ask a connected provider for its current model list.
    pub fn fetch_models(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context, provider: ProviderConfig) {
        let name = format!("models:{}", provider.id);
        if !self.busy.insert(name) {
            return;
        }
        let (tx, ctx, http) = (self.tx.clone(), ctx.clone(), self.http.clone());
        rt.spawn(async move {
            let id = provider.id.clone();
            let result = match stored_key(&provider).await {
                Ok(key) => list_models(&provider, key, http).await,
                Err(problem) => Err(problem),
            };
            let _ = tx.send(Outcome::Models { provider: id, result });
            ctx.request_repaint();
        });
    }

    pub fn test_provider(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context, provider: ProviderConfig) {
        let name = format!("test:{}", provider.id);
        if !self.busy.insert(name.clone()) {
            return;
        }
        self.results.remove(&name);
        let (tx, ctx, http) = (self.tx.clone(), ctx.clone(), self.http.clone());
        rt.spawn(async move {
            let id = provider.id.clone();
            let result = match stored_key(&provider).await {
                Ok(key) => list_models(&provider, key, http).await.map(|models| match models.len() {
                    1 => "Connected · 1 model available".to_string(),
                    n => format!("Connected · {n} models available"),
                }),
                Err(problem) => Err(problem),
            };
            let _ = tx.send(Outcome::Tested { provider: id, result });
            ctx.request_repaint();
        });
    }

    pub fn test_mcp(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context, server: McpServerConfig) {
        let name = format!("mcp:{}", server.id);
        if !self.busy.insert(name.clone()) {
            return;
        }
        self.results.remove(&name);
        let (tx, ctx, http) = (self.tx.clone(), ctx.clone(), self.http.clone());
        rt.spawn(async move {
            let result = tokio::time::timeout(Duration::from_secs(40), mcp::test(&server, &http))
                .await
                .unwrap_or_else(|_| Err("The server did not answer in time.".to_string()));
            let _ = tx.send(Outcome::McpTested { server: server.id, result });
            ctx.request_repaint();
        });
    }

    /// Sign in to a remote MCP server in the browser.
    pub fn sign_in_mcp(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context, server: McpServerConfig) {
        let name = format!("mcp:{}", server.id);
        if !self.busy.insert(name.clone()) {
            return;
        }
        self.results.remove(&name);
        let (tx, ctx, http) = (self.tx.clone(), ctx.clone(), self.http.clone());
        rt.spawn(async move {
            let result = mcp::authorize(&server, &http).await;
            let _ = tx.send(Outcome::McpSignedIn { server: server.id, result });
            ctx.request_repaint();
        });
    }
}

impl Default for Services {
    fn default() -> Self {
        Self::new()
    }
}

async fn stored_key(provider: &ProviderConfig) -> Result<String, Problem> {
    if !provider.needs_key() {
        return Ok(String::new());
    }
    let id = provider.id.clone();
    tokio::task::spawn_blocking(move || keys::load(&id))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| Problem { title: "No key is stored for this account".to_string(), detail: None, rejected: false })
}

async fn list_models(provider: &ProviderConfig, key: String, http: reqwest::Client) -> Result<Vec<ModelInfo>, Problem> {
    let adapter = providers::build(provider, key, http, None)?;
    match tokio::time::timeout(Duration::from_secs(30), adapter.list_models()).await {
        Ok(result) => result.map_err(Problem::from),
        Err(_) => Err(Problem { title: format!("{} did not answer in time", provider.name), detail: None, rejected: false }),
    }
}
