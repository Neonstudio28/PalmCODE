//! Context assembly for agents.
//!
//! Palm is deliberate about context: it sends the current task, the relevant
//! files, and a compact project map. It never uploads the repository wholesale.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::permissions::AgentMode;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkspaceContext {
    pub name: String,
    pub root: String,
    pub branch: Option<String>,
    pub top_level: Vec<String>,
    pub project_markers: Vec<String>,
    pub open_files: Vec<String>,
    pub current_file: Option<String>,
    pub selection: Option<SelectionContext>,
    pub git_summary: Option<String>,
    pub git_diff: Option<String>,
    pub diagnostics: Vec<String>,
    pub terminal_tail: Option<String>,
    pub browser_page: Option<String>,
    pub docs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectionContext {
    pub path: String,
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
}

impl WorkspaceContext {
    pub fn brief(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("Workspace: {}\nRoot: {}\n", self.name, self.root));
        if let Some(branch) = &self.branch {
            out.push_str(&format!("Git branch: {branch}\n"));
        }
        if !self.project_markers.is_empty() {
            out.push_str(&format!("Project files: {}\n", self.project_markers.join(", ")));
        }
        if !self.top_level.is_empty() {
            out.push_str(&format!("Top level: {}\n", self.top_level.join(", ")));
        }
        if !self.open_files.is_empty() {
            out.push_str(&format!("Open files: {}\n", self.open_files.join(", ")));
        }
        if let Some(f) = &self.current_file {
            out.push_str(&format!("Active file: {f}\n"));
        }
        out
    }

    pub fn char_budget(&self) -> usize {
        let base = self.brief().len();
        let extra = self.git_diff.as_ref().map(|s| s.len()).unwrap_or(0)
            + self.terminal_tail.as_ref().map(|s| s.len()).unwrap_or(0)
            + self.browser_page.as_ref().map(|s| s.len()).unwrap_or(0)
            + self.docs.iter().map(|s| s.len()).sum::<usize>();
        base + extra
    }
}

pub fn system_prompt(
    agent_name: &str,
    agent_instructions: &str,
    mode: AgentMode,
    workspace: &WorkspaceContext,
) -> String {
    format!(
        "You are {agent_name}, an AI engineer working inside Palm, a native macOS IDE.\n\
         {mode_instructions}\n\n\
         ## Environment\n\
         {brief}\n\
         You have tools to inspect the workspace. Use them instead of guessing. \
         Never claim to have run something unless a tool result confirms it. \
         Prefer small, reviewable edits. Preserve the user's code style. \
         When you modify files, briefly summarize what changed and why.\n\n\
         ## Agent instructions\n\
         {agent_instructions}\n",
        mode_instructions = mode.system_preamble(),
        brief = workspace.brief(),
    )
}

/// Resolve `@file`, `@folder`, `@git`, `@code`, `@terminal`, `@browser`, `@docs`
/// mentions into explicit context sections. Returns the cleaned prompt and a
/// list of human-readable attachments for the UI.
pub fn mention_attachments(prompt: &str, root: &Path) -> (String, Vec<String>) {
    let mut attachments = Vec::new();
    let mut cleaned = Vec::new();
    for token in prompt.split_whitespace() {
        if let Some(rest) = token.strip_prefix('@') {
            if rest.is_empty() {
                cleaned.push(token.to_string());
                continue;
            }
            if !rest.contains('/') && !rest.contains('.') && !matches!(rest, "git" | "terminal" | "browser" | "code" | "docs") {
                cleaned.push(token.to_string());
                continue;
            }
            let clean = rest.trim_end_matches(|c: char| c == ',' || c == ';' || c == ')' || c == '.');
            let candidate = root.join(clean);
            if candidate.exists() {
                attachments.push(clean.to_string());
                continue;
            }
            if matches!(rest, "git" | "terminal" | "browser" | "code" | "docs") {
                attachments.push(rest.to_string());
                continue;
            }
        }
        cleaned.push(token.to_string());
    }
    (cleaned.join(" "), attachments)
}

/// Trim context sections so a provider request stays within the model's budget.
pub fn clamp_text(text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars {
        return text.to_string();
    }
    let mut end = max_chars;
    while !text.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    format!("{}\n… [truncated {} characters]", &text[..end], text.len() - end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_existing_attachments() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Auth.swift"), "struct A {}").unwrap();
        let (clean, attachments) = mention_attachments("Please fix @Auth.swift and run @git", dir.path());
        assert!(clean.contains("Please fix"));
        assert!(attachments.contains(&"Auth.swift".to_string()));
        assert!(attachments.contains(&"git".to_string()));
    }
}
