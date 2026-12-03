//! OpenAI Responses API adapter (OpenAI itself, Azure OpenAI, and the gateway
//! models that are served in this shape).
//!
//! The base URL includes its version path (`https://api.openai.com/v1`), so
//! endpoints are `{base}/models` and `{base}/responses`. Requests are
//! stateless (`store: false`): the conversation is sent each time and the
//! model's own output items, encrypted reasoning included, are replayed
//! unchanged while a tool loop runs.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::StatusCode;
use serde_json::{json, Value};

use super::sse::SseDecoder;
use super::AIProvider;
use crate::ai::catalog;
use crate::ai::types::{
    AIError, AIEvent, AIRequest, EventSink, ModelInfo, Protocol, ProviderConfig, ReasoningStyle, Role,
    TokenUsage, ToolCall,
};

pub struct ResponsesProvider {
    pub config: ProviderConfig,
    pub api_key: String,
    pub http: reqwest::Client,
    pub base: String,
}

impl ResponsesProvider {
    pub fn new(config: ProviderConfig, api_key: String, http: reqwest::Client, base: String) -> Self {
        Self { config, api_key, http, base }
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.base.trim_end_matches('/'), path)
    }

    fn network_error(&self, error: reqwest::Error) -> AIError {
        AIError::Network { provider: self.config.name.clone(), detail: error.to_string() }
    }

    fn request_body(&self, request: &AIRequest) -> Value {
        let model = catalog::describe(&self.config, &request.model);
        let max_tokens = match model.max_output {
            0 => request.max_tokens as u64,
            cap => (request.max_tokens as u64).min(cap),
        };
        let mut body = json!({
            "model": request.model,
            "input": input_items(request),
            "stream": true,
            "store": false,
            "max_output_tokens": max_tokens,
        });
        let Some(object) = body.as_object_mut() else {
            return body;
        };

        let system = system_text(request);
        if !system.is_empty() {
            object.insert("instructions".into(), json!(system));
        }

        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "type": "function",
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                    })
                })
                .collect();
            object.insert("tools".into(), Value::Array(tools));
            object.insert("tool_choice".into(), json!("auto"));
        }

        if model.supports_reasoning {
            let mut reasoning = json!({ "summary": "auto" });
            if model.reasoning_style == ReasoningStyle::Effort {
                if let Some(effort) = request.reasoning.effort_for(&model.efforts) {
                    reasoning["effort"] = json!(effort);
                }
            }
            object.insert("reasoning".into(), reasoning);
            // Without server-side storage, reasoning has to travel with us.
            object.insert("include".into(), json!(["reasoning.encrypted_content"]));
        } else if let Some(temperature) = request.temperature {
            object.insert("temperature".into(), json!(temperature));
        }

        body
    }
}

#[async_trait]
impl AIProvider for ResponsesProvider {
    fn name(&self) -> &str {
        &self.config.name
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, AIError> {
        let response = self
            .http
            .get(self.endpoint("/models"))
            .headers(super::headers(&self.config, Protocol::Responses, &self.api_key))
            .send()
            .await
            .map_err(|e| self.network_error(e))?;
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

        let ranks: HashMap<&str, usize> =
            self.config.models.iter().enumerate().map(|(i, m)| (m.id.as_str(), i)).collect();
        let mut seen = HashSet::new();
        let mut models: Vec<ModelInfo> = data
            .iter()
            .filter_map(|item| item.get("id").and_then(Value::as_str))
            .map(str::trim)
            .filter(|id| !id.is_empty() && !super::openai::is_non_chat_model(id) && seen.insert(id.to_string()))
            .map(|id| catalog::describe(&self.config, id))
            .collect();
        models.sort_by_key(|m| ranks.get(m.id.as_str()).copied().unwrap_or(usize::MAX));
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

        let body = self.request_body(&request);
        let response = self
            .http
            .post(self.endpoint("/responses"))
            .headers(super::headers(&self.config, Protocol::Responses, &self.api_key))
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
        let mut pending: Vec<u8> = Vec::new();
        let mut state = StreamState::default();

        'stream: loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AIError::Cancelled);
            }
            match stream.next().await {
                Some(Ok(bytes)) => {
                    pending.extend_from_slice(&bytes);
                    let text = take_utf8(&mut pending);
                    for payload in decoder.push(&text) {
                        if state.handle(&payload, &sink, &self.config.name)? {
                            break 'stream;
                        }
                    }
                }
                Some(Err(error)) => return Err(self.network_error(error)),
                None => break,
            }
        }
        if let Some(payload) = decoder.finish() {
            let _ = state.handle(&payload, &sink, &self.config.name)?;
        }

        state.finish(&sink);
        Ok(())
    }
}

