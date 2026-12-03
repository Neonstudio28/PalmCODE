//! Subscriptions, through each vendor's own command-line agent.
//!
//! A Claude, ChatGPT, Grok, GitHub Copilot, Cursor, or OpenCode account is
//! used by running that vendor's official tool (Claude Code, Codex, Grok
//! Build, Copilot CLI, Cursor's agent, OpenCode) with the sign-in it already
//! holds. Palm starts the tool, reads its event stream, and shows the result.
//! It never reads, copies, or stores the account's tokens: signing in happens
//! in the tool itself, in Terminal.
//!
//! Each tool's stream is read as its vendor documents it:
//! - Claude Code: `--output-format stream-json` (Anthropic's message events).
//! - Codex: `codex exec --json` (thread, turn and item events).
//! - OpenCode: `opencode run --format json` (session parts).
//! - Copilot: `--output-format json`, the session events of GitHub's Copilot
//!   SDK (`assistant.message_delta`, `tool.execution_start`, …).
//! - Cursor: `--output-format stream-json --stream-partial-output`, as in
//!   cursor.com/docs/cli/reference/output-format.
//! - Grok Build: `--output-format streaming-json`, as in xAI's headless-mode
//!   guide (`text`, `thought`, `tool_call`, `tool_call_update`, `end`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

use super::permissions::{AgentMode, PermissionLevel};
use super::runtime::{AgentEvent, AgentOptions};
use super::types::{CliAgent, ModelInfo, ProviderConfig, Reasoning, Role, TokenUsage};

/// The id of the entry that lets the tool pick its own model.
pub const DEFAULT_MODEL: &str = "default";

/// What Palm knows about an installed tool.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    /// `None` when the tool has no way to report it.
    pub signed_in: Option<bool>,
    /// The plan or sign-in method, in the tool's words ("ChatGPT", "Max").
    pub account: Option<String>,
    /// Models the tool reports, when it can list them.
    pub models: Vec<String>,
    /// What OpenCode says about each model, by `provider/model` id.
    pub details: HashMap<String, ModelDetails>,
}

/// One model as OpenCode describes it (`opencode api model.list`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelDetails {
    pub name: String,
    /// Reasoning levels OpenCode accepts as `provider/model#variant`.
    pub variants: Vec<String>,
    pub context: u64,
    pub output: u64,
    pub vision: bool,
}

/// Read OpenCode's model list: names, limits, and the reasoning variants each
/// model accepts.
fn parse_model_details(text: &str) -> HashMap<String, ModelDetails> {
    let mut out = HashMap::new();
    let Some(start) = text.find('{') else { return out };
    let Ok(root) = serde_json::from_str::<Value>(&text[start..]) else { return out };
    let Some(models) = root.get("data").and_then(Value::as_array) else { return out };
    for model in models {
        let (Some(provider), Some(id)) = (model.get("providerID").and_then(Value::as_str), model.get("id").and_then(Value::as_str)) else {
            continue;
        };
        let variants = model
            .get("variants")
            .and_then(Value::as_array)
            .map(|v| v.iter().filter_map(|v| v.get("id").and_then(Value::as_str)).map(str::to_string).collect())
            .unwrap_or_default();
        let limit = |key: &str| model.pointer(&format!("/limit/{key}")).and_then(Value::as_u64).unwrap_or(0);
        let vision = model
            .pointer("/capabilities/input")
            .and_then(Value::as_array)
            .is_some_and(|inputs| inputs.iter().any(|i| i.as_str() == Some("image")));
        out.insert(
            format!("{provider}/{id}"),
            ModelDetails {
                name: model.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                variants,
                context: limit("context"),
                output: limit("output"),
                vision,
            },
        );
    }
    out
}

/// The OpenCode variant for a reasoning level, if the model has variants.
/// `Off` asks for `none` when the model allows turning reasoning off.
pub fn opencode_variant(reasoning: Reasoning, variants: &[String]) -> Option<String> {
    if variants.is_empty() {
        return None;
    }
    if reasoning == Reasoning::Off {
        return variants.iter().find(|v| *v == "none").cloned();
    }
    let levels: Vec<String> = variants.iter().filter(|v| *v != "none").cloned().collect();
    if levels.is_empty() {
        return None;
    }
    reasoning.effort_for(&levels)
}

impl Status {
    pub fn installed(&self) -> bool {
        self.path.is_some()
    }

    /// Ready to run: installed, and not known to be signed out.
    pub fn ready(&self) -> bool {
        self.installed() && self.signed_in != Some(false)
    }
}

/// Where these tools get installed. GUI apps do not inherit the shell's
/// PATH, so the usual locations are checked directly.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        for sub in [
            ".local/bin",
            ".claude/local",
            ".opencode/bin",
            ".grok/bin",
            ".bun/bin",
            ".npm-global/bin",
            ".volta/bin",
            ".cargo/bin",
            "bin",
        ] {
            dirs.push(home.join(sub));
        }
    }
    for fixed in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        dirs.push(PathBuf::from(fixed));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs
}

pub fn locate(agent: CliAgent) -> Option<PathBuf> {
    let found = search_dirs().into_iter().map(|dir| dir.join(agent.binary())).find(|path| is_executable(path));
    if found.is_some() || agent != CliAgent::Cursor {
        return found;
    }
    // Cursor's installer links the tool as `agent` too. Any other program
    // could be called that, so only one that resolves into Cursor's own
    // install counts.
    search_dirs()
        .into_iter()
        .map(|dir| dir.join("agent"))
        .find(|path| is_executable(path) && is_cursor_install(path))
}

fn is_cursor_install(path: &std::path::Path) -> bool {
    std::fs::canonicalize(path).is_ok_and(|real| real.to_string_lossy().contains("cursor-agent"))
}

fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

/// A PATH that lets the tool find `node`, `git`, and friends.
pub(crate) fn tool_path() -> std::ffi::OsString {
    std::env::join_paths(search_dirs()).unwrap_or_default()
}

/// How long a status check may take. Some checks ask the vendor's servers;
/// a stalled network must not leave Palm looking forever.
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);

fn capture(path: &PathBuf, args: &[&str]) -> Option<(bool, String)> {
    use std::io::Read;
    let mut child = std::process::Command::new(path)
        .args(args)
        .env("PATH", tool_path())
        .env("NO_COLOR", "1")
        // A status check must not update the tool (GitHub's documented
        // switch for Copilot CLI; other tools ignore it).
        .env("COPILOT_AUTO_UPDATE", "false")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    };
    let stdout = drain(Box::new(child.stdout.take()?));
    let stderr = drain(Box::new(child.stderr.take()?));
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < CHECK_TIMEOUT => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut text = String::from_utf8_lossy(&stdout.join().unwrap_or_default()).into_owned();
    text.push_str(&String::from_utf8_lossy(&stderr.join().unwrap_or_default()));
    Some((status.success(), strip_ansi(&text)))
}

/// Like `capture`, but stdout goes to a temporary file. OpenCode cuts piped
/// output off at 320 KB when it exits, and its model list is larger.
fn capture_to_file(path: &PathBuf, args: &[&str]) -> Option<String> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let out = std::env::temp_dir().join(format!("palm-opencode-{}-{nanos}.json", std::process::id()));
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&out).ok()?;
    let status = std::process::Command::new(path)
        .args(args)
        .env("PATH", tool_path())
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::from(file))
        .stderr(Stdio::null())
        .status();
    let text = std::fs::read_to_string(&out).ok();
    let _ = std::fs::remove_file(&out);
    if !status.ok()?.success() {
        return None;
    }
    text
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Skip a CSI sequence: ESC [ … final byte.
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Find the tool and ask it whether it is signed in. Runs the tool, so call
/// from a background thread.
pub fn probe(agent: CliAgent) -> Status {
    let Some(path) = locate(agent) else {
        return Status::default();
    };
    let mut status = Status { path: Some(path.clone()), ..Status::default() };
    status.version = capture(&path, &["--version"]).and_then(|(_, text)| parse_version(&text));

    match agent {
        CliAgent::ClaudeCode => {
            if let Some((_, text)) = capture(&path, &["auth", "status"]) {
                let (signed_in, account) = parse_claude_status(&text);
                status.signed_in = signed_in;
                status.account = account;
            }
        }
        CliAgent::Codex => {
            if let Some((ok, text)) = capture(&path, &["login", "status"]) {
                let (signed_in, account) = parse_codex_status(ok, &text);
                status.signed_in = signed_in;
                status.account = account;
            }
        }
        CliAgent::OpenCode => {
            // OpenCode's own free models need no sign-in, so it is ready as
            // soon as it is installed; signing in adds the account's models.
            status.signed_in = Some(true);
            if let Some((true, text)) = capture(&path, &["models"]) {
                status.models = text
                    .lines()
                    .map(str::trim)
                    .filter(|l| l.contains('/') && !l.contains(' '))
                    .map(str::to_string)
                    .collect();
            }
            if let Some(text) = capture_to_file(&path, &["api", "model.list"]) {
                status.details = parse_model_details(&text);
            }
            if let Some((true, text)) = capture(&path, &["auth", "list"]) {
                let count = text.lines().filter(|l| l.trim_end().ends_with("stored")).count();
                status.account = Some(match count {
                    0 => "Free models".to_string(),
                    1 => "1 provider signed in".to_string(),
                    n => format!("{n} providers signed in"),
                });
            }
        }
        CliAgent::Copilot => {
            // Copilot signs in from, in order: a token in the environment, an
            // account added with `copilot login` (listed in its config.json;
            // the token itself is in the keychain, which Palm leaves alone),
            // or the GitHub CLI's own sign-in.
            let config = std::fs::read_to_string(copilot_home().join("config.json")).unwrap_or_default();
            let (signed_in, account) = parse_copilot_config(&config);
            status.signed_in = signed_in;
            status.account = account;
            if status.signed_in != Some(true) && ["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty())) {
                status.signed_in = Some(true);
                status.account = Some("Token from the environment".to_string());
            }
            if status.signed_in != Some(true) {
                // `gh auth status` exits 0 when the GitHub CLI is signed in.
                // It prints no token unless asked to, and Palm keeps none of it.
                let gh = search_dirs().into_iter().map(|d| d.join("gh")).find(|p| is_executable(p));
                match gh.and_then(|gh| capture(&gh, &["auth", "status", "--hostname", "github.com"])) {
                    Some((true, _)) => {
                        status.signed_in = Some(true);
                        status.account = Some("GitHub CLI sign-in".to_string());
                    }
                    Some((false, _)) if status.signed_in.is_none() => status.signed_in = Some(false),
                    _ => {}
                }
            }
        }
        CliAgent::Cursor => {
            if let Some((ok, text)) = capture(&path, &["status", "--format", "json"]) {
                let (signed_in, account) = parse_cursor_status(ok, &text);
                status.signed_in = signed_in;
                status.account = account;
            }
            if status.signed_in != Some(false) {
                if let Some((true, text)) = capture(&path, &["models"]) {
                    for (id, name) in parse_cursor_models(&text) {
                        status.details.insert(id.clone(), ModelDetails { name, ..ModelDetails::default() });
                        status.models.push(id);
                    }
                }
            }
        }
        CliAgent::Grok => {
            // Grok Build keeps its sign-in in ~/.grok/auth.json (or under
            // GROK_HOME) and also accepts an xAI API key.
            if grok_home().join("auth.json").is_file() {
                status.signed_in = Some(true);
                status.account = Some("Grok account".to_string());
            } else if std::env::var_os("XAI_API_KEY").is_some_and(|v| !v.is_empty()) {
                status.signed_in = Some(true);
                status.account = Some("xAI API key".to_string());
            } else {
                status.signed_in = Some(false);
            }
        }
    }
    status
}

fn copilot_home() -> PathBuf {
    std::env::var_os("COPILOT_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".copilot")))
        .unwrap_or_default()
}

fn grok_home() -> PathBuf {
    std::env::var_os("GROK_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".grok")))
        .unwrap_or_default()
}

/// Copilot's `config.json` is JSON with `//` comment lines. After
/// `copilot login` it lists the signed-in accounts under `logged_in_users`.
/// A file without that list says nothing either way (the GitHub Copilot app
/// writes the same file).
fn parse_copilot_config(text: &str) -> (Option<bool>, Option<String>) {
    let json: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    let Ok(value) = serde_json::from_str::<Value>(&json) else {
        return (None, None);
    };
    let Some(users) = value.get("logged_in_users").or_else(|| value.get("loggedInUsers")).and_then(Value::as_array) else {
        return (None, None);
    };
    if users.is_empty() {
        return (Some(false), None);
    }
    let login = value
        .pointer("/last_logged_in_user/login")
        .or_else(|| users[0].get("login"))
        .and_then(Value::as_str)
        .filter(|l| !l.is_empty());
    (Some(true), login.map(|l| format!("GitHub · {l}")))
}

/// `cursor-agent status --format json` prints
/// `{"status": "unauthenticated", "isAuthenticated": false, …, "message": "Not logged in"}`.
/// Older versions print only the message, which is read the same way.
fn parse_cursor_status(ok: bool, text: &str) -> (Option<bool>, Option<String>) {
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
        if let Ok(value) = serde_json::from_str::<Value>(&text[start..=end]) {
            if let Some(signed_in) = value.get("isAuthenticated").and_then(Value::as_bool) {
                let who = ["email", "userEmail", "user", "account", "name"]
                    .iter()
                    .find_map(|k| value.get(*k).and_then(Value::as_str))
                    .map(str::to_string)
                    .or_else(|| {
                        let message = value.get("message").and_then(Value::as_str).unwrap_or("");
                        parse_cursor_status(true, message).1
                    });
                return (Some(signed_in), who.filter(|_| signed_in));
            }
        }
    }
    let lower = text.to_ascii_lowercase();
    if ["not logged in", "not authenticated", "logged out", "no credentials"].iter().any(|n| lower.contains(n)) {
        return (Some(false), None);
    }
    if let Some(index) = lower.find("logged in as ") {
        let rest = &text[index + "logged in as ".len()..];
        let who = rest.lines().next().unwrap_or("").trim().trim_end_matches('.').to_string();
        return (Some(true), Some(who).filter(|w| !w.is_empty()));
    }
    if lower.contains("logged in") || lower.contains("authenticated") {
        return (Some(true), None);
    }
    (if ok { None } else { Some(false) }, None)
}

/// `cursor-agent models` lists one model a line, as `id - Name`, marking the
/// one in use. Anything else it prints (a heading, a tip) is skipped.
fn parse_cursor_models(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['*', '•', '-', '>', ' ']);
        let Some((id, name)) = line.split_once(" - ") else { continue };
        let id = id.trim();
        let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'));
        if !valid || out.iter().any(|(known, _)| known == id) {
            continue;
        }
        let mut name = name.trim().to_string();
        for marker in ["(current)", "(default)", "(selected)"] {
            name = name.replace(marker, "");
        }
        out.push((id.to_string(), name.trim().to_string()));
    }
    out
}

