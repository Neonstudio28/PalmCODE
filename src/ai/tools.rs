//! Tool schemas exposed to models, and their execution layer.
//!
//! Execution is implemented against the workspace root; the agent runtime is
//! responsible for approval *before* calling into the mutating tools here.

use serde_json::json;

use super::types::ToolDefinition;

pub fn definitions(allowed: &[&str]) -> Vec<ToolDefinition> {
    let all = vec![
        tool(
            "read_file",
            "Read a UTF-8 text file. Paths are relative to the workspace root. Returns numbered lines.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Workspace-relative path"},
                    "start_line": {"type": "integer", "minimum": 1},
                    "end_line": {"type": "integer", "minimum": 1}
                },
                "required": ["path"]
            }),
        ),
        tool(
            "list_directory",
            "List files and folders at a workspace-relative path.",
            json!({
                "type": "object",
                "properties": {"path": {"type": "string", "default": "."}},
                "required": []
            }),
        ),
        tool(
            "search_files",
            "Search file contents with a regular expression. Returns matching lines with paths and line numbers.",
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "glob": {"type": "string", "description": "Optional glob such as **/*.swift"},
                    "case_sensitive": {"type": "boolean", "default": false}
                },
                "required": ["query"]
            }),
        ),
        tool(
            "search_symbols",
            "Search the workspace symbol index by name.",
            json!({
                "type": "object",
                "properties": {"query": {"type": "string"}},
                "required": ["query"]
            }),
        ),
        tool(
            "git_status",
            "Show the current git branch and changed files.",
            json!({"type": "object", "properties": {}}),
        ),
        tool(
            "git_diff",
            "Show a unified diff for the working tree, or a specific file.",
            json!({
                "type": "object",
                "properties": {"path": {"type": "string"}, "staged": {"type": "boolean", "default": false}},
                "required": []
            }),
        ),
        tool(
            "git_log",
            "Show recent commits.",
            json!({"type": "object", "properties": {"limit": {"type": "integer", "default": 10}}}),
        ),
        tool(
            "git_blame",
            "Show blame for a file, one line per source line.",
            json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}),
        ),
        tool(
            "read_diagnostics",
            "Read the latest build/compiler diagnostics known to Palm.",
            json!({"type": "object", "properties": {}}),
        ),
        tool(
            "write_file",
            "Replace the entire contents of a workspace file. Prefer apply_patch for edits to existing files.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "content": {"type": "string"},
                    "explanation": {"type": "string"}
                },
                "required": ["path", "content"]
            }),
        ),
        tool(
            "create_file",
            "Create a new file. Fails if the file already exists.",
            json!({
                "type": "object",
                "properties": {"path": {"type": "string"}, "content": {"type": "string"}},
                "required": ["path", "content"]
            }),
        ),
        tool(
            "apply_patch",
            "Apply a unified diff to one or more workspace files. All hunks must apply cleanly.",
            json!({
                "type": "object",
                "properties": {
                    "patch": {"type": "string", "description": "Unified diff text"},
                    "explanation": {"type": "string"}
                },
                "required": ["patch"]
            }),
        ),
        tool(
            "delete_file",
            "Move a workspace file to the Trash.",
            json!({
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": ["path"]
            }),
        ),
        tool(
            "rename_file",
            "Rename or move a file within the workspace.",
            json!({
                "type": "object",
                "properties": {"from": {"type": "string"}, "to": {"type": "string"}},
                "required": ["from", "to"]
            }),
        ),
        tool(
            "run_command",
            "Run a shell command inside the workspace. The user may need to approve it. Output is captured.",
            json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"},
                    "cwd": {"type": "string"},
                    "timeout_seconds": {"type": "integer", "default": 120}
                },
                "required": ["command"]
            }),
        ),
        tool(
            "fetch_url",
            "Fetch a URL and return its readable text content. Use for documentation research.",
            json!({
                "type": "object",
                "properties": {"url": {"type": "string"}},
                "required": ["url"]
            }),
        ),
        tool(
            "browser_inspect",
            "Read the title, URL, visible text, and recent console errors from Palm's built-in browser.",
            json!({"type": "object", "properties": {}}),
        ),
    ];
    all.into_iter().filter(|t| allowed.contains(&t.name.as_str())).collect()
}

