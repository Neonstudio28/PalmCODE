//! What the model picker's card says about a model: its class, a line on
//! what it is good for, and how it rates for intelligence and speed (1–5).
//!
//! These are Palm's own notes on the models people pick most. A model with
//! no notes still gets a card, with its context window, price and reasoning.

/// Palm's notes on one model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub class: &'static str,
    pub description: &'static str,
    /// 1–5.
    pub intelligence: u8,
    /// 1–5.
    pub speed: u8,
}

const FRONTIER: &str = "Frontier";
const EVERYDAY: &str = "Everyday";
const LIGHT: &str = "Fast and light";
const OPEN: &str = "Open weights";

const fn p(class: &'static str, description: &'static str, intelligence: u8, speed: u8) -> Profile {
    Profile { class, description, intelligence, speed }
}

/// Keyed by the model's id as normalized by [`key`].
const PROFILES: &[(&str, Profile)] = &[
    // OpenAI
    ("gpt-6-astra", p(FRONTIER, "The deepest-thinking GPT. For the hardest, longest tasks, where time and cost matter least.", 5, 2)),
    ("gpt-6-1-sol", p(FRONTIER, "The latest Sol. A strong default for agent work, at a mid-range price.", 4, 3)),
    ("gpt-6-sol", p(FRONTIER, "GPT-6's main model. Dependable coding across large codebases.", 4, 3)),
    ("gpt-6-1-terra", p(EVERYDAY, "Mid-size GPT-6.1. Much of Sol's skill at half the price.", 3, 4)),
    ("gpt-6-luna", p(LIGHT, "The smallest GPT-6. Quick and very cheap for routine edits and lookups.", 3, 5)),
    ("gpt-5-6-sol", p(EVERYDAY, "The previous Sol. Still a capable general coder.", 4, 3)),
    ("gpt-5-6", p(EVERYDAY, "GPT-5.6's standard model, for general coding.", 4, 3)),
    ("gpt-5-6-terra", p(EVERYDAY, "Mid-size GPT-5.6. Steady coding for less than Sol.", 3, 3)),
    ("gpt-5-6-luna", p(LIGHT, "Small GPT-5.6, for simple tasks done fast.", 2, 5)),
    ("gpt-5-5", p(EVERYDAY, "An older GPT flagship, kept for existing threads.", 4, 3)),
    ("gpt-5-5-pro", p(FRONTIER, "Spends far more compute on each answer. Slow and costly; for the hardest problems.", 5, 1)),
    ("gpt-5-4-pro", p(FRONTIER, "Spends far more compute on each answer. Slow and costly; for the hardest problems.", 5, 1)),
    ("gpt-5-2-pro", p(FRONTIER, "Spends far more compute on each answer. Slow and costly; for the hardest problems.", 4, 1)),
    ("gpt-5-4", p(EVERYDAY, "An older general GPT, kept for existing threads.", 3, 3)),
    ("gpt-5-4-mini", p(LIGHT, "A small GPT-5.4 for quick, inexpensive work.", 2, 4)),
    ("gpt-5-4-nano", p(LIGHT, "The smallest GPT-5.4. For short, simple tasks.", 1, 5)),
    ("gpt-5-3-codex", p(EVERYDAY, "A coding-tuned GPT with a 400K window.", 3, 3)),
    ("gpt-5-3-codex-spark", p(LIGHT, "A small, very fast Codex for quick edits.", 2, 5)),
    ("gpt-5-2", p(EVERYDAY, "An older GPT, kept for existing threads.", 3, 3)),
    ("gpt-5-1", p(EVERYDAY, "An older GPT with low, medium and high reasoning only.", 3, 3)),
    // Anthropic
    ("claude-fable-5-2", p(FRONTIER, "Anthropic's most capable model. For long, hard, multi-step work.", 5, 2)),
    ("claude-fable-5-1", p(FRONTIER, "The previous Fable. Top-tier reasoning for difficult work.", 5, 2)),
    ("claude-fable-5", p(FRONTIER, "The first Fable. Top-tier reasoning for difficult work.", 5, 2)),
    ("claude-opus-5-5", p(FRONTIER, "Strong all-round coding over a 1M window, for much less than Fable.", 5, 3)),
    ("claude-opus-5", p(FRONTIER, "The previous Opus. Deep reasoning over large codebases.", 4, 3)),
    ("claude-opus-4-8", p(EVERYDAY, "An older Opus, kept for existing threads.", 4, 3)),
    ("claude-opus-4-7", p(EVERYDAY, "An older Opus, kept for existing threads.", 4, 3)),
    ("claude-opus-4-6", p(EVERYDAY, "An older Opus, kept for existing threads.", 4, 3)),
    ("claude-opus-4-5", p(EVERYDAY, "An older Opus with a 200K window.", 4, 3)),
    ("claude-sonnet-5-5", p(EVERYDAY, "The newest Sonnet. A balanced coder for day-to-day work.", 4, 4)),
    ("claude-sonnet-5", p(EVERYDAY, "The previous Sonnet. Balanced day-to-day coding.", 4, 4)),
    ("claude-sonnet-4-6", p(EVERYDAY, "An older Sonnet, kept for existing threads.", 3, 4)),
    ("claude-haiku-5-5", p(LIGHT, "The smallest current Claude. Cheap and quick, and it can still reason.", 3, 5)),
    // Google
    ("gemini-4-argon", p(FRONTIER, "Gemini 4 for deep reasoning over very long context.", 4, 3)),
    ("gemini-pro-latest", p(EVERYDAY, "Gemini Pro, for careful reasoning over long context.", 4, 3)),
    ("gemini-3-1-pro-preview", p(EVERYDAY, "Gemini Pro, for careful reasoning over long context.", 4, 3)),
    ("gemini-3-8-flash", p(LIGHT, "A quick, inexpensive Gemini with a 1M window.", 3, 5)),
    ("gemini-3-7-flash", p(LIGHT, "A quick, inexpensive Gemini with a 1M window.", 3, 5)),
    ("gemini-flash-latest", p(LIGHT, "A quick, inexpensive Gemini with a 1M window.", 3, 5)),
    ("gemini-3-5-flash-lite", p(LIGHT, "Google's cheapest Gemini, for simple high-volume work.", 2, 5)),
    ("gemini-flash-lite-latest", p(LIGHT, "Google's cheapest Gemini, for simple high-volume work.", 2, 5)),
    // xAI
    ("grok-4-7", p(FRONTIER, "xAI's newest Grok, for demanding coding work.", 4, 3)),
    ("grok-4-6", p(EVERYDAY, "The previous Grok. Capable general coding.", 4, 3)),
    ("grok-4-3", p(EVERYDAY, "An older Grok with a 1M window, at a low price.", 3, 4)),
    ("grok-build-0-1", p(LIGHT, "A fast Grok for quick coding tasks.", 2, 5)),
    // Open-weight models
    ("kimi-k3-1-pro", p(OPEN, "Moonshot's newest Kimi. Strong on long agentic coding runs.", 4, 3)),
    ("kimi-k3", p(OPEN, "Moonshot's open model. Strong on long agentic coding runs.", 4, 3)),
    ("kimi-k2-7-code", p(OPEN, "A Kimi tuned for writing and fixing code.", 3, 4)),
    ("deepseek-v4-pro", p(OPEN, "DeepSeek's large open model. Strong reasoning at a low price.", 4, 3)),
    ("deepseek-v4-1-flash", p(OPEN, "A fast, very cheap open model for everyday edits.", 3, 5)),
    ("glm-5-3", p(OPEN, "Z.ai's open flagship. Capable coding at a low price.", 3, 3)),
    ("glm-5-3-flash", p(OPEN, "A small, fast GLM for simple tasks.", 2, 5)),
    ("minimax-m3", p(OPEN, "MiniMax's open model, built for agent work.", 3, 4)),
    ("minimax-m3-1-flash", p(OPEN, "A small, fast MiniMax for quick tasks.", 2, 5)),
    ("qwen3-8-max", p(EVERYDAY, "Alibaba's largest Qwen, for general coding.", 4, 3)),
    ("qwen3-8-flash", p(LIGHT, "A quick, very cheap Qwen for simple tasks.", 2, 5)),
    ("inkling-2-small", p(LIGHT, "Thinking Machines' small model, for quick tasks.", 2, 5)),
];

