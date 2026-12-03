//! Google Gemini `generateContent` adapter.
//!
//! The configured base URL is assumed to include its version path
//! (`https://generativelanguage.googleapis.com/v1beta`), so endpoints are
//! `{base}/models` and `{base}/models/{model}:streamGenerateContent`.

use std::collections::{HashMap, HashSet};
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
    AIError, AIEvent, AIRequest, EventSink, ModelInfo, ProviderConfig, Protocol, Reasoning,
    ReasoningStyle, Role, TokenUsage, ToolCall, ToolDefinition,
};

pub struct GeminiProvider {
    pub config: ProviderConfig,
    pub api_key: String,
    pub http: reqwest::Client,
    pub base: String,
}

impl GeminiProvider {
    pub fn new(config: ProviderConfig, api_key: String, http: reqwest::Client, base: String) -> Self {
        Self { config, api_key, http, base }
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.base.trim_end_matches('/'), path)
    }

    fn headers(&self) -> HeaderMap {
        // The key goes in a header, never in the `?key=` query string.
        super::headers(&self.config, Protocol::Google, &self.api_key)
    }

    fn network_error(&self, error: reqwest::Error) -> AIError {
        AIError::Network {
            provider: self.config.name.clone(),
            detail: error.to_string(),
        }
    }

    fn enrich(&self, id: &str, display_name: Option<&str>) -> ModelInfo {
        let mut model = catalog::describe(&self.config, id);
        model.id = id.to_string();
        if let Some(name) = display_name.map(str::trim).filter(|name| !name.is_empty()) {
            if !model.builtin {
                model.name = name.to_string();
            }
        }
        model
    }

    fn model(&self, id: &str) -> ModelInfo {
        self.enrich(id, None)
    }

    fn curated_ranks(&self) -> HashMap<String, usize> {
        self.config.models.iter().enumerate().map(|(i, m)| (m.id.clone(), i)).collect()
    }

    fn request_body(&self, request: &AIRequest) -> Value {
        let mut body = json!({
            "contents": build_contents(request),
        });

        if let Some(object) = body.as_object_mut() {
            let system = system_text(request);
            if !system.is_empty() {
                object.insert(
                    "systemInstruction".into(),
                    json!({ "parts": [{ "text": system }] }),
                );
            }

            let model = self.model(&request.model);
            let max_tokens = match model.max_output {
                0 => request.max_tokens as u64,
                cap => (request.max_tokens as u64).min(cap),
            };
            let mut generation = json!({ "maxOutputTokens": max_tokens });
            if let Some(config) = generation.as_object_mut() {
                if let Some(temperature) = request.temperature {
                    config.insert("temperature".into(), json!(temperature));
                }
                if let Some(thinking) = thinking_config(request, &model) {
                    config.insert("thinkingConfig".into(), thinking);
                }
            }
            object.insert("generationConfig".into(), generation);

            let declarations = function_declarations(&request.tools);
            if !declarations.is_empty() {
                object.insert(
                    "tools".into(),
                    json!([{ "functionDeclarations": declarations }]),
                );
            }
        }

        body
    }
}

#[async_trait]
impl AIProvider for GeminiProvider {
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
        let mut page_token: Option<String> = None;