/// The longest valid UTF-8 prefix; a split codepoint waits for the next chunk.
fn take_utf8(pending: &mut Vec<u8>) -> String {
    match std::str::from_utf8(pending) {
        Ok(text) => {
            let text = text.to_string();
            pending.clear();
            text
        }
        Err(error) => {
            let valid = error.valid_up_to();
            let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
            if error.error_len().is_some() {
                // Genuinely invalid bytes: drop them rather than stall.
                pending.clear();
            } else {
                pending.drain(..valid);
            }
            text
        }
    }
}

fn system_text(request: &AIRequest) -> String {
    let mut parts = Vec::new();
    if !request.system.trim().is_empty() {
        parts.push(request.system.trim().to_string());
    }
    for message in &request.messages {
        if message.role == Role::System && !message.content.trim().is_empty() && message.content.trim() != request.system.trim() {
            parts.push(message.content.trim().to_string());
        }
    }
    parts.join("\n\n")
}

/// Convert Palm messages to Responses input items.
fn input_items(request: &AIRequest) -> Vec<Value> {
    let mut items = Vec::new();
    for message in &request.messages {
        match message.role {
            Role::System => {}
            Role::User => {
                if !message.content.is_empty() {
                    items.push(json!({ "role": "user", "content": message.content }));
                }
            }
            Role::Assistant => {
                // This turn's own output items, exactly as the model sent them.
                if let Some(own) = message.state.as_ref().and_then(|s| s.get("responses")).and_then(Value::as_array) {
                    items.extend(own.iter().cloned());
                    continue;
                }
                if !message.content.is_empty() {
                    items.push(json!({ "role": "assistant", "content": message.content }));
                }
                for call in &message.tool_calls {
                    items.push(json!({
                        "type": "function_call",
                        "call_id": call.id,
                        "name": call.name,
                        "arguments": call.arguments,
                    }));
                }
            }
            Role::Tool => {
                items.push(json!({
                    "type": "function_call_output",
                    "call_id": message.tool_call_id.clone().unwrap_or_default(),
                    "output": message.content,
                }));
            }
        }
    }
    items
}

fn http_error(provider: &str, status: StatusCode, body: &str) -> AIError {
    AIError::Http {
        provider: provider.to_string(),
        status: status.as_u16(),
        detail: body.trim().chars().take(2_048).collect(),
    }
}

#[derive(Default)]
struct StreamState {
    /// Completed output items, kept to replay on the next request.
    items: Vec<Value>,
    done: bool,
}

