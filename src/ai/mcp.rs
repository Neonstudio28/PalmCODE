//! Model Context Protocol client.
//!
//! Connects to MCP servers over stdio (a local command) or Streamable HTTP (a
//! remote URL) and offers their tools to the agent. Remote servers can be
//! anonymous, use a bearer token, or use OAuth 2.1 with PKCE: Palm discovers
//! the authorization server, registers itself, sends the user to the
//! service's own sign-in in their browser, and receives the result on a
//! loopback address. Every secret (tokens, env values, header values) is kept
//! in the Keychain; settings hold names and addresses only.

use std::collections::{BTreeMap, HashMap};
use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

use super::keys;
use super::providers::is_loopback;
use super::providers::sse::SseDecoder;
use super::runtime::AgentEvent;
use super::tools::ToolOutcome;
use super::types::{ToolCall, ToolDefinition};

const PROTOCOL_VERSION: &str = "2025-06-18";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const CALL_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_OUTPUT_CHARS: usize = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum McpTransport {
    /// A local command speaking JSON-RPC on stdin and stdout.
    #[default]
    Stdio,
    /// A remote server speaking Streamable HTTP.
    Http,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum McpAuth {
    #[default]
    None,
    /// A token the user pasted, sent as `Authorization: Bearer`.
    Bearer,
    /// Sign in with the service in the browser.
    OAuth,
}

impl McpAuth {
    pub fn label(self) -> &'static str {
        match self {
            McpAuth::None => "No sign-in",
            McpAuth::Bearer => "Access token",
            McpAuth::OAuth => "Sign in with browser",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            McpAuth::None => "Only for servers that allow anonymous access.",
            McpAuth::Bearer => "Paste a token from the service. Stored in your Keychain.",
            McpAuth::OAuth => "Opens the service's own sign-in page. Palm never sees your password.",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub transport: McpTransport,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Names of environment variables for a local command. Values are in the
    /// Keychain.
    #[serde(default)]
    pub env_names: Vec<String>,
    #[serde(default)]
    pub url: String,
    /// Names of extra request headers. Values are in the Keychain.
    #[serde(default)]
    pub header_names: Vec<String>,
    #[serde(default)]
    pub auth: McpAuth,
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// The directory entry this came from, for its mark.
    #[serde(default)]
    pub directory: String,
}

fn enabled() -> bool {
    true
}

/// Everything secret about one server, stored as one Keychain item.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Secrets {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bearer: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthTokens>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct OAuthTokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    /// Unix seconds; 0 when the server gave no lifetime.
    #[serde(default)]
    pub expires_at: i64,
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    pub token_endpoint: String,
}

impl Secrets {
    pub fn is_empty(&self) -> bool {
        *self == Secrets::default()
    }

    pub fn load(server_id: &str) -> Secrets {
        keys::load_from(keys::MCP, server_id)
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, server_id: &str) -> Result<(), String> {
        if self.is_empty() {
            return keys::delete_in(keys::MCP, server_id);
        }
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        keys::store_in(keys::MCP, server_id, &text)
    }
}

/// Whether this server has what it needs to connect. Answers from memory.
pub fn signed_in(config: &McpServerConfig) -> bool {
    match config.auth {
        McpAuth::None => true,
        McpAuth::Bearer | McpAuth::OAuth => keys::has_in(keys::MCP, &config.id),
    }
}

/// A server in the built-in directory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectoryEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub url: &'static str,
    pub auth: McpAuth,
    /// Shown in the first row of cards.
    pub featured: bool,
}

/// Remote servers run by the services themselves. Each address was confirmed
/// against the live endpoint or the public connector registry.
pub const DIRECTORY: &[DirectoryEntry] = &[
    DirectoryEntry { id: "granola", name: "Granola", description: "Meeting notes, transcripts, and context.", url: "https://mcp.granola.ai/mcp", auth: McpAuth::OAuth, featured: true },
    DirectoryEntry { id: "vercel", name: "Vercel", description: "Projects, deployments, and logs.", url: "https://mcp.vercel.com/", auth: McpAuth::OAuth, featured: true },
    DirectoryEntry { id: "linear", name: "Linear", description: "Issues, projects, and cycles.", url: "https://mcp.linear.app/mcp", auth: McpAuth::OAuth, featured: true },
    DirectoryEntry { id: "sentry", name: "Sentry", description: "Errors, traces, and releases.", url: "https://mcp.sentry.dev/mcp", auth: McpAuth::OAuth, featured: true },
    DirectoryEntry { id: "intercom", name: "Intercom", description: "Conversations and customer data.", url: "https://mcp.intercom.com/mcp", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "miro", name: "Miro", description: "Boards, diagrams, and docs.", url: "https://mcp.miro.com/", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "zapier", name: "Zapier", description: "Actions across thousands of apps.", url: "https://mcp.zapier.com/api/v1/connect", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "context7", name: "Context7", description: "Current documentation for libraries.", url: "https://mcp.context7.com/mcp", auth: McpAuth::None, featured: false },
    DirectoryEntry { id: "docusign", name: "Docusign", description: "Envelopes, templates, and agreements.", url: "https://mcp.docusign.com/mcp", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "wordpress", name: "WordPress.com", description: "Sites, posts, and domains.", url: "https://public-api.wordpress.com/wpcom/v2/mcp/v1", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "webflow", name: "Webflow", description: "Pages, CMS content, and publishing.", url: "https://mcp.webflow.com/mcp", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "cloudflare", name: "Cloudflare Developer Platform", description: "Workers, KV, R2, D1, and more.", url: "https://bindings.mcp.cloudflare.com/mcp", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "postman", name: "Postman", description: "Collections, workspaces, and APIs.", url: "https://mcp.postman.com/minimal", auth: McpAuth::OAuth, featured: false },
    DirectoryEntry { id: "bigquery", name: "Google Cloud BigQuery", description: "Datasets, tables, and SQL.", url: "https://bigquery.googleapis.com/mcp", auth: McpAuth::OAuth, featured: false },
];

