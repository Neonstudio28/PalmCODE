use serde::{Deserialize, Serialize};

/// Who may execute what. Parsed from settings, enforced by the agent runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionLevel {
    /// Ask before anything with side effects.
    AskEveryTime,
    /// Ask for writes and commands; reads and searches are automatic.
    #[default]
    AskForDestructive,
    /// Automatically allow reads, writes, and commands; ask only for dangerous
    /// shell patterns.
    AutoSafe,
    /// Unrestricted. Deliberately hard to enable.
    Unrestricted,
}

impl PermissionLevel {
    pub const ALL: [PermissionLevel; 4] = [
        PermissionLevel::AskEveryTime,
        PermissionLevel::AskForDestructive,
        PermissionLevel::AutoSafe,
        PermissionLevel::Unrestricted,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PermissionLevel::AskEveryTime => "Ask every time",
            PermissionLevel::AskForDestructive => "Ask for risky actions",
            PermissionLevel::AutoSafe => "Auto-allow safe actions",
            PermissionLevel::Unrestricted => "Unrestricted",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            PermissionLevel::AskEveryTime => "Palm asks before it reads, edits, or runs anything.",
            PermissionLevel::AskForDestructive => {
                "Reads and searches run automatically. Edits and commands need approval."
            }
            PermissionLevel::AutoSafe => {
                "Safe edits and commands run automatically. Destructive commands still require approval."
            }
            PermissionLevel::Unrestricted => {
                "Everything runs without prompting. Use only in throwaway sandboxes."
            }
        }
    }

    pub fn allows_read(self) -> bool {
        !matches!(self, PermissionLevel::AskEveryTime)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    Ask,
    #[default]
    Agent,
    Edit,
    Review,
    Research,
}

impl AgentMode {
    pub const ALL: [AgentMode; 5] = [
        AgentMode::Ask,
        AgentMode::Edit,
        AgentMode::Agent,
        AgentMode::Review,
        AgentMode::Research,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AgentMode::Ask => "Ask",
            AgentMode::Edit => "Edit",
            AgentMode::Agent => "Agent",
            AgentMode::Review => "Review",
            AgentMode::Research => "Research",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            AgentMode::Ask => "Answer questions about your code. No edits.",
            AgentMode::Edit => "Propose precise code changes, reviewed as diffs.",
            AgentMode::Agent => "Investigate, edit, run commands, and iterate until done.",
            AgentMode::Review => "Audit changes and surface risks. Read-only.",
            AgentMode::Research => "Read code and the web, then report back. Read-only.",
        }
    }

    pub fn allows_write(self) -> bool {
        matches!(self, AgentMode::Edit | AgentMode::Agent)
    }

    pub fn allows_shell(self) -> bool {
        matches!(self, AgentMode::Agent)
    }

    pub fn allows_web(self) -> bool {
        matches!(self, AgentMode::Research | AgentMode::Agent)
    }

    pub fn system_preamble(self) -> &'static str {
        match self {
            AgentMode::Ask => "You are answering a question. Do not modify files or run mutating commands. Be concise and cite paths.",
            AgentMode::Edit => "You are implementing a focused code change. Read carefully, make the smallest correct edit, and explain it briefly. You cannot run shell commands in this mode.",
            AgentMode::Agent => "You are an autonomous coding agent. Explore the project, make changes, run commands and tests, and iterate until the task is complete. Prefer reading before writing. Report what you changed.",
            AgentMode::Review => "You are reviewing code. Focus on correctness, security, performance, and maintainability. Do not modify files.",
            AgentMode::Research => "You are researching. Inspect the project and, if permitted, the web. Return a concise, well-sourced report. Do not modify files.",
        }
    }
}

/// Classifications used by the approval UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    Safe,
    Mutating,
    Destructive,
}

pub fn classify_command(command: &str) -> Risk {
    let lower = command.to_ascii_lowercase();
    let destructive = [
        "rm ", "rm -", "rmdir", "git reset --hard", "git clean", "git checkout --", "git restore",
        "sudo ", "shutdown", "reboot", "mkfs", "diskutil erase", "dd if=", "> /dev/", "chmod 777",
        "pkill", "killall", "npm publish", "cargo publish", "drop database", "truncate table",
        "delete from", "createdb", "psql -c", "brew uninstall", "defaults write",
    ];
    if destructive.iter().any(|d| lower.contains(d)) {
        return Risk::Destructive;
    }
    if is_simple_read_only_command(command) {
        return Risk::Safe;
    }
    // Shell syntax is too expressive for a denylist to be a boundary: command
    // substitution, networking tools, interpreters and obfuscation all reach
    // side effects while looking unlike the examples above. Anything that is
    // not a narrow read-only command is therefore mutating and needs the
    // approval policy for commands.
    Risk::Mutating
}

/// Commands whose own behavior is read-only even before looking at their
/// output. Anything with shell control or expansion syntax is excluded: this
/// allowlist is deliberately small because it runs without a prompt in
/// AutoSafe.
fn is_simple_read_only_command(command: &str) -> bool {
    let command = command.trim();
    if command.is_empty()
        || command.chars().any(|c| matches!(c, ';' | '&' | '|' | '<' | '>' | '(' | ')' | '$' | '`' | '\n' | '\r'))
    {
        return false;
    }
    let words: Vec<&str> = command.split_whitespace().collect();
    let Some((program, args)) = words.split_first() else {
        return false;
    };
    match *program {
        "ls" | "pwd" | "cat" | "head" | "tail" | "wc" | "which" | "echo" => true,
        "git" => matches!(args.first(), Some(&"status")),
        _ => false,
    }
}

/// Header and tool capabilities available in each mode.
pub fn tools_for_mode(mode: AgentMode) -> Vec<&'static str> {
    let mut tools = vec![
        "read_file", "list_directory", "search_files", "search_symbols", "git_status", "git_diff",
        "read_diagnostics",
    ];
    if mode.allows_write() {
        tools.extend(["write_file", "apply_patch", "create_file", "delete_file", "rename_file"]);
    }
    if mode.allows_shell() {
        tools.push("run_command");
    }
    if mode.allows_web() {
        tools.extend(["fetch_url", "browser_inspect"]);
    }
    if matches!(mode, AgentMode::Review) {
        tools.extend(["git_log", "git_blame"]);
    }
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dangerous_commands_are_destructive() {
        assert_eq!(classify_command("rm -rf dist"), Risk::Destructive);
        assert_eq!(classify_command("git reset --hard HEAD~1"), Risk::Destructive);
        assert_eq!(classify_command("cargo test"), Risk::Mutating);
        assert_eq!(classify_command("git status"), Risk::Safe);
        assert_eq!(classify_command("ls -la"), Risk::Safe);
    }

    #[test]
    fn unknown_or_expressive_shell_commands_are_not_safe() {
        assert_eq!(classify_command("curl https://example.com"), Risk::Mutating);
        assert_eq!(classify_command("sh run"), Risk::Mutating);
        assert_eq!(classify_command("ls; curl https://example.com"), Risk::Mutating);
        assert_eq!(classify_command("echo $(curl https://example.com)"), Risk::Mutating);
    }

    #[test]
    fn read_only_modes_have_no_write_tools() {
        assert!(!tools_for_mode(AgentMode::Ask).contains(&"write_file"));
        assert!(!tools_for_mode(AgentMode::Review).contains(&"run_command"));
        assert!(tools_for_mode(AgentMode::Agent).contains(&"run_command"));
    }
}
