//! Local conversation records. Secrets never appear here.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
}

// Full UI conversation types are owned by the app model; this module provides
// the durable envelope so files remain forward-compatible.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationFile {
    pub version: u32,
    pub id: String,
    pub title: String,
    pub workspace: Option<String>,
    pub agent: String,
    pub provider: String,
    pub model: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub messages: serde_json::Value,
}
