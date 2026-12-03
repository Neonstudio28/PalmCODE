//! The provider catalog.
//!
//! Generated from models.dev (the open catalog OpenCode uses) by
//! `assets/catalog/build_catalog.py` and compiled in, so every provider's
//! endpoint, protocol, and models are known without a network round trip. A
//! provider's live model list can still add to it.

use std::collections::{BTreeMap, HashMap};

use once_cell::sync::Lazy;
use serde::Deserialize;

use super::types::{ModelInfo, Protocol, ProviderConfig, Reasoning, ReasoningStyle};

static CATALOG_JSON: &str = include_str!("../../assets/catalog/catalog.json");
static LOGOS_JSON: &str = include_str!("../../assets/catalog/logos.json");

/// A value the endpoint needs that is not the key, such as a resource name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The environment variable other tools use for it; also the option key.
    pub env: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct CatalogProvider {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    /// May contain `${NAME}` placeholders, filled from `fields`.
    pub url: String,
    /// The environment variable other tools read this provider's key from.
    pub env: String,
    pub auth_header: String,
    pub fields: Vec<Field>,
    pub doc: String,
    /// Why Palm cannot connect this provider, when it cannot.
    pub unsupported: Option<String>,
    /// Position among the providers shown first.
    pub popular: Option<u32>,
    pub models: Vec<ModelInfo>,
}

impl CatalogProvider {
    /// A local server, which takes no key.
    pub fn is_local(&self) -> bool {
        self.url.contains("://localhost") || self.url.contains("://127.0.0.1")
    }

    /// A connected provider built from this entry.
    pub fn config(&self, options: BTreeMap<String, String>) -> ProviderConfig {
        let mut config = ProviderConfig::custom(self.id.clone(), self.name.clone(), fill_template(&self.url, &options));
        config.catalog = self.id.clone();
        config.protocol = self.protocol;
        config.auth_header = self.auth_header.clone();
        config.options = options;
        config.keyless = self.is_local();
        config.models = self.models.clone();
        config.default_model = self.default_model().map(|m| m.id.clone()).unwrap_or_default();
        config.default_reasoning = Reasoning::Medium;
        config
    }

    /// The newest model that can use tools, which an agent needs.
    pub fn default_model(&self) -> Option<&ModelInfo> {
        self.models.iter().find(|m| m.supports_tools).or_else(|| self.models.first())
    }
}

#[derive(Deserialize)]
struct RawCatalog {
    providers: Vec<RawProvider>,
}

#[derive(Deserialize)]
struct RawProvider {
    id: String,
    name: String,
    p: String,
    url: String,
    #[serde(default)]
    env: String,
    #[serde(default)]
    auth: String,
    #[serde(default)]
    fields: Vec<RawField>,
    #[serde(default)]
    doc: String,
    #[serde(default)]
    unsupported: Option<String>,
    #[serde(default)]
    popular: Option<u32>,
    #[serde(default)]
    models: Vec<RawModel>,
}

#[derive(Deserialize)]
struct RawField {
    env: String,
    label: String,
}

#[derive(Deserialize)]
struct RawModel {
    id: String,
    name: String,
    #[serde(default)]
    ctx: Option<u64>,
    #[serde(default)]
    out: Option<u64>,
    #[serde(default)]
    i: Option<f64>,
    #[serde(default)]
    o: Option<f64>,
    #[serde(default)]
    r: Option<String>,
    #[serde(default)]
    e: Vec<String>,
    #[serde(default)]
    t: u8,
    #[serde(default)]
    v: u8,
    #[serde(default)]
    p: Option<String>,
    #[serde(default)]
    u: Option<String>,
}