        for _ in 0..10 {
            let mut request = self
                .http
                .get(self.endpoint("/models"))
                .headers(self.headers())
                .query(&[("pageSize", 1_000u32)]);
            if let Some(token) = &page_token {
                request = request.query(&[("pageToken", token)]);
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
            let Some(list) = value.get("models").and_then(Value::as_array) else {
                return Err(AIError::Protocol {
                    provider: self.config.name.clone(),
                    detail: "Model list did not contain a models array.".into(),
                });
            };

            for item in list {
                let Some(name) = item.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let id = name.strip_prefix("models/").unwrap_or(name).trim();
                if id.is_empty() || is_non_chat_model(id) || !seen.insert(id.to_string()) {
                    continue;
                }

                let methods = item
                    .get("supportedGenerationMethods")
                    .and_then(Value::as_array);
                if let Some(methods) = methods {
                    let supports_generate = methods
                        .iter()
                        .any(|method| method.as_str() == Some("generateContent"));
                    if !methods.is_empty() && !supports_generate {
                        continue;
                    }
                }

                let display_name = item.get("displayName").and_then(Value::as_str);
                let mut model = self.enrich(id, display_name);

                if let Some(context) = item.get("inputTokenLimit").and_then(Value::as_u64) {
                    if context > 0 {
                        model.context_window = context;
                    }
                }
                if let Some(output) = item.get("outputTokenLimit").and_then(Value::as_u64) {
                    if output > 0 {
                        model.max_output = output;
                    }
                }
                if supports_thinking(id) {
                    model.supports_reasoning = true;
                    model.reasoning_style = ReasoningStyle::GeminiThinking;
                }

                models.push(model);
            }

            match value.get("nextPageToken").and_then(Value::as_str) {
                Some(token) if !token.is_empty() => page_token = Some(token.to_string()),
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

        let model = request.model.trim().trim_start_matches("models/");
        if model.is_empty() {
            return Err(AIError::Other("Choose a Gemini model first.".into()));
        }

        let body = self.request_body(&request);
        let url = self.endpoint(&format!("/models/{model}:streamGenerateContent"));
        let response = self
            .http
            .post(url)
            .headers(self.headers())
            .query(&[("alt", "sse")])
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

        state.finish(&sink);
        Ok(())
    }
}

/// Gemini 3 and later take a thinking level; 2.5 takes a token budget.
fn thinking_config(request: &AIRequest, model: &ModelInfo) -> Option<Value> {
    if !model.supports_reasoning {
        return None;
    }
    if !model.efforts.is_empty() {
        // These models cannot stop thinking, so Off asks for the least.
        let level = match request.reasoning {
            Reasoning::Off => Reasoning::Low,
            level => level,
        };
        let effort = level.effort_for(&model.efforts)?;
        return Some(json!({ "thinkingLevel": effort, "includeThoughts": request.reasoning != Reasoning::Off }));
    }
    if request.reasoning == Reasoning::Off {
        return None;
    }
    Some(json!({ "thinkingBudget": request.reasoning.token_budget(), "includeThoughts": true }))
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
struct OutContent {
    role: &'static str,
    parts: Vec<Value>,
}

/// Convert Palm messages to Gemini `contents`. Adjacent messages with the same
/// role are merged, which is important for parallel tool results.
fn build_contents(request: &AIRequest) -> Vec<Value> {
    let mut contents: Vec<OutContent> = Vec::new();

    for message in &request.messages {
        match message.role {
            Role::System => {}
            Role::User => {
                push_parts(&mut contents, "user", text_parts(&message.content));
            }
            Role::Assistant => {
                // This turn's own parts, thought signatures included.
                if let Some(own) = message.state.as_ref().and_then(|s| s.get("google")).and_then(Value::as_array) {
                    push_parts(&mut contents, "model", own.clone());
                    continue;
                }
                let mut parts = Vec::new();
                if !message.content.is_empty() {
                    parts.push(json!({ "text": message.content }));
                }
                for call in &message.tool_calls {
                    parts.push(json!({
                        "functionCall": {
                            "name": call.name,
                            "args": function_args(&call.arguments),
                        },
                    }));
                }
                push_parts(&mut contents, "model", parts);
            }
            Role::Tool => {
                let name = message
                    .name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| "tool".to_string());
                let part = json!({
                    "functionResponse": {
                        "name": name,
                        "response": { "result": message.content },
                    },
                });
                push_parts(&mut contents, "user", vec![part]);
            }
        }
    }

    contents
        .into_iter()
        .map(|content| json!({ "role": content.role, "parts": content.parts }))
        .collect()
}

fn push_parts(contents: &mut Vec<OutContent>, role: &'static str, parts: Vec<Value>) {
    if parts.is_empty() {
        return;
    }
    if let Some(last) = contents.last_mut() {
        if last.role == role {
            last.parts.extend(parts);
            return;
        }
    }
    contents.push(OutContent { role, parts });
}

fn text_parts(text: &str) -> Vec<Value> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![json!({ "text": text })]
    }
}