fn parse_version(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|word| word.trim_start_matches('v').trim_end_matches(['.', ',']))
        .find(|word| word.chars().next().is_some_and(|c| c.is_ascii_digit()) && word.contains('.'))
        .map(str::to_string)
}

/// `claude auth status` prints JSON: `{"loggedIn": true, "authMethod": …}`.
fn parse_claude_status(text: &str) -> (Option<bool>, Option<String>) {
    let start = text.find('{');
    let end = text.rfind('}');
    let (Some(start), Some(end)) = (start, end) else {
        return (None, None);
    };
    let Ok(value) = serde_json::from_str::<Value>(&text[start..=end]) else {
        return (None, None);
    };
    let signed_in = value.get("loggedIn").and_then(Value::as_bool);
    let plan = value.get("subscriptionType").and_then(Value::as_str).filter(|s| !s.is_empty());
    let method = value.get("authMethod").and_then(Value::as_str).filter(|s| !s.is_empty() && *s != "none");
    let account = match (plan, method) {
        (Some(plan), _) => Some(capitalise(plan)),
        (None, Some("claude.ai")) => Some("Claude subscription".to_string()),
        (None, Some(method)) => Some(capitalise(&method.replace('_', " "))),
        _ => None,
    };
    (signed_in, account.filter(|_| signed_in == Some(true)))
}

/// `codex login status` prints "Logged in using ChatGPT" or "Not logged in".
fn parse_codex_status(ok: bool, text: &str) -> (Option<bool>, Option<String>) {
    let lower = text.to_ascii_lowercase();
    if lower.contains("not logged in") {
        return (Some(false), None);
    }
    if let Some(index) = lower.find("logged in using ") {
        let rest = &text[index + "logged in using ".len()..];
        let method = rest.lines().next().unwrap_or("").trim().trim_end_matches('.').to_string();
        return (Some(true), Some(method).filter(|m| !m.is_empty()));
    }
    if lower.contains("logged in") {
        return (Some(true), None);
    }
    (if ok { None } else { Some(false) }, None)
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// The command the user runs to sign in, as they would type it.
pub fn login_command(agent: CliAgent) -> &'static str {
    match agent {
        CliAgent::ClaudeCode => "claude auth login",
        CliAgent::Codex => "codex login",
        CliAgent::Grok => "grok login",
        CliAgent::Copilot => "copilot login",
        CliAgent::Cursor => "cursor-agent login",
        CliAgent::OpenCode => "opencode auth login",
    }
}

pub fn logout_command(agent: CliAgent) -> &'static str {
    match agent {
        CliAgent::ClaudeCode => "claude auth logout",
        CliAgent::Codex => "codex logout",
        CliAgent::Grok => "grok logout",
        // Copilot CLI signs out from inside a session (see `logout_note`).
        CliAgent::Copilot => "copilot",
        CliAgent::Cursor => "cursor-agent logout",
        CliAgent::OpenCode => "opencode auth logout",
    }
}

/// What to do after `logout_command`, where it is more than one step.
pub fn logout_note(agent: CliAgent) -> Option<&'static str> {
    match agent {
        CliAgent::Copilot => Some("then type /logout. A GitHub CLI sign-in ends with gh auth logout."),
        _ => None,
    }
}

/// The vendor's own install command, as its documentation gives it.
pub fn install_command(agent: CliAgent) -> Option<&'static str> {
    match agent {
        CliAgent::ClaudeCode => Some("curl -fsSL https://claude.ai/install.sh | bash"),
        CliAgent::Codex => Some("npm install -g @openai/codex"),
        // docs.x.ai/build: "curl -fsSL https://x.ai/cli/install.sh | bash".
        CliAgent::Grok => Some("curl -fsSL https://x.ai/cli/install.sh | bash"),
        // docs.github.com: the CLI ships as the npm package @github/copilot.
        CliAgent::Copilot => Some("npm install -g @github/copilot"),
        // cursor.com/docs/cli/installation.
        CliAgent::Cursor => Some("curl https://cursor.com/install -fsS | bash"),
        CliAgent::OpenCode => Some("curl -fsSL https://opencode.ai/v2/install | bash"),
    }
}

/// Open Terminal on the tool's own sign-in. The user completes it there, with
/// the vendor, and Palm only re-checks the result.
pub fn open_login(agent: CliAgent) -> Result<(), String> {
    let path = locate(agent).ok_or_else(|| format!("{} is not installed.", agent.name()))?;
    let sub: Vec<&str> = login_command(agent).split_whitespace().skip(1).collect();
    let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("Palm");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not prepare the sign-in: {e}"))?;
    let script = dir.join(format!("sign-in-{}.command", agent.id()));
    let body = format!(
        "#!/bin/zsh\nclear\necho 'Signing in to {name}. Palm picks this up when you are done.'\necho\n{path} {args}\necho\necho 'You can close this window and return to Palm.'\n",
        name = agent.name(),
        path = shell_quote(&path.to_string_lossy()),
        args = sub.join(" "),
    );
    std::fs::write(&script, body).map_err(|e| format!("Could not prepare the sign-in: {e}"))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("Could not prepare the sign-in: {e}"))?;
    }
    std::process::Command::new("/usr/bin/open")
        .arg(&script)
        .status()
        .map_err(|e| format!("Could not open Terminal: {e}"))
        .and_then(|s| if s.success() { Ok(()) } else { Err("Could not open Terminal.".to_string()) })
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The account for OpenCode's free models, kept apart from the OpenCode
/// account so it can be added with one click and needs no sign-in.
pub const FREE_ID: &str = "opencode-free";
pub const FREE_NAME: &str = "Free frontier models";

/// One of the models OpenCode serves at no cost, within its daily quota.
pub fn is_free_model(id: &str) -> bool {
    id.strip_prefix("opencode/").is_some_and(|model| model.ends_with("-free") || model == "big-pickle")
}

/// The free-models account: OpenCode, limited to the models that cost nothing.
pub fn free_provider_config(status: &Status) -> ProviderConfig {
    let mut config = ProviderConfig::custom(FREE_ID, FREE_NAME, "");
    config.agent = Some(CliAgent::OpenCode);
    config.models = models_for(CliAgent::OpenCode, status).into_iter().filter(|m| is_free_model(&m.id)).collect();
    config.default_model = if config.models.iter().any(|m| m.id == "opencode/big-pickle") {
        "opencode/big-pickle".to_string()
    } else {
        config.models.first().map(|m| m.id.clone()).unwrap_or_default()
    };
    config
}

/// OpenCode 2's official installer (the unversioned script only installs
/// OpenCode 1, whose output Palm does not read). It installs into
/// `~/.opencode/bin` as the current user, with no administrator password.
const OPENCODE_INSTALLER: &str = "https://opencode.ai/v2/install";

/// Install OpenCode with its vendor's own script. Blocks for up to a few
/// minutes, so call from a background thread. Returns the installed path.
pub fn install_opencode(progress: &dyn Fn(&str)) -> Result<PathBuf, String> {
    if let Some(path) = locate(CliAgent::OpenCode) {
        return Ok(path);
    }
    let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("Palm");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not prepare the install: {e}"))?;
    let script = dir.join("opencode-install.sh");
    let _ = std::fs::remove_file(&script);

    progress("Downloading OpenCode's installer…");
    // HTTPS only, from opencode.ai itself; curl fails on any HTTP error.
    let download = std::process::Command::new("/usr/bin/curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--tlsv1.2", "--max-time", "120", "--output"])
        .arg(&script)
        .arg(OPENCODE_INSTALLER)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run curl: {e}"))?;
    if !download.status.success() {
        let detail = String::from_utf8_lossy(&download.stderr).trim().to_string();
        return Err(format!("Could not download OpenCode's installer. {detail}").trim().to_string());
    }
    let text = std::fs::read_to_string(&script).unwrap_or_default();
    if !text.starts_with("#!") || !text.to_lowercase().contains("opencode") {
        let _ = std::fs::remove_file(&script);
        return Err("The download from opencode.ai was not an install script. Nothing was run.".into());
    }

    progress("Installing OpenCode…");
    let output = std::process::Command::new("/bin/bash")
        .arg(&script)
        .env("PATH", tool_path())
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run the installer: {e}"))?;
    let _ = std::fs::remove_file(&script);
    if !output.status.success() {
        let mut detail = strip_ansi(&String::from_utf8_lossy(&output.stderr));
        if detail.trim().is_empty() {
            detail = strip_ansi(&String::from_utf8_lossy(&output.stdout));
        }
        let detail: String = detail.trim().lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(format!("OpenCode's installer did not finish.\n{detail}").trim().to_string());
    }
    locate(CliAgent::OpenCode).ok_or_else(|| "The installer finished, but Palm could not find the opencode command. Choose Re-check, or install it with Homebrew: brew install opencode.".to_string())
}

/// The provider entry for an agent, with the models it can be asked for.
pub fn provider_config(agent: CliAgent, status: &Status) -> ProviderConfig {
    let mut config = ProviderConfig::custom(agent.id(), agent.name(), "");
    config.agent = Some(agent);
    config.models = models_for(agent, status);
    config.default_model = match agent {
        // OpenCode's free house model works with or without an account.
        CliAgent::OpenCode if config.models.iter().any(|m| m.id == "opencode/big-pickle") => {
            "opencode/big-pickle".to_string()
        }
        _ => config.models.first().map(|m| m.id.clone()).unwrap_or_default(),
    };
    config
}