fn model_from(raw: RawModel, protocol: Protocol) -> ModelInfo {
    let own = raw.p.as_deref().map(Protocol::parse);
    let style = match raw.r.as_deref() {
        Some("effort") => ReasoningStyle::Effort,
        Some("native") => ReasoningStyle::Native,
        Some("anthropic") => ReasoningStyle::AnthropicThinking,
        Some("google") => ReasoningStyle::GeminiThinking,
        _ => ReasoningStyle::None,
    };
    ModelInfo {
        id: raw.id,
        name: raw.name,
        context_window: raw.ctx.unwrap_or(0),
        max_output: raw.out.unwrap_or(0),
        supports_tools: raw.t != 0,
        supports_reasoning: style != ReasoningStyle::None,
        supports_vision: raw.v != 0,
        input_price: raw.i,
        output_price: raw.o,
        reasoning_style: style,
        efforts: raw.e,
        protocol: own.filter(|p| *p != protocol),
        url: raw.u,
        builtin: true,
    }
}

struct Catalog {
    providers: Vec<CatalogProvider>,
    index: HashMap<String, usize>,
}

static CATALOG: Lazy<Catalog> = Lazy::new(|| {
    let raw: RawCatalog = serde_json::from_str(CATALOG_JSON).expect("the built-in catalog is valid JSON");
    let providers: Vec<CatalogProvider> = raw
        .providers
        .into_iter()
        .map(|p| {
            let protocol = Protocol::parse(&p.p);
            CatalogProvider {
                models: p.models.into_iter().map(|m| model_from(m, protocol)).collect(),
                id: p.id,
                name: p.name,
                protocol,
                url: p.url,
                env: p.env,
                auth_header: p.auth,
                fields: p.fields.into_iter().map(|f| Field { env: f.env, label: f.label }).collect(),
                doc: p.doc,
                unsupported: p.unsupported,
                popular: p.popular,
            }
        })
        .collect();
    let index = providers.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
    Catalog { providers, index }
});

static LOGOS: Lazy<HashMap<String, String>> =
    Lazy::new(|| serde_json::from_str(LOGOS_JSON).expect("the built-in logo set is valid JSON"));

/// Every provider, alphabetical by id.
pub fn providers() -> &'static [CatalogProvider] {
    &CATALOG.providers
}

pub fn provider(id: &str) -> Option<&'static CatalogProvider> {
    CATALOG.index.get(id).map(|i| &CATALOG.providers[*i])
}

/// A provider's position in [`providers`].
pub fn index_of(id: &str) -> Option<usize> {
    CATALOG.index.get(id).copied()
}

/// The providers shown first, in their set order.
pub fn popular() -> Vec<&'static CatalogProvider> {
    let mut list: Vec<&CatalogProvider> = providers().iter().filter(|p| p.popular.is_some()).collect();
    list.sort_by_key(|p| p.popular);
    list
}

/// The provider's mark as SVG text.
pub fn logo_svg(id: &str) -> Option<&'static str> {
    LOGOS.get(id).map(String::as_str)
}

/// Replace `${NAME}` placeholders with the matching option.
pub fn fill_template(template: &str, options: &BTreeMap<String, String>) -> String {
    let mut out = template.to_string();
    for (key, value) in options {
        out = out.replace(&format!("${{{key}}}"), value.trim());
    }
    out
}

/// Placeholders still unfilled, so a request is never sent to a broken URL.
pub fn missing_fields(url: &str) -> Vec<String> {
    let mut missing = Vec::new();
    let mut rest = url;
    while let Some(start) = rest.find("${") {
        let tail = &rest[start + 2..];
        match tail.find('}') {
            Some(end) => {
                missing.push(tail[..end].to_string());
                rest = &tail[end + 1..];
            }
            None => break,
        }
    }
    missing
}

/// Bring a saved provider up to date with the catalog: current endpoint and
/// models, keeping any models the user added themselves.
pub fn hydrate(config: &mut ProviderConfig) {
    let Some(entry) = provider(&config.catalog) else {
        return;
    };
    config.protocol = entry.protocol;
    config.auth_header = entry.auth_header.clone();
    config.base_url = fill_template(&entry.url, &config.options);
    let own: Vec<ModelInfo> = config
        .models
        .drain(..)
        .filter(|m| !m.builtin && !entry.models.iter().any(|c| c.id == m.id))
        .collect();
    config.models = entry.models.clone();
    config.models.extend(own);
    if config.default_model.is_empty() || config.model(&config.default_model).is_none() {
        config.default_model = entry.default_model().map(|m| m.id.clone()).unwrap_or_default();
    }
}

