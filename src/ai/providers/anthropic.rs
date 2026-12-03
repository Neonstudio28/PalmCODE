//! Anthropic Messages API adapter.
//!
//! Catalog base URLs end in `/v1` (`https://api.anthropic.com/v1`), so
//! endpoints are `{base}/models` and `{base}/messages`. A base without the
//! version path is accepted too.
//!
//! Thinking differs by model generation. Current Claude models take
//! `thinking: {type: "adaptive"}` with an effort and reject a token budget;
//! Claude 4.5 and earlier, and other vendors' Anthropic-compatible endpoints,
//! take `{type: "enabled", budget_tokens}`. While a tool loop runs, the
//! model's own content blocks (thinking signatures included) are sent back
//! exactly as received, which the API requires.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE};
use reqwest::StatusCode;
use serde_json::{json, Value};

use super::sse::SseDecoder;
use super::AIProvider;
use crate::ai::catalog;
use crate::ai::types::{
    AIError, AIEvent, AIRequest, EventSink, ModelInfo, Protocol, ProviderConfig, Reasoning,
    ReasoningStyle, Role, TokenUsage, ToolCall, ToolDefinition,
};

const ANTHROPIC_VERSION: &str = "2023-06-01";

pub struct AnthropicProvider {
    pub config: ProviderConfig,
    pub api_key: String,
    pub http: reqwest::Client,
    pub base: String,
}

impl AnthropicProvider {
    pub fn new(config: ProviderConfig, api_key: String, http: reqwest::Client, base: String) -> Self {
        Self { config, api_key, http, base }
    }

    fn endpoint(&self, path: &str) -> String {
        let base = self.base.trim_end_matches('/');
        if base.ends_with("/v1") {
            format!("{base}{path}")
        } else {
            format!("{base}/v1{path}")
        }
    }

    fn headers(&self) -> HeaderMap {
        let mut headers = super::headers(&self.config, Protocol::Anthropic, &self.api_key);
        if !headers.contains_key("anthropic-version") {
            headers.insert("anthropic-version", HeaderValue::from_static(ANTHROPIC_VERSION));
        }
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers
    }

    fn network_error(&self, error: reqwest::Error) -> AIError {
        AIError::Network {
            provider: self.config.name.clone(),
            detail: error.to_string(),
        }
    }

    fn enrich(&self, id: &str, display_name: Option<&str>) -> ModelInfo {
        let mut model = catalog::describe(&self.config, id);
        if let Some(name) = display_name.map(str::trim).filter(|name| !name.is_empty()) {
            if !model.builtin {
                model.name = name.to_string();
            }
        } else if model.name == model.id {
            model.name = pretty_name(id);
        }
        model
    }

    fn model(&self, id: &str) -> ModelInfo {
        self.enrich(id, None)
    }

    fn curated_ranks(&self) -> HashMap<String, usize> {
        self.config.models.iter().enumerate().map(|(i, m)| (m.id.clone(), i)).collect()
    }