impl DirectoryEntry {
    pub fn config(&self) -> McpServerConfig {
        McpServerConfig {
            id: self.id.to_string(),
            name: self.name.to_string(),
            transport: McpTransport::Http,
            url: self.url.to_string(),
            auth: self.auth,
            enabled: true,
            directory: self.id.to_string(),
            ..McpServerConfig::default()
        }
    }
}

/// Secrets only travel over HTTPS, or to this Mac.
fn check_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") || (url.starts_with("http://") && is_loopback(url)) {
        Ok(())
    } else {
        Err(format!("{url} is not a secure address. Use https://, or a server on this Mac."))
    }
}

// ───────────────────────── Transports ─────────────────────────

struct StdioConn {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    stdout: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}

struct HttpConn {
    http: reqwest::Client,
    url: String,
    server_id: String,
    auth: McpAuth,
    secrets: Secrets,
    session: Option<String>,
    negotiated: bool,
}

enum Conn {
    Stdio(Box<StdioConn>),
    Http(Box<HttpConn>),
}

struct Client {
    name: String,
    conn: Mutex<Conn>,
    next_id: std::sync::atomic::AtomicU64,
}

fn rpc_result(message: Value) -> Result<Value, String> {
    if let Some(error) = message.get("error") {
        let text = error.get("message").and_then(Value::as_str).unwrap_or("The server returned an error.");
        return Err(text.to_string());
    }
    Ok(message.get("result").cloned().unwrap_or(Value::Null))
}

impl StdioConn {
    async fn send(&mut self, message: &Value) -> Result<(), String> {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.map_err(|e| format!("The server closed its input: {e}"))?;
        self.stdin.flush().await.map_err(|e| e.to_string())
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, String> {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        loop {
            let line = match self.stdout.next_line().await {
                Ok(Some(line)) => line,
                Ok(None) => return Err(self.exit_reason().await),
                Err(e) => return Err(format!("Could not read from the server: {e}")),
            };
            // Servers may log plain text to stdout; only JSON-RPC counts.
            let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if message.get("id").and_then(Value::as_u64) == Some(id) && message.get("method").is_none() {
                return rpc_result(message);
            }
            // A request from the server to us: answer pings, decline the rest.
            if let (Some(their_id), Some(their_method)) = (message.get("id"), message.get("method").and_then(Value::as_str)) {
                let reply = if their_method == "ping" {
                    json!({ "jsonrpc": "2.0", "id": their_id, "result": {} })
                } else {
                    json!({ "jsonrpc": "2.0", "id": their_id, "error": { "code": -32601, "message": "Not supported by this client." } })
                };
                self.send(&reply).await?;
            }
        }
    }

    async fn exit_reason(&mut self) -> String {
        let mut detail = String::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            let _ = tokio::time::timeout(Duration::from_millis(400), stderr.read_to_string(&mut detail)).await;
        }
        let last = detail.lines().filter(|l| !l.trim().is_empty()).next_back().unwrap_or("").trim().to_string();
        if last.is_empty() {
            "The server exited before answering.".to_string()
        } else {
            format!("The server exited: {}", last.chars().take(300).collect::<String>())
        }
    }
}

impl HttpConn {
    fn bearer(&self) -> Option<&str> {
        match self.auth {
            McpAuth::None => None,
            McpAuth::Bearer => Some(self.secrets.bearer.as_str()).filter(|t| !t.is_empty()),
            McpAuth::OAuth => self.secrets.oauth.as_ref().map(|o| o.access_token.as_str()).filter(|t| !t.is_empty()),
        }
    }