fn tool(name: &str, description: &str, parameters: serde_json::Value) -> ToolDefinition {
    ToolDefinition {
        name: name.to_string(),
        description: description.to_string(),
        parameters,
    }
}

// ---------------------------------------------------------------------------
// Execution
// ---------------------------------------------------------------------------

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use super::permissions::{classify_command, Risk};
use super::types::ToolCall;

pub struct ToolContext<'a> {
    pub root: &'a Path,
    pub index: Option<&'a crate::core::index::WorkspaceIndex>,
    pub diagnostics: &'a str,
}

#[derive(Debug, Clone)]
pub struct ToolOutcome {
    pub ok: bool,
    pub output: String,
}

impl ToolOutcome {
    fn ok(text: impl Into<String>) -> Self {
        Self { ok: true, output: text.into() }
    }
    fn err(text: impl Into<String>) -> Self {
        Self { ok: false, output: text.into() }
    }
}

/// Resolve a workspace-relative path, refusing traversal and absolute paths.
pub fn resolve_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim();
    if rel.is_empty() {
        return Err("A path is required.".into());
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err("Paths must be relative to the workspace root.".into());
    }
    for component in path.components() {
        match component {
            Component::ParentDir => return Err("Paths may not leave the workspace.".into()),
            Component::Prefix(_) | Component::RootDir => {
                return Err("Paths must be relative to the workspace root.".into())
            }
            _ => {}
        }
    }
    let joined = root.join(path);
    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    if joined.exists() {
        let canon = joined.canonicalize().map_err(|e| e.to_string())?;
        if !canon.starts_with(&root_canon) {
            return Err("The requested path is outside the workspace.".into());
        }
        return Ok(canon);
    }
    let mut parent = joined.parent();
    while let Some(p) = parent {
        if p.exists() {
            let canon = p.canonicalize().map_err(|e| e.to_string())?;
            if !canon.starts_with(&root_canon) {
                return Err("The requested path is outside the workspace.".into());
            }
            break;
        }
        parent = p.parent();
    }
    Ok(joined)
}