    fn request_body(&self, request: &AIRequest, model: &ModelInfo) -> Value {
        let mut thinking = thinking_for(request, model);
        let cap = if model.max_output > 0 { model.max_output } else { u64::MAX };
        let max_tokens = match &thinking {
            // max_tokens has to exceed a fixed thinking budget.
            Thinking::Budget(budget) => (request.max_tokens as u64).max(*budget as u64 + 4_096),
            _ => request.max_tokens as u64,
        }
        .min(cap);
        // The model's output cap can leave less room than the budget asked
        // for. Shrink the budget to fit, keeping room for the answer, or send
        // no thinking when not even the 1,024-token minimum fits.
        if let Thinking::Budget(budget) = &mut thinking {
            let room = max_tokens.saturating_sub(1_024);
            if room < 1_024 {
                thinking = Thinking::None;
            } else if (*budget as u64) >= max_tokens {
                *budget = room.min(u32::MAX as u64) as u32;
            }
        }

        let mut body = json!({
            "model": request.model,
            "max_tokens": max_tokens,
            "messages": build_messages(request),
            "stream": true,
        });

        if let Some(object) = body.as_object_mut() {
            let system = system_text(request);
            if !system.is_empty() {
                object.insert("system".into(), json!(system));
            }

            let tools = anthropic_tools(&request.tools);
            if !tools.is_empty() {
                object.insert("tools".into(), Value::Array(tools));
            }

            match thinking {
                Thinking::Adaptive { effort, declare } => {
                    if declare {
                        // "summarized" returns readable reasoning; the default
                        // on current models streams empty thinking blocks.
                        object.insert("thinking".into(), json!({ "type": "adaptive", "display": "summarized" }));
                    }
                    if let Some(effort) = effort {
                        object.insert("output_config".into(), json!({ "effort": effort }));
                    }
                }
                Thinking::Budget(budget) => {
                    object.insert("thinking".into(), json!({ "type": "enabled", "budget_tokens": budget }));
                }
                Thinking::None => {
                    if let Some(temperature) = request.temperature {
                        object.insert("temperature".into(), json!(temperature.clamp(0.0, 1.0)));
                    }
                }
            }
        }

        body
    }
}

#[async_trait]
impl AIProvider for AnthropicProvider {
    fn name(&self) -> &str {
        &self.config.name
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, AIError> {
        if self.base.trim().is_empty() {
            return Err(AIError::Other(
                "Set a base URL for this provider in Settings.".into(),
            ));
        }

        let mut models = Vec::new();
        let mut seen = HashSet::new();
        let mut after_id: Option<String> = None;

        // The models endpoint is paginated; ten pages of 1000 is ample.
        for _ in 0..10 {
            let mut request = self
                .http
                .get(self.endpoint("/models"))
                .headers(self.headers())
                .query(&[("limit", 1_000u32)]);
            if let Some(after) = &after_id {
                request = request.query(&[("after_id", after)]);
            }

            let response = request.send().await.map_err(|e| self.network_error(e))?;
            let status = response.status();
            let body = response.text().await.map_err(|e| self.network_error(e))?;

            if status == StatusCode::NOT_FOUND {
                return Ok(self.config.models.clone());
            }
            if !status.is_success() {
                return Err(http_error(&self.config.name, status, &body));
            }

            let value: Value = serde_json::from_str(&body).map_err(|e| AIError::Protocol {
                provider: self.config.name.clone(),
                detail: format!("Invalid model list: {e}"),
            })?;
            let Some(data) = value.get("data").and_then(Value::as_array) else {
                return Err(AIError::Protocol {
                    provider: self.config.name.clone(),
                    detail: "Model list did not contain a data array.".into(),
                });
            };

            for item in data {
                let Some(id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let id = id.trim();
                if id.is_empty() || !seen.insert(id.to_string()) {
                    continue;
                }
                let display_name = item.get("display_name").and_then(Value::as_str);
                models.push(self.enrich(id, display_name));
            }

            let has_more = value
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let last_id = value
                .get("last_id")
                .and_then(Value::as_str)
                .map(str::to_string);
            if !has_more {
                break;
            }
            match last_id {
                Some(id) if !id.is_empty() && Some(&id) != after_id.as_ref() => {
                    after_id = Some(id);
                }
                _ => break,
            }
        }

        sort_models(&mut models, &self.curated_ranks());
        Ok(models)
    }

    async fn test(&self) -> Result<String, AIError> {
        let models = self.list_models().await?;
        Ok(format!("Connected · {} models available", models.len()))
    }

    async fn stream(
        &self,
        request: AIRequest,
        sink: EventSink,
        cancel: Arc<AtomicBool>,
    ) -> Result<(), AIError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AIError::Cancelled);
        }
        if self.base.trim().is_empty() {
            return Err(AIError::Other(
                "Set a base URL for this provider in Settings.".into(),
            ));
        }

        let model = self.model(&request.model);
        let body = self.request_body(&request, &model);