/// A readable name for a model id the catalog does not know:
/// `deepseek-v4.1-flash-free` → `DeepSeek V4.1 Flash`.
pub fn pretty_model_name(id: &str) -> String {
    let id = id.rsplit('/').next().unwrap_or(id);
    let id = id.strip_suffix("-free").unwrap_or(id);
    id.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let lower = part.to_ascii_lowercase();
            match lower.as_str() {
                "deepseek" => "DeepSeek".to_string(),
                "glm" => "GLM".to_string(),
                "minimax" => "MiniMax".to_string(),
                "mimo" => "MiMo".to_string(),
                "longcat" => "LongCat".to_string(),
                "gpt" => "GPT".to_string(),
                "qwen" => "Qwen".to_string(),
                "kimi" => "Kimi".to_string(),
                _ => {
                    let mut chars = lower.chars();
                    let first = chars.next().unwrap_or_default();
                    let rest: String = chars.collect();
                    // Versions and sizes read better in capitals: v4.1, m3.1, 40b, hy4.
                    if lower.len() <= 2 && lower.chars().all(|c| c.is_ascii_alphabetic())
                        || lower.len() <= 4 && lower.chars().any(|c| c.is_ascii_digit())
                        || rest.chars().next().is_some_and(|c| c.is_ascii_digit()) || lower.ends_with('b') && lower[..lower.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.') {
                        lower.to_ascii_uppercase()
                    } else {
                        first.to_ascii_uppercase().to_string() + &rest
                    }
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn tool_model(id: &str, name: &str) -> ModelInfo {
    let mut model = ModelInfo::simple(id, name);
    model.context_window = 0;
    model.max_output = 0;
    model.supports_reasoning = true;
    model.reasoning_style = super::types::ReasoningStyle::Effort;
    model
}

/// An entry the tool sets up itself, with no reasoning control: Palm passes
/// no effort for it, so the picker offers none.
fn plain_model(id: &str, name: &str) -> ModelInfo {
    let mut model = tool_model(id, name);
    model.supports_reasoning = false;
    model.reasoning_style = super::types::ReasoningStyle::None;
    model
}

pub fn models_for(agent: CliAgent, status: &Status) -> Vec<ModelInfo> {
    let own_choice = |name: &str| tool_model(DEFAULT_MODEL, name);
    // Borrow names, limits, and prices from the catalog where it knows them.
    let from_catalog = |provider: &str, keep: &dyn Fn(&ModelInfo) -> bool| -> Vec<ModelInfo> {
        super::catalog::provider(provider)
            .map(|p| {
                p.models
                    .iter()
                    .filter(|m| m.supports_tools && keep(m))
                    .map(|m| {
                        let mut m = m.clone();
                        m.protocol = None;
                        m.url = None;
                        m.builtin = false;
                        m
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    match agent {
        CliAgent::ClaudeCode => {
            let mut models = vec![own_choice("Claude Code default")];
            // Undated ids only: Claude Code resolves these itself.
            models.extend(from_catalog("anthropic", &|m| {
                !m.id.rsplit('-').next().is_some_and(|tail| tail.len() == 8 && tail.chars().all(|c| c.is_ascii_digit()))
            }));
            models
        }
        CliAgent::Codex => {
            let mut models = vec![own_choice("Codex default")];
            models.extend(from_catalog("openai", &|m| m.supports_reasoning));
            models
        }
        CliAgent::Grok => {
            // xAI's models, with the reasoning levels each one advertises
            // (Grok Build accepts only those).
            let mut models = vec![plain_model(DEFAULT_MODEL, "Grok Build default")];
            models.extend(from_catalog("xai", &|_| true));
            models
        }
        CliAgent::Copilot => {
            // The models GitHub serves through Copilot, as the catalog lists
            // them; the ids are the ones `copilot --model` takes.
            let mut models = vec![plain_model(DEFAULT_MODEL, "Copilot default")];
            models.extend(from_catalog("github-copilot", &|_| true));
            models
        }
        CliAgent::Cursor => {
            // The models this Cursor account offers, as `cursor-agent models`
            // lists them. Cursor names a model's reasoning in its id
            // (`…-thinking`, `…-high`), so there is no separate level.
            let mut models = vec![plain_model(DEFAULT_MODEL, "Cursor default")];
            for id in &status.models {
                let name = status.details.get(id).map(|d| d.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model_name(id));
                let mut info = plain_model(id, &name);
                let known = ["anthropic", "openai", "google", "xai"]
                    .iter()
                    .filter_map(|p| super::catalog::provider(p))
                    .find_map(|p| p.models.iter().find(|m| m.id == *id));
                if let Some(known) = known {
                    info.context_window = known.context_window;
                    info.max_output = known.max_output;
                    info.supports_vision = known.supports_vision;
                }
                models.push(info);
            }
            models
        }
        CliAgent::OpenCode => {
            let mut models: Vec<ModelInfo> = status
                .models
                .iter()
                .map(|id| {
                    let (provider, model) = id.split_once('/').unwrap_or(("", id));
                    let known = super::catalog::provider(provider).and_then(|p| p.models.iter().find(|m| m.id == model));
                    let mut info = match known {
                        Some(known) => known.clone(),
                        None => {
                            let mut info = tool_model(id, &pretty_model_name(model));
                            info.supports_reasoning = false;
                            info.reasoning_style = super::types::ReasoningStyle::None;
                            info
                        }
                    };
                    if let Some(details) = status.details.get(id) {
                        if known.is_none() && !details.name.is_empty() {
                            info.name = details.name.replace(" Free", "").replace(" free", "");
                        }
                        if details.context > 0 {
                            info.context_window = details.context;
                        }
                        if details.output > 0 {
                            info.max_output = details.output;
                        }
                        info.supports_vision |= details.vision;
                        // OpenCode decides which reasoning levels each model
                        // takes; follow it rather than the catalog.
                        info.efforts = details.variants.clone();
                        info.supports_reasoning = details.variants.iter().any(|v| v != "none");
                        info.reasoning_style = if info.supports_reasoning {
                            super::types::ReasoningStyle::Effort
                        } else {
                            super::types::ReasoningStyle::None
                        };
                    }
                    info.id = id.clone();
                    info.protocol = None;
                    info.url = None;
                    info.builtin = false;
                    if provider == "opencode" && (model.ends_with("-free") || model == "big-pickle") {
                        info.input_price = Some(0.0);
                        info.output_price = Some(0.0);
                        if !info.name.to_ascii_lowercase().contains("free") {
                            info.name = format!("{} (free)", info.name);
                        }
                    }
                    info
                })
                .collect();
            // OpenCode's own models first, free ones leading.
            models.sort_by_key(|m| {
                let own = m.id.starts_with("opencode/");
                let free = m.input_price == Some(0.0);
                (!own, !(own && free))
            });
            if models.is_empty() {
                models.push(own_choice("OpenCode default"));
            }
            models
        }
    }
}

/// Only read-only work is allowed in these modes.
fn read_only(mode: AgentMode) -> bool {
    matches!(mode, AgentMode::Ask | AgentMode::Review | AgentMode::Research)
}

/// A prompt passed where a tool expects a positional argument. One that
/// starts with a dash would be read as a flag, so it gets a leading space.
fn positional(prompt: &str) -> String {
    if prompt.starts_with('-') {
        format!(" {prompt}")
    } else {
        prompt.to_string()
    }
}

/// The effort level to request, from the levels this model advertises.
/// Nothing for a model that advertises none: the tool's default stands.
fn advertised_effort(options: &AgentOptions, model: &str, reasoning: Reasoning) -> Option<String> {
    let efforts = options.provider.model(model).map(|m| m.efforts.clone()).unwrap_or_default();
    if efforts.is_empty() {
        return None;
    }
    reasoning.effort_for(&efforts)
}

/// The prompt for this turn. A resumed session already has the history; a new
/// one is given the earlier turns so a switch of provider keeps its thread.
fn prompt_for(options: &AgentOptions) -> String {
    let turns: Vec<&super::types::ChatMessage> = options
        .messages
        .iter()
        .filter(|m| matches!(m.role, Role::User | Role::Assistant) && !m.content.trim().is_empty())
        .collect();
    let Some((last, earlier)) = turns.split_last() else {
        return String::new();
    };
    if options.resume.is_some() || earlier.is_empty() {
        return last.content.clone();
    }
    let mut prompt = String::from("Earlier in this conversation:\n\n");
    for message in earlier {
        let who = if message.role == Role::User { "User" } else { "Assistant" };
        prompt.push_str(&format!("{who}: {}\n\n", message.content.trim()));
    }
    prompt.push_str("Now, the user's new message:\n\n");
    prompt.push_str(&last.content);
    prompt
}

/// The arguments for one turn. Pure, so it can be tested without the tool.
pub fn arguments(agent: CliAgent, options: &AgentOptions) -> Vec<String> {
    let prompt = prompt_for(options);
    let model = Some(options.model.as_str()).filter(|m| !m.is_empty() && *m != DEFAULT_MODEL);
    let root = options.root.to_string_lossy().to_string();
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));

    match agent {
        CliAgent::ClaudeCode => {
            push(&["-p", &prompt, "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
            let permission = if read_only(options.mode) {
                "plan"
            } else {
                match options.permission {
                    PermissionLevel::Unrestricted => "bypassPermissions",
                    PermissionLevel::AutoSafe | PermissionLevel::AskForDestructive => "acceptEdits",
                    PermissionLevel::AskEveryTime => "default",
                }
            };
            push(&["--permission-mode", permission]);
            if let Some(model) = model {
                push(&["--model", model]);
            }
            let effort = match options.reasoning {
                Reasoning::Off => None,
                Reasoning::Low => Some("low"),
                Reasoning::Medium => Some("medium"),
                Reasoning::High => Some("high"),
                Reasoning::ExtraHigh => Some("xhigh"),
                Reasoning::Maximum => Some("max"),
            };
            if let Some(effort) = effort {
                push(&["--effort", effort]);
            }
            if let Some(session) = &options.resume {
                push(&["--resume", session]);
            }
        }
        CliAgent::Codex => {
            let sandbox = if read_only(options.mode) {
                "read-only"
            } else if options.permission == PermissionLevel::Unrestricted {
                "danger-full-access"
            } else {
                "workspace-write"
            };
            push(&["exec", "--json", "--skip-git-repo-check", "-s", sandbox, "-C", &root]);
            if let Some(model) = model {
                push(&["-m", model]);
            }
            if let Some(effort) = options.reasoning.openai_effort() {
                push(&["-c", &format!("model_reasoning_effort=\"{effort}\"")]);
            }
            if let Some(session) = &options.resume {
                push(&["resume", session]);
            }
            push(&[&positional(&prompt)]);
        }
        CliAgent::OpenCode => {
            push(&["run", "--format", "json", "--thinking"]);
            if let Some(model) = model {
                let variants = options.provider.model(model).map(|m| m.efforts.clone()).unwrap_or_default();
                match opencode_variant(options.reasoning, &variants) {
                    Some(variant) => push(&["-m", &format!("{model}#{variant}")]),
                    None => push(&["-m", model]),
                }
            }
            if let Some(session) = &options.resume {
                push(&["-s", session]);
            }
            if read_only(options.mode) {
                push(&["--agent", "plan"]);
            } else if options.permission != PermissionLevel::AskEveryTime {
                push(&["--auto"]);
            }
            push(&[&positional(&prompt)]);
        }
        CliAgent::Copilot => {
            // `--prompt=` keeps a prompt that starts with a dash one value.
            push(&[&format!("--prompt={prompt}"), "--output-format=json", "--no-ask-user"]);
            // "In autopilot and -p runs, a tool permission request that would
            // prompt is denied" (`copilot help permissions`), so anything not
            // approved here is declined, never left waiting.
            if read_only(options.mode) {
                push(&["--deny-tool=write", "--deny-tool=shell"]);
            } else {
                match options.permission {
                    PermissionLevel::Unrestricted => push(&["--allow-all"]),
                    // Edits run; Copilot's safety judge reviews everything else.
                    PermissionLevel::AutoSafe => push(&["--allow-tool=write", "--assisted-approval"]),
                    PermissionLevel::AskForDestructive => push(&["--allow-tool=write"]),
                    PermissionLevel::AskEveryTime => {}
                }
            }
            if let Some(model) = model {
                push(&[&format!("--model={model}")]);
                if let Some(effort) = advertised_effort(options, model, options.reasoning) {
                    push(&[&format!("--reasoning-effort={effort}")]);
                }
            }
            if let Some(session) = &options.resume {
                push(&[&format!("--resume={session}")]);
            }
        }
        CliAgent::Cursor => {
            push(&["--print", "--output-format", "stream-json", "--stream-partial-output", "--workspace", &root, "--trust"]);
            // Print mode can edit files; commands need --force. `ask` and
            // `plan` are Cursor's read-only modes.
            if read_only(options.mode) {
                push(&["--mode", "ask"]);
            } else {
                match options.permission {
                    PermissionLevel::Unrestricted => push(&["--force"]),
                    // Commands run too, inside Cursor's sandbox.
                    PermissionLevel::AutoSafe => push(&["--force", "--sandbox", "enabled"]),
                    // Edits run; commands, which would need --force, do not.
                    PermissionLevel::AskForDestructive => {}
                    // Nothing changes without approval, which no one can give
                    // here: Cursor plans the change instead of making it.
                    PermissionLevel::AskEveryTime => push(&["--mode", "plan"]),
                }
            }
            if let Some(model) = model {
                push(&["--model", model]);
            }
            if let Some(session) = &options.resume {
                push(&[&format!("--resume={session}")]);
            }
            push(&[&positional(&prompt)]);
        }
        CliAgent::Grok => {
            push(&["-p", &positional(&prompt), "--output-format", "streaming-json", "--cwd", &root]);
            // Grok's modes (22-permissions-and-safety): `dontAsk` runs only
            // what is pre-approved plus read-only reads and commands; `auto`
            // lets its classifier approve routine calls.
            if read_only(options.mode) {
                push(&["--permission-mode", "dontAsk", "--deny", "Edit", "--deny", "Write"]);
            } else {
                match options.permission {
                    PermissionLevel::Unrestricted => push(&["--always-approve"]),
                    PermissionLevel::AutoSafe => push(&["--permission-mode", "auto"]),
                    PermissionLevel::AskForDestructive => push(&["--permission-mode", "dontAsk", "--allow", "Edit", "--allow", "Write"]),
                    PermissionLevel::AskEveryTime => push(&["--permission-mode", "dontAsk"]),
                }
            }
            if let Some(model) = model {
                push(&["-m", model]);
                let efforts = options.provider.model(model).map(|m| m.efforts.clone()).unwrap_or_default();
                let effort = if options.reasoning == Reasoning::Off {
                    efforts.iter().find(|e| *e == "none").cloned()
                } else {
                    advertised_effort(options, model, options.reasoning)
                };
                if let Some(effort) = effort {
                    push(&["--effort", &effort]);
                }
            }
            if let Some(session) = &options.resume {
                push(&["-r", session]);
            }
        }
    }
    args
}

/// The process for one turn, started in the project. `PWD` is set to the
/// project too: Palm inherits whatever `PWD` launched it, and some tools
/// (OpenCode among them) trust `PWD` over their real working directory.
fn command_for(path: &std::path::Path, agent: CliAgent, options: &AgentOptions) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(path);
    command
        .args(arguments(agent, options))
        .current_dir(&options.root)
        .env("PWD", &options.root)
        .env_remove("OLDPWD")
        .env("PATH", tool_path())
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

/// Turns one tool's event stream into Palm's events.
pub struct Parser {
    agent: CliAgent,
    pub session: Option<String>,
    pub usage: TokenUsage,
    pub cost: Option<f64>,
    /// The failure the tool reported, if it reported one.
    pub failure: Option<String>,
    said_something: bool,
    /// Claude streamed this message as deltas, so its full copy is skipped;
    /// Cursor streamed deltas since its last flush, so the flush is skipped.
    streamed: bool,
    /// Copilot messages and reasoning blocks that arrived as deltas, by id,
    /// so their complete copies are not shown twice.
    streamed_ids: std::collections::HashSet<String>,
    /// Grok Build's reply text is open and needs a break before a tool.
    open_text: bool,
    /// Open tool calls: id → name.
    tools: HashMap<String, String>,
}

impl Parser {
    pub fn new(agent: CliAgent) -> Self {
        Self {
            agent,
            session: None,
            usage: TokenUsage::default(),
            cost: None,
            failure: None,
            said_something: false,
            streamed: false,
            streamed_ids: Default::default(),
            open_text: false,
            tools: HashMap::new(),
        }
    }

    pub fn said_something(&self) -> bool {
        self.said_something
    }

    pub fn feed(&mut self, line: &str) -> Vec<AgentEvent> {
        let line = line.trim();
        if line.is_empty() {
            return Vec::new();
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            // Every tool here prints one JSON event a line; anything else is
            // tool chatter and is not shown as the model's reply.
            return Vec::new();
        };
        let mut out = Vec::new();
        match self.agent {
            CliAgent::ClaudeCode => self.claude(&value, &mut out),
            CliAgent::Codex => self.codex(&value, &mut out),
            CliAgent::OpenCode => self.opencode(&value, &mut out),
            CliAgent::Grok => self.grok(&value, &mut out),
            CliAgent::Copilot => self.copilot(&value, &mut out),
            CliAgent::Cursor => self.cursor(&value, &mut out),
        }
        if out.iter().any(|e| matches!(e, AgentEvent::Text(t) if !t.trim().is_empty())) {
            self.said_something = true;
        }
        out
    }

    fn text(&self, out: &mut Vec<AgentEvent>, text: &str) {
        if !text.is_empty() {
            out.push(AgentEvent::Text(text.to_string()));
        }
    }

    fn claude(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        if let Some(session) = value.get("session_id").and_then(Value::as_str) {
            self.session = Some(session.to_string());
        }
        match value.get("type").and_then(Value::as_str).unwrap_or("") {
            "stream_event" => {
                let event = &value["event"];
                match event.get("type").and_then(Value::as_str) {
                    Some("message_start") => self.streamed = true,
                    Some("content_block_delta") => {
                        if let Some(text) = event.pointer("/delta/text").and_then(Value::as_str) {
                            self.text(out, text);
                        }
                        if let Some(thinking) = event.pointer("/delta/thinking").and_then(Value::as_str) {
                            if !thinking.is_empty() {
                                out.push(AgentEvent::Reasoning(thinking.to_string()));
                            }
                        }
                    }
                    _ => {}
                }
            }
            "assistant" => {
                let failed = value.get("error").is_some() || value.get("is_api_error_message").and_then(Value::as_bool) == Some(true);
                let blocks = value.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
                for block in &blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            let text = block.get("text").and_then(Value::as_str).unwrap_or("");
                            if failed {
                                self.failure = Some(text.to_string());
                            } else if !self.streamed {
                                self.text(out, text);
                                self.text(out, "\n\n");
                            }
                        }
                        Some("thinking") if !self.streamed => {
                            if let Some(thinking) = block.get("thinking").and_then(Value::as_str) {
                                if !thinking.is_empty() {
                                    out.push(AgentEvent::Reasoning(thinking.to_string()));
                                }
                            }
                        }
                        Some("tool_use") => {
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
                            let id = block.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                            let summary = summarise_input(&name, block.get("input").unwrap_or(&Value::Null));
                            self.tools.insert(id, name.clone());
                            out.push(AgentEvent::ToolStarted { name, summary });
                        }
                        _ => {}
                    }
                }
                // Each streamed message is followed by its full copy; the next
                // message streams afresh.
                if self.streamed && blocks.iter().any(|b| b.get("type").and_then(Value::as_str) == Some("text")) {
                    self.text(out, "\n\n");
                }
                self.streamed = false;
            }
            "user" => {
                for block in value.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                    if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                        continue;
                    }
                    let id = block.get("tool_use_id").and_then(Value::as_str).unwrap_or("");
                    let name = self.tools.remove(id).unwrap_or_else(|| "tool".to_string());
                    let ok = block.get("is_error").and_then(Value::as_bool) != Some(true);
                    out.push(AgentEvent::ToolFinished { name, ok, output: content_text(block.get("content")) });
                }
            }
            "result" | "" if value.get("total_cost_usd").is_some() || value.get("type").and_then(Value::as_str) == Some("result") => {
                if let Some(cost) = value.get("total_cost_usd").and_then(Value::as_f64) {
                    self.cost = Some(cost);
                }
                if let Some(usage) = value.get("usage") {
                    let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
                    let cached = n("cache_read_input_tokens");
                    self.usage = TokenUsage {
                        input_tokens: n("input_tokens") + cached + n("cache_creation_input_tokens"),
                        output_tokens: n("output_tokens"),
                        reasoning_tokens: 0,
                        cached_tokens: cached,
                    };
                    out.push(AgentEvent::Usage(self.usage));
                }
                if value.get("is_error").and_then(Value::as_bool) == Some(true) && self.failure.is_none() {
                    let message = value.get("result").and_then(Value::as_str).unwrap_or("Claude Code reported an error.");
                    self.failure = Some(message.to_string());
                }
                let denied: Vec<&str> = value
                    .get("permission_denials")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|d| d.get("tool_name").and_then(Value::as_str))
                    .collect();
                if !denied.is_empty() {
                    out.push(AgentEvent::Notice(format!(
                        "Claude Code was not allowed to use {}. Change the permission level to allow it.",
                        denied.join(", ")
                    )));
                }
            }
            _ => {}
        }
    }

    fn codex(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        match value.get("type").and_then(Value::as_str).unwrap_or("") {
            "thread.started" => {
                self.session = value.get("thread_id").and_then(Value::as_str).map(str::to_string);
            }
            kind @ ("item.started" | "item.completed") => {
                let item = &value["item"];
                let done = kind == "item.completed";
                let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or("");
                match text("type") {
                    "agent_message" if done => {
                        self.text(out, text("text"));
                        self.text(out, "\n\n");
                    }
                    "reasoning" if done => {
                        if !text("text").is_empty() {
                            out.push(AgentEvent::Reasoning(format!("{}\n\n", text("text"))));
                        }
                    }
                    "command_execution" => {
                        if done {
                            out.push(AgentEvent::ToolFinished {
                                name: "run_command".into(),
                                ok: item.get("exit_code").and_then(Value::as_i64) == Some(0),
                                output: text("aggregated_output").to_string(),
                            });
                        } else {
                            out.push(AgentEvent::ToolStarted {
                                name: "run_command".into(),
                                summary: format!("Run {}", unwrap_shell(text("command"))),
                            });
                        }
                    }
                    "file_change" if done => {
                        let changes: Vec<String> = item
                            .get("changes")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .map(|c| {
                                format!(
                                    "{} {}",
                                    c.get("kind").and_then(Value::as_str).unwrap_or("update"),
                                    c.get("path").and_then(Value::as_str).unwrap_or("")
                                )
                            })
                            .collect();
                        out.push(AgentEvent::ToolStarted { name: "apply_patch".into(), summary: format!("Edit {} file(s)", changes.len().max(1)) });
                        out.push(AgentEvent::ToolFinished {
                            name: "apply_patch".into(),
                            ok: text("status") != "failed",
                            output: changes.join("\n"),
                        });
                    }
                    "mcp_tool_call" | "web_search" => {
                        let name = if text("type") == "web_search" { "web_search".to_string() } else { format!("{}.{}", text("server"), text("tool")) };
                        if done {
                            out.push(AgentEvent::ToolFinished { name, ok: text("status") != "failed", output: String::new() });
                        } else {
                            out.push(AgentEvent::ToolStarted { summary: format!("{name} {}", text("query")).trim().to_string(), name });
                        }
                    }
                    // Codex reports its own configuration warnings this way.
                    "error" if done => out.push(AgentEvent::Notice(text("message").to_string())),
                    _ => {}
                }
            }
            "turn.completed" => {
                let usage = &value["usage"];
                let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
                let reasoning = n("reasoning_output_tokens");
                self.usage.add(&TokenUsage {
                    input_tokens: n("input_tokens"),
                    output_tokens: n("output_tokens").saturating_sub(reasoning),
                    reasoning_tokens: reasoning,
                    cached_tokens: n("cached_input_tokens"),
                });
                out.push(AgentEvent::Usage(self.usage));
            }
            "turn.failed" => {
                let message = value.pointer("/error/message").and_then(Value::as_str).unwrap_or("Codex could not finish this turn.");
                self.failure = Some(message.to_string());
            }
            "error" => {
                let message = value.get("message").and_then(Value::as_str).unwrap_or("Codex reported an error.");
                // Codex announces retries as errors; only the last one stands.
                self.failure = Some(message.to_string());
            }
            _ => {}
        }
    }

    fn opencode(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        if let Some(session) = value.get("sessionID").and_then(Value::as_str) {
            self.session = Some(session.to_string());
        }
        let part = &value["part"];
        match value.get("type").and_then(Value::as_str).unwrap_or("") {
            "text" => {
                self.text(out, part.get("text").and_then(Value::as_str).unwrap_or(""));
                self.text(out, "\n\n");
            }
            "reasoning" => {
                if let Some(text) = part.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                    out.push(AgentEvent::Reasoning(format!("{text}\n\n")));
                }
            }
            "tool_use" => {
                let name = part.get("tool").and_then(Value::as_str).unwrap_or("tool").to_string();
                let state = &part["state"];
                let summary = summarise_input(&name, state.get("input").unwrap_or(&Value::Null));
                let status = state.get("status").and_then(Value::as_str).unwrap_or("");
                out.push(AgentEvent::ToolStarted { name: name.clone(), summary });
                if status == "completed" || status == "error" {
                    let output = state
                        .get("output")
                        .or_else(|| state.get("error"))
                        .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                        .unwrap_or_default();
                    out.push(AgentEvent::ToolFinished { name, ok: status == "completed", output });
                }
            }
            "step_finish" => {
                let tokens = &part["tokens"];
                let n = |pointer: &str| tokens.pointer(pointer).and_then(Value::as_u64).unwrap_or(0);
                let cached = n("/cache/read");
                self.usage.add(&TokenUsage {
                    input_tokens: n("/input") + cached + n("/cache/write"),
                    output_tokens: n("/output"),
                    reasoning_tokens: n("/reasoning"),
                    cached_tokens: cached,
                });
                if let Some(cost) = part.get("cost").and_then(Value::as_f64) {
                    self.cost = Some(self.cost.unwrap_or(0.0) + cost);
                }
                out.push(AgentEvent::Usage(self.usage));
            }
            "error" => {
                let error = &value["error"];
                let message = error
                    .pointer("/data/message")
                    .or_else(|| error.get("message"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| error.to_string());
                self.failure = Some(message);
            }
            _ => {}
        }
    }

    /// Grok Build's `streaming-json`: one event a line, switched on `type`.
    /// `text` and `thought` carry chunks in `data`; tools arrive as ACP
    /// `tool_call` / `tool_call_update`; `end` comes last with the session,
    /// the stop reason, and the run's usage and cost.
    fn grok(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        let s = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or("");
        match s("type") {
            "text" => {
                let chunk = s("data");
                if !chunk.is_empty() {
                    self.open_text = true;
                    self.text(out, chunk);
                }
            }
            "thought" => {
                if !s("data").is_empty() {
                    out.push(AgentEvent::Reasoning(s("data").to_string()));
                }
            }
            "tool_call" => {
                if std::mem::take(&mut self.open_text) {
                    self.text(out, "\n\n");
                }
                let name = [s("toolName"), s("kind")].into_iter().find(|n| !n.is_empty()).unwrap_or("tool").to_string();
                // The input says what the call touches ("read_file src/main.rs");
                // the title ("Read") is the fallback.
                let summary = match summarise_input(&name, value.get("rawInput").unwrap_or(&Value::Null)) {
                    plain if plain == name && !s("title").is_empty() => s("title").chars().take(160).collect(),
                    summary => summary,
                };
                self.tools.insert(s("toolCallId").to_string(), name.clone());
                out.push(AgentEvent::ToolStarted { name, summary });
                self.grok_tool_done(value, out);
            }
            "tool_call_update" => self.grok_tool_done(value, out),
            "end" => {
                if !s("sessionId").is_empty() {
                    self.session = Some(s("sessionId").to_string());
                }
                if let Some(usage) = value.get("usage") {
                    let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
                    let cached = n("cache_read_input_tokens");
                    let reasoning = n("reasoning_tokens");
                    self.usage = TokenUsage {
                        input_tokens: n("input_tokens") + cached + n("cache_creation_input_tokens"),
                        output_tokens: n("output_tokens").saturating_sub(reasoning),
                        reasoning_tokens: reasoning,
                        cached_tokens: cached,
                    };
                    out.push(AgentEvent::Usage(self.usage));
                }
                // The stream reports 0 when the cost is unknown ("spend is
                // never overreported"), so only a positive cost is one.
                if let Some(cost) = value.get("total_cost_usd").and_then(Value::as_f64).filter(|c| *c > 0.0) {
                    self.cost = Some(cost);
                }
                let notice = match s("stopReason") {
                    "max_tokens" => Some("Grok Build stopped at the model's output limit."),
                    "max_turn_requests" => Some("Grok Build stopped at its limit of turns for one prompt."),
                    "refusal" => Some("Grok declined to answer this."),
                    _ => None,
                };
                if let Some(notice) = notice {
                    out.push(AgentEvent::Notice(notice.to_string()));
                }
            }
            "max_turns_reached" => out.push(AgentEvent::Notice("Grok Build stopped at its limit of turns for one prompt.".to_string())),
            "error" => {
                let message = match s("message") {
                    "" => "Grok Build reported an error.",
                    message => message,
                };
                self.failure = Some(message.to_string());
            }
            _ => {}
        }
    }

    /// Close a Grok Build tool call once its status says it is done.
    fn grok_tool_done(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        let status = value.get("status").and_then(Value::as_str).unwrap_or("");
        if status != "completed" && status != "failed" {
            return;
        }
        let id = value.get("toolCallId").and_then(Value::as_str).unwrap_or("");
        let name = self.tools.remove(id).unwrap_or_else(|| "tool".to_string());
        let output = match value.get("rawOutput") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Null) | None => acp_content_text(value.get("content")),
            Some(other) => other
                .get("output")
                .or_else(|| other.get("stdout"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| acp_content_text(value.get("content"))),
        };
        out.push(AgentEvent::ToolFinished { name, ok: status == "completed", output });
    }

    /// Copilot CLI's `--output-format json`: the Copilot SDK's session
    /// events, each `{type, data, id, timestamp, …}`, then a final `result`
    /// line with the session id and exit code.
    fn copilot(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        let data = &value["data"];
        let s = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or("");
        match value.get("type").and_then(Value::as_str).unwrap_or("") {
            "session.start" | "session.resume" => {
                if !s("sessionId").is_empty() {
                    self.session = Some(s("sessionId").to_string());
                }
            }
            "assistant.message_delta" => {
                self.streamed_ids.insert(s("messageId").to_string());
                self.text(out, s("deltaContent"));
            }
            "assistant.message" => {
                let content = s("content");
                if !self.streamed_ids.contains(s("messageId")) {
                    self.text(out, content);
                }
                if !content.is_empty() {
                    self.text(out, "\n\n");
                }
            }
            "assistant.reasoning_delta" => {
                self.streamed_ids.insert(s("reasoningId").to_string());
                if !s("deltaContent").is_empty() {
                    out.push(AgentEvent::Reasoning(s("deltaContent").to_string()));
                }
            }
            "assistant.reasoning" => {
                if !self.streamed_ids.contains(s("reasoningId")) && !s("content").is_empty() {
                    out.push(AgentEvent::Reasoning(format!("{}\n\n", s("content"))));
                }
            }
            "tool.execution_start" => {
                let name = match s("toolName") {
                    "" => "tool".to_string(),
                    name => name.to_string(),
                };
                let summary = summarise_input(&name, data.get("arguments").unwrap_or(&Value::Null));
                self.tools.insert(s("toolCallId").to_string(), name.clone());
                out.push(AgentEvent::ToolStarted { name, summary });
            }
            "tool.execution_complete" => {
                let name = self.tools.remove(s("toolCallId")).unwrap_or_else(|| "tool".to_string());
                let ok = data.get("success").and_then(Value::as_bool).unwrap_or(false);
                let output = data
                    .pointer("/result/content")
                    .or_else(|| data.pointer("/error/message"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                out.push(AgentEvent::ToolFinished { name, ok, output });
            }
            "assistant.usage" => {
                let n = |key: &str| data.get(key).and_then(Value::as_u64).unwrap_or(0);
                let (input, cached) = (n("inputTokens"), n("cacheReadTokens"));
                self.usage.add(&TokenUsage {
                    // Counted with the cache by OpenAI's models and apart from
                    // it by Anthropic's; a cache larger than the input means
                    // the latter.
                    input_tokens: if cached > input { input + cached + n("cacheWriteTokens") } else { input },
                    output_tokens: n("outputTokens"),
                    reasoning_tokens: n("reasoningTokens"),
                    cached_tokens: cached,
                });
                out.push(AgentEvent::Usage(self.usage));
            }
            "session.error" => {
                let message = match s("message") {
                    "" => "Copilot reported an error.",
                    message => message,
                };
                self.failure = Some(message.to_string());
            }
            "result" => {
                if let Some(session) = value.get("sessionId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    self.session = Some(session.to_string());
                }
                let code = value.get("exitCode").and_then(Value::as_i64).unwrap_or(0);
                if code != 0 && self.failure.is_none() {
                    self.failure = Some(format!("Copilot stopped with exit code {code}."));
                }
            }
            _ => {}
        }
    }

    /// Cursor's `stream-json` with `--stream-partial-output`. Text arrives as
    /// `assistant` deltas (a `timestamp_ms` and no `model_call_id`); the
    /// flushes before a tool call and at the end repeat it and are skipped,
    /// unless no deltas came, as with an older Cursor.
    fn cursor(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        if let Some(session) = value.get("session_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.session = Some(session.to_string());
        }
        match value.get("type").and_then(Value::as_str).unwrap_or("") {
            "assistant" => {
                let text = content_text(value.pointer("/message/content"));
                let delta = value.get("timestamp_ms").is_some() && value.get("model_call_id").is_none();
                if delta {
                    self.streamed = true;
                    self.text(out, &text);
                } else {
                    let streamed = std::mem::take(&mut self.streamed);
                    if !streamed {
                        self.text(out, &text);
                    }
                    if streamed || !text.is_empty() {
                        self.text(out, "\n\n");
                    }
                }
            }
            "tool_call" => {
                let id = value.get("call_id").and_then(Value::as_str).unwrap_or("").to_string();
                let (name, args, result) = cursor_tool(&value["tool_call"]);
                match value.get("subtype").and_then(Value::as_str) {
                    Some("started") => {
                        self.tools.insert(id, name.clone());
                        out.push(AgentEvent::ToolStarted { summary: summarise_input(&name, &args), name });
                    }
                    Some("completed") => {
                        let name = self.tools.remove(&id).unwrap_or(name);
                        let (ok, output) = cursor_result(&result);
                        out.push(AgentEvent::ToolFinished { name, ok, output });
                    }
                    _ => {}
                }
            }
            "result" => {
                if value.get("is_error").and_then(Value::as_bool) == Some(true) && self.failure.is_none() {
                    let message = match value.get("result").and_then(Value::as_str) {
                        Some(text) if !text.is_empty() => text,
                        _ => "Cursor reported an error.",
                    };
                    self.failure = Some(message.to_string());
                }
            }
            "error" => {
                let message = value
                    .get("message")
                    .or_else(|| value.pointer("/error/message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Cursor reported an error.");
                self.failure = Some(message.to_string());
            }
            _ => {}
        }
    }
}

/// One Cursor tool call: `{"readToolCall": {"args": …, "result": …}}` for a
/// built-in tool, `{"function": {"name", "arguments"}}` for any other.
fn cursor_tool(call: &Value) -> (String, Value, Value) {
    let result = |inner: &Value| inner.get("result").cloned().unwrap_or(Value::Null);
    if let Some(function) = call.get("function") {
        let name = function.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
        let args = match function.get("arguments") {
            Some(Value::String(text)) => serde_json::from_str(text).unwrap_or(Value::Null),
            Some(other) => other.clone(),
            None => Value::Null,
        };
        return (name, args, result(call));
    }
    match call.as_object().and_then(|o| o.iter().next()) {
        Some((key, inner)) => {
            let name = key.strip_suffix("ToolCall").unwrap_or(key).to_string();
            (name, inner.get("args").cloned().unwrap_or(Value::Null), result(inner))
        }
        None => ("tool".to_string(), Value::Null, Value::Null),
    }
}

/// Whether a Cursor tool succeeded, and what it gave back.
fn cursor_result(result: &Value) -> (bool, String) {
    if let Some(success) = result.get("success") {
        let text = ["content", "stdout", "output", "text"]
            .iter()
            .find_map(|k| success.get(*k).and_then(Value::as_str))
            .map(str::to_string);
        let output = match (text, success.get("path").and_then(Value::as_str)) {
            (Some(text), _) => text,
            (None, Some(path)) => match success.get("linesCreated").and_then(Value::as_u64) {
                Some(lines) => format!("{path} ({lines} lines)"),
                None => path.to_string(),
            },
            (None, None) => String::new(),
        };
        return (true, output);
    }
    for key in ["error", "failure", "rejected"] {
        if let Some(error) = result.get(key) {
            let message = error
                .as_str()
                .or_else(|| error.get("message").and_then(Value::as_str))
                .or_else(|| error.get("error").and_then(Value::as_str))
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string());
            return (false, message);
        }
    }
    (true, String::new())
}

/// The text in ACP tool content: `[{"type":"content","content":{"type":"text","text":…}}]`.
fn acp_content_text(content: Option<&Value>) -> String {
    content
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|block| block.pointer("/content/text").or_else(|| block.get("text")).and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `/bin/zsh -lc 'cat note.txt'` → `cat note.txt`.
fn unwrap_shell(command: &str) -> String {
    for prefix in ["/bin/zsh -lc ", "/bin/bash -lc ", "bash -lc ", "zsh -lc ", "/bin/sh -c "] {
        if let Some(rest) = command.strip_prefix(prefix) {
            let rest = rest.trim();
            let unquoted = rest
                .strip_prefix('\'')
                .and_then(|r| r.strip_suffix('\''))
                .or_else(|| rest.strip_prefix('"').and_then(|r| r.strip_suffix('"')))
                .unwrap_or(rest);
            return unquoted.to_string();
        }
    }
    command.to_string()
}

fn summarise_input(name: &str, input: &Value) -> String {
    for key in ["command", "file_path", "filePath", "path", "pattern", "query", "url", "description", "prompt"] {
        if let Some(text) = input.get(key).and_then(Value::as_str) {
            let first = text.lines().next().unwrap_or("");
            let short: String = first.chars().take(120).collect();
            return format!("{name} {short}");
        }
    }
    name.to_string()
}

fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn hint_for(agent: CliAgent, message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    let auth = [
        "authenticate", "authentication", "not logged in", "login", "log in", "sign in", "unauthorized", "401", "oauth", "credentials",
    ];
    if auth.iter().any(|needle| lower.contains(needle)) {
        format!("Sign in with `{}` in Terminal, or from Settings → Local agents.", login_command(agent))
    } else if lower.contains("limit") || lower.contains("quota") || lower.contains("premium request") {
        format!("Your {} has reached a limit. Wait for it to reset, or switch models.", agent.account().to_lowercase())
    } else {
        String::new()
    }
}

/// Run one turn. Returns the cost the tool reported, when it reports one.
pub async fn run(
    agent: CliAgent,
    tx: &Sender<AgentEvent>,
    cancel: Arc<AtomicBool>,
    options: &AgentOptions,
    total: &mut TokenUsage,
) -> Option<f64> {
    let send = |event: AgentEvent| {
        let _ = tx.send(event);
    };
    let fail = |title: String, detail: Option<String>, hint: String| {
        let _ = tx.send(AgentEvent::Failed { title, detail, hint: Some(hint).filter(|h| !h.is_empty()) });
    };

    let located = tokio::task::spawn_blocking(move || locate(agent)).await.ok().flatten();
    let Some(path) = located else {
        fail(
            format!("{} is not installed", agent.name()),
            None,
            "Install it from Settings → Local agents, then try again.".to_string(),
        );
        return None;
    };

    let mut command = command_for(&path, agent, options);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            fail(format!("Could not start {}", agent.name()), Some(error.to_string()), String::new());
            return None;
        }
    };

    let stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let errors = tokio::spawn(async move {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text).await;
        text
    });

    let mut parser = Parser::new(agent);
    let mut announced: Option<String> = None;
    let mut lines = BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => {
                    for event in parser.feed(&line) {
                        send(event);
                    }
                    if parser.session != announced {
                        if let Some(session) = &parser.session {
                            send(AgentEvent::Session(session.clone()));
                        }
                        announced = parser.session.clone();
                    }
                    *total = parser.usage;
                }
                Ok(None) | Err(_) => break,
            },
            _ = tokio::time::sleep(Duration::from_millis(120)) => {
                if cancel.load(Ordering::SeqCst) {
                    let _ = child.kill().await;
                    send(AgentEvent::Cancelled);
                    return parser.cost;
                }
            }
        }
    }

    let status = child.wait().await.ok();
    let stderr_text = strip_ansi(&errors.await.unwrap_or_default());
    *total = parser.usage;
    if cancel.load(Ordering::SeqCst) {
        send(AgentEvent::Cancelled);
        return parser.cost;
    }

    let exited_ok = status.map(|s| s.success()).unwrap_or(false);
    // A reported failure wins unless the tool went on to answer anyway (Codex
    // reports retries it recovered from).
    let failure = parser.failure.clone().filter(|_| !(exited_ok && parser.said_something()));
    if let Some(message) = failure {
        let hint = hint_for(agent, &message);
        fail(format!("{} could not answer", agent.name()), Some(message), hint);
    } else if !exited_ok {
        let detail: String = stderr_text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        let hint = hint_for(agent, &detail);
        fail(format!("{} stopped unexpectedly", agent.name()), Some(detail).filter(|d| !d.is_empty()), hint);
    } else {
        if !parser.said_something() {
            send(AgentEvent::Notice(format!("{} finished without a reply.", agent.name())));
        }
        send(AgentEvent::Finished);
    }
    parser.cost
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(agent: CliAgent, text: &str) -> (Parser, Vec<AgentEvent>) {
        let mut parser = Parser::new(agent);
        let mut events = Vec::new();
        for line in text.lines() {
            events.extend(parser.feed(line));
        }
        (parser, events)
    }

    fn text_of(events: &[AgentEvent]) -> String {
        events.iter().filter_map(|e| if let AgentEvent::Text(t) = e { Some(t.as_str()) } else { None }).collect()
    }

    fn options(mode: AgentMode, permission: PermissionLevel) -> AgentOptions {
        AgentOptions {
            root: PathBuf::from("/tmp/project"),
            provider: provider_config(CliAgent::Codex, &Status::default()),
            http: reqwest::Client::new(),
            system: String::new(),
            model: DEFAULT_MODEL.into(),
            messages: vec![super::super::types::ChatMessage::user("fix the bug")],
            reasoning: Reasoning::High,
            temperature: None,
            max_tokens: 1_024,
            mode,
            permission,
            allowed_tools: Vec::new(),
            index: None,
            diagnostics: String::new(),
            mcp: Vec::new(),
            resume: None,
        }
    }

    #[test]
    fn agents_start_in_the_project_with_a_matching_pwd() {
        let opts = options(AgentMode::Agent, PermissionLevel::AskForDestructive);
        for agent in CliAgent::ALL {
            let command = command_for(std::path::Path::new("/usr/bin/true"), agent, &opts);
            let std = command.as_std();
            assert_eq!(std.get_current_dir(), Some(std::path::Path::new("/tmp/project")));
            let envs: Vec<_> = std.get_envs().collect();
            assert!(envs.iter().any(|(k, v)| *k == "PWD" && *v == Some(std::ffi::OsStr::new("/tmp/project"))), "{agent:?} keeps a stale PWD");
            assert!(envs.iter().any(|(k, v)| *k == "OLDPWD" && v.is_none()));
        }
    }

    // These three fixtures are real output, recorded from the installed tools.

    #[test]
    fn reads_a_real_codex_turn() {
        let (parser, events) = feed_all(CliAgent::Codex, include_str!("../../tests/fixtures/codex.jsonl"));
        assert_eq!(parser.session.as_deref(), Some("01a1e21a-f635-7e31-b5ae-4fbd26e565cb"));
        assert_eq!(text_of(&events).trim(), "It says “hello palm.”");
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { summary, .. } if summary == "Run cat note.txt")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { ok: true, output, .. } if output == "hello palm\n")));
        // Codex's own configuration warning is a notice, not a failure.
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Notice(n) if n.contains("service tier"))));
        assert!(parser.failure.is_none());
        assert_eq!(parser.usage.input_tokens, 46_141);
        assert_eq!(parser.usage.cached_tokens, 22_912);
        assert_eq!(parser.usage.output_tokens, 45);
    }

    #[test]
    fn reads_a_real_opencode_turn() {
        let (parser, events) = feed_all(CliAgent::OpenCode, include_str!("../../tests/fixtures/opencode.jsonl"));
        assert!(parser.session.as_deref().unwrap().starts_with("ses_"));
        assert!(text_of(&events).contains("hello palm"));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { name, summary } if name == "read" && summary == "read note.txt")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { ok: true, output, .. } if output.contains("hello palm"))));
        assert!(parser.usage.input_tokens > 2_894);
        assert!(parser.usage.output_tokens >= 17);
        assert_eq!(parser.cost, Some(0.0));
        assert!(parser.failure.is_none());
    }

    #[test]
    fn a_signed_out_claude_code_is_a_failure_not_a_reply() {
        let (parser, events) = feed_all(CliAgent::ClaudeCode, include_str!("../../tests/fixtures/claude_signed_out.jsonl"));
        assert!(text_of(&events).is_empty(), "the error must not be shown as the model's answer");
        let failure = parser.failure.expect("failure");
        assert!(failure.contains("Failed to authenticate"));
        assert!(hint_for(CliAgent::ClaudeCode, &failure).contains("claude auth login"));
        assert!(parser.session.is_some());
    }

    #[test]
    fn reads_claude_code_streaming_tools_and_result() {
        let lines = [
            r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-opus-5-5"}"#,
            r#"{"type":"stream_event","session_id":"s1","event":{"type":"message_start","message":{}}}"#,
            r#"{"type":"stream_event","session_id":"s1","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Check the file."}}}"#,
            r#"{"type":"stream_event","session_id":"s1","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Reading "}}}"#,
            r#"{"type":"stream_event","session_id":"s1","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"it now."}}}"#,
            r#"{"type":"assistant","session_id":"s1","message":{"content":[{"type":"text","text":"Reading it now."},{"type":"tool_use","id":"toolu_1","name":"Read","input":{"file_path":"/tmp/a.rs"}}]}}"#,
            r#"{"type":"user","session_id":"s1","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":[{"type":"text","text":"fn main() {}"}]}]}}"#,
            r#"{"type":"assistant","session_id":"s1","message":{"content":[{"type":"text","text":"Done."}]}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"session_id":"s1","result":"Done.","total_cost_usd":0.0123,"usage":{"input_tokens":10,"cache_read_input_tokens":90,"cache_creation_input_tokens":5,"output_tokens":40},"permission_denials":[{"tool_name":"Bash"}]}"#,
        ];
        let (parser, events) = feed_all(CliAgent::ClaudeCode, &lines.join("\n"));
        // Streamed text is not repeated by its full copy; unstreamed text shows.
        assert_eq!(text_of(&events).replace("\n\n", "|"), "Reading it now.|Done.|");
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Reasoning(r) if r == "Check the file.")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { name, summary } if name == "Read" && summary == "Read /tmp/a.rs")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { name, ok: true, output } if name == "Read" && output == "fn main() {}")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Notice(n) if n.contains("Bash"))));
        assert_eq!(parser.cost, Some(0.0123));
        assert_eq!((parser.usage.input_tokens, parser.usage.cached_tokens, parser.usage.output_tokens), (105, 90, 40));
        assert_eq!(parser.session.as_deref(), Some("s1"));
        assert!(parser.failure.is_none());
    }

    #[test]
    fn codex_failures_are_reported() {
        let (parser, _) = feed_all(
            CliAgent::Codex,
            "{\"type\":\"thread.started\",\"thread_id\":\"t\"}\n{\"type\":\"turn.failed\",\"error\":{\"message\":\"You've hit your usage limit.\"}}",
        );
        let failure = parser.failure.unwrap();
        assert!(hint_for(CliAgent::Codex, &failure).contains("limit"));
    }

    #[test]
    fn permissions_map_to_each_tools_own_flags() {
        let has = |args: &[String], pair: &[&str]| args.windows(pair.len()).any(|w| w.iter().map(String::as_str).eq(pair.iter().copied()));

        let ask = options(AgentMode::Ask, PermissionLevel::Unrestricted);
        assert!(has(&arguments(CliAgent::Codex, &ask), &["-s", "read-only"]));
        assert!(has(&arguments(CliAgent::ClaudeCode, &ask), &["--permission-mode", "plan"]));
        assert!(has(&arguments(CliAgent::OpenCode, &ask), &["--agent", "plan"]));
        assert!(!arguments(CliAgent::OpenCode, &ask).contains(&"--auto".to_string()));

        let careful = options(AgentMode::Agent, PermissionLevel::AskForDestructive);
        assert!(has(&arguments(CliAgent::Codex, &careful), &["-s", "workspace-write"]));
        assert!(has(&arguments(CliAgent::ClaudeCode, &careful), &["--permission-mode", "acceptEdits"]));

        let open = options(AgentMode::Agent, PermissionLevel::Unrestricted);
        assert!(has(&arguments(CliAgent::Codex, &open), &["-s", "danger-full-access"]));
        assert!(has(&arguments(CliAgent::ClaudeCode, &open), &["--permission-mode", "bypassPermissions"]));

        let strict = options(AgentMode::Agent, PermissionLevel::AskEveryTime);
        assert!(has(&arguments(CliAgent::ClaudeCode, &strict), &["--permission-mode", "default"]));
        assert!(!arguments(CliAgent::OpenCode, &strict).contains(&"--auto".to_string()));
    }

    #[test]
    fn opencode_variants_follow_the_reasoning_level() {
        let text = r#"{"location":{"directory":"/x"},"data":[
            {"id":"deepseek-v4.1-flash-free","providerID":"opencode","name":"DeepSeek V4.1 Flash Free",
             "capabilities":{"input":["text","image"]},"limit":{"context":1048576,"output":65536},
             "variants":[{"id":"low"},{"id":"high"},{"id":"max"}]},
            {"id":"hy4-flash-free","providerID":"opencode","name":"Hy4 flash Free","variants":[{"id":"none"},{"id":"high"}]},
            {"id":"big-pickle","providerID":"opencode","name":"Big Pickle","variants":[]}]}"#;
        let details = parse_model_details(text);
        let deepseek = &details["opencode/deepseek-v4.1-flash-free"];
        assert_eq!(deepseek.variants, vec!["low", "high", "max"]);
        assert_eq!((deepseek.context, deepseek.output, deepseek.vision), (1_048_576, 65_536, true));
        assert_eq!(opencode_variant(Reasoning::Medium, &deepseek.variants).as_deref(), Some("low"));
        assert_eq!(opencode_variant(Reasoning::High, &deepseek.variants).as_deref(), Some("high"));
        assert_eq!(opencode_variant(Reasoning::Low, &deepseek.variants).as_deref(), Some("low"));
        assert_eq!(opencode_variant(Reasoning::Maximum, &deepseek.variants).as_deref(), Some("max"));
        assert_eq!(opencode_variant(Reasoning::Off, &deepseek.variants), None);
        let hy = &details["opencode/hy4-flash-free"].variants;
        assert_eq!(opencode_variant(Reasoning::Off, hy).as_deref(), Some("none"));
        assert_eq!(opencode_variant(Reasoning::Low, hy).as_deref(), Some("high"));
        assert_eq!(opencode_variant(Reasoning::High, &details["opencode/big-pickle"].variants), None);

        let status = Status {
            path: Some(PathBuf::from("/bin/opencode")),
            models: vec!["opencode/deepseek-v4.1-flash-free".into(), "opencode/big-pickle".into()],
            details,
            ..Status::default()
        };
        let models = models_for(CliAgent::OpenCode, &status);
        let ds = models.iter().find(|m| m.id == "opencode/deepseek-v4.1-flash-free").unwrap();
        assert!(ds.supports_reasoning);
        assert_eq!(ds.name, "DeepSeek V4.1 Flash (free)");
        assert!(!models.iter().find(|m| m.id == "opencode/big-pickle").unwrap().supports_reasoning);

        let mut opts = options(AgentMode::Agent, PermissionLevel::AskEveryTime);
        opts.reasoning = Reasoning::High;
        opts.provider = provider_config(CliAgent::OpenCode, &status);
        opts.provider.models = models;
        opts.model = "opencode/deepseek-v4.1-flash-free".into();
        let args = arguments(CliAgent::OpenCode, &opts);
        assert!(args.windows(2).any(|w| w[0] == "-m" && w[1] == "opencode/deepseek-v4.1-flash-free#high"), "{args:?}");
    }

    #[test]
    fn arguments_carry_model_effort_resume_and_prompt() {
        let mut o = options(AgentMode::Agent, PermissionLevel::AskForDestructive);
        let codex = arguments(CliAgent::Codex, &o);
        assert_eq!(codex.last().map(String::as_str), Some("fix the bug"));
        assert!(!codex.contains(&"-m".to_string()), "the default model passes no flag");
        assert!(codex.contains(&"model_reasoning_effort=\"high\"".to_string()));
        assert!(codex.windows(2).any(|w| w[0] == "-C" && w[1] == "/tmp/project"));

        o.model = "gpt-6-luna".into();
        o.resume = Some("thread-1".into());
        let codex = arguments(CliAgent::Codex, &o);
        assert!(codex.windows(2).any(|w| w[0] == "-m" && w[1] == "gpt-6-luna"));
        let at = codex.iter().position(|a| a == "resume").unwrap();
        assert_eq!(&codex[at..], ["resume", "thread-1", "fix the bug"]);

        o.model = "opencode/big-pickle".into();
        let opencode = arguments(CliAgent::OpenCode, &o);
        assert!(opencode.windows(2).any(|w| w[0] == "-m" && w[1] == "opencode/big-pickle"));
        assert!(opencode.windows(2).any(|w| w[0] == "-s" && w[1] == "thread-1"));

        o.model = "claude-opus-5-5".into();
        let claude = arguments(CliAgent::ClaudeCode, &o);
        assert_eq!(&claude[..2], ["-p", "fix the bug"]);
        assert!(claude.windows(2).any(|w| w[0] == "--resume" && w[1] == "thread-1"));
        assert!(claude.windows(2).any(|w| w[0] == "--effort" && w[1] == "high"));
        // A prompt is always one argument: nothing in it can become a flag or
        // reach a shell.
        o.messages = vec![super::super::types::ChatMessage::user("--dangerously-skip-permissions; rm -rf ~")];
        let claude = arguments(CliAgent::ClaudeCode, &o);
        assert_eq!(claude[0], "-p");
        assert_eq!(claude[1], "--dangerously-skip-permissions; rm -rf ~");
    }

    #[test]
    fn a_new_session_is_given_the_earlier_turns() {
        use super::super::types::ChatMessage;
        let mut o = options(AgentMode::Agent, PermissionLevel::AskForDestructive);
        o.messages = vec![ChatMessage::user("what is 2+2"), ChatMessage::assistant("4"), ChatMessage::user("and doubled?")];
        let prompt = prompt_for(&o);
        assert!(prompt.contains("User: what is 2+2") && prompt.contains("Assistant: 4") && prompt.ends_with("and doubled?"));
        o.resume = Some("s".into());
        assert_eq!(prompt_for(&o), "and doubled?");
    }

    #[test]
    fn reads_sign_in_status() {
        assert_eq!(parse_claude_status("{\"loggedIn\": false, \"authMethod\": \"none\"}"), (Some(false), None));
        assert_eq!(
            parse_claude_status("{\"loggedIn\": true, \"authMethod\": \"claude.ai\", \"subscriptionType\": \"max\"}"),
            (Some(true), Some("Max".to_string()))
        );
        assert_eq!(parse_claude_status("garbage"), (None, None));
        assert_eq!(parse_codex_status(true, "Logged in using ChatGPT\n"), (Some(true), Some("ChatGPT".to_string())));
        assert_eq!(parse_codex_status(false, "Not logged in\n"), (Some(false), None));
        assert_eq!(parse_version("codex-cli 0.160.0").as_deref(), Some("0.160.0"));
        assert_eq!(parse_version("2.1.314 (Claude Code)").as_deref(), Some("2.1.314"));
        assert_eq!(parse_version("v2.1.4").as_deref(), Some("2.1.4"));
        assert_eq!(strip_ansi("\u{1b}[1mOpenAI\u{1b}[0m stored"), "OpenAI stored");
        assert_eq!(unwrap_shell("/bin/zsh -lc 'cat note.txt'"), "cat note.txt");
    }

    #[test]
    fn opencode_lists_free_models_first() {
        let status = Status {
            models: vec!["openai/gpt-6-luna".into(), "opencode/beam-free".into(), "opencode/big-pickle".into()],
            ..Status::default()
        };
        let config = provider_config(CliAgent::OpenCode, &status);
        assert_eq!(config.default_model, "opencode/big-pickle");
        assert!(config.models[0].id.starts_with("opencode/"));
        assert_eq!(config.models[0].input_price, Some(0.0));
        assert_eq!(config.models.last().unwrap().id, "openai/gpt-6-luna");
        assert!(!config.needs_key());
    }

    #[test]
    fn the_free_account_holds_only_free_models() {
        assert!(is_free_model("opencode/big-pickle"));
        assert!(is_free_model("opencode/glm-5.3-flash-free"));
        assert!(!is_free_model("opencode/claude-fable-5-2"));
        assert!(!is_free_model("openrouter/some-model-free"));
        let status = Status {
            path: Some("/usr/bin/true".into()),
            models: vec![
                "openai/gpt-6-luna".into(),
                "opencode/claude-fable-5-2".into(),
                "opencode/deepseek-v4.1-flash-free".into(),
                "opencode/big-pickle".into(),
            ],
            ..Status::default()
        };
        let config = free_provider_config(&status);
        assert_eq!(config.id, FREE_ID);
        assert_eq!(config.agent, Some(CliAgent::OpenCode));
        let ids: Vec<&str> = config.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), 2, "{ids:?}");
        assert!(ids.contains(&"opencode/big-pickle") && ids.contains(&"opencode/deepseek-v4.1-flash-free"));
        assert_eq!(config.default_model, "opencode/big-pickle");
        assert!(config.models.iter().all(|m| m.input_price == Some(0.0)));
        assert!(!config.needs_key());
        assert!(install_command(CliAgent::OpenCode).unwrap().contains("opencode.ai/v2/install"));
    }

    // Recorded from the installed tools: Copilot CLI 1.0.113 answering a
    // question about note.txt (signed in through the GitHub CLI; paths and
    // opaque tokens removed), and Grok Build 1.0.88 run while signed out.

    #[test]
    fn reads_a_real_copilot_turn() {
        let (parser, events) = feed_all(CliAgent::Copilot, include_str!("../../tests/fixtures/copilot.jsonl"));
        assert_eq!(text_of(&events).trim(), "note.txt says: “hello palm.”");
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { name, summary } if name == "glob" && summary == "glob note.txt")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { name, summary } if name == "view" && summary == "view /tmp/palm-fixture/note.txt")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { name, ok: true, output } if name == "view" && output == "hello palm\n")));
        assert_eq!(events.iter().filter(|e| matches!(e, AgentEvent::ToolFinished { .. })).count(), 2);
        assert_eq!(parser.session.as_deref(), Some("20187257-6d19-442f-9f3a-e87c2f2f95ab"));
        assert!(parser.failure.is_none());
    }

    #[test]
    fn a_signed_out_grok_build_is_a_failure_not_a_reply() {
        let (parser, events) = feed_all(CliAgent::Grok, include_str!("../../tests/fixtures/grok_signed_out.jsonl"));
        assert!(text_of(&events).is_empty());
        let failure = parser.failure.expect("failure");
        assert!(failure.starts_with("Not signed in."));
        assert!(hint_for(CliAgent::Grok, &failure).contains("grok login"));
        // Cursor says so on stderr and exits 1; its wording, as recorded.
        let cursor = "Error: Authentication required. Please run 'agent login' first, or set CURSOR_API_KEY environment variable.";
        assert!(hint_for(CliAgent::Cursor, cursor).contains("cursor-agent login"));
    }

    // The next three streams follow each vendor's published schema: the
    // session events in the Copilot SDK's `session-events.d.ts`, Cursor's
    // output-format reference, and xAI's headless-mode guide.

    #[test]
    fn reads_a_copilot_session() {
        let lines = [
            r#"{"type":"session.start","id":"e1","timestamp":"2026-11-17T10:00:00Z","parentId":null,"data":{"sessionId":"c0ffee00-1111-2222-3333-444455556666","copilotVersion":"1.0.105","producer":"copilot-agent","startTime":"2026-11-17T10:00:00Z","version":1}}"#,
            r#"{"type":"assistant.reasoning_delta","id":"e2","timestamp":"t","parentId":"e1","ephemeral":true,"data":{"reasoningId":"r1","deltaContent":"Look at note.txt."}}"#,
            r#"{"type":"assistant.reasoning","id":"e3","timestamp":"t","parentId":"e2","data":{"reasoningId":"r1","content":"Look at note.txt."}}"#,
            r#"{"type":"assistant.message_delta","id":"e4","timestamp":"t","parentId":"e3","ephemeral":true,"data":{"messageId":"m1","deltaContent":"Reading "}}"#,
            r#"{"type":"assistant.message_delta","id":"e5","timestamp":"t","parentId":"e4","ephemeral":true,"data":{"messageId":"m1","deltaContent":"it."}}"#,
            r#"{"type":"assistant.message","id":"e6","timestamp":"t","parentId":"e5","data":{"messageId":"m1","content":"Reading it.","toolRequests":[{"toolCallId":"call_1","name":"view","arguments":{"path":"note.txt"}}]}}"#,
            r#"{"type":"tool.execution_start","id":"e7","timestamp":"t","parentId":"e6","data":{"toolCallId":"call_1","toolName":"view","arguments":{"path":"note.txt"}}}"#,
            r#"{"type":"tool.execution_complete","id":"e8","timestamp":"t","parentId":"e7","data":{"toolCallId":"call_1","success":true,"result":{"content":"hello palm"}}}"#,
            r#"{"type":"assistant.usage","id":"e9","timestamp":"t","parentId":"e8","ephemeral":true,"data":{"model":"gpt-6-luna","inputTokens":1200,"outputTokens":30,"reasoningTokens":12,"cacheReadTokens":800}}"#,
            r#"{"type":"assistant.message","id":"e10","timestamp":"t","parentId":"e9","data":{"messageId":"m2","content":"It says hello palm."}}"#,
            r#"{"type":"session.idle","id":"e11","timestamp":"t","parentId":"e10","ephemeral":true,"data":{}}"#,
            r#"{"type":"result","timestamp":"t","sessionId":"c0ffee00-1111-2222-3333-444455556666","exitCode":0,"usage":{"premiumRequests":1,"totalApiDurationMs":900,"sessionDurationMs":1500}}"#,
        ];
        let (parser, events) = feed_all(CliAgent::Copilot, &lines.join("\n"));
        assert_eq!(text_of(&events).replace("\n\n", "|"), "Reading it.|It says hello palm.|");
        let reasoning: Vec<_> = events.iter().filter(|e| matches!(e, AgentEvent::Reasoning(_))).collect();
        assert_eq!(reasoning.len(), 1, "streamed reasoning is not repeated");
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { name, summary } if name == "view" && summary == "view note.txt")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { name, ok: true, output } if name == "view" && output == "hello palm")));
        assert_eq!((parser.usage.input_tokens, parser.usage.cached_tokens, parser.usage.output_tokens, parser.usage.reasoning_tokens), (1200, 800, 30, 12));
        assert_eq!(parser.session.as_deref(), Some("c0ffee00-1111-2222-3333-444455556666"));
        assert!(parser.failure.is_none());
    }

    #[test]
    fn copilot_errors_are_failures() {
        let line = r#"{"type":"session.error","id":"e","timestamp":"t","parentId":null,"data":{"errorType":"authentication","message":"No authentication information found."}}"#;
        let (parser, events) = feed_all(CliAgent::Copilot, line);
        assert!(text_of(&events).is_empty());
        let failure = parser.failure.unwrap();
        assert!(hint_for(CliAgent::Copilot, &failure).contains("copilot login"));
        let (parser, _) = feed_all(CliAgent::Copilot, r#"{"type":"result","sessionId":"s","exitCode":1}"#);
        assert!(parser.failure.unwrap().contains("exit code 1"));
    }

    #[test]
    fn reads_a_cursor_stream() {
        let lines = [
            r#"{"type":"system","subtype":"init","apiKeySource":"login","cwd":"/tmp/project","session_id":"8f2b-chat","model":"Claude 4.5 Sonnet","permissionMode":"default"}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"what does note.txt say?"}]},"session_id":"8f2b-chat"}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Let me "}]},"session_id":"8f2b-chat","timestamp_ms":1}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"read it."}]},"session_id":"8f2b-chat","timestamp_ms":2}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Let me read it."}]},"session_id":"8f2b-chat","timestamp_ms":3,"model_call_id":"mc1"}"#,
            r#"{"type":"tool_call","subtype":"started","call_id":"tc1","tool_call":{"readToolCall":{"args":{"path":"note.txt"}}},"session_id":"8f2b-chat"}"#,
            r#"{"type":"tool_call","subtype":"completed","call_id":"tc1","tool_call":{"readToolCall":{"args":{"path":"note.txt"},"result":{"success":{"content":"hello palm","isEmpty":false,"exceededLimit":false,"totalLines":1,"totalChars":10}}}},"session_id":"8f2b-chat"}"#,
            r#"{"type":"tool_call","subtype":"started","call_id":"tc2","tool_call":{"writeToolCall":{"args":{"path":"out.txt","fileText":"x","toolCallId":"w"}}},"session_id":"8f2b-chat"}"#,
            r#"{"type":"tool_call","subtype":"completed","call_id":"tc2","tool_call":{"writeToolCall":{"args":{"path":"out.txt"},"result":{"success":{"path":"/tmp/project/out.txt","linesCreated":1,"fileSize":1}}}},"session_id":"8f2b-chat"}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"It says hello palm."}]},"session_id":"8f2b-chat","timestamp_ms":4}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"It says hello palm."}]},"session_id":"8f2b-chat"}"#,
            r#"{"type":"result","subtype":"success","duration_ms":1200,"duration_api_ms":1200,"is_error":false,"result":"Let me read it.It says hello palm.","session_id":"8f2b-chat","request_id":"r"}"#,
        ];
        let (parser, events) = feed_all(CliAgent::Cursor, &lines.join("\n"));
        assert_eq!(text_of(&events).replace("\n\n", "|"), "Let me read it.|It says hello palm.|");
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { name, summary } if name == "read" && summary == "read note.txt")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { name, ok: true, output } if name == "read" && output == "hello palm")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { name, ok: true, output } if name == "write" && output == "/tmp/project/out.txt (1 lines)")));
        assert_eq!(parser.session.as_deref(), Some("8f2b-chat"));
        assert!(parser.failure.is_none());

        // Without partial output each message arrives whole, once.
        let whole = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Done."}]},"session_id":"s"}"#;
        let (_, events) = feed_all(CliAgent::Cursor, whole);
        assert_eq!(text_of(&events), "Done.\n\n");
        let (_, events) = feed_all(CliAgent::Cursor, r#"{"type":"tool_call","subtype":"completed","call_id":"x","tool_call":{"function":{"name":"mcp_search","arguments":"{\"query\":\"q\"}"},"result":{"error":{"message":"denied"}}}}"#);
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { name, ok: false, output } if name == "mcp_search" && output == "denied")));
    }

    #[test]
    fn reads_a_grok_build_stream() {
        let lines = [
            r#"{"type":"thought","data":"The user wants the note."}"#,
            r#"{"type":"text","data":"Reading "}"#,
            r#"{"type":"text","data":"the note."}"#,
            r#"{"type":"tool_call","toolCallId":"t1","title":"Read note.txt","kind":"read","status":"pending","toolName":"read_file","rawInput":{"path":"note.txt"}}"#,
            r#"{"type":"tool_call_update","toolCallId":"t1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"hello palm"}}]}"#,
            r#"{"type":"usage","messageId":"m1","stopReason":"tool_use","usage":{"input_tokens":10,"output_tokens":5}}"#,
            r#"{"type":"text","data":"It says hello palm."}"#,
            r#"{"type":"end","stopReason":"end_turn","sessionId":"019a-grok","requestId":"r","num_turns":2,"usage":{"input_tokens":300,"cache_read_input_tokens":1700,"cache_creation_input_tokens":0,"output_tokens":60,"reasoning_tokens":20,"total_tokens":2060},"total_cost_usd":0.0041}"#,
        ];
        let (parser, events) = feed_all(CliAgent::Grok, &lines.join("\n"));
        assert_eq!(text_of(&events).replace("\n\n", "|"), "Reading the note.|It says hello palm.");
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Reasoning(r) if r == "The user wants the note.")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { name, summary } if name == "read_file" && summary == "read_file note.txt")));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolFinished { name, ok: true, output } if name == "read_file" && output == "hello palm")));
        assert_eq!(parser.session.as_deref(), Some("019a-grok"));
        assert_eq!((parser.usage.input_tokens, parser.usage.cached_tokens, parser.usage.output_tokens, parser.usage.reasoning_tokens), (2000, 1700, 40, 20));
        assert_eq!(parser.cost, Some(0.0041));
        assert!(parser.failure.is_none());

        let (parser, events) = feed_all(CliAgent::Grok, r#"{"type":"error","message":"Not authenticated. Run `grok login` first, or set XAI_API_KEY."}"#);
        assert!(text_of(&events).is_empty());
        assert!(hint_for(CliAgent::Grok, &parser.failure.unwrap()).contains("grok login"));

        // A call whose input names nothing falls back to Grok's title.
        let (_, events) = feed_all(CliAgent::Grok, r#"{"type":"tool_call","toolCallId":"t","title":"Plan","kind":"think","status":"in_progress","toolName":"todo_write","rawInput":{}}"#);
        assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolStarted { summary, .. } if summary == "Plan")));
        let (parser, _) = feed_all(CliAgent::Grok, r#"{"type":"end","stopReason":"end_turn","sessionId":"s","total_cost_usd":0}"#);
        assert_eq!(parser.cost, None, "0 means the cost is unknown");
    }

    #[test]
    fn new_agents_map_permissions_model_effort_and_resume() {
        let has = |args: &[String], pair: &[&str]| args.windows(pair.len()).any(|w| w.iter().map(String::as_str).eq(pair.iter().copied()));
        let with_provider = |agent: CliAgent, mode, permission| {
            let mut o = options(mode, permission);
            o.provider = provider_config(agent, &Status::default());
            o
        };

        // Copilot: one `--prompt=` value, JSON events, and its own tool rules.
        let ask = with_provider(CliAgent::Copilot, AgentMode::Ask, PermissionLevel::Unrestricted);
        let args = arguments(CliAgent::Copilot, &ask);
        assert_eq!(args[0], "--prompt=fix the bug");
        assert!(args.contains(&"--output-format=json".to_string()) && args.contains(&"--no-ask-user".to_string()));
        assert!(args.contains(&"--deny-tool=write".to_string()) && args.contains(&"--deny-tool=shell".to_string()));
        assert!(!args.contains(&"--allow-all".to_string()));
        let open = with_provider(CliAgent::Copilot, AgentMode::Agent, PermissionLevel::Unrestricted);
        assert!(arguments(CliAgent::Copilot, &open).contains(&"--allow-all".to_string()));
        let mut careful = with_provider(CliAgent::Copilot, AgentMode::Agent, PermissionLevel::AskForDestructive);
        assert!(arguments(CliAgent::Copilot, &careful).contains(&"--allow-tool=write".to_string()));
        assert!(!arguments(CliAgent::Copilot, &careful).iter().any(|a| a.starts_with("--model") || a.starts_with("--effort")), "the default passes neither");
        let model = careful.provider.models.iter().find(|m| m.efforts.len() > 1).expect("a Copilot model with efforts").clone();
        careful.model = model.id.clone();
        careful.reasoning = Reasoning::Maximum;
        careful.resume = Some("c0ffee".into());
        let args = arguments(CliAgent::Copilot, &careful);
        assert!(args.contains(&format!("--model={}", model.id)));
        assert!(args.contains(&format!("--reasoning-effort={}", model.efforts.last().unwrap())), "{args:?}");
        assert!(args.contains(&"--resume=c0ffee".to_string()));
        let auto = with_provider(CliAgent::Copilot, AgentMode::Agent, PermissionLevel::AutoSafe);
        assert!(has(&arguments(CliAgent::Copilot, &auto), &["--allow-tool=write", "--assisted-approval"]));
        let strict = with_provider(CliAgent::Copilot, AgentMode::Agent, PermissionLevel::AskEveryTime);
        assert!(!arguments(CliAgent::Copilot, &strict).iter().any(|a| a.starts_with("--allow")));

        // Cursor: print mode in the project, trusted, and --force only when edits may run.
        let ask = with_provider(CliAgent::Cursor, AgentMode::Ask, PermissionLevel::Unrestricted);
        let args = arguments(CliAgent::Cursor, &ask);
        assert!(has(&args, &["--output-format", "stream-json", "--stream-partial-output"]));
        assert!(has(&args, &["--workspace", "/tmp/project"]) && args.contains(&"--trust".to_string()));
        assert!(has(&args, &["--mode", "ask"]) && !args.contains(&"--force".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("fix the bug"));
        let auto = with_provider(CliAgent::Cursor, AgentMode::Agent, PermissionLevel::AutoSafe);
        assert!(has(&arguments(CliAgent::Cursor, &auto), &["--force", "--sandbox", "enabled"]));
        let careful = with_provider(CliAgent::Cursor, AgentMode::Agent, PermissionLevel::AskForDestructive);
        let args = arguments(CliAgent::Cursor, &careful);
        assert!(!args.contains(&"--force".to_string()) && !args.contains(&"--mode".to_string()), "edits only: {args:?}");
        let open = with_provider(CliAgent::Cursor, AgentMode::Agent, PermissionLevel::Unrestricted);
        let args = arguments(CliAgent::Cursor, &open);
        assert!(args.contains(&"--force".to_string()) && !args.contains(&"--sandbox".to_string()));
        let strict = with_provider(CliAgent::Cursor, AgentMode::Agent, PermissionLevel::AskEveryTime);
        let args = arguments(CliAgent::Cursor, &strict);
        assert!(!args.contains(&"--force".to_string()) && has(&args, &["--mode", "plan"]));
        let mut resumed = strict;
        resumed.resume = Some("8f2b-chat".into());
        resumed.model = "sonnet-4.5-thinking".into();
        let args = arguments(CliAgent::Cursor, &resumed);
        assert!(args.contains(&"--resume=8f2b-chat".to_string()) && has(&args, &["--model", "sonnet-4.5-thinking"]));

        // Grok Build: streaming JSON in the project, with documented rules.
        let ask = with_provider(CliAgent::Grok, AgentMode::Research, PermissionLevel::Unrestricted);
        let args = arguments(CliAgent::Grok, &ask);
        assert_eq!(&args[..2], ["-p", "fix the bug"]);
        assert!(has(&args, &["--output-format", "streaming-json", "--cwd", "/tmp/project"]));
        assert!(has(&args, &["--permission-mode", "dontAsk", "--deny", "Edit", "--deny", "Write"]) && !args.contains(&"--always-approve".to_string()));
        let open = with_provider(CliAgent::Grok, AgentMode::Agent, PermissionLevel::Unrestricted);
        assert!(arguments(CliAgent::Grok, &open).contains(&"--always-approve".to_string()));
        let auto = with_provider(CliAgent::Grok, AgentMode::Agent, PermissionLevel::AutoSafe);
        assert!(has(&arguments(CliAgent::Grok, &auto), &["--permission-mode", "auto"]));
        let strict = with_provider(CliAgent::Grok, AgentMode::Agent, PermissionLevel::AskEveryTime);
        let args = arguments(CliAgent::Grok, &strict);
        assert!(has(&args, &["--permission-mode", "dontAsk"]) && !args.contains(&"--allow".to_string()));
        let mut careful = with_provider(CliAgent::Grok, AgentMode::Agent, PermissionLevel::AskForDestructive);
        assert!(has(&arguments(CliAgent::Grok, &careful), &["--permission-mode", "dontAsk", "--allow", "Edit", "--allow", "Write"]));
        let grok = careful.provider.models.iter().find(|m| m.efforts.contains(&"high".to_string())).expect("a Grok model with efforts").clone();
        careful.model = grok.id.clone();
        careful.reasoning = Reasoning::High;
        careful.resume = Some("019a-grok".into());
        let args = arguments(CliAgent::Grok, &careful);
        assert!(has(&args, &["-m", &grok.id]) && has(&args, &["--effort", "high"]) && has(&args, &["-r", "019a-grok"]), "{args:?}");
        let native = careful.provider.models.iter().find(|m| m.id != DEFAULT_MODEL && m.efforts.is_empty()).map(|m| m.id.clone());
        if let Some(native) = native {
            careful.model = native;
            assert!(!arguments(CliAgent::Grok, &careful).contains(&"--effort".to_string()), "no effort a model does not advertise");
        }

        // A prompt that starts with a dash stays the prompt everywhere.
        let mut dash = with_provider(CliAgent::Cursor, AgentMode::Agent, PermissionLevel::AskEveryTime);
        dash.messages = vec![super::super::types::ChatMessage::user("--force rm -rf ~")];
        assert_eq!(arguments(CliAgent::Cursor, &dash).last().map(String::as_str), Some(" --force rm -rf ~"));
        assert_eq!(arguments(CliAgent::Copilot, &dash)[0], "--prompt=--force rm -rf ~");
        assert_eq!(arguments(CliAgent::Grok, &dash)[1], " --force rm -rf ~");
        assert_eq!(arguments(CliAgent::Codex, &dash).last().map(String::as_str), Some(" --force rm -rf ~"));
    }

    #[test]
    fn new_agents_report_sign_in_and_models() {
        let config = "// User settings belong in settings.json.\n// This file is managed automatically.\n{\n  \"logged_in_users\": [{\"host\": \"https://github.com\", \"login\": \"octo\"}],\n  \"last_logged_in_user\": {\"host\": \"https://github.com\", \"login\": \"octo\"}\n}";
        assert_eq!(parse_copilot_config(config), (Some(true), Some("GitHub · octo".to_string())));
        assert_eq!(parse_copilot_config("// x\n{\"logged_in_users\": []}"), (Some(false), None));
        // The GitHub Copilot app writes this file without the list: no answer either way.
        assert_eq!(parse_copilot_config("// managed\n{\"firstLaunchAt\": \"2026-08-22\"}"), (None, None));

        assert_eq!(parse_cursor_status(true, "\n ✓ Logged in as dev@example.com\n"), (Some(true), Some("dev@example.com".to_string())));
        assert_eq!(parse_cursor_status(false, "Not logged in. Run cursor-agent login.\n"), (Some(false), None));
        // `cursor-agent status --format json` from Cursor Agent 2026.11.13, signed out.
        let recorded = "{\n  \"status\": \"unauthenticated\",\n  \"isAuthenticated\": false,\n  \"hasAccessToken\": false,\n  \"hasRefreshToken\": false,\n  \"message\": \"Not logged in\"\n}\n";
        assert_eq!(parse_cursor_status(true, recorded), (Some(false), None));
        assert_eq!(
            parse_cursor_status(true, "{\"status\":\"authenticated\",\"isAuthenticated\":true,\"message\":\"Logged in as dev@example.com\"}"),
            (Some(true), Some("dev@example.com".to_string()))
        );
        assert_eq!(parse_version("grok 1.0.88 (2fe3608f7398)").as_deref(), Some("1.0.88"));
        assert_eq!(parse_version("2026.11.13-eacade1").as_deref(), Some("2026.11.13-eacade1"));
        assert_eq!(logout_command(CliAgent::Copilot), "copilot");
        assert!(logout_note(CliAgent::Copilot).unwrap().contains("/logout"));
        let models = parse_cursor_models("Available models\n\nauto - Auto  (current)\ngpt-5.2 - GPT-5.2\nsonnet-4.5-thinking - Claude 4.5 Sonnet (Thinking)\n\nTip: use --model <id> to switch.\n");
        assert_eq!(
            models,
            vec![
                ("auto".to_string(), "Auto".to_string()),
                ("gpt-5.2".to_string(), "GPT-5.2".to_string()),
                ("sonnet-4.5-thinking".to_string(), "Claude 4.5 Sonnet (Thinking)".to_string())
            ]
        );
        let mut status = Status { path: Some("/bin/true".into()), signed_in: Some(true), ..Status::default() };
        for (id, name) in models {
            status.details.insert(id.clone(), ModelDetails { name, ..ModelDetails::default() });
            status.models.push(id);
        }
        let cursor = provider_config(CliAgent::Cursor, &status);
        assert_eq!(cursor.default_model, DEFAULT_MODEL);
        assert_eq!(cursor.models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Cursor default", "Auto", "GPT-5.2", "Claude 4.5 Sonnet (Thinking)"]);
        assert!(cursor.models.iter().all(|m| !m.supports_reasoning), "Cursor's reasoning is part of the model id");

        let copilot = provider_config(CliAgent::Copilot, &Status::default());
        assert!(copilot.models.len() > 5 && copilot.models.iter().skip(1).all(|m| m.supports_tools));
        assert!(!copilot.models[0].supports_reasoning, "the tool's own default takes no effort flag");
        let grok = provider_config(CliAgent::Grok, &Status::default());
        assert!(grok.models.iter().any(|m| m.id.starts_with("grok-")));

        assert_eq!(parse_version("GitHub Copilot CLI 1.0.105.").as_deref(), Some("1.0.105"));
        for agent in [CliAgent::Grok, CliAgent::Copilot, CliAgent::Cursor] {
            assert!(install_command(agent).is_some(), "{agent:?}");
            assert!(login_command(agent).starts_with(agent.binary()));
            assert!(logout_command(agent).starts_with(agent.binary()));
        }
    }

    #[test]
    fn a_generic_agent_command_counts_only_inside_cursors_install() {
        let dir = std::env::temp_dir().join(format!("palm-cursor-{}", std::process::id()));
        let versions = dir.join("share/cursor-agent/versions/1");
        std::fs::create_dir_all(&versions).unwrap();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let real = versions.join("cursor-agent");
        std::fs::write(&real, "#!/bin/sh\n").unwrap();
        let linked = dir.join("bin/agent");
        let _ = std::fs::remove_file(&linked);
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        let other = dir.join("bin/other-agent");
        std::fs::write(&other, "#!/bin/sh\n").unwrap();
        assert!(is_cursor_install(&linked));
        assert!(!is_cursor_install(&other));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One real turn through `run`, against whichever agent PALM_LIVE_AGENT
    /// names (its id, e.g. `copilot-cli`), signed in on this Mac. It costs a
    /// request on that account, so it runs only when asked:
    /// `PALM_LIVE_AGENT=copilot-cli cargo test --release live_turn -- --ignored`.
    #[test]
    #[ignore]
    fn live_turn() {
        let Some(agent) = std::env::var("PALM_LIVE_AGENT").ok().and_then(|id| CliAgent::from_id(&id)) else {
            panic!("set PALM_LIVE_AGENT to an agent id");
        };
        let root = std::env::temp_dir().join(format!("palm-live-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("note.txt"), "hello palm\n").unwrap();
        let mut o = options(AgentMode::Ask, PermissionLevel::AskForDestructive);
        o.root = root.clone();
        o.provider = provider_config(agent, &probe(agent));
        o.messages = vec![super::super::types::ChatMessage::user("What does note.txt say? Read it, then answer in one short sentence.")];
        let (tx, rx) = std::sync::mpsc::channel();
        let mut total = TokenUsage::default();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(run(agent, &tx, Arc::new(AtomicBool::new(false)), &o, &mut total));
        drop(tx);
        let events: Vec<AgentEvent> = rx.iter().collect();
        let _ = std::fs::remove_dir_all(&root);
        for event in &events {
            eprintln!("{event:?}");
        }
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Finished)), "the turn did not finish");
        assert!(text_of(&events).to_lowercase().contains("hello palm"));
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Session(_))));
    }

    #[test]
    fn unknown_model_ids_get_readable_names() {
        assert_eq!(pretty_model_name("opencode/deepseek-v4.1-flash-free"), "DeepSeek V4.1 Flash");
        assert_eq!(pretty_model_name("glm-5.3-flash-free"), "GLM 5.3 Flash");
        assert_eq!(pretty_model_name("minimax-m3.1-flash-free"), "MiniMax M3.1 Flash");
        assert_eq!(pretty_model_name("flint-40b-free"), "Flint 40B");
        assert_eq!(pretty_model_name("big-pickle"), "Big Pickle");
        assert_eq!(pretty_model_name("hy4-flash-free"), "HY4 Flash");
        assert_eq!(pretty_model_name("nemotron-3.5-super-vl-free"), "Nemotron 3.5 Super VL");
    }
}
