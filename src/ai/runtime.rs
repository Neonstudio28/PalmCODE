//! The agent loop: streaming, tool calls, approvals, and cancellation.
//!
//! The runtime is UI-agnostic. It reports progress through [`AgentEvent`] and
//! waits for explicit approval before any action the permission policy marks
//! risky. Nothing is ever executed behind the user's back.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc as async_mpsc;

use super::permissions::{tools_for_mode, AgentMode, PermissionLevel, Risk};
use super::providers;
use super::types::{
    AIError, AIEvent, AIRequest, ChatMessage, ProviderConfig, Reasoning, TokenUsage, ToolCall,
};
use crate::core::index::WorkspaceIndex;

const MAX_STEPS: usize = 24;

#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub id: u64,
    pub tool: String,
    pub summary: String,
    pub risk: Risk,
    pub preview: Option<String>,
}

#[derive(Debug, Clone)]
pub enum AgentEvent {
    Text(String),
    Reasoning(String),
    /// A tool is about to run: surfaced immediately as an activity row.
    ToolStarted { name: String, summary: String },
    ToolFinished { name: String, ok: bool, output: String },
    Approval(ApprovalRequest),
    Usage(TokenUsage),
    Notice(String),
    /// A command-line agent's session id, to resume it on the next turn.
    Session(String),
    Finished,
    Failed { title: String, detail: Option<String>, hint: Option<String> },
    Cancelled,
}

struct Decision {
    id: u64,
    approved: bool,
}

pub struct AgentRun {
    pub rx: Receiver<AgentEvent>,
    decisions: async_mpsc::UnboundedSender<Decision>,
    cancel: Arc<AtomicBool>,
}