        let response = self
            .http
            .post(self.endpoint("/messages"))
            .headers(self.headers())
            .json(&body)
            .send()
            .await
            .map_err(|e| self.network_error(e))?;

        let status = response.status();
        if !status.is_success() {
            let detail = response.text().await.unwrap_or_default();
            return Err(http_error(&self.config.name, status, &detail));
        }

        let mut stream = response.bytes_stream();
        let mut decoder = SseDecoder::new();
        let mut utf8 = Utf8Stream::default();
        let mut state = StreamState::default();

        'stream: loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AIError::Cancelled);
            }

            match stream.next().await {
                Some(Ok(bytes)) => {
                    let text = utf8.push(&bytes);
                    for payload in decoder.push(&text) {
                        if is_done_payload(&payload) {
                            break 'stream;
                        }
                        if state.handle(&payload, &sink, &self.config.name)? {
                            break 'stream;
                        }
                    }
                }
                Some(Err(error)) => return Err(self.network_error(error)),
                None => break,
            }
        }

        let tail = utf8.finish();
        if !tail.is_empty() {
            for payload in decoder.push(&tail) {
                if !is_done_payload(&payload) {
                    let _ = state.handle(&payload, &sink, &self.config.name)?;
                }
            }
        }
        if let Some(payload) = decoder.finish() {
            if !is_done_payload(&payload) {
                let _ = state.handle(&payload, &sink, &self.config.name)?;
            }
        }

        state.finish(&sink);
        Ok(())
    }
}

fn system_text(request: &AIRequest) -> String {
    let mut parts = Vec::new();
    if !request.system.trim().is_empty() {
        parts.push(request.system.trim().to_string());
    }
    for message in &request.messages {
        if message.role == Role::System
            && !message.content.trim().is_empty()
            && message.content.trim() != request.system.trim()
        {
            parts.push(message.content.trim().to_string());
        }
    }
    parts.join("\n\n")
}

#[derive(Default)]
struct OutMessage {
    role: &'static str,
    blocks: Vec<Value>,
}

/// Convert Palm messages to Anthropic content-block messages with strict
/// user/assistant alternation (adjacent same-role messages are merged).
fn build_messages(request: &AIRequest) -> Vec<Value> {
    let mut messages: Vec<OutMessage> = Vec::new();

    for message in &request.messages {
        match message.role {
            Role::System => {}
            Role::User => {
                push_blocks(&mut messages, "user", text_blocks(&message.content));
            }
            Role::Assistant => {
                // This turn's own blocks, thinking signatures and all.
                if let Some(own) = message.state.as_ref().and_then(|s| s.get("anthropic")).and_then(Value::as_array) {
                    push_blocks(&mut messages, "assistant", own.clone());
                    continue;
                }
                let mut blocks = Vec::new();
                if !message.content.is_empty() {
                    blocks.push(json!({ "type": "text", "text": message.content }));
                }
                for call in &message.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": tool_input(&call.arguments),
                    }));
                }
                push_blocks(&mut messages, "assistant", blocks);
            }
            Role::Tool => {
                let block = json!({
                    "type": "tool_result",
                    "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                    "content": message.content,
                });
                push_blocks(&mut messages, "user", vec![block]);
            }
        }
    }

    messages
        .into_iter()
        .map(|message| json!({ "role": message.role, "content": message.blocks }))
        .collect()
}

fn push_blocks(messages: &mut Vec<OutMessage>, role: &'static str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut() {
        if last.role == role {
            last.blocks.extend(blocks);
            return;
        }
    }
    messages.push(OutMessage { role, blocks });
}

fn text_blocks(text: &str) -> Vec<Value> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![json!({ "type": "text", "text": text })]
    }
}

fn tool_input(arguments: &str) -> Value {
    match serde_json::from_str::<Value>(arguments) {
        Ok(value @ Value::Object(_)) => value,
        _ => json!({}),
    }
}

fn anthropic_tools(tools: &[ToolDefinition]) -> Vec<Value> {
    tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.parameters,
            })
        })
        .collect()
}