fn function_args(arguments: &str) -> Value {
    match serde_json::from_str::<Value>(arguments) {
        Ok(value @ Value::Object(_)) => value,
        _ => json!({}),
    }
}

fn function_declarations(tools: &[ToolDefinition]) -> Vec<Value> {
    tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.parameters,
            })
        })
        .collect()
}

fn supports_thinking(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.contains("thinking") || id.contains("2.5") || id.contains("gemini-3")
}

/// Obvious non-chat entries that appear in Google's model list.
fn is_non_chat_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "embedding",
        "embed",
        "aqa",
        "imagen",
        "veo",
        "tts",
        "whisper",
        "native-audio",
        "live-",
        "image",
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

#[derive(Default)]
struct StreamState {
    usage: TokenUsage,
    /// The model's parts as received, to send back while tools run.
    parts: Vec<Value>,
    /// A part carried a thought signature, so the turn must be replayed whole.
    signed: bool,
    done: bool,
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

        if let Some(block_reason) = value
            .pointer("/promptFeedback/blockReason")
            .and_then(Value::as_str)
        {
            return Err(AIError::Other(format!(
                "{provider} blocked the request: {block_reason}"
            )));
        }

        if let Some(usage) = value.get("usageMetadata").and_then(usage_from) {
            self.usage = usage;
            let _ = sink.send(AIEvent::Usage(usage));
        }

        let Some(candidate) = value
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|candidates| candidates.first())
        else {
            return Ok(());
        };

        if let Some(parts) = candidate
            .pointer("/content/parts")
            .and_then(Value::as_array)
        {
            for part in parts {
                self.keep(part);
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        let thought = part
                            .get("thought")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let event = if thought {
                            AIEvent::ReasoningDelta(text.to_string())
                        } else {
                            AIEvent::TextDelta(text.to_string())
                        };
                        let _ = sink.send(event);
                    }
                }

                if let Some(call) = part.get("functionCall") {
                    let Some(name) = call
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                    else {
                        let _ = sink.send(AIEvent::Warning(
                            "Model returned a tool call without a name; ignoring it.".into(),
                        ));
                        continue;
                    };

                    let arguments = match call.get("args") {
                        Some(Value::String(raw)) => raw.clone(),
                        Some(args) => serde_json::to_string(args).unwrap_or_else(|_| "{}".into()),
                        None => "{}".to_string(),
                    };
                    let _ = sink.send(AIEvent::ToolCall(ToolCall {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: name.to_string(),
                        arguments,
                    }));
                }
            }
        }

        Ok(())
    }

    /// Keep a part for replay. Streamed text arrives in fragments, so adjacent
    /// text of the same kind is joined; a part carrying a thought signature is
    /// kept whole, because the signature must go back on that exact part.
    fn keep(&mut self, part: &Value) {
        let signed = part.get("thoughtSignature").is_some();
        if signed {
            self.signed = true;
        }
        let thought = part.get("thought").and_then(Value::as_bool).unwrap_or(false);
        if let (false, Some(text)) = (signed, part.get("text").and_then(Value::as_str)) {
            if let Some(last) = self.parts.last_mut() {
                let same = last.get("thoughtSignature").is_none()
                    && last.get("functionCall").is_none()
                    && last.get("thought").and_then(Value::as_bool).unwrap_or(false) == thought;
                if let (true, Some(so_far)) = (same, last.get("text").and_then(Value::as_str)) {
                    last["text"] = json!(format!("{so_far}{text}"));
                    return;
                }
            }
        }
        self.parts.push(part.clone());
    }

    fn finish(&mut self, sink: &EventSink) {
        if self.done {
            return;
        }
        // Only signed turns need verbatim replay; plain turns rebuild fine.
        if self.signed {
            let _ = sink.send(AIEvent::State(json!({ "google": std::mem::take(&mut self.parts) })));
        }
        let _ = sink.send(AIEvent::Done);
        self.done = true;
    }
}