fn arg(call: &ToolCall, key: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(&call.arguments).ok()?;
    value.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn arg_usize(call: &ToolCall, key: &str) -> Option<usize> {
    let value: serde_json::Value = serde_json::from_str(&call.arguments).ok()?;
    value.get(key).and_then(|v| v.as_u64()).map(|v| v as usize)
}

fn arg_bool(call: &ToolCall, key: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(&call.arguments).ok()?;
    value.get(key).and_then(|v| v.as_bool())
}

/// A one-line description used by the approval card.
pub fn summarize(call: &ToolCall) -> String {
    match call.name.as_str() {
        "read_file" => format!("Read {}", arg(call, "path").unwrap_or_else(|| "a file".into())),
        "list_directory" => format!("List {}", arg(call, "path").unwrap_or_else(|| ".".into())),
        "search_files" => format!("Search for “{}”", arg(call, "query").unwrap_or_default()),
        "search_symbols" => format!("Find symbol “{}”", arg(call, "query").unwrap_or_default()),
        "git_status" => "Inspect git status".into(),
        "git_diff" => format!("Inspect diff{}", arg(call, "path").map(|p| format!(" of {p}")).unwrap_or_default()),
        "git_log" => "Read recent commits".into(),
        "git_blame" => format!("Blame {}", arg(call, "path").unwrap_or_else(|| "a file".into())),
        "read_diagnostics" => "Read diagnostics".into(),
        "write_file" => format!("Write {}", arg(call, "path").unwrap_or_else(|| "a file".into())),
        "create_file" => format!("Create {}", arg(call, "path").unwrap_or_else(|| "a file".into())),
        "apply_patch" => "Apply a patch".into(),
        "delete_file" => format!("Move {} to the Trash", arg(call, "path").unwrap_or_else(|| "a file".into())),
        "rename_file" => format!(
            "Rename {} → {}",
            arg(call, "from").unwrap_or_else(|| "?".into()),
            arg(call, "to").unwrap_or_else(|| "?".into())
        ),
        "run_command" => format!("Run {}", arg(call, "command").unwrap_or_else(|| "a command".into())),
        "fetch_url" => format!("Fetch {}", arg(call, "url").unwrap_or_else(|| "a URL".into())),
        "browser_inspect" => "Inspect the browser".into(),
        other => other.to_string(),
    }
}

/// Risk classification for the approval flow.
pub fn risk_of(call: &ToolCall) -> Risk {
    match call.name.as_str() {
        "write_file" | "create_file" | "apply_patch" | "rename_file" | "delete_file" | "fetch_url" => Risk::Mutating,
        "run_command" => classify_command(&arg(call, "command").unwrap_or_default()),
        _ => Risk::Safe,
    }
}

pub fn preview_of(call: &ToolCall) -> Option<String> {
    match call.name.as_str() {
        "write_file" | "create_file" => {
            let content = arg(call, "content").unwrap_or_default();
            let mut out = String::new();
            for (i, line) in content.lines().take(80).enumerate() {
                out.push_str(&format!("{:>4}  {}\n", i + 1, line));
            }
            if content.lines().count() > 80 {
                out.push_str("…\n");
            }
            Some(out)
        }
        "apply_patch" => Some(arg(call, "patch").unwrap_or_default().chars().take(8000).collect()),
        "run_command" => Some(arg(call, "command").unwrap_or_default()),
        "delete_file" => Some(format!(
            "This moves {} to the Trash. It can be restored from the Finder.",
            arg(call, "path").unwrap_or_else(|| "the file".into())
        )),
        "fetch_url" => Some(arg(call, "url").unwrap_or_default()),
        _ => None,
    }
}

pub async fn execute(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    match call.name.as_str() {
        "read_file" => read_file(ctx, call),
        "list_directory" => list_directory(ctx, call),
        "search_files" => search_files(ctx, call),
        "search_symbols" => search_symbols(ctx, call),
        "git_status" => git(ctx, &["status", "--short", "--branch"]).await,
        "git_diff" => {
            let mut args = vec!["diff", "--no-color", "--unified=3"];
            if arg_bool(call, "staged").unwrap_or(false) {
                args.push("--cached");
            }
            let path = arg(call, "path");
            if let Some(p) = &path {
                args.push("--");
                args.push(p);
            }
            git(ctx, &args).await
        }
        "git_log" => {
            let limit = arg_usize(call, "limit").unwrap_or(10).clamp(1, 100);
            let n = format!("-{limit}");
            let out = crate::core::git::run_git(ctx.root, &["log", &n, "--pretty=format:%h  %an  %ar  %s"]).await;
            match out {
                Ok(s) => ToolOutcome::ok(if s.is_empty() { "No commits.".into() } else { s }),
                Err(e) => ToolOutcome::err(e),
            }
        }
        "git_blame" => {
            let Some(path) = arg(call, "path") else { return ToolOutcome::err("path is required") };
            let out = crate::core::git::run_git(ctx.root, &["blame", "--date=short", "--", path.as_str()]).await;
            match out {
                Ok(s) => ToolOutcome::ok(truncate(&s, 16_000)),
                Err(e) => ToolOutcome::err(e),
            }
        }
        "read_diagnostics" => {
            if ctx.diagnostics.trim().is_empty() {
                ToolOutcome::ok("No diagnostics have been collected. Run a build or task to populate them.")
            } else {
                ToolOutcome::ok(ctx.diagnostics.to_string())
            }
        }
        "write_file" => write_file(ctx, call),
        "create_file" => create_file(ctx, call),
        "apply_patch" => apply_patch(ctx, call).await,
        "delete_file" => delete_file(ctx, call),
        "rename_file" => rename_file(ctx, call),
        "run_command" => run_command(ctx, call).await,
        "fetch_url" => fetch_url(call).await,
        "browser_inspect" => ToolOutcome::ok("No browser page is open in this workspace yet."),
        other => ToolOutcome::err(format!("Unknown tool: {other}")),
    }
}

fn read_file(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let Some(rel) = arg(call, "path") else { return ToolOutcome::err("path is required") };
    let path = match resolve_path(ctx.root, &rel) {
        Ok(p) => p,
        Err(e) => return ToolOutcome::err(e),
    };
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return ToolOutcome::err(format!("Could not read {rel}: {e}")),
    };
    if meta.len() > 2 * 1024 * 1024 {
        return ToolOutcome::err(format!("{rel} is larger than 2 MB and was not read."));
    }
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => return ToolOutcome::err(format!("Could not read {rel}: {e}")),
    };
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return ToolOutcome::err(format!("{rel} appears to be binary."));
    }
    let text = String::from_utf8_lossy(&bytes);
    let start = arg_usize(call, "start_line").unwrap_or(1).max(1);
    let end = arg_usize(call, "end_line").unwrap_or(0);
    let mut out = String::new();
    let lines: Vec<&str> = text.lines().collect();
    let last = if end > 0 { end.min(lines.len()) } else { (start + 399).min(lines.len()) };
    for i in start..=last {
        if let Some(line) = lines.get(i - 1) {
            out.push_str(&format!("{i:>5}  {line}\n"));
        }
    }
    if last < lines.len() {
        out.push_str(&format!(
            "… {} more lines (call read_file with start_line={} to continue)\n",
            lines.len() - last,
            last + 1
        ));
    }
    ToolOutcome::ok(out)
}