#[derive(Debug, PartialEq)]
enum Thinking {
    None,
    /// Current Claude models. `declare` sends the `thinking` field; leaving it
    /// out is how thinking is turned down on the models that allow that.
    Adaptive { effort: Option<String>, declare: bool },
    /// Claude 4.5 and earlier, and Anthropic-compatible endpoints.
    Budget(u32),
}

/// `(family, major, minor)` from ids like `claude-opus-4-8` or
/// `anthropic/claude-sonnet-4-5-20250929`.
fn claude_version(id: &str) -> Option<(String, u32, u32)> {
    let lower = id.to_ascii_lowercase();
    let tail = &lower[lower.find("claude-")? + "claude-".len()..];
    let mut parts = tail.split(['-', '.', '@', ':']);
    let family = parts.next()?.to_string();
    if family.chars().all(|c| c.is_ascii_digit()) {
        // The old `claude-3-7-sonnet` naming: all of those predate adaptive.
        return Some((String::new(), 3, 0));
    }
    let major: u32 = parts.next()?.parse().ok()?;
    // A minor is one or two digits; anything longer is a date stamp.
    let minor = parts.next().filter(|p| p.len() <= 2).and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((family, major, minor))
}

/// Models that take adaptive thinking and reject a token budget.
fn takes_adaptive_thinking(id: &str) -> bool {
    match claude_version(id) {
        Some((family, major, minor)) => match family.as_str() {
            "opus" | "sonnet" => (major, minor) >= (4, 6),
            "haiku" => (major, minor) >= (5, 5),
            "" => false,
            // Fable, Mythos, and whatever comes next.
            _ => major >= 5,
        },
        None => false,
    }
}

fn thinking_for(request: &AIRequest, model: &ModelInfo) -> Thinking {
    if takes_adaptive_thinking(&request.model) {
        let allowed: Vec<String> = if model.efforts.is_empty() {
            ["low", "medium", "high", "max"].iter().map(|s| s.to_string()).collect()
        } else {
            model.efforts.clone()
        };
        return match request.reasoning {
            // Several current models cannot switch thinking off. Leaving the
            // field out and asking for the lowest effort is accepted by all of
            // them and is the least thinking each one allows.
            Reasoning::Off => Thinking::Adaptive { effort: Reasoning::Low.effort_for(&allowed), declare: false },
            level => Thinking::Adaptive { effort: level.effort_for(&allowed), declare: true },
        };
    }
    if request.reasoning == Reasoning::Off || !model.supports_reasoning {
        return Thinking::None;
    }
    match model.reasoning_style {
        ReasoningStyle::AnthropicThinking | ReasoningStyle::Native | ReasoningStyle::Effort => {
            Thinking::Budget(request.reasoning.token_budget().max(1_024))
        }
        _ => Thinking::None,
    }
}