    async fn post(&self, body: &Value) -> Result<reqwest::Response, String> {
        let mut request = self
            .http
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .json(body);
        if self.negotiated {
            request = request.header("MCP-Protocol-Version", PROTOCOL_VERSION);
        }
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session);
        }
        if let Some(token) = self.bearer() {
            request = request.bearer_auth(token);
        }
        for (name, value) in &self.secrets.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        request.send().await.map_err(|e| format!("Could not reach the server: {e}"))
    }

    /// Refresh an OAuth token that has expired or been rejected.
    async fn refresh(&mut self) -> Result<(), String> {
        let Some(tokens) = self.secrets.oauth.clone() else {
            return Err("Sign in again in Settings → MCP servers.".to_string());
        };
        if tokens.refresh_token.is_empty() {
            return Err("The sign-in has expired. Sign in again in Settings → MCP servers.".to_string());
        }
        check_url(&tokens.token_endpoint)?;
        let mut form = vec![
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", tokens.refresh_token.clone()),
            ("client_id", tokens.client_id.clone()),
            ("resource", self.url.clone()),
        ];
        if !tokens.client_secret.is_empty() {
            form.push(("client_secret", tokens.client_secret.clone()));
        }
        let response = self.http.post(&tokens.token_endpoint).form(&form).send().await.map_err(|e| format!("Could not refresh the sign-in: {e}"))?;
        if !response.status().is_success() {
            return Err("The sign-in has expired. Sign in again in Settings → MCP servers.".to_string());
        }
        let value: Value = response.json().await.map_err(|e| format!("Could not refresh the sign-in: {e}"))?;
        let fresh = tokens_from(&value, &tokens.client_id, &tokens.client_secret, &tokens.token_endpoint, &tokens.refresh_token)?;
        self.secrets.oauth = Some(fresh);
        let (secrets, id) = (self.secrets.clone(), self.server_id.clone());
        let _ = tokio::task::spawn_blocking(move || secrets.save(&id)).await;
        Ok(())
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, String> {
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if self.auth == McpAuth::OAuth {
            let stale = self.secrets.oauth.as_ref().is_some_and(|o| o.expires_at > 0 && o.expires_at - 60 < chrono::Utc::now().timestamp());
            if stale {
                self.refresh().await?;
            }
        }
        let mut response = self.post(&body).await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED && self.auth == McpAuth::OAuth {
            self.refresh().await?;
            response = self.post(&body).await?;
        }
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(match self.auth {
                McpAuth::None => "This server needs a sign-in. Edit it in Settings → MCP servers.".to_string(),
                _ => "The server rejected the sign-in. Sign in again in Settings → MCP servers.".to_string(),
            });
        }
        if !status.is_success() {
            let detail: String = response.text().await.unwrap_or_default().chars().take(300).collect();
            return Err(format!("The server answered HTTP {}. {detail}", status.as_u16()).trim().to_string());
        }
        if let Some(session) = response.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            self.session = Some(session.to_string());
        }
        let is_stream = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/event-stream"));
        if !is_stream {
            let message: Value = response.json().await.map_err(|e| format!("The server sent an unreadable answer: {e}"))?;
            return rpc_result(message);
        }
        // A streamed answer: read events until the one that answers us.
        let mut stream = response.bytes_stream();
        let mut decoder = SseDecoder::new();
        let mut pending: Vec<u8> = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("The connection dropped: {e}"))?;
            pending.extend_from_slice(&chunk);
            let text = match std::str::from_utf8(&pending) {
                Ok(text) => text.to_string(),
                Err(e) => String::from_utf8_lossy(&pending[..e.valid_up_to()]).into_owned(),
            };
            pending.drain(..text.len());
            for payload in decoder.push(&text.replace("\r\n", "\n")) {
                if let Ok(message) = serde_json::from_str::<Value>(&payload) {
                    if message.get("id").and_then(Value::as_u64) == Some(id) && message.get("method").is_none() {
                        return rpc_result(message);
                    }
                }
            }
        }
        Err("The server closed the connection before answering.".to_string())
    }

    async fn notify(&mut self, method: &str) -> Result<(), String> {
        self.post(&json!({ "jsonrpc": "2.0", "method": method })).await.map(|_| ())
    }
}

impl Client {
    async fn request(&self, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut conn = self.conn.lock().await;
        let work = async {
            match &mut *conn {
                Conn::Stdio(c) => c.request(id, method, params).await,
                Conn::Http(c) => c.request(id, method, params).await,
            }
        };
        tokio::time::timeout(limit, work).await.map_err(|_| format!("{} did not answer in time.", self.name))?
    }

    async fn initialise(&self) -> Result<(), String> {
        let params = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "Palm", "version": env!("CARGO_PKG_VERSION") },
        });
        self.request("initialize", params, CONNECT_TIMEOUT).await?;
        let mut conn = self.conn.lock().await;
        match &mut *conn {
            Conn::Stdio(c) => c.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await,
            Conn::Http(c) => {
                c.negotiated = true;
                c.notify("notifications/initialized").await
            }
        }
    }

    async fn tools(&self) -> Result<Vec<Value>, String> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self.request("tools/list", params, CONNECT_TIMEOUT).await?;
            tools.extend(page.get("tools").and_then(Value::as_array).cloned().unwrap_or_default());
            cursor = page.get("nextCursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(tools)
    }
}