fn list_directory(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let rel = arg(call, "path").unwrap_or_else(|| ".".into());
    let path = match resolve_path(ctx.root, &rel) {
        Ok(p) => p,
        Err(e) => return ToolOutcome::err(e),
    };
    let read = match std::fs::read_dir(&path) {
        Ok(r) => r,
        Err(e) => return ToolOutcome::err(format!("Could not list {rel}: {e}")),
    };
    let mut entries: Vec<(bool, String)> = Vec::new();
    for item in read.flatten().take(500) {
        let name = item.file_name().to_string_lossy().to_string();
        if name == ".git" {
            continue;
        }
        let is_dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
        entries.push((is_dir, name));
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut out = String::new();
    for (is_dir, name) in entries {
        if is_dir {
            out.push_str(&format!("{name}/\n"));
        } else {
            out.push_str(&format!("{name}\n"));
        }
    }
    if out.is_empty() {
        out.push_str("(empty)");
    }
    ToolOutcome::ok(out)
}

fn search_files(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let Some(query) = arg(call, "query") else { return ToolOutcome::err("query is required") };
    let mut options = crate::core::search::SearchOptions::default();
    options.regex = true;
    options.case_sensitive = arg_bool(call, "case_sensitive").unwrap_or(false);
    options.include = arg(call, "glob");
    options.max_results = 120;
    let outcome = crate::core::search::search_workspace(ctx.root, &query, &options);
    if outcome.results.is_empty() {
        return ToolOutcome::ok(format!("No matches for `{query}` in {} files.", outcome.files_searched));
    }
    let mut out = String::new();
    let mut last = "";
    for result in outcome.results.iter().take(120) {
        if result.path != last {
            out.push_str(&format!("\n{}:\n", result.path));
            last = &result.path;
        }
        out.push_str(&format!("  {}: {}\n", result.line, result.preview));
    }
    ToolOutcome::ok(out)
}

fn search_symbols(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let Some(query) = arg(call, "query") else { return ToolOutcome::err("query is required") };
    let Some(index) = ctx.index else {
        return ToolOutcome::ok("The workspace index is still building. Try again shortly.");
    };
    let hits = index.search_symbols(&query, 40);
    if hits.is_empty() {
        return ToolOutcome::ok(format!("No symbols matching `{query}`."));
    }
    let mut out = String::new();
    for symbol in hits {
        out.push_str(&format!("{} {}  {}:{}\n", symbol.kind.label(), symbol.name, symbol.path, symbol.line));
    }
    ToolOutcome::ok(out)
}

async fn git(ctx: &ToolContext<'_>, args: &[&str]) -> ToolOutcome {
    match crate::core::git::run_git(ctx.root, args).await {
        Ok(out) => {
            if out.is_empty() {
                ToolOutcome::ok("(no changes)")
            } else {
                ToolOutcome::ok(truncate(&out, 24_000))
            }
        }
        Err(e) => ToolOutcome::err(e),
    }
}

fn write_file(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let (Some(rel), Some(content)) = (arg(call, "path"), arg(call, "content")) else {
        return ToolOutcome::err("path and content are required");
    };
    let path = match resolve_path(ctx.root, &rel) {
        Ok(p) => p,
        Err(e) => return ToolOutcome::err(e),
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let before = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let temp = path.with_extension(format!("palm-tmp-{}", std::process::id()));
    match std::fs::write(&temp, content.as_bytes()) {
        Ok(()) => match std::fs::rename(&temp, &path) {
            Ok(()) => ToolOutcome::ok(format!(
                "Wrote {} ({} bytes, was {} bytes).",
                rel,
                content.len(),
                before
            )),
            Err(e) => {
                let _ = std::fs::remove_file(&temp);
                ToolOutcome::err(format!("Could not replace {rel}: {e}"))
            }
        },
        Err(e) => ToolOutcome::err(format!("Could not write {rel}: {e}")),
    }
}

fn create_file(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let (Some(rel), Some(content)) = (arg(call, "path"), arg(call, "content")) else {
        return ToolOutcome::err("path and content are required");
    };
    let path = match resolve_path(ctx.root, &rel) {
        Ok(p) => p,
        Err(e) => return ToolOutcome::err(e),
    };
    if path.exists() {
        return ToolOutcome::err(format!("{rel} already exists. Use apply_patch or write_file."));
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::write(&path, content.as_bytes()) {
        Ok(()) => ToolOutcome::ok(format!("Created {rel} ({} bytes).", content.len())),
        Err(e) => ToolOutcome::err(format!("Could not create {rel}: {e}")),
    }
}

async fn apply_patch(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let Some(patch) = arg(call, "patch") else { return ToolOutcome::err("patch is required") };
    if !patch.contains("@@") || (!patch.contains("---") && !patch.contains("diff --git")) {
        return ToolOutcome::err("The patch is not a unified diff.");
    }
    let dir = std::env::temp_dir().join(format!("palm-patch-{}", uuid::Uuid::new_v4()));
    if std::fs::create_dir_all(&dir).is_err() {
        return ToolOutcome::err("Could not create a temporary directory for the patch.");
    }
    let file = dir.join("change.patch");
    if let Err(e) = std::fs::write(&file, patch) {
        let _ = std::fs::remove_dir_all(&dir);
        return ToolOutcome::err(format!("Could not stage the patch: {e}"));
    }
    let git_apply = tokio::process::Command::new("git")
        .current_dir(ctx.root)
        .args(["apply", "--whitespace=nowarn", "--recount"])
        .arg(&file)
        .output()
        .await;
    let result = match git_apply {
        Ok(out) if out.status.success() => Ok("Applied patch with git apply."),
        // Never fall back to patch(1): it accepts `../` paths and can write
        // outside the workspace. git apply rejects absolute, parent-traversing
        // and symlink-crossing paths, and also works outside a git repository.
        Ok(out) => Err(String::from_utf8_lossy(&out.stderr).to_string()),
        Err(e) => Err(format!("Could not run git apply: {e}")),
    };
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Ok(msg) => ToolOutcome::ok(msg),
        Err(e) => ToolOutcome::err(format!("The patch did not apply cleanly:\n{}", truncate(&e, 4000))),
    }
}

fn delete_file(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let Some(rel) = arg(call, "path") else { return ToolOutcome::err("path is required") };
    let path = match resolve_path(ctx.root, &rel) {
        Ok(p) => p,
        Err(e) => return ToolOutcome::err(e),
    };
    if !path.is_file() {
        return ToolOutcome::err(format!("{rel} is not a file."));
    }
    match move_to_trash(&path) {
        Ok(dest) => ToolOutcome::ok(format!("Moved {rel} to the Trash ({}).", dest.display())),
        Err(e) => ToolOutcome::err(format!("Could not trash {rel}: {e}")),
    }
}

fn move_to_trash(path: &Path) -> Result<PathBuf, String> {
    let trash = dirs::home_dir()
        .ok_or("No home directory")?
        .join(".Trash");
    std::fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
    let name = path.file_name().ok_or("Invalid file name")?.to_string_lossy().to_string();
    let mut dest = trash.join(&name);
    if dest.exists() {
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.clone());
        let ext = path.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
        for n in 2..1000 {
            dest = trash.join(format!("{stem} {n}{ext}"));
            if !dest.exists() {
                break;
            }
        }
    }
    match std::fs::rename(path, &dest) {
        Ok(()) => Ok(dest),
        Err(_) => {
            std::fs::copy(path, &dest).map_err(|e| e.to_string())?;
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
            Ok(dest)
        }
    }
}

fn rename_file(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let (Some(from), Some(to)) = (arg(call, "from"), arg(call, "to")) else {
        return ToolOutcome::err("from and to are required");
    };
    let src = match resolve_path(ctx.root, &from) {
        Ok(p) => p,
        Err(e) => return ToolOutcome::err(e),
    };
    let dst = match resolve_path(ctx.root, &to) {
        Ok(p) => p,
        Err(e) => return ToolOutcome::err(e),
    };
    if !src.exists() {
        return ToolOutcome::err(format!("{from} does not exist."));
    }
    if dst.exists() {
        return ToolOutcome::err(format!("{to} already exists."));
    }
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::rename(&src, &dst) {
        Ok(()) => ToolOutcome::ok(format!("Renamed {from} → {to}.")),
        Err(e) => ToolOutcome::err(format!("Could not rename: {e}")),
    }
}

async fn run_command(ctx: &ToolContext<'_>, call: &ToolCall) -> ToolOutcome {
    let Some(command) = arg(call, "command") else { return ToolOutcome::err("command is required") };
    let cwd = if let Some(rel) = arg(call, "cwd") {
        match resolve_path(ctx.root, &rel) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::err(e),
        }
    } else {
        ctx.root.to_path_buf()
    };
    let timeout = arg_usize(call, "timeout_seconds").unwrap_or(120).clamp(1, 900);
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let child = tokio::process::Command::new(&shell)
        .arg("-lc")
        .arg(&command)
        .current_dir(&cwd)
        .env("PWD", &cwd)
        .env_remove("OLDPWD")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("PAGER", "cat")
        .stdin(std::process::Stdio::null())
        .output();
    match tokio::time::timeout(Duration::from_secs(timeout as u64), child).await {
        Ok(Ok(out)) => {
            let mut text = String::new();
            text.push_str(&format!("$ {command}\n"));
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            if !stdout.trim().is_empty() {
                text.push_str(&stdout);
            }
            if !stderr.trim().is_empty() {
                if !stdout.trim().is_empty() {
                    text.push('\n');
                }
                text.push_str(&stderr);
            }
            let code = out.status.code().unwrap_or(-1);
            text.push_str(&format!("\n[exit {code}]"));
            ToolOutcome { ok: out.status.success(), output: truncate(&text, 24_000) }
        }
        Ok(Err(e)) => ToolOutcome::err(format!("Could not run the command: {e}")),
        Err(_) => ToolOutcome::err(format!("Command timed out after {timeout}s.")),
    }
}