fn pretty_name(id: &str) -> String {
    let name = id.rsplit('/').next().unwrap_or(id);
    let mut out = String::new();
    for (index, part) in name.split('-').enumerate() {
        if index > 0 {
            out.push(' ');
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        id.to_string()
    } else {
        out
    }
}

fn sort_models(models: &mut [ModelInfo], ranks: &HashMap<String, usize>) {
    models.sort_by_key(|model| ranks.get(&model.id).copied().unwrap_or(usize::MAX));
}

fn http_error(provider: &str, status: StatusCode, body: &str) -> AIError {
    AIError::Http {
        provider: provider.to_string(),
        status: status.as_u16(),
        detail: truncate(body.trim(), 2_048),
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}

fn is_done_payload(payload: &str) -> bool {
    payload.trim() == "[DONE]"
}

#[derive(Default, Debug)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments: String,
}

fn emit_tool_call(partial: PartialToolCall, sink: &EventSink) {
    if partial.name.trim().is_empty() {
        let _ = sink.send(AIEvent::Warning(
            "Model returned a tool call without a name; ignoring it.".into(),
        ));
        return;
    }
    let id = if partial.id.is_empty() {
        uuid::Uuid::new_v4().to_string()
    } else {
        partial.id
    };
    let arguments = if partial.arguments.trim().is_empty() {
        "{}".to_string()
    } else {
        partial.arguments
    };
    let _ = sink.send(AIEvent::ToolCall(ToolCall {
        id,
        name: partial.name,
        arguments,
    }));
}

#[derive(Default)]
struct StreamState {
    tools: BTreeMap<u64, PartialToolCall>,
    /// Every content block as received, to send back while tools run.
    blocks: BTreeMap<u64, Value>,
    usage: TokenUsage,
    done: bool,
}

impl StreamState {
    /// Handle one SSE payload. Returns `true` when the message is complete.
    fn handle(
        &mut self,
        payload: &str,
        sink: &EventSink,
        provider: &str,
    ) -> Result<bool, AIError> {
        if payload.trim().is_empty() {
            return Ok(false);
        }

        let value: Value = match serde_json::from_str(payload) {
            Ok(value) => value,
            Err(error) => {
                let _ = sink.send(AIEvent::Warning(format!(
                    "Ignoring malformed stream chunk: {error}"
                )));
                return Ok(false);
            }
        };

        let event_type = value.get("type").and_then(Value::as_str).unwrap_or("");
        if event_type == "error" || (value.get("error").is_some() && event_type.is_empty()) {
            let error = value.get("error").unwrap_or(&value);
            let kind = error
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("error");
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Unknown provider error");
            return Err(AIError::Protocol {
                provider: provider.to_string(),
                detail: format!("{kind}: {message}"),
            });
        }

        match event_type {
            "message_start" => {
                if let Some(usage) = value.pointer("/message/usage") {
                    self.update_usage(usage);
                    self.emit_usage(sink);
                }
            }
            "content_block_start" => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0);
                if let Some(block) = value.get("content_block") {
                    self.blocks.insert(index, block.clone());
                    match block.get("type").and_then(Value::as_str) {
                        Some("tool_use") => {
                            let id = block
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            let name = block
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            self.tools.insert(
                                index,
                                PartialToolCall { id, name, arguments: String::new() },
                            );
                        }
                        Some("text") => {
                            if let Some(text) = block.get("text").and_then(Value::as_str) {
                                if !text.is_empty() {
                                    let _ = sink.send(AIEvent::TextDelta(text.to_string()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "content_block_delta" => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0);
                if let Some(delta) = value.get("delta") {
                    for field in ["text", "thinking", "signature"] {
                        if let Some(piece) = delta.get(field).and_then(Value::as_str) {
                            if let Some(block) = self.blocks.get_mut(&index).and_then(Value::as_object_mut) {
                                let so_far = block.get(field).and_then(Value::as_str).unwrap_or("");
                                block.insert(field.to_string(), json!(format!("{so_far}{piece}")));
                            }
                        }
                    }
                    if let Some(text) = delta.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            let _ = sink.send(AIEvent::TextDelta(text.to_string()));
                        }
                    }
                    if let Some(thinking) = delta.get("thinking").and_then(Value::as_str) {
                        if !thinking.is_empty() {
                            let _ = sink.send(AIEvent::ReasoningDelta(thinking.to_string()));
                        }
                    }
                    if let Some(fragment) = delta.get("partial_json").and_then(Value::as_str) {
                        self.tools
                            .entry(index)
                            .or_default()
                            .arguments
                            .push_str(fragment);
                    }
                }
            }
            "content_block_stop" => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0);
                if let Some(partial) = self.tools.remove(&index) {
                    if let Some(block) = self.blocks.get_mut(&index).and_then(Value::as_object_mut) {
                        block.insert("input".to_string(), tool_input(&partial.arguments));
                    }
                    emit_tool_call(partial, sink);
                }
            }
            "message_delta" => {
                if let Some(usage) = value.get("usage") {
                    self.update_usage(usage);
                    self.emit_usage(sink);
                }
                match value.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    Some("refusal") => {
                        let _ = sink.send(AIEvent::Warning(format!("{provider} declined this request.")));
                    }
                    Some("max_tokens") => {
                        let _ = sink.send(AIEvent::Warning("The reply was cut off at the output limit.".into()));
                    }
                    Some("model_context_window_exceeded") => {
                        let _ = sink.send(AIEvent::Warning("The conversation no longer fits this model's context window.".into()));
                    }
                    _ => {}
                }
            }
            "message_stop" => return Ok(true),
            _ => {}
        }

        Ok(false)
    }

    fn update_usage(&mut self, usage: &Value) {
        // input_tokens excludes cached tokens; Palm reports the whole prompt.
        let read = usage.get("cache_read_input_tokens").and_then(Value::as_u64);
        let written = usage.get("cache_creation_input_tokens").and_then(Value::as_u64);
        if let Some(input) = usage.get("input_tokens").and_then(Value::as_u64) {
            self.usage.input_tokens = input + read.unwrap_or(0) + written.unwrap_or(0);
        }
        if let Some(read) = read {
            self.usage.cached_tokens = read;
        }
        if let Some(output) = usage.get("output_tokens").and_then(Value::as_u64) {
            self.usage.output_tokens = output;
        }
    }

    fn emit_usage(&self, sink: &EventSink) {
        if self.usage.input_tokens > 0 || self.usage.output_tokens > 0 {
            let _ = sink.send(AIEvent::Usage(self.usage));
        }
    }

    fn finish(&mut self, sink: &EventSink) {
        if self.done {
            return;
        }
        for (index, partial) in std::mem::take(&mut self.tools) {
            if let Some(block) = self.blocks.get_mut(&index).and_then(Value::as_object_mut) {
                block.insert("input".to_string(), tool_input(&partial.arguments));
            }
            emit_tool_call(partial, sink);
        }
        let blocks: Vec<Value> = std::mem::take(&mut self.blocks).into_values().collect();
        let is_thinking = |b: &Value| {
            matches!(b.get("type").and_then(Value::as_str), Some("thinking") | Some("redacted_thinking"))
        };
        // Only thinking needs verbatim replay; plain turns rebuild fine.
        if blocks.iter().any(is_thinking) {
            let _ = sink.send(AIEvent::State(json!({ "anthropic": blocks })));
        }
        let _ = sink.send(AIEvent::Done);
        self.done = true;
    }
}