impl AgentRun {
    pub fn approve(&self, id: u64) {
        let _ = self.decisions.send(Decision { id, approved: true });
    }
    pub fn deny(&self, id: u64) {
        let _ = self.decisions.send(Decision { id, approved: false });
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

pub struct AgentOptions {
    pub root: PathBuf,
    pub provider: ProviderConfig,
    pub http: reqwest::Client,
    pub system: String,
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub reasoning: Reasoning,
    /// `None` leaves sampling to the provider.
    pub temperature: Option<f32>,
    pub max_tokens: u32,
    pub mode: AgentMode,
    pub permission: PermissionLevel,
    pub allowed_tools: Vec<String>,
    pub index: Option<WorkspaceIndex>,
    pub diagnostics: String,
    /// MCP servers whose tools this run may call.
    pub mcp: Vec<crate::settings::McpServerConfig>,
    /// Session id of an earlier turn with a command-line agent, to resume it.
    pub resume: Option<String>,
}

/// Spawn the agent loop on the given runtime. Returns immediately.
pub fn spawn(rt: &tokio::runtime::Handle, options: AgentOptions) -> AgentRun {
    let (tx, rx) = std::sync::mpsc::channel();
    let (decision_tx, decision_rx) = async_mpsc::unbounded_channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let task_cancel = cancel.clone();

    rt.spawn(async move {
        let mut total = TokenUsage::default();
        let started = std::time::Instant::now();
        let provider = options.provider.clone();
        let model = options.model.clone();
        let reported = if let Some(agent) = provider.agent {
            super::cli_agent::run(agent, &tx, task_cancel, &options, &mut total).await
        } else {
            run(tx, decision_rx, task_cancel, options, &mut total).await;
            None
        };
        super::usage::record(&provider, &model, &total, reported, started.elapsed());
    });

    AgentRun { rx, decisions: decision_tx, cancel }
}

async fn run(
    tx: std::sync::mpsc::Sender<AgentEvent>,
    mut decisions: async_mpsc::UnboundedReceiver<Decision>,
    cancel: Arc<AtomicBool>,
    options: AgentOptions,
    total: &mut TokenUsage,
) {
    let send = |event: AgentEvent| {
        let _ = tx.send(event);
    };

    // The key is read from the Keychain here, for this run only, and off the
    // UI thread: macOS may ask the user for permission first.
    let api_key = if options.provider.needs_key() {
        let id = options.provider.id.clone();
        match tokio::task::spawn_blocking(move || super::keys::load(&id)).await.ok().flatten() {
            Some(key) => key,
            None => {
                let err = AIError::MissingKey { provider: options.provider.name.clone() };
                send(AgentEvent::Failed { title: err.title(), detail: None, hint: Some(err.action_hint()) });
                return;
            }
        }
    } else {
        String::new()
    };

    let provider = match providers::build(&options.provider, api_key, options.http.clone(), Some(&options.model)) {
        Ok(p) => p,
        Err(err) => {
            send(AgentEvent::Failed {
                title: err.title(),
                detail: err.detail(),
                hint: Some(err.action_hint()),
            });
            return;
        }
    };

    let mut allowed: Vec<&'static str> = tools_for_mode(options.mode);
    let requested: Vec<String> = if options.allowed_tools.is_empty() {
        allowed.iter().map(|s| s.to_string()).collect()
    } else {
        options.allowed_tools.clone()
    };
    allowed.retain(|name| requested.iter().any(|r| r == name));
    let tool_defs = super::tools::definitions(&allowed);

    let mut messages = options.messages.clone();
    let mut total_usage = TokenUsage::default();
    let mcp = super::mcp::Session::connect(&options.mcp, &options.http, &tx).await;
    let mut tool_defs = tool_defs;
    tool_defs.extend(mcp.definitions());
    let mut next_id: u64 = 1;

    for step in 0..MAX_STEPS {
        if cancel.load(Ordering::SeqCst) {
            send(AgentEvent::Cancelled);
            return;
        }

        if !options.system.trim().is_empty()
            && !messages.iter().any(|m| m.role == super::types::Role::System)
        {
            messages.insert(0, ChatMessage::system(options.system.clone()));
        }

        let mut request = AIRequest::new(options.model.clone());
        request.system = options.system.clone();
        request.messages = messages.clone();
        request.tools = tool_defs.clone();
        request.reasoning = options.reasoning;
        request.temperature = options.temperature;
        request.max_tokens = options.max_tokens;

        let (evt_tx, mut evt_rx) = async_mpsc::unbounded_channel::<AIEvent>();
        let sink = evt_tx.clone();
        drop(evt_tx);

        let mut text = String::new();
        let mut reasoning = String::new();
        let mut calls: Vec<ToolCall> = Vec::new();
        let mut step_usage = TokenUsage::default();
        let mut state: Option<serde_json::Value> = None;
        let mut failed: Option<AIError> = None;

        {
            let stream = provider.stream(request, sink, cancel.clone());
            tokio::pin!(stream);
            loop {
                tokio::select! {
                    result = &mut stream => {
                        while let Ok(event) = evt_rx.try_recv() {
                            apply_event(event, &tx, &mut text, &mut reasoning, &mut calls, &mut step_usage, &mut state);
                        }
                        match result {
                            Ok(()) => break,
                            Err(err) => { failed = Some(err); break; }
                        }
                    }
                    Some(event) = evt_rx.recv() => {
                        apply_event(event, &tx, &mut text, &mut reasoning, &mut calls, &mut step_usage, &mut state);
                    }
                }
            }
        }

        if cancel.load(Ordering::SeqCst) {
            send(AgentEvent::Cancelled);
            return;
        }

        if let Some(err) = failed {
            send(AgentEvent::Failed {
                title: err.title(),
                detail: err.detail(),
                hint: Some(err.action_hint()),
            });
            return;
        }

        total_usage.add(&step_usage);
        *total = total_usage;

        if calls.is_empty() {
            let mut message = ChatMessage::assistant(text.clone());
            message.reasoning = if reasoning.is_empty() { None } else { Some(reasoning.clone()) };
            messages.push(message);
            let _ = tx.send(AgentEvent::Usage(total_usage));
            if text.trim().is_empty() && reasoning.trim().is_empty() {
                let _ = tx.send(AgentEvent::Notice(
                    "The model finished without returning any text.".into(),
                ));
            }
            let _ = tx.send(AgentEvent::Finished);
            return;
        }

        let mut assistant = ChatMessage::assistant(text.clone());
        assistant.reasoning = if reasoning.is_empty() { None } else { Some(reasoning.clone()) };
        assistant.tool_calls = calls.clone();
        assistant.state = state;
        messages.push(assistant);

        for call in &calls {
            if cancel.load(Ordering::SeqCst) {
                send(AgentEvent::Cancelled);
                return;
            }
            // An MCP tool can act on outside systems, so it is never "safe".
            let risk = if mcp.owns(&call.name) { Risk::Mutating } else { super::tools::risk_of(call) };
            let needs_approval = match options.permission {
                PermissionLevel::Unrestricted => false,
                PermissionLevel::AutoSafe => risk == Risk::Destructive,
                // Commands are never treated like reads here: even a seemingly
                // read-only shell invocation runs in the workspace shell, so the
                // user sees and approves it before it executes.
                PermissionLevel::AskForDestructive => risk != Risk::Safe || call.name == "run_command",
                PermissionLevel::AskEveryTime => true,
            };

            let summary = if mcp.owns(&call.name) { mcp.summarize(call) } else { super::tools::summarize(call) };
            let id = next_id;
            next_id += 1;

            if needs_approval {
                let request = ApprovalRequest {
                    id,
                    tool: call.name.clone(),
                    summary: summary.clone(),
                    risk,
                    preview: super::tools::preview_of(call),
                };
                if tx.send(AgentEvent::Approval(request)).is_err() {
                    return;
                }
                // Wait for a decision, checking cancellation twice a second.
                let mut approved = false;
                let mut answered = false;
                while !answered {
                    tokio::select! {
                        Some(decision) = decisions.recv() => {
                            if decision.id == id {
                                approved = decision.approved;
                                answered = true;
                            }
                        }
                        _ = tokio::time::sleep(Duration::from_millis(150)) => {
                            if cancel.load(Ordering::SeqCst) {
                                break;
                            }
                        }
                    }
                }
                if cancel.load(Ordering::SeqCst) {
                    send(AgentEvent::Cancelled);
                    return;
                }
                if !approved {
                    let output = "The user declined this action. Do not retry it; continue without it or ask what to do instead.";
                    send(AgentEvent::ToolFinished {
                        name: call.name.clone(),
                        ok: false,
                        output: output.to_string(),
                    });
                    messages.push(ChatMessage::tool(call.id.clone(), call.name.clone(), output));
                    continue;
                }
            }

            let _ = tx.send(AgentEvent::ToolStarted {
                name: call.name.clone(),
                summary: summary.clone(),
            });

            let outcome = if mcp.owns(&call.name) {
                mcp.call(call).await
            } else {
                let context = super::tools::ToolContext {
                    root: &options.root,
                    index: options.index.as_ref(),
                    diagnostics: &options.diagnostics,
                };
                super::tools::execute(&context, call).await
            };
            let _ = tx.send(AgentEvent::ToolFinished {
                name: call.name.clone(),
                ok: outcome.ok,
                output: outcome.output.clone(),
            });
            messages.push(ChatMessage::tool(call.id.clone(), call.name.clone(), outcome.output));
        }

        let _ = tx.send(AgentEvent::Usage(total_usage));

        if step + 1 == MAX_STEPS {
            let _ = tx.send(AgentEvent::Notice(format!(
                "Stopped after {MAX_STEPS} steps. Send another message to continue."
            )));
            let _ = tx.send(AgentEvent::Finished);
            return;
        }
    }
}

fn apply_event(
    event: AIEvent,
    tx: &std::sync::mpsc::Sender<AgentEvent>,
    text: &mut String,
    reasoning: &mut String,
    calls: &mut Vec<ToolCall>,
    usage: &mut TokenUsage,
    state: &mut Option<serde_json::Value>,
) {
    match event {
        AIEvent::TextDelta(delta) => {
            text.push_str(&delta);
            let _ = tx.send(AgentEvent::Text(delta));
        }
        AIEvent::ReasoningDelta(delta) => {
            reasoning.push_str(&delta);
            let _ = tx.send(AgentEvent::Reasoning(delta));
        }
        AIEvent::ToolCall(call) => calls.push(call),
        AIEvent::Usage(step) => {
            usage.input_tokens = usage.input_tokens.max(step.input_tokens);
            usage.output_tokens = usage.output_tokens.max(step.output_tokens);
            usage.reasoning_tokens = usage.reasoning_tokens.max(step.reasoning_tokens);
            usage.cached_tokens = usage.cached_tokens.max(step.cached_tokens);
        }
        AIEvent::State(value) => match (state.as_mut().and_then(|s| s.as_object_mut()), value) {
            (Some(existing), serde_json::Value::Object(more)) => existing.extend(more),
            (_, value) => *state = Some(value),
        },
        AIEvent::Warning(message) => {
            let _ = tx.send(AgentEvent::Notice(message));
        }
        AIEvent::Done => {}
    }
}

fn arg(call: &ToolCall, key: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(&call.arguments).ok()?;
    value.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_is_required_for_writes() {
        let call = ToolCall {
            id: "1".into(),
            name: "write_file".into(),
            arguments: "{\"path\":\"a.txt\",\"content\":\"hi\"}".into(),
        };
        let risk = super::super::tools::risk_of(&call);
        assert_eq!(risk, Risk::Mutating);
        assert_eq!(
            match PermissionLevel::AskForDestructive {
                PermissionLevel::Unrestricted => false,
                PermissionLevel::AutoSafe => risk == Risk::Destructive,
                PermissionLevel::AskForDestructive => risk != Risk::Safe,
                PermissionLevel::AskEveryTime => true,
            },
            true
        );
    }
}
