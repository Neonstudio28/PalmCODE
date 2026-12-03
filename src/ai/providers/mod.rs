//! Pluggable provider adapters.
//!
//! All providers implement [`AIProvider`]. The app never matches on a concrete
//! provider type outside this module.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION};

use super::catalog;
use super::types::{AIError, AIRequest, EventSink, ModelInfo, Protocol, ProviderConfig};

pub mod anthropic;
pub mod gemini;
pub mod openai;
pub mod responses;
pub mod sse;

#[async_trait]
pub trait AIProvider: Send + Sync {
    fn name(&self) -> &str;

    /// Discover models from the provider. Adapters fall back to the catalog
    /// when the endpoint has no list API.
    async fn list_models(&self) -> Result<Vec<ModelInfo>, AIError>;

    /// A lightweight, user-initiated connection test. Returns a message such as
    /// "Connected · 34 models available".
    async fn test(&self) -> Result<String, AIError>;

    /// Stream a chat response. The returned future completes when the stream is
    /// finished or cancelled. Events are delivered over `sink`.
    async fn stream(
        &self,
        request: AIRequest,
        sink: EventSink,
        cancel: Arc<AtomicBool>,
    ) -> Result<(), AIError>;
}

/// Build the adapter for a provider. With a model, the adapter is the one for
/// that model's own protocol and endpoint, which can differ from the
/// provider's (a gateway serving Claude over the Anthropic protocol, say).
pub fn build(
    config: &ProviderConfig,
    api_key: String,
    http: reqwest::Client,
    model: Option<&str>,
) -> Result<Box<dyn AIProvider>, AIError> {
    let (protocol, base) = match model {
        Some(model) => config.route(model),
        None => (config.protocol, config.base_url.trim().trim_end_matches('/').to_string()),
    };
    if base.is_empty() {
        return Err(AIError::Other(format!("{} has no endpoint set. Add one in Settings.", config.name)));
    }
    let missing = catalog::missing_fields(&base);
    if !missing.is_empty() {
        return Err(AIError::Other(format!(
            "{} still needs {}. Add it in Settings → Providers.",
            config.name,
            missing.join(", ")
        )));
    }
    if !base.starts_with("https://") && !is_loopback(&base) {
        // A key must never travel in the clear to another machine.
        return Err(AIError::Other(format!(
            "{} uses an insecure address. Palm only sends keys over HTTPS, or to this Mac.",
            config.name
        )));
    }
    Ok(match protocol {
        Protocol::Anthropic => Box::new(anthropic::AnthropicProvider::new(config.clone(), api_key, http, base)),
        Protocol::Google => Box::new(gemini::GeminiProvider::new(config.clone(), api_key, http, base)),
        Protocol::Responses => Box::new(responses::ResponsesProvider::new(config.clone(), api_key, http, base)),
        Protocol::Chat => Box::new(openai::OpenAICompatibleProvider::new(config.clone(), api_key, http, base)),
    })
}

/// `http://` is only acceptable for a server on this Mac.
pub fn is_loopback(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    match parsed.host() {
        Some(url::Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Request headers for a provider: the key in the place this provider reads
/// it from, then the user's own headers, which win.
pub fn headers(config: &ProviderConfig, protocol: Protocol, api_key: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let key = api_key.trim();
    if !key.is_empty() {
        let mut parts = config.auth_header.split_whitespace();
        let (name, value) = match (parts.next(), parts.next()) {
            (Some(name), Some(scheme)) => (name.to_string(), format!("{scheme} {key}")),
            (Some(name), None) => (name.to_string(), key.to_string()),
            _ => match protocol {
                Protocol::Chat | Protocol::Responses => (AUTHORIZATION.as_str().to_string(), format!("Bearer {key}")),
                Protocol::Anthropic => ("x-api-key".to_string(), key.to_string()),
                Protocol::Google => ("x-goog-api-key".to_string(), key.to_string()),
            },
        };
        if let (Ok(name), Ok(mut value)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(&value)) {
            // Keeps the key out of any debug print of the headers.
            value.set_sensitive(true);
            headers.insert(name, value);
        }
    }
    for header in &config.custom_headers {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(header.name.trim().as_bytes()),
            HeaderValue::from_str(header.value.trim()),
        ) {
            headers.insert(name, value);
        }
    }
    headers
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn value(headers: &HeaderMap, name: &str) -> String {
        headers.get(name).map(|v| v.to_str().unwrap().to_string()).unwrap_or_default()
    }

    #[test]
    fn each_protocol_sends_the_key_where_its_provider_reads_it() {
        let config = ProviderConfig::custom("x", "X", "https://example.com/v1");
        assert_eq!(value(&headers(&config, Protocol::Chat, " k1 "), "authorization"), "Bearer k1");
        assert_eq!(value(&headers(&config, Protocol::Responses, "k1"), "authorization"), "Bearer k1");
        assert_eq!(value(&headers(&config, Protocol::Anthropic, "k1"), "x-api-key"), "k1");
        assert_eq!(value(&headers(&config, Protocol::Google, "k1"), "x-goog-api-key"), "k1");
        assert!(headers(&config, Protocol::Chat, "").is_empty());
    }

    #[test]
    fn catalog_auth_styles_are_honoured() {
        let azure = catalog::provider("azure").unwrap().config(BTreeMap::new());
        let h = headers(&azure, Protocol::Responses, "k1");
        assert_eq!(value(&h, "api-key"), "k1");
        assert!(h.get("authorization").is_none());
        let cf = catalog::provider("cloudflare-ai-gateway").unwrap().config(BTreeMap::new());
        assert_eq!(value(&headers(&cf, Protocol::Chat, "k1"), "cf-aig-authorization"), "Bearer k1");
    }

    #[test]
    fn keys_are_marked_sensitive() {
        let config = ProviderConfig::custom("x", "X", "https://example.com/v1");
        let h = headers(&config, Protocol::Chat, "super-secret-key");
        assert!(h.get("authorization").unwrap().is_sensitive());
        assert!(!format!("{h:?}").contains("super-secret-key"));
    }

    #[test]
    fn keys_only_go_over_https_or_to_this_mac() {
        let http = reqwest::Client::new();
        let remote = ProviderConfig::custom("x", "X", "http://example.com/v1");
        assert!(build(&remote, "k".into(), http.clone(), None).is_err());
        let local = ProviderConfig::custom("x", "X", "http://localhost:1234/v1");
        assert!(build(&local, String::new(), http.clone(), None).is_ok());
        let ip = ProviderConfig::custom("x", "X", "http://127.0.0.1:11434/v1");
        assert!(build(&ip, String::new(), http.clone(), None).is_ok());
        let sneaky = ProviderConfig::custom("x", "X", "http://localhost.evil.com/v1");
        assert!(build(&sneaky, "k".into(), http.clone(), None).is_err());
        let unfilled = catalog::provider("azure").unwrap().config(BTreeMap::new());
        assert!(build(&unfilled, "k".into(), http, None).is_err());
    }
}