/// Best-effort details for a model id that is not in the catalog, so any
/// endpoint stays usable without setup.
pub fn infer_model(id: &str) -> ModelInfo {
    let lower = id.to_ascii_lowercase();
    let mut model = ModelInfo::simple(id, id);
    if lower.contains("claude") {
        model.supports_reasoning = true;
        model.reasoning_style = ReasoningStyle::AnthropicThinking;
        model.context_window = 200_000;
    } else if lower.contains("gemini") {
        model.supports_reasoning = true;
        model.reasoning_style = ReasoningStyle::GeminiThinking;
        model.context_window = 1_000_000;
    } else if lower.contains("gpt-5") || lower.contains("gpt-6") || lower.starts_with("o3") || lower.starts_with("o4") {
        model.supports_reasoning = true;
        model.reasoning_style = ReasoningStyle::Effort;
        model.context_window = 400_000;
    } else if lower.contains("grok") {
        model.supports_reasoning = true;
        model.reasoning_style = ReasoningStyle::Effort;
        model.context_window = 256_000;
    } else if lower.contains("reason") || lower.contains("think") {
        model.supports_reasoning = true;
        model.reasoning_style = ReasoningStyle::Native;
    }
    if lower.contains("vision") || lower.contains("4o") || lower.contains("gemini") || lower.contains("claude") {
        model.supports_vision = true;
    }
    model
}