/// Incremental UTF-8 decoding: reqwest byte chunks may split a codepoint.
#[derive(Default)]
struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    fn push(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut text = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    text.push_str(valid);
                    self.pending.clear();
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    text.push_str(&String::from_utf8_lossy(&self.pending[..valid]));
                    match error.error_len() {
                        Some(length) => {
                            self.pending.drain(..valid + length);
                            text.push('\u{FFFD}');
                        }
                        None => {
                            self.pending.drain(..valid);
                            break;
                        }
                    }
                }
            }
        }
        text
    }

    fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.pending);
        String::from_utf8_lossy(&rest).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::types::ChatMessage;

    fn tool_call() -> ToolCall {
        ToolCall {
            id: "toolu_1".into(),
            name: "read_file".into(),
            arguments: r#"{"path":"src/main.rs"}"#.into(),
        }
    }

    #[test]
    fn maps_tool_use_and_tool_result_blocks() {
        let mut assistant = ChatMessage::assistant("Reading now.");
        assistant.tool_calls = vec![tool_call()];

        let request = AIRequest {
            model: "claude-sonnet-4-5".into(),
            system: "Be terse.".into(),
            messages: vec![
                ChatMessage::user("Read the file."),
                assistant,
                ChatMessage::tool("toolu_1", "read_file", "fn main() {}"),
            ],
            reasoning: Reasoning::Off,
            temperature: None,
            max_tokens: 1_024,
            tools: Vec::new(),
        };

        let messages = build_messages(&request);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["content"][0]["type"], "text");
        assert_eq!(messages[1]["content"][1]["type"], "tool_use");
        assert_eq!(messages[1]["content"][1]["id"], "toolu_1");
        assert_eq!(messages[1]["content"][1]["input"]["path"], "src/main.rs");
        assert_eq!(messages[2]["role"], "user");
        assert_eq!(messages[2]["content"][0]["type"], "tool_result");
        assert_eq!(messages[2]["content"][0]["tool_use_id"], "toolu_1");
        assert_eq!(messages[2]["content"][0]["content"], "fn main() {}");
    }

    #[test]
    fn merges_consecutive_same_role_messages() {
        let request = AIRequest {
            model: "claude-haiku-4-5".into(),
            system: String::new(),
            messages: vec![
                ChatMessage::user("one"),
                ChatMessage::user("two"),
                ChatMessage::assistant("reply"),
                ChatMessage::user("three"),
            ],
            tools: Vec::new(),
            reasoning: Reasoning::Off,
            temperature: None,
            max_tokens: 100,
        };

        let messages = build_messages(&request);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["content"].as_array().map(Vec::len), Some(2));
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[2]["role"], "user");
    }

    fn provider() -> AnthropicProvider {
        let config = catalog::provider("anthropic").unwrap().config(Default::default());
        let base = config.base_url.clone();
        AnthropicProvider::new(config, "k".into(), reqwest::Client::new(), base)
    }

    fn body_for(model: &str, reasoning: Reasoning) -> Value {
        let p = provider();
        let mut request = AIRequest::new(model);
        request.reasoning = reasoning;
        request.max_tokens = 16_384;
        request.messages = vec![ChatMessage::user("hi")];
        let info = p.model(model);
        p.request_body(&request, &info)
    }

    #[test]
    fn endpoints_do_not_double_the_version_path() {
        let p = provider();
        assert_eq!(p.endpoint("/messages"), "https://api.anthropic.com/v1/messages");
        assert_eq!(p.endpoint("/models"), "https://api.anthropic.com/v1/models");
        let mut bare = provider();
        bare.base = "https://api.anthropic.com".into();
        assert_eq!(bare.endpoint("/messages"), "https://api.anthropic.com/v1/messages");
    }

    #[test]
    fn knows_which_models_take_adaptive_thinking() {
        for id in [
            "claude-fable-5-2", "claude-mythos-5-1", "claude-opus-5-5", "claude-opus-5", "claude-opus-4-8",
            "claude-opus-4-7", "claude-opus-4-6", "claude-sonnet-5-5", "claude-sonnet-5", "claude-sonnet-4-6",
            "claude-haiku-5-5", "anthropic/claude-opus-4.7",
        ] {
            assert!(takes_adaptive_thinking(id), "{id}");
        }
        for id in [
            "claude-opus-4-5", "claude-opus-4-5-20251101", "claude-sonnet-4-5", "claude-sonnet-4-5-20250929",
            "claude-haiku-4-5", "claude-haiku-4-5-20251001", "claude-opus-4-1", "claude-3-7-sonnet-20250219",
            "claude-sonnet-4-20250514", "MiniMax-M3", "kimi-for-coding",
        ] {
            assert!(!takes_adaptive_thinking(id), "{id}");
        }
    }

    #[test]
    fn current_models_get_adaptive_thinking_and_an_effort_never_a_budget() {
        for model in ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-opus-4-8"] {
            let body = body_for(model, Reasoning::High);
            assert_eq!(body["thinking"], json!({ "type": "adaptive", "display": "summarized" }), "{model}");
            assert_eq!(body["output_config"]["effort"], "high", "{model}");
            assert!(body.get("temperature").is_none(), "{model}");
            assert!(body["thinking"].get("budget_tokens").is_none(), "{model}");
        }
        assert_eq!(body_for("claude-fable-5-2", Reasoning::Maximum)["output_config"]["effort"], "max");
        // Off never sends `disabled`, which several current models reject.
        let off = body_for("claude-opus-5-5", Reasoning::Off);
        assert!(off.get("thinking").is_none());
        assert_eq!(off["output_config"]["effort"], "low");
    }

    #[test]
    fn a_small_output_cap_shrinks_or_drops_the_thinking_budget() {
        let p = provider();
        let mut request = AIRequest::new("claude-opus-4-1");
        request.reasoning = Reasoning::Maximum;
        request.max_tokens = 16_384;
        request.messages = vec![ChatMessage::user("hi")];
        let mut model = p.model("claude-opus-4-1");
        model.max_output = 4_096;
        let body = p.request_body(&request, &model);
        let budget = body["thinking"]["budget_tokens"].as_u64().unwrap();
        assert_eq!(body["max_tokens"], 4_096);
        assert!((1_024..4_096).contains(&budget), "{budget}");
        model.max_output = 1_500;
        let body = p.request_body(&request, &model);
        assert!(body.get("thinking").is_none());
        assert_eq!(body["max_tokens"], 1_500);
    }

    #[test]
    fn older_models_get_a_budget_below_max_tokens() {
        let body = body_for("claude-haiku-4-5", Reasoning::Maximum);
        assert_eq!(body["thinking"]["type"], "enabled");
        let budget = body["thinking"]["budget_tokens"].as_u64().unwrap();
        assert!(budget >= 1_024);
        assert!(body["max_tokens"].as_u64().unwrap() > budget);
        assert!(body.get("output_config").is_none());
        let off = body_for("claude-haiku-4-5", Reasoning::Off);
        assert!(off.get("thinking").is_none());
    }

    #[test]
    fn thinking_blocks_are_replayed_exactly_during_a_tool_loop() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut state = StreamState::default();
        let events = [
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 1 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "Let me " } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "look." } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "sig==" } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "toolu_9", "name": "read_file", "input": {} } }),
            json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{\"path\":" } }),
            json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "\"a.rs\"}" } }),
            json!({ "type": "content_block_stop", "index": 1 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 42 } }),
        ];
        for event in events {
            assert!(!state.handle(&event.to_string(), &tx, "Anthropic").unwrap());
        }
        assert!(state.handle(&json!({ "type": "message_stop" }).to_string(), &tx, "Anthropic").unwrap());
        state.finish(&tx);

        let mut events = Vec::new();
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        let replay = events.iter().find_map(|e| if let AIEvent::State(s) = e { Some(s.clone()) } else { None }).unwrap();
        assert_eq!(replay["anthropic"], json!([
            { "type": "thinking", "thinking": "Let me look.", "signature": "sig==" },
            { "type": "tool_use", "id": "toolu_9", "name": "read_file", "input": { "path": "a.rs" } },
        ]));
        let usage = events.iter().rev().find_map(|e| if let AIEvent::Usage(u) = e { Some(*u) } else { None }).unwrap();
        assert_eq!((usage.input_tokens, usage.cached_tokens, usage.output_tokens), (100, 90, 42));

        // And the next request carries those blocks back untouched.
        let mut assistant = ChatMessage::assistant("");
        assistant.tool_calls = vec![ToolCall { id: "toolu_9".into(), name: "read_file".into(), arguments: "{\"path\":\"a.rs\"}".into() }];
        assistant.state = Some(replay.clone());
        let mut request = AIRequest::new("claude-opus-5-5");
        request.messages = vec![ChatMessage::user("go"), assistant, ChatMessage::tool("toolu_9", "read_file", "fn main() {}")];
        let messages = build_messages(&request);
        assert_eq!(messages[1]["content"], replay["anthropic"]);
        assert_eq!(messages[2]["content"][0]["type"], "tool_result");
    }

    #[test]
    fn parses_tool_input_safely() {
        assert_eq!(tool_input(r#"{"a":1}"#), json!({"a": 1}));
        assert_eq!(tool_input("not json"), json!({}));
        assert_eq!(tool_input("42"), json!({}));
    }
}