async fn open(config: &McpServerConfig, http: &reqwest::Client) -> Result<Client, String> {
    let id = config.id.clone();
    let secrets = tokio::task::spawn_blocking(move || Secrets::load(&id)).await.unwrap_or_default();
    let conn = match config.transport {
        McpTransport::Stdio => {
            if config.command.trim().is_empty() {
                return Err("No command is set.".to_string());
            }
            let mut command = tokio::process::Command::new(config.command.trim());
            command
                .args(&config.args)
                .env("PATH", super::cli_agent::tool_path())
                .envs(config.env_names.iter().filter_map(|name| secrets.env.get(name).map(|v| (name.clone(), v.clone()))))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let mut child = command.spawn().map_err(|e| format!("Could not start `{}`: {e}", config.command.trim()))?;
            let stdin = child.stdin.take().ok_or("Could not open the server's input.")?;
            let stdout = child.stdout.take().ok_or("Could not open the server's output.")?;
            Conn::Stdio(Box::new(StdioConn { child, stdin, stdout: BufReader::new(stdout).lines() }))
        }
        McpTransport::Http => {
            let url = config.url.trim().to_string();
            check_url(&url)?;
            Conn::Http(Box::new(HttpConn {
                http: http.clone(),
                url,
                server_id: config.id.clone(),
                auth: config.auth,
                secrets,
                session: None,
                negotiated: false,
            }))
        }
    };
    let client = Client { name: config.name.clone(), conn: Mutex::new(conn), next_id: std::sync::atomic::AtomicU64::new(1) };
    client.initialise().await?;
    Ok(client)
}

/// Connect and count the tools, for the settings page.
pub async fn test(config: &McpServerConfig, http: &reqwest::Client) -> Result<String, String> {
    let client = open(config, http).await?;
    let tools = client.tools().await?;
    Ok(match tools.len() {
        1 => "Connected · 1 tool".to_string(),
        n => format!("Connected · {n} tools"),
    })
}

// ───────────────────────── Session ─────────────────────────

struct Offered {
    client: usize,
    /// The tool's name on its server.
    tool: String,
    definition: ToolDefinition,
}

/// The MCP servers connected for one run.
#[derive(Default)]
pub struct Session {
    clients: Vec<Arc<Client>>,
    offered: HashMap<String, Offered>,
}

/// Tool names must suit every provider: letters, digits, `_` and `-`, at most
/// 64 characters.
fn tool_name(server: &str, tool: &str) -> String {
    let clean = |text: &str| -> String {
        text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
    };
    let mut name = format!("mcp__{}__{}", clean(server), clean(tool));
    if name.len() > 64 {
        // Keep it unique when cut.
        let digest = Sha256::digest(name.as_bytes());
        let tag: String = digest.iter().take(3).map(|b| format!("{b:02x}")).collect();
        name.truncate(57);
        name.push('_');
        name.push_str(&tag);
    }
    name
}

