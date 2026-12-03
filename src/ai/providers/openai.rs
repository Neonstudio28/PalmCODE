//! OpenAI chat-completions adapter: the dialect most providers in the
//! catalog speak, and what a custom endpoint is assumed to speak.
//!
//! The configured base URL is assumed to include its version path (for example
//! `https://api.openai.com/v1`), so endpoints are `{base}/models` and
//! `{base}/chat/completions`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::header::HeaderMap;
use reqwest::StatusCode;
use serde_json::{json, Value};

use super::sse::SseDecoder;
use super::AIProvider;
use crate::ai::catalog;
use crate::ai::types::{
    AIError, AIEvent, AIRequest, ChatMessage, EventSink, ModelInfo, Protocol, ProviderConfig,
    ReasoningStyle, Role, TokenUsage, ToolCall, ToolDefinition,
};

pub struct OpenAICompatibleProvider {
    pub config: ProviderConfig,
    pub api_key: String,
    pub http: reqwest::Client,
    pub base: String,
}

impl OpenAICompatibleProvider {
    pub fn new(config: ProviderConfig, api_key: String, http: reqwest::Client, base: String) -> Self {
        Self { config, api_key, http, base }
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.base.trim_end_matches('/'), path)
    }

    fn headers(&self) -> HeaderMap {
        super::headers(&self.config, Protocol::Chat, &self.api_key)
    }

    fn network_error(&self, error: reqwest::Error) -> AIError {
        AIError::Network {
            provider: self.config.name.clone(),
            detail: error.to_string(),
        }
    }

    fn model(&self, id: &str) -> ModelInfo {
        catalog::describe(&self.config, id)
    }

    fn curated_ranks(&self) -> HashMap<String, usize> {
        self.config.models.iter().enumerate().map(|(i, m)| (m.id.clone(), i)).collect()
    }

    fn request_body(&self, request: &AIRequest) -> Value {
        let model = self.model(&request.model);
        let max_tokens = match model.max_output {
            0 => request.max_tokens as u64,
            cap => (request.max_tokens as u64).min(cap),
        };
        let mut body = json!({
            "model": request.model,
            "messages": messages_json(request),
            "max_tokens": max_tokens,
            "stream": true,
            "stream_options": { "include_usage": true },
        });

        if let Some(object) = body.as_object_mut() {
            if let Some(temperature) = request.temperature {
                object.insert("temperature".into(), json!(temperature));
            }

            let tools = tools_json(&request.tools);
            if !tools.is_empty() {
                object.insert("tools".into(), Value::Array(tools));
                object.insert("tool_choice".into(), json!("auto"));
            }

            // Models that reason on their own take no setting; only send an
            // effort to models the catalog says accept one.
            if model.reasoning_style == ReasoningStyle::Effort {
                if let Some(effort) = request.reasoning.effort_for(&model.efforts) {
                    if self.config.catalog == "openrouter" {
                        object.insert("reasoning".into(), json!({ "effort": effort }));
                    } else {
                        object.insert("reasoning_effort".into(), json!(effort));
                    }
                }
            }
        }

        body
    }
}

#[async_trait]
impl AIProvider for OpenAICompatibleProvider {
    fn name(&self) -> &str {
        &self.config.name
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, AIError> {
        if self.base.trim().is_empty() {
            return Err(AIError::Other(
                "Set a base URL for this provider in Settings.".into(),
            ));
        }

        let response = self
            .http
            .get(self.endpoint("/models"))
            .headers(self.headers())
            .send()
            .await
            .map_err(|e| self.network_error(e))?;

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| self.network_error(e))?;

        // Many OpenAI-compatible servers do not expose a models endpoint.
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

        let data = value
            .get("data")
            .and_then(Value::as_array)
            .or_else(|| value.as_array());
        let Some(data) = data else {
            return Err(AIError::Protocol {
                provider: self.config.name.clone(),
                detail: "Model list did not contain a data array.".into(),
            });
        };

        let mut models = Vec::new();
        let mut seen = HashSet::new();
        for item in data {
            let Some(id) = item
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| item.as_str())
            else {
                continue;
            };
            let id = id.trim();
            if id.is_empty() || is_non_chat_model(id) || !seen.insert(id.to_string()) {
                continue;
            }
            models.push(self.model(id));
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

        let body = self.request_body(&request);
        let response = self
            .http
            .post(self.endpoint("/chat/completions"))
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
                        state.handle(&payload, &sink, &self.config.name)?;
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
                    state.handle(&payload, &sink, &self.config.name)?;
                }
            }
        }
        if let Some(payload) = decoder.finish() {
            if !is_done_payload(&payload) {
                state.handle(&payload, &sink, &self.config.name)?;
            }
        }

        state.flush_tools(&sink);
        // Success always ends with exactly one Done event (not sent on errors).
        let _ = sink.send(AIEvent::Done);
        Ok(())
    }
}

/// Convert a Palm request into OpenAI chat messages.
fn messages_json(request: &AIRequest) -> Vec<Value> {
    let mut messages = Vec::with_capacity(request.messages.len() + 1);
    if !request.system.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": request.system }));
    }
    for message in &request.messages {
        if let Some(value) = message_json(message) {
            messages.push(value);
        }
    }
    messages
}