/// Details for a live model id: the provider's own list first, then inference.
pub fn describe(config: &ProviderConfig, id: &str) -> ModelInfo {
    if let Some(model) = config.models.iter().find(|m| m.id.eq_ignore_ascii_case(id)) {
        return model.clone();
    }
    // Dated snapshots (`claude-sonnet-4-5-20250929`) inherit from their base.
    if let Some(model) = config
        .models
        .iter()
        .filter(|m| id.len() > m.id.len() && id.starts_with(m.id.as_str()))
        .filter(|m| {
            let rest = &id[m.id.len()..];
            rest.starts_with('-') && rest[1..].chars().all(|c| c.is_ascii_digit() || c == '-')
        })
        .max_by_key(|m| m.id.len())
    {
        let mut model = model.clone();
        model.id = id.to_string();
        model.builtin = false;
        return model;
    }
    infer_model(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_loads_with_the_providers_palm_leads_with() {
        assert!(providers().len() >= 300);
        for id in ["openai", "anthropic", "google", "moonshotai", "alibaba", "minimax", "deepseek"] {
            let p = provider(id).unwrap_or_else(|| panic!("{id} missing"));
            assert!(p.unsupported.is_none(), "{id}");
            assert!(p.url.starts_with("https://"), "{id}: {}", p.url);
            assert!(!p.models.is_empty(), "{id}");
            assert!(p.popular.is_some(), "{id}");
            assert!(p.default_model().unwrap().supports_tools, "{id}");
        }
        assert_eq!(provider("openai").unwrap().protocol, Protocol::Responses);
        assert_eq!(provider("anthropic").unwrap().protocol, Protocol::Anthropic);
        assert_eq!(provider("google").unwrap().protocol, Protocol::Google);
        assert_eq!(provider("deepseek").unwrap().protocol, Protocol::Chat);
    }

    #[test]
    fn groq_is_not_a_featured_provider() {
        assert!(popular().iter().all(|p| p.id != "groq"));
    }

    #[test]
    fn every_supported_provider_has_an_endpoint_and_a_logo() {
        for p in providers() {
            assert!(logo_svg(&p.id).is_some(), "{} has no logo", p.id);
            if p.unsupported.is_some() {
                continue;
            }
            assert!(p.url.starts_with("http") || p.url.starts_with("${"), "{}: {}", p.id, p.url);
            let fields: Vec<&str> = p.fields.iter().map(|f| f.env.as_str()).collect();
            for name in missing_fields(&p.url) {
                assert!(fields.contains(&name.as_str()), "{}: no field for {name}", p.id);
            }
        }
    }

    #[test]
    fn templates_fill_from_options() {
        let azure = provider("azure").unwrap();
        let mut options = BTreeMap::new();
        options.insert("AZURE_RESOURCE_NAME".to_string(), " contoso ".to_string());
        let config = azure.config(options);
        assert_eq!(config.base_url, "https://contoso.openai.azure.com/openai/v1");
        assert_eq!(config.auth_header, "api-key");
        assert!(missing_fields(&config.base_url).is_empty());
        assert_eq!(missing_fields(&azure.url), vec!["AZURE_RESOURCE_NAME"]);
    }

    #[test]
    fn saved_providers_keep_only_their_own_models() {
        let mut config = provider("deepseek").unwrap().config(BTreeMap::new());
        let mut mine = ModelInfo::simple("my-finetune", "My finetune");
        mine.builtin = false;
        config.models.push(mine);
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains("my-finetune"));
        assert!(!text.contains("deepseek-chat") || config.default_model == "deepseek-chat");
        let mut loaded: ProviderConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded.models.len(), 1);
        hydrate(&mut loaded);
        assert!(loaded.models.len() > 1);
        assert!(loaded.model("my-finetune").is_some());
    }

    #[test]
    fn per_model_routes_override_the_provider() {
        let config = provider("opencode").unwrap().config(BTreeMap::new());
        let claude = config.models.iter().find(|m| m.id.starts_with("claude")).expect("a Claude model");
        let (protocol, url) = config.route(&claude.id);
        assert_eq!(protocol, Protocol::Anthropic);
        assert!(url.starts_with("https://opencode.ai/"), "{url}");
    }

    #[test]
    fn effort_maps_to_what_the_model_accepts() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Reasoning::Maximum.effort_for(&list(&["low", "medium", "high", "xhigh"])).as_deref(), Some("xhigh"));
        assert_eq!(Reasoning::Medium.effort_for(&list(&["low", "high", "max"])).as_deref(), Some("low"));
        assert_eq!(Reasoning::High.effort_for(&list(&["low", "medium"])).as_deref(), Some("medium"));
        assert_eq!(Reasoning::Low.effort_for(&[]).as_deref(), Some("low"));
        assert_eq!(Reasoning::Off.effort_for(&list(&["high"])), None);
        assert_eq!(Reasoning::ExtraHigh.effort_for(&list(&["low", "medium", "high", "xhigh", "max"])).as_deref(), Some("xhigh"));
        assert_eq!(Reasoning::ExtraHigh.effort_for(&list(&["low", "high", "max"])).as_deref(), Some("high"));
    }

    #[test]
    fn each_model_offers_the_levels_it_accepts() {
        let openai = provider("openai").unwrap();
        let sol = openai.models.iter().find(|m| m.id == "gpt-6.1-sol").unwrap();
        assert_eq!(
            Reasoning::levels_for(sol),
            vec![Reasoning::Low, Reasoning::Medium, Reasoning::High, Reasoning::ExtraHigh, Reasoning::Maximum]
        );
        let mut kimi = sol.clone();
        kimi.efforts = vec!["low".into(), "high".into(), "max".into()];
        assert_eq!(Reasoning::levels_for(&kimi), vec![Reasoning::Low, Reasoning::High, Reasoning::Maximum]);
        // Medium isn't offered: it lands on the lower neighbour, as the request does.
        assert_eq!(Reasoning::Medium.nearest(&Reasoning::levels_for(&kimi)), Reasoning::Low);
        let mut native = sol.clone();
        native.efforts.clear();
        native.reasoning_style = ReasoningStyle::Native;
        assert!(Reasoning::levels_for(&native).is_empty());
        // Saved settings that say "xhigh" read as Extra high.
        assert_eq!(serde_json::from_str::<Reasoning>("\"xhigh\"").unwrap(), Reasoning::ExtraHigh);
    }

    #[test]
    fn dated_snapshots_inherit_catalog_details() {
        let config = provider("anthropic").unwrap().config(BTreeMap::new());
        let base = config.models.iter().find(|m| m.id == "claude-opus-4-5").expect("opus 4.5");
        let dated = describe(&config, "claude-opus-4-5-20251101");
        assert_eq!(dated.context_window, base.context_window);
        assert_eq!(dated.id, "claude-opus-4-5-20251101");
    }
}