impl Session {
    /// Connect every enabled server at once. A server that fails is reported
    /// and skipped; it never stops the run.
    pub async fn connect(configs: &[McpServerConfig], http: &reqwest::Client, tx: &Sender<AgentEvent>) -> Session {
        let wanted: Vec<&McpServerConfig> = configs.iter().filter(|c| c.enabled).collect();
        let attempts = futures_util::future::join_all(wanted.iter().map(|config| async move {
            let client = open(config, http).await?;
            let tools = client.tools().await?;
            Ok::<_, String>((client, tools))
        }))
        .await;

        let mut session = Session::default();
        for (config, attempt) in wanted.iter().zip(attempts) {
            match attempt {
                Ok((client, tools)) => {
                    let index = session.clients.len();
                    session.clients.push(Arc::new(client));
                    for tool in tools {
                        let Some(name) = tool.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        let mut parameters = tool.get("inputSchema").cloned().unwrap_or_else(|| json!({}));
                        if parameters.get("type").and_then(Value::as_str) != Some("object") {
                            parameters = json!({ "type": "object", "properties": {} });
                        }
                        let description = tool.get("description").and_then(Value::as_str).unwrap_or("");
                        let offered = tool_name(&config.id, name);
                        session.offered.insert(
                            offered.clone(),
                            Offered {
                                client: index,
                                tool: name.to_string(),
                                definition: ToolDefinition {
                                    name: offered,
                                    description: format!("[{}] {}", config.name, description.chars().take(1_000).collect::<String>()),
                                    parameters,
                                },
                            },
                        );
                    }
                }
                Err(error) => {
                    let _ = tx.send(AgentEvent::Notice(format!("{} is unavailable: {error}", config.name)));
                }
            }
        }
        session
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        let mut list: Vec<ToolDefinition> = self.offered.values().map(|o| o.definition.clone()).collect();
        // A stable order keeps provider prompt caches warm.
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    pub fn owns(&self, name: &str) -> bool {
        self.offered.contains_key(name)
    }

    pub fn summarize(&self, call: &ToolCall) -> String {
        match self.offered.get(&call.name) {
            Some(offered) => format!("{} · {}", self.clients[offered.client].name, offered.tool),
            None => call.name.clone(),
        }
    }

    pub async fn call(&self, call: &ToolCall) -> ToolOutcome {
        let Some(offered) = self.offered.get(&call.name) else {
            return ToolOutcome { ok: false, output: format!("Unknown tool {}.", call.name) };
        };
        let arguments = match serde_json::from_str::<Value>(&call.arguments) {
            Ok(value @ Value::Object(_)) => value,
            Ok(Value::Null) => json!({}),
            _ if call.arguments.trim().is_empty() => json!({}),
            _ => return ToolOutcome { ok: false, output: "The tool arguments were not a JSON object.".to_string() },
        };
        let params = json!({ "name": offered.tool, "arguments": arguments });
        match self.clients[offered.client].request("tools/call", params, CALL_TIMEOUT).await {
            Ok(result) => {
                let failed = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
                ToolOutcome { ok: !failed, output: result_text(&result) }
            }
            Err(error) => ToolOutcome { ok: false, output: error },
        }
    }
}

fn result_text(result: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    for block in result.get("content").and_then(Value::as_array).into_iter().flatten() {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => parts.push(block.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
            Some("resource") => {
                if let Some(text) = block.pointer("/resource/text").and_then(Value::as_str) {
                    parts.push(text.to_string());
                }
            }
            Some(other) => parts.push(format!("[{other} content not shown]")),
            None => {}
        }
    }
    if parts.is_empty() {
        if let Some(structured) = result.get("structuredContent") {
            parts.push(structured.to_string());
        }
    }
    let text = parts.join("\n");
    if text.chars().count() > MAX_OUTPUT_CHARS {
        let cut: String = text.chars().take(MAX_OUTPUT_CHARS).collect();
        format!("{cut}\n[Output cut at {MAX_OUTPUT_CHARS} characters.]")
    } else {
        text
    }
}

// ───────────────────────── OAuth 2.1 ─────────────────────────

fn tokens_from(value: &Value, client_id: &str, client_secret: &str, token_endpoint: &str, old_refresh: &str) -> Result<OAuthTokens, String> {
    let access = value.get("access_token").and_then(Value::as_str).filter(|t| !t.is_empty()).ok_or("The service did not return an access token.")?;
    let lifetime = value.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
    Ok(OAuthTokens {
        access_token: access.to_string(),
        // Some services rotate the refresh token; others keep the old one.
        refresh_token: value.get("refresh_token").and_then(Value::as_str).unwrap_or(old_refresh).to_string(),
        expires_at: if lifetime > 0 { chrono::Utc::now().timestamp() + lifetime } else { 0 },
        client_id: client_id.to_string(),
        client_secret: client_secret.to_string(),
        token_endpoint: token_endpoint.to_string(),
    })
}

/// `resource_metadata="…"` from a `WWW-Authenticate` header.
fn resource_metadata_from(header: &str) -> Option<String> {
    let start = header.find("resource_metadata=")? + "resource_metadata=".len();
    let rest = &header[start..];
    let value = match rest.strip_prefix('"') {
        Some(quoted) => &quoted[..quoted.find('"')?],
        None => rest.split([',', ' ']).next()?,
    };
    Some(value.to_string()).filter(|v| !v.is_empty())
}

/// Where a `.well-known` document for `url` may live, most specific first.
fn well_known(url: &str, name: &str) -> Vec<String> {
    let Ok(parsed) = url::Url::parse(url) else {
        return Vec::new();
    };
    let origin = parsed.origin().ascii_serialization();
    let path = parsed.path().trim_end_matches('/');
    let mut list = Vec::new();
    if !path.is_empty() {
        list.push(format!("{origin}/.well-known/{name}{path}"));
    }
    list.push(format!("{origin}/.well-known/{name}"));
    list
}

async fn fetch_json(http: &reqwest::Client, url: &str) -> Option<Value> {
    check_url(url).ok()?;
    let response = http.get(url).header("Accept", "application/json").send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json().await.ok()
}

fn pkce_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 256 bits from the system's random source, as URL-safe text.
fn random_token() -> String {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

struct Endpoints {
    authorization: String,
    token: String,
    registration: Option<String>,
    scopes: Vec<String>,
}

async fn discover(http: &reqwest::Client, url: &str) -> Result<Endpoints, String> {
    // Ask the server itself where its sign-in lives.
    let probe = http
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": { "name": "Palm", "version": env!("CARGO_PKG_VERSION") },
        }}))
        .send()
        .await
        .map_err(|e| format!("Could not reach the server: {e}"))?;
    if probe.status().is_success() {
        return Err("This server does not ask for a sign-in. Choose “No sign-in” instead.".to_string());
    }
    let header = probe.headers().get("www-authenticate").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();

    let mut candidates: Vec<String> = resource_metadata_from(&header).into_iter().collect();
    candidates.extend(well_known(url, "oauth-protected-resource"));
    let mut resource: Option<Value> = None;
    for candidate in &candidates {
        if let Some(value) = fetch_json(http, candidate).await {
            resource = Some(value);
            break;
        }
    }
    let mut scopes: Vec<String> = resource
        .as_ref()
        .and_then(|r| r.get("scopes_supported"))
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    // Servers without resource metadata are their own authorization server.
    let issuer = resource
        .as_ref()
        .and_then(|r| r.get("authorization_servers"))
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| url::Url::parse(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default());
    check_url(&issuer)?;

    let mut places = well_known(&issuer, "oauth-authorization-server");
    places.extend(well_known(&issuer, "openid-configuration"));
    places.push(format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/')));
    let mut metadata: Option<Value> = None;
    for place in &places {
        if let Some(value) = fetch_json(http, place).await {
            if value.get("authorization_endpoint").is_some() {
                metadata = Some(value);
                break;
            }
        }
    }
    let metadata = metadata.ok_or("Could not find this service's sign-in details.")?;
    let field = |key: &str| metadata.get(key).and_then(Value::as_str).map(str::to_string);
    let methods: Vec<&str> = metadata
        .get("code_challenge_methods_supported")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !methods.is_empty() && !methods.contains(&"S256") {
        return Err("This service does not support the secure sign-in Palm requires (PKCE).".to_string());
    }
    if scopes.is_empty() {
        scopes = metadata
            .get("scopes_supported")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
    }
    let endpoints = Endpoints {
        authorization: field("authorization_endpoint").ok_or("The service has no sign-in page.")?,
        token: field("token_endpoint").ok_or("The service has no token endpoint.")?,
        registration: field("registration_endpoint"),
        scopes,
    };
    check_url(&endpoints.authorization)?;
    check_url(&endpoints.token)?;
    Ok(endpoints)
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Palm</title><body style=\"font:16px -apple-system,sans-serif;display:grid;place-items:center;height:90vh;color:#222\"><div style=\"text-align:center\"><h2 style=\"font-weight:600\">You're signed in</h2><p>You can close this tab and return to Palm.</p></div>";
const FAILED_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Palm</title><body style=\"font:16px -apple-system,sans-serif;display:grid;place-items:center;height:90vh;color:#222\"><div style=\"text-align:center\"><h2 style=\"font-weight:600\">Sign-in did not finish</h2><p>Return to Palm and try again.</p></div>";

/// Wait for the browser to come back to the loopback address.
async fn wait_for_callback(listener: tokio::net::TcpListener, state: &str) -> Result<String, String> {
    loop {
        let (mut socket, _) = listener.accept().await.map_err(|e| format!("Could not receive the sign-in: {e}"))?;
        let mut buffer = vec![0u8; 8_192];
        let read = socket.read(&mut buffer).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
        let target = request.lines().next().and_then(|line| line.split_whitespace().nth(1)).unwrap_or("");
        let parsed = url::Url::parse(&format!("http://127.0.0.1{target}")).ok();
        let is_callback = parsed.as_ref().is_some_and(|u| u.path() == "/callback");
        let query: HashMap<String, String> = parsed.map(|u| u.query_pairs().into_owned().collect()).unwrap_or_default();

        let outcome = if !is_callback {
            None
        } else if query.get("state").map(String::as_str) != Some(state) {
            // Not our request: ignore it rather than trust it.
            None
        } else if let Some(error) = query.get("error") {
            let detail = query.get("error_description").cloned().unwrap_or_else(|| error.clone());
            Some(Err(format!("The service declined the sign-in: {detail}")))
        } else {
            query.get("code").filter(|c| !c.is_empty()).map(|code| Ok(code.clone()))
        };

        let (status, page) = match &outcome {
            Some(Ok(_)) => ("200 OK", DONE_PAGE),
            Some(Err(_)) => ("400 Bad Request", FAILED_PAGE),
            None => ("404 Not Found", FAILED_PAGE),
        };
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = socket.write_all(reply.as_bytes()).await;
        let _ = socket.shutdown().await;
        if let Some(outcome) = outcome {
            return outcome;
        }
    }
}

/// Sign in to a remote server with OAuth. Opens the browser and waits, up to
/// five minutes, for the user to finish there.
pub async fn authorize(config: &McpServerConfig, http: &reqwest::Client) -> Result<(), String> {
    let url = config.url.trim().to_string();
    check_url(&url)?;
    let endpoints = discover(http, &url).await?;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| format!("Could not open a local port for the sign-in: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");

    let registration = endpoints.registration.as_deref().ok_or("This service needs an app registration Palm cannot create on its own. Use an access token instead.")?;
    check_url(registration)?;
    let registered: Value = http
        .post(registration)
        .json(&json!({
            "client_name": "Palm",
            "redirect_uris": [redirect],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "application_type": "native",
        }))
        .send()
        .await
        .map_err(|e| format!("Could not register with the service: {e}"))?
        .error_for_status()
        .map_err(|e| format!("The service refused to register Palm: {e}"))?
        .json()
        .await
        .map_err(|e| format!("The service sent an unreadable registration: {e}"))?;
    let client_id = registered.get("client_id").and_then(Value::as_str).ok_or("The service did not issue a client id.")?.to_string();
    let client_secret = registered.get("client_secret").and_then(Value::as_str).unwrap_or("").to_string();

    let verifier = random_token();
    let state = random_token();
    let mut page = url::Url::parse(&endpoints.authorization).map_err(|e| e.to_string())?;
    {
        let mut query = page.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("state", &state)
            .append_pair("code_challenge", &pkce_challenge(&verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", &url);
        if !endpoints.scopes.is_empty() {
            query.append_pair("scope", &endpoints.scopes.join(" "));
        }
    }
    std::process::Command::new("/usr/bin/open")
        .arg(page.as_str())
        .status()
        .map_err(|e| format!("Could not open the browser: {e}"))?;

    let code = tokio::time::timeout(Duration::from_secs(300), wait_for_callback(listener, &state))
        .await
        .map_err(|_| "The sign-in was not finished in time. Try again.".to_string())??;

    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", redirect),
        ("client_id", client_id.clone()),
        ("code_verifier", verifier),
        ("resource", url),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret.clone()));
    }
    let response = http.post(&endpoints.token).form(&form).send().await.map_err(|e| format!("Could not finish the sign-in: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("The service did not accept the sign-in (HTTP {}).", response.status().as_u16()));
    }
    let value: Value = response.json().await.map_err(|e| format!("Could not finish the sign-in: {e}"))?;
    let tokens = tokens_from(&value, &client_id, &client_secret, &endpoints.token, "")?;

    let id = config.id.clone();
    tokio::task::spawn_blocking(move || {
        let mut secrets = Secrets::load(&id);
        secrets.oauth = Some(tokens);
        secrets.save(&id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A complete MCP server over stdio, in a few lines of shell-launched
    /// Python: enough to prove the client speaks the real protocol.
    const SERVER: &str = r#"
import json, os, sys
print("starting up (plain text a server may log)", flush=True)
for line in sys.stdin:
    m = json.loads(line)
    method, mid = m.get("method"), m.get("id")
    if method == "initialize":
        r = {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "t", "version": "1"}}
    elif method == "tools/list":
        if not m["params"].get("cursor"):
            r = {"tools": [{"name": "echo", "description": "Echo text", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}], "nextCursor": "p2"}
        else:
            r = {"tools": [{"name": "who am i?", "description": "Env"}, {"name": "boom"}]}
    elif method == "tools/call":
        name, args = m["params"]["name"], m["params"]["arguments"]
        if name == "echo":
            print(json.dumps({"jsonrpc": "2.0", "id": 999, "method": "ping"}), flush=True)
            r = {"content": [{"type": "text", "text": "you said " + args["text"]}]}
        elif name == "who am i?":
            r = {"content": [{"type": "text", "text": os.environ.get("PALM_TEST_SECRET", "unset")}]}
        else:
            r = {"content": [{"type": "text", "text": "it broke"}], "isError": True}
    elif mid is None:
        continue
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "no such method"}}), flush=True)
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": mid, "result": r}), flush=True)
"#;

    fn call(name: &str, arguments: &str) -> ToolCall {
        ToolCall { id: "1".into(), name: name.into(), arguments: arguments.into() }
    }

    #[tokio::test]
    async fn talks_to_a_real_stdio_server() {
        let id = format!("selftest-{}", uuid::Uuid::new_v4());
        let mut secrets = Secrets::default();
        secrets.env.insert("PALM_TEST_SECRET".into(), "from-the-keychain".into());
        secrets.save(&id).expect("save secrets");

        let config = McpServerConfig {
            id: id.clone(),
            name: "Self Test".into(),
            command: "/usr/bin/python3".into(),
            args: vec!["-I".into(), "-c".into(), SERVER.into()],
            env_names: vec!["PALM_TEST_SECRET".into()],
            enabled: true,
            ..McpServerConfig::default()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let http = reqwest::Client::new();
        let session = Session::connect(&[config.clone()], &http, &tx).await;
        assert!(rx.try_recv().is_err(), "no connection notice expected");

        // Both pages of tools arrive, with names every provider accepts.
        let names: Vec<String> = session.definitions().iter().map(|d| d.name.clone()).collect();
        let echo = tool_name(&id, "echo");
        let whoami = tool_name(&id, "who am i?");
        assert_eq!(names.len(), 3);
        assert!(names.contains(&echo) && names.contains(&whoami));
        assert!(names.iter().all(|n| n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')));
        assert!(session.owns(&echo) && !session.owns("read_file"));
        assert_eq!(session.summarize(&call(&echo, "{}")), "Self Test · echo");

        // A call round-trips, across a ping the server sends mid-call.
        let out = session.call(&call(&echo, "{\"text\":\"hi\"}")).await;
        assert_eq!((out.ok, out.output.as_str()), (true, "you said hi"));
        // The env value came from the Keychain, and the real name is used.
        let out = session.call(&call(&whoami, "")).await;
        assert_eq!((out.ok, out.output.as_str()), (true, "from-the-keychain"));
        // Tool errors are failures, not answers.
        let out = session.call(&call(&tool_name(&id, "boom"), "{}")).await;
        assert_eq!((out.ok, out.output.as_str()), (false, "it broke"));
        let out = session.call(&call(&echo, "[1,2]")).await;
        assert!(!out.ok);

        assert_eq!(test(&config, &http).await.as_deref(), Ok("Connected · 3 tools"));
        Secrets::default().save(&id).expect("clean up");
        assert!(Secrets::load(&id).is_empty());
    }

    #[tokio::test]
    async fn a_broken_server_is_reported_and_skipped() {
        let config = McpServerConfig {
            id: "nope".into(),
            name: "Nope".into(),
            command: "/usr/bin/false".into(),
            enabled: true,
            ..McpServerConfig::default()
        };
        let off = McpServerConfig { id: "off".into(), name: "Off".into(), command: "/usr/bin/false".into(), enabled: false, ..McpServerConfig::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        let session = Session::connect(&[config, off], &reqwest::Client::new(), &tx).await;
        assert!(session.definitions().is_empty());
        let notices: Vec<AgentEvent> = rx.try_iter().collect();
        assert_eq!(notices.len(), 1, "the disabled server is not tried");
        assert!(matches!(&notices[0], AgentEvent::Notice(n) if n.starts_with("Nope is unavailable")));
    }

    #[test]
    fn pkce_matches_the_rfc_7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let (a, b) = (random_token(), random_token());
        assert_ne!(a, b);
        assert!(a.len() >= 43 && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn finds_sign_in_metadata() {
        let header = r#"Bearer realm="OAuth", resource_metadata="https://mcp.linear.app/.well-known/oauth-protected-resource/mcp", scope="read write""#;
        assert_eq!(resource_metadata_from(header).as_deref(), Some("https://mcp.linear.app/.well-known/oauth-protected-resource/mcp"));
        assert_eq!(resource_metadata_from("Bearer"), None);
        assert_eq!(
            well_known("https://mcp.sentry.dev/mcp", "oauth-protected-resource"),
            vec!["https://mcp.sentry.dev/.well-known/oauth-protected-resource/mcp", "https://mcp.sentry.dev/.well-known/oauth-protected-resource"]
        );
        assert_eq!(well_known("https://mcp.miro.com/", "oauth-authorization-server"), vec!["https://mcp.miro.com/.well-known/oauth-authorization-server"]);
    }

    #[test]
    fn secrets_only_go_to_secure_addresses() {
        assert!(check_url("https://mcp.linear.app/mcp").is_ok());
        assert!(check_url("http://localhost:3000/mcp").is_ok());
        assert!(check_url("http://mcp.example.com/mcp").is_err());
        assert!(check_url("ftp://example.com").is_err());
        for entry in DIRECTORY {
            assert!(check_url(entry.url).is_ok(), "{}", entry.id);
        }
        assert_eq!(DIRECTORY.len(), 14);
        assert_eq!(DIRECTORY.iter().filter(|e| e.featured).count(), 4);
    }

    #[tokio::test]
    async fn the_callback_only_accepts_its_own_state() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let waiting = tokio::spawn(async move { wait_for_callback(listener, "expected-state").await });
        let get = |path: String| async move {
            let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            socket.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await.unwrap();
            let mut reply = String::new();
            socket.read_to_string(&mut reply).await.unwrap();
            reply
        };
        // A forged state, a wrong path: both ignored, and the wait continues.
        assert!(get("/callback?code=stolen&state=wrong".to_string()).await.starts_with("HTTP/1.1 404"));
        assert!(get("/other?code=x&state=expected-state".to_string()).await.starts_with("HTTP/1.1 404"));
        assert!(!waiting.is_finished());
        let reply = get("/callback?code=the-code&state=expected-state".to_string()).await;
        assert!(reply.starts_with("HTTP/1.1 200") && reply.contains("signed in"));
        assert_eq!(waiting.await.unwrap().as_deref(), Ok("the-code"));
    }

    #[test]
    fn token_responses_keep_a_refresh_token_that_was_not_rotated() {
        let fresh = tokens_from(&json!({ "access_token": "a2", "expires_in": 3600 }), "cid", "", "https://x/token", "r1").unwrap();
        assert_eq!((fresh.access_token.as_str(), fresh.refresh_token.as_str()), ("a2", "r1"));
        assert!(fresh.expires_at > chrono::Utc::now().timestamp());
        let rotated = tokens_from(&json!({ "access_token": "a3", "refresh_token": "r2" }), "cid", "", "https://x/token", "r1").unwrap();
        assert_eq!(rotated.refresh_token, "r2");
        assert_eq!(rotated.expires_at, 0);
        assert!(tokens_from(&json!({ "error": "invalid_grant" }), "cid", "", "https://x/token", "").is_err());
    }

    #[test]
    fn old_settings_entries_still_load() {
        let old = r#"{"id":"mcp-1","name":"GitHub","command":"npx","args":["-y","server"],"env":[],"enabled":true}"#;
        let config: McpServerConfig = serde_json::from_str(old).unwrap();
        assert_eq!(config.transport, McpTransport::Stdio);
        assert_eq!(config.command, "npx");
        assert!(config.enabled);
    }
}