fn message_json(message: &ChatMessage) -> Option<Value> {
    match message.role {
        Role::System | Role::User => {
            let role = if message.role == Role::System { "system" } else { "user" };
            Some(json!({ "role": role, "content": message.content }))
        }
        Role::Assistant => {
            let mut value = json!({
                "role": "assistant",
                "content": if message.content.is_empty() && !message.tool_calls.is_empty() {
                    Value::Null
                } else {
                    Value::String(message.content.clone())
                },
            });
            if !message.tool_calls.is_empty() {
                if let Some(object) = value.as_object_mut() {
                    object.insert(
                        "tool_calls".into(),
                        Value::Array(message.tool_calls.iter().map(tool_call_json).collect()),
                    );
                    // Providers that stream `reasoning_content` (DeepSeek,
                    // Kimi, GLM…) need it back while the tool loop runs.
                    let echoes = message
                        .state
                        .as_ref()
                        .and_then(|s| s.get("reasoning_content"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if echoes {
                        object.insert(
                            "reasoning_content".into(),
                            json!(message.reasoning.clone().unwrap_or_default()),
                        );
                    }
                }
            }
            Some(value)
        }
        Role::Tool => {
            let mut value = json!({
                "role": "tool",
                "content": message.content,
                "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
            });
            if let Some(name) = &message.name {
                if let Some(object) = value.as_object_mut() {
                    object.insert("name".into(), json!(name));
                }
            }
            Some(value)
        }
    }
}

fn tool_call_json(call: &ToolCall) -> Value {
    json!({
        "id": call.id,
        "type": "function",
        "function": { "name": call.name, "arguments": call.arguments },
    })
}

fn tools_json(tools: &[ToolDefinition]) -> Vec<Value> {
    tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                },
            })
        })
        .collect()
}

/// Obvious non-chat models that show up in OpenAI-style model lists.
pub(crate) fn is_non_chat_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "embedding",
        "embed-",
        "whisper",
        "tts",
        "transcribe",
        "moderation",
        "dall-e",
        "sora",
        "rerank",
        "text-to-speech",
        "speech-to-text",
        "-audio",
        "audio-",
        "realtime",
        "-image",
        "image-",
    ];
    MARKERS.iter().any(|marker| id.contains(marker))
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

#[derive(Default)]
struct ToolCallAccumulator {
    calls: BTreeMap<usize, PartialToolCall>,
}

impl ToolCallAccumulator {
    /// Merge one `delta.tool_calls` fragment set, keyed by `index`.
    fn push(&mut self, delta: &Value) {
        let Some(items) = delta.get("tool_calls").and_then(Value::as_array) else {
            return;
        };
        for (position, item) in items.iter().enumerate() {
            let index = item
                .get("index")
                .and_then(Value::as_u64)
                .map(|index| index as usize)
                .unwrap_or(position);
            let entry = self.calls.entry(index).or_default();

            if let Some(id) = item.get("id").and_then(Value::as_str) {
                if !id.is_empty() {
                    entry.id.push_str(id);
                }
            }

            let function = item.get("function");
            if let Some(name) = function
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
            {
                if !name.is_empty() {
                    entry.name.push_str(name);
                }
            }
            if let Some(arguments) = function.and_then(|function| function.get("arguments")) {
                match arguments {
                    Value::String(fragment) => entry.arguments.push_str(fragment),
                    Value::Null => {}
                    other => entry.arguments.push_str(&other.to_string()),
                }
            }
        }
    }

    fn take(&mut self) -> Vec<PartialToolCall> {
        std::mem::take(&mut self.calls).into_values().collect()
    }
}

#[derive(Default)]
struct StreamState {
    tools: ToolCallAccumulator,
    /// The provider streamed its reasoning as `reasoning_content`.
    reasoning_content: bool,
}

impl StreamState {
    fn handle(
        &mut self,
        payload: &str,
        sink: &EventSink,
        provider: &str,
    ) -> Result<(), AIError> {
        if payload.trim().is_empty() {
            return Ok(());
        }

        let value: Value = match serde_json::from_str(payload) {
            Ok(value) => value,
            Err(error) => {
                let _ = sink.send(AIEvent::Warning(format!(
                    "Ignoring malformed stream chunk: {error}"
                )));
                return Ok(());
            }
        };

        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Unknown provider error");
            return Err(AIError::Protocol {
                provider: provider.to_string(),
                detail: message.to_string(),
            });
        }

        if let Some(usage) = value.get("usage").and_then(usage_from) {
            let _ = sink.send(AIEvent::Usage(usage));
        }

        let Some(choice) = value.pointer("/choices/0") else {
            return Ok(());
        };