/// A model id as the table spells it: lowercase, without a router's
/// "provider/" prefix or a "free" tag, and with dots as dashes, so
/// `anthropic/claude-fable-5.2` and `opencode/glm-5.3-flash-free` match.
fn key(id: &str) -> String {
    let id = id.rsplit('/').next().unwrap_or(id).to_lowercase();
    let id = id.strip_suffix(":free").or_else(|| id.strip_suffix("-free")).unwrap_or(&id);
    id.replace('.', "-")
}

/// Palm's notes on a model, if it has any.
pub fn of(model_id: &str) -> Option<Profile> {
    let key = key(model_id);
    PROFILES.iter().find(|(k, _)| *k == key).map(|(_, p)| *p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_match_across_routers_and_free_tiers() {
        assert_eq!(of("claude-fable-5-2"), of("anthropic/claude-fable-5.2"));
        assert!(of("opencode/glm-5.3-flash-free").is_some());
        assert!(of("openai/gpt-6.1-terra").is_some());
        assert!(of("opencode/deepseek-v4.1-flash-free").is_some());
        assert!(of("some-unknown-model").is_none());
    }

    #[test]
    fn ratings_stay_on_the_scale() {
        for (k, p) in PROFILES {
            assert!((1..=5).contains(&p.intelligence) && (1..=5).contains(&p.speed), "{k}");
            assert!(!p.description.is_empty() && p.description.ends_with('.'), "{k}");
        }
        let mut keys: Vec<&str> = PROFILES.iter().map(|(k, _)| *k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), PROFILES.len(), "duplicate profile");
    }
}
