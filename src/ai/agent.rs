//! Agent runtime. Implemented in the next layer; this module holds the shared
//! event types so UI and runtime can evolve independently.

use serde::{Deserialize, Serialize};

use super::types::TokenUsage;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRunSummary {
    pub steps: u32,
    pub usage: TokenUsage,
    pub cost: Option<f64>,
}