        if let Some(delta) = choice.get("delta") {
            if let Some(text) = delta.get("content").and_then(Value::as_str) {
                if !text.is_empty() {
                    let _ = sink.send(AIEvent::TextDelta(text.to_string()));
                }
            }

            let native = delta.get("reasoning_content").and_then(Value::as_str);
            let reasoning = native.or_else(|| delta.get("reasoning").and_then(Value::as_str));
            if let Some(reasoning) = reasoning {
                if !reasoning.is_empty() {
                    if native.is_some() && !self.reasoning_content {
                        self.reasoning_content = true;
                        let _ = sink.send(AIEvent::State(json!({ "reasoning_content": true })));
                    }
                    let _ = sink.send(AIEvent::ReasoningDelta(reasoning.to_string()));
                }
            }

            self.tools.push(delta);
        }

        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            if !reason.is_empty() {
                self.flush_tools(sink);
            }
        }

        Ok(())
    }

    fn flush_tools(&mut self, sink: &EventSink) {
        for partial in self.tools.take() {
            if partial.name.trim().is_empty() {
                let _ = sink.send(AIEvent::Warning(
                    "Model returned a tool call without a name; ignoring it.".into(),
                ));
                continue;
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
    }
}

fn usage_from(value: &Value) -> Option<TokenUsage> {
    let input = value
        .get("prompt_tokens")
        .or_else(|| value.get("input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completion = value
        .get("completion_tokens")
        .or_else(|| value.get("output_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning = value
        .pointer("/completion_tokens_details/reasoning_tokens")
        .or_else(|| value.pointer("/output_tokens_details/reasoning_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached = value
        .pointer("/prompt_tokens_details/cached_tokens")
        .or_else(|| value.pointer("/input_tokens_details/cached_tokens"))
        .or_else(|| value.get("prompt_cache_hit_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    // OpenAI's completion_tokens already includes reasoning tokens.
    let output = completion.saturating_sub(reasoning);

    if input == 0 && output == 0 && reasoning == 0 {
        None
    } else {
        Some(TokenUsage {
            input_tokens: input,
            output_tokens: output,
            reasoning_tokens: reasoning,
            cached_tokens: cached,
        })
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
    use crate::ai::types::Reasoning;

    fn tool(name: &str, arguments: &str) -> ToolCall {
        ToolCall {
            id: "call_1".into(),
            name: name.into(),
            arguments: arguments.into(),
        }
    }

    #[test]
    fn maps_system_tool_calls_and_tool_results() {
        let mut assistant = ChatMessage::assistant("");
        assistant.tool_calls = vec![tool("read_file", r#"{"path":"src/main.rs"}"#)];

        let request = AIRequest {
            model: "gpt-5.1".into(),
            system: "Be concise.".into(),
            messages: vec![
                ChatMessage::user("Read the file."),
                assistant,
                ChatMessage::tool("call_1", "read_file", "fn main() {}"),
            ],
            tools: vec![ToolDefinition {
                name: "read_file".into(),
                description: "Read a file".into(),
                parameters: json!({"type": "object", "properties": {}}),
            }],
            reasoning: Reasoning::Off,
            temperature: None,
            max_tokens: 1_024,
        };

        let messages = messages_json(&request);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[2]["role"], "assistant");
        assert_eq!(messages[2]["content"], Value::Null);
        assert_eq!(messages[2]["tool_calls"][0]["id"], "call_1");
        assert_eq!(messages[2]["tool_calls"][0]["type"], "function");
        assert_eq!(
            messages[2]["tool_calls"][0]["function"]["arguments"],
            r#"{"path":"src/main.rs"}"#
        );
        assert_eq!(messages[3]["role"], "tool");
        assert_eq!(messages[3]["tool_call_id"], "call_1");
        assert_eq!(messages[3]["content"], "fn main() {}");
    }

    #[test]
    fn assembles_streamed_tool_call_fragments() {
        let mut accumulator = ToolCallAccumulator::default();
        accumulator.push(&json!({
            "tool_calls": [{
                "index": 0,
                "id": "call_",
                "function": { "name": "read_", "arguments": "{\"pa" }
            }]
        }));
        accumulator.push(&json!({
            "tool_calls": [{
                "index": 0,
                "id": "42",
                "function": { "name": "file", "arguments": "th\":\"a.rs\"}" }
            }]
        }));

        let calls = accumulator.take();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_42");
        assert_eq!(calls[0].name, "read_file");
        assert_eq!(calls[0].arguments, r#"{"path":"a.rs"}"#);
    }

    #[test]
    fn parses_openai_usage() {
        let usage = usage_from(&json!({
            "prompt_tokens": 100,
            "completion_tokens": 40,
            "completion_tokens_details": { "reasoning_tokens": 15 }
        }))
        .expect("usage");
        assert_eq!(usage.input_tokens, 100);
        assert_eq!(usage.output_tokens, 25);
        assert_eq!(usage.reasoning_tokens, 15);
    }

    #[test]
    fn ignores_obvious_non_chat_models() {
        assert!(is_non_chat_model("text-embedding-3-small"));
        assert!(is_non_chat_model("whisper-1"));
        assert!(is_non_chat_model("gpt-4o-audio-preview"));
        assert!(!is_non_chat_model("gpt-5.1"));
        assert!(!is_non_chat_model("deepseek-chat"));
    }
}