impl StreamState {
    /// Handle one event. Returns `true` when the response is complete.
    fn handle(&mut self, payload: &str, sink: &EventSink, provider: &str) -> Result<bool, AIError> {
        let payload = payload.trim();
        if payload.is_empty() || payload == "[DONE]" {
            return Ok(payload == "[DONE]");
        }
        let value: Value = match serde_json::from_str(payload) {
            Ok(value) => value,
            Err(error) => {
                let _ = sink.send(AIEvent::Warning(format!("Ignoring malformed stream chunk: {error}")));
                return Ok(false);
            }
        };

        match value.get("type").and_then(Value::as_str).unwrap_or("") {
            "response.output_text.delta" => {
                if let Some(delta) = value.get("delta").and_then(Value::as_str) {
                    if !delta.is_empty() {
                        let _ = sink.send(AIEvent::TextDelta(delta.to_string()));
                    }
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                if let Some(delta) = value.get("delta").and_then(Value::as_str) {
                    if !delta.is_empty() {
                        let _ = sink.send(AIEvent::ReasoningDelta(delta.to_string()));
                    }
                }
            }
            "response.reasoning_summary_part.done" => {
                // Separate one summary paragraph from the next.
                let _ = sink.send(AIEvent::ReasoningDelta("\n\n".to_string()));
            }
            "response.output_item.done" => {
                if let Some(item) = value.get("item") {
                    if item.get("type").and_then(Value::as_str) == Some("function_call") {
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("").trim();
                        if name.is_empty() {
                            let _ = sink.send(AIEvent::Warning(
                                "Model returned a tool call without a name; ignoring it.".into(),
                            ));
                        } else {
                            let id = item
                                .get("call_id")
                                .and_then(Value::as_str)
                                .filter(|id| !id.is_empty())
                                .map(str::to_string)
                                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                            let arguments = item
                                .get("arguments")
                                .and_then(Value::as_str)
                                .filter(|a| !a.trim().is_empty())
                                .unwrap_or("{}");
                            let _ = sink.send(AIEvent::ToolCall(ToolCall {
                                id,
                                name: name.to_string(),
                                arguments: arguments.to_string(),
                            }));
                        }
                    }
                    self.items.push(item.clone());
                }
            }
            "response.completed" | "response.incomplete" => {
                if let Some(usage) = value.pointer("/response/usage").and_then(usage_from) {
                    let _ = sink.send(AIEvent::Usage(usage));
                }
                if let Some(reason) = value.pointer("/response/incomplete_details/reason").and_then(Value::as_str) {
                    let note = match reason {
                        "max_output_tokens" => "The reply was cut off at the output limit.".to_string(),
                        "content_filter" => format!("{provider} stopped the reply: content filter."),
                        other => format!("{provider} stopped the reply early: {other}."),
                    };
                    let _ = sink.send(AIEvent::Warning(note));
                }
                return Ok(true);
            }
            "response.failed" => {
                let message = value
                    .pointer("/response/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("The response failed.");
                return Err(AIError::Protocol { provider: provider.to_string(), detail: message.to_string() });
            }
            "error" => {
                let message = value
                    .get("message")
                    .or_else(|| value.pointer("/error/message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown provider error");
                return Err(AIError::Protocol { provider: provider.to_string(), detail: message.to_string() });
            }
            _ => {}
        }
        Ok(false)
    }

    fn finish(&mut self, sink: &EventSink) {
        if self.done {
            return;
        }
        let items = replayable(std::mem::take(&mut self.items));
        if !items.is_empty() {
            let _ = sink.send(AIEvent::State(json!({ "responses": items })));
        }
        let _ = sink.send(AIEvent::Done);
        self.done = true;
    }
}

/// Output items in the form they can be sent back as input. Reasoning travels
/// as encrypted content; a reasoning item without it cannot be resolved by a
/// stateless request, so it is dropped, and the ids that would point at it
/// are dropped with it.
fn replayable(items: Vec<Value>) -> Vec<Value> {
    let is_reasoning = |item: &Value| item.get("type").and_then(Value::as_str) == Some("reasoning");
    let unreadable = |item: &Value| {
        is_reasoning(item) && item.get("encrypted_content").and_then(Value::as_str).unwrap_or("").is_empty()
    };
    if !items.iter().any(unreadable) {
        return items;
    }
    items
        .into_iter()
        .filter(|item| !is_reasoning(item))
        .map(|mut item| {
            if let Some(object) = item.as_object_mut() {
                object.remove("id");
            }
            item
        })
        .collect()
}

fn usage_from(value: &Value) -> Option<TokenUsage> {
    let input = value.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let total_output = value.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    let reasoning = value
        .pointer("/output_tokens_details/reasoning_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached = value
        .pointer("/input_tokens_details/cached_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if input == 0 && total_output == 0 {
        return None;
    }
    Some(TokenUsage {
        input_tokens: input,
        // output_tokens already includes reasoning tokens.
        output_tokens: total_output.saturating_sub(reasoning),
        reasoning_tokens: reasoning,
        cached_tokens: cached,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::types::{ChatMessage, Reasoning, ToolDefinition};
    use std::collections::BTreeMap;

    fn provider() -> ResponsesProvider {
        let config = catalog::provider("openai").unwrap().config(BTreeMap::new());
        let base = config.base_url.clone();
        ResponsesProvider::new(config, "k".into(), reqwest::Client::new(), base)
    }

    fn drain(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AIEvent>) -> Vec<AIEvent> {
        let mut out = Vec::new();
        while let Ok(event) = rx.try_recv() {
            out.push(event);
        }
        out
    }

    #[test]
    fn builds_a_stateless_request_with_tools_and_effort() {
        let p = provider();
        let model = p.config.models.iter().find(|m| m.supports_reasoning && m.supports_tools).unwrap().id.clone();
        let mut request = AIRequest::new(model.clone());
        request.system = "Be brief.".into();
        request.reasoning = Reasoning::Low;
        request.messages = vec![ChatMessage::system("Be brief."), ChatMessage::user("hi")];
        request.tools = vec![ToolDefinition {
            name: "read_file".into(),
            description: "Read".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }];
        let body = p.request_body(&request);
        assert_eq!(body["model"], model);
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        assert_eq!(body["instructions"], "Be brief.");
        assert_eq!(body["input"], json!([{ "role": "user", "content": "hi" }]));
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["name"], "read_file");
        assert_eq!(body["reasoning"]["effort"], "low");
        assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
        assert!(body.get("temperature").is_none());
        assert!(body.get("messages").is_none());
    }

    #[test]
    fn replays_tool_calls_and_results_as_items() {
        let mut request = AIRequest::new("m");
        let mut assistant = ChatMessage::assistant("");
        assistant.tool_calls = vec![ToolCall { id: "call_1".into(), name: "read_file".into(), arguments: "{\"path\":\"a\"}".into() }];
        request.messages = vec![ChatMessage::user("go"), assistant, ChatMessage::tool("call_1", "read_file", "contents")];
        let items = input_items(&request);
        assert_eq!(items[1]["type"], "function_call");
        assert_eq!(items[1]["call_id"], "call_1");
        assert_eq!(items[2], json!({ "type": "function_call_output", "call_id": "call_1", "output": "contents" }));
    }

    #[test]
    fn replays_the_models_own_items_when_it_has_them() {
        let mut request = AIRequest::new("m");
        let mut assistant = ChatMessage::assistant("ignored");
        assistant.state = Some(json!({ "responses": [
            { "type": "reasoning", "encrypted_content": "abc", "summary": [] },
            { "type": "function_call", "call_id": "call_1", "name": "t", "arguments": "{}" },
        ]}));
        request.messages = vec![assistant];
        let items = input_items(&request);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["encrypted_content"], "abc");
    }

    #[test]
    fn decodes_a_streamed_response() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut state = StreamState::default();
        let events = [
            json!({ "type": "response.created", "response": {} }),
            json!({ "type": "response.reasoning_summary_text.delta", "delta": "Thinking" }),
            json!({ "type": "response.output_item.done", "item": { "type": "reasoning", "id": "rs_1", "encrypted_content": "enc", "summary": [] } }),
            json!({ "type": "response.output_text.delta", "delta": "Hel" }),
            json!({ "type": "response.output_text.delta", "delta": "lo" }),
            json!({ "type": "response.function_call_arguments.delta", "delta": "{\"pa" }),
            json!({ "type": "response.output_item.done", "item": { "type": "function_call", "id": "fc_1", "status": "completed", "call_id": "call_9", "name": "read_file", "arguments": "{\"path\":\"a.rs\"}" } }),
        ];
        for event in events {
            assert!(!state.handle(&event.to_string(), &tx, "OpenAI").unwrap());
        }
        let done = json!({ "type": "response.completed", "response": { "usage": {
            "input_tokens": 100, "output_tokens": 50,
            "input_tokens_details": { "cached_tokens": 40 },
            "output_tokens_details": { "reasoning_tokens": 30 },
        }}});
        assert!(state.handle(&done.to_string(), &tx, "OpenAI").unwrap());
        state.finish(&tx);

        let events = drain(&mut rx);
        let text: String = events.iter().filter_map(|e| if let AIEvent::TextDelta(t) = e { Some(t.as_str()) } else { None }).collect();
        assert_eq!(text, "Hello");
        assert!(events.iter().any(|e| matches!(e, AIEvent::ReasoningDelta(t) if t == "Thinking")));
        let call = events.iter().find_map(|e| if let AIEvent::ToolCall(c) = e { Some(c.clone()) } else { None }).unwrap();
        assert_eq!((call.id.as_str(), call.name.as_str(), call.arguments.as_str()), ("call_9", "read_file", "{\"path\":\"a.rs\"}"));
        let usage = events.iter().find_map(|e| if let AIEvent::Usage(u) = e { Some(*u) } else { None }).unwrap();
        assert_eq!(usage, TokenUsage { input_tokens: 100, output_tokens: 20, reasoning_tokens: 30, cached_tokens: 40 });
        let state = events.iter().find_map(|e| if let AIEvent::State(s) = e { Some(s.clone()) } else { None }).unwrap();
        let items = state["responses"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["encrypted_content"], "enc");
        assert_eq!(items[0]["id"], "rs_1");
        assert_eq!(items[1]["id"], "fc_1");
        assert!(matches!(events.last(), Some(AIEvent::Done)));
    }

    #[test]
    fn reasoning_that_cannot_be_replayed_is_dropped_with_its_ids() {
        let items = replayable(vec![
            json!({ "type": "reasoning", "id": "rs_1", "summary": [] }),
            json!({ "type": "function_call", "id": "fc_1", "call_id": "call_1", "name": "t", "arguments": "{}" }),
        ]);
        assert_eq!(items, vec![json!({ "type": "function_call", "call_id": "call_1", "name": "t", "arguments": "{}" })]);
    }

    #[test]
    fn surfaces_stream_errors() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut state = StreamState::default();
        let failed = json!({ "type": "response.failed", "response": { "error": { "message": "quota exceeded" } } });
        let error = state.handle(&failed.to_string(), &tx, "OpenAI").unwrap_err();
        assert!(error.detail().unwrap().contains("quota exceeded"));
    }

    #[test]
    fn split_codepoints_wait_for_the_next_chunk() {
        let bytes = "héllo".as_bytes();
        let mut pending = bytes[..2].to_vec();
        assert_eq!(take_utf8(&mut pending), "h");
        pending.extend_from_slice(&bytes[2..]);
        assert_eq!(take_utf8(&mut pending), "éllo");
        assert!(pending.is_empty());
    }
}