fn usage_from(value: &Value) -> Option<TokenUsage> {
    let input = value
        .get("promptTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = value
        .get("candidatesTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning = value
        .get("thoughtsTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    if input == 0 && output == 0 && reasoning == 0 {
        None
    } else {
        Some(TokenUsage {
            input_tokens: input,
            output_tokens: output,
            reasoning_tokens: reasoning,
            cached_tokens: value.get("cachedContentTokenCount").and_then(Value::as_u64).unwrap_or(0),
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
    use crate::ai::types::ChatMessage;

    #[test]
    fn maps_function_calls_and_responses() {
        let mut assistant = ChatMessage::assistant("");
        assistant.tool_calls = vec![ToolCall {
            id: "ignored".into(),
            name: "read_file".into(),
            arguments: r#"{"path":"src/main.rs"}"#.into(),
        }];

        let request = AIRequest {
            model: "gemini-2.5-pro".into(),
            system: "Be terse.".into(),
            messages: vec![
                ChatMessage::user("Read the file."),
                assistant,
                ChatMessage::tool("ignored", "read_file", "fn main() {}"),
            ],
            tools: Vec::new(),
            reasoning: Reasoning::Off,
            temperature: None,
            max_tokens: 1_024,
        };

        let contents = build_contents(&request);
        assert_eq!(contents.len(), 3);
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(
            contents[1]["parts"][0]["functionCall"]["name"],
            "read_file"
        );
        assert_eq!(
            contents[1]["parts"][0]["functionCall"]["args"]["path"],
            "src/main.rs"
        );
        assert_eq!(contents[2]["role"], "user");
        assert_eq!(
            contents[2]["parts"][0]["functionResponse"]["name"],
            "read_file"
        );
        assert_eq!(
            contents[2]["parts"][0]["functionResponse"]["response"]["result"],
            "fn main() {}"
        );
    }

    #[test]
    fn merges_parallel_tool_responses() {
        let mut assistant = ChatMessage::assistant("");
        assistant.tool_calls = vec![
            ToolCall {
                id: "a".into(),
                name: "read_file".into(),
                arguments: r#"{"path":"one"}"#.into(),
            },
            ToolCall {
                id: "b".into(),
                name: "read_file".into(),
                arguments: r#"{"path":"two"}"#.into(),
            },
        ];

        let request = AIRequest {
            model: "gemini-2.5-flash".into(),
            system: String::new(),
            messages: vec![
                ChatMessage::user("go"),
                assistant,
                ChatMessage::tool("a", "read_file", "one"),
                ChatMessage::tool("b", "read_file", "two"),
            ],
            tools: Vec::new(),
            reasoning: Reasoning::Off,
            temperature: None,
            max_tokens: 100,
        };

        let contents = build_contents(&request);
        assert_eq!(contents.len(), 3);
        assert_eq!(contents[2]["role"], "user");
        assert_eq!(contents[2]["parts"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn parses_function_args_safely() {
        assert_eq!(function_args(r#"{"a":1}"#), json!({"a": 1}));
        assert_eq!(function_args("not json"), json!({}));
        assert_eq!(function_args("[1,2]"), json!({}));
    }

    #[test]
    fn parses_usage_metadata() {
        let usage = usage_from(&json!({
            "promptTokenCount": 10,
            "candidatesTokenCount": 20,
            "thoughtsTokenCount": 5
        }))
        .expect("usage");
        assert_eq!(usage.input_tokens, 10);
        assert_eq!(usage.output_tokens, 20);
        assert_eq!(usage.reasoning_tokens, 5);
    }
}