async fn fetch_url(call: &ToolCall) -> ToolOutcome {
    let Some(url) = arg(call, "url") else { return ToolOutcome::err("url is required") };
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("Palm/0.1 (+https://palm.app)")
        .build()
    {
        Ok(c) => c,
        Err(e) => return ToolOutcome::err(format!("Could not create HTTP client: {e}")),
    };
    match client.get(url.clone()).send().await {
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return ToolOutcome::err(format!("HTTP {status} for {url}"));
            }
            ToolOutcome::ok(truncate(&strip_html(&body), 24_000))
        }
        Err(e) => ToolOutcome::err(format!("Could not fetch {url}: {e}")),
    }
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len() / 3);
    let mut in_tag = false;
    let mut in_script = false;
    let lower = input.to_ascii_lowercase();
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < input.len() {
        if !in_tag && lower[i..].starts_with("<script") {
            in_script = true;
        }
        if !in_tag && lower[i..].starts_with("</script") {
            in_script = false;
        }
        let ch = bytes[i] as char;
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' {
            in_tag = false;
            i += 1;
            continue;
        } else if !in_tag && !in_script {
            out.push(ch);
        }
        i += 1;
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    format!("{}\n… [truncated {} bytes]", &text[..end], text.len() - end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_path(dir.path(), "../etc/passwd").is_err());
        assert!(resolve_path(dir.path(), "/etc/passwd").is_err());
        assert!(resolve_path(dir.path(), "src/main.rs").is_ok());
    }

    #[test]
    fn summarizes_and_classifies() {
        let call = ToolCall {
            id: "1".into(),
            name: "run_command".into(),
            arguments: "{\"command\":\"git reset --hard\"}".into(),
        };
        assert_eq!(risk_of(&call), Risk::Destructive);
        assert!(summarize(&call).contains("git reset"));
    }

    #[test]
    fn fetching_is_a_permissioned_action() {
        let call = ToolCall {
            id: "1".into(),
            name: "fetch_url".into(),
            arguments: "{\"url\":\"https://example.com\"}".into(),
        };
        assert_eq!(risk_of(&call), Risk::Mutating);
    }

    #[tokio::test]
    async fn patches_stay_inside_the_workspace_without_git() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let victim = root.parent().unwrap().join(format!("palm-patch-victim-{}", uuid::Uuid::new_v4()));
        let victim_name = victim.file_name().unwrap().to_string_lossy().to_string();
        let ctx = ToolContext { root, index: None, diagnostics: "" };

        let good = ToolCall {
            id: "1".into(),
            name: "apply_patch".into(),
            arguments: serde_json::json!({"patch": "--- a/new.txt\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hello\n"}).to_string(),
        };
        let outcome = apply_patch(&ctx, &good).await;
        assert!(outcome.ok, "{}", outcome.output);
        assert_eq!(std::fs::read_to_string(root.join("new.txt")).unwrap(), "hello\n");

        let traversal = format!("--- a/../{victim_name}\n+++ b/../{victim_name}\n@@ -0,0 +1 @@\n+pwned\n");
        let evil = ToolCall {
            id: "2".into(),
            name: "apply_patch".into(),
            arguments: serde_json::json!({"patch": traversal}).to_string(),
        };
        let outcome = apply_patch(&ctx, &evil).await;
        assert!(!outcome.ok);
        assert!(!victim.exists());
        let _ = std::fs::remove_file(victim);
    }

    #[test]
    fn strips_markup() {
        let text = strip_html("<html><style>x</style><body><h1>Hello</h1><p>world</p></body></html>");
        assert!(text.contains("Hello"));
        assert!(text.contains("world"));
    }
}
