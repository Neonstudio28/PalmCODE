//! Small, safe file operations used by the explorer and agent tools.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub modified: Option<i64>,
}

impl FileEntry {
    pub fn read_dir(dir: &Path, show_hidden: bool) -> Result<Vec<FileEntry>, String> {
        let mut entries = Vec::new();
        let reader = std::fs::read_dir(dir).map_err(|e| format!("Could not read {}: {e}", dir.display()))?;
        for item in reader.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            if !show_hidden && name.starts_with('.') && name != ".env" && name != ".gitignore" && name != ".github" {
                continue;
            }
            let meta = item.metadata().ok();
            entries.push(FileEntry {
                name,
                is_dir: meta.as_ref().map(|m| m.is_dir()).unwrap_or(false),
                is_symlink: meta.as_ref().map(|m| m.file_type().is_symlink()).unwrap_or(false),
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                modified: meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64),
                path,
            });
        }
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(entries)
    }
}

pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| format!("{} isn't valid UTF-8 text.", path.display()))
}

pub fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
    }
    // Atomic-ish save: write next to the file, then rename.
    let tmp = path.with_extension(format!(
        "{}.palm-tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("")
    ));
    std::fs::write(&tmp, text.as_bytes()).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("Could not save {}: {e}", path.display()))
}

pub fn create_file(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Err(format!("{} already exists.", path.display()));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, "").map_err(|e| format!("Could not create file: {e}"))
}

pub fn create_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("Could not create folder: {e}"))
}

pub fn rename(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} already exists.", to.display()));
    }
    std::fs::rename(from, to).map_err(|e| format!("Could not rename: {e}"))
}

pub fn duplicate(path: &Path) -> Result<PathBuf, String> {
    if path.is_dir() {
        return Err("Duplicating folders is not supported yet.".to_string());
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "untitled".into());
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let parent = path.parent().ok_or("The file has no parent folder.")?;
    let mut i = 1;
    loop {
        let name = if i == 1 { format!("{stem} copy{ext}") } else { format!("{stem} copy {i}{ext}") };
        let candidate = parent.join(name);
        if !candidate.exists() {
            std::fs::copy(path, &candidate).map_err(|e| format!("Could not duplicate: {e}"))?;
            return Ok(candidate);
        }
        i += 1;
    }
}

/// Quote a string literal for AppleScript. Backslashes must be escaped
/// before quotes; otherwise a path containing `\"` can close the literal and
/// inject script.
fn applescript_string(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Move a file to the macOS Trash rather than unlinking it outright.
pub fn trash(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(format!(
                "tell application \"Finder\" to delete POSIX file \"{}\"",
                applescript_string(&path.display().to_string())
            ))
            .output()
            .map_err(|e| format!("Could not move to Trash: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
    }
    if path.is_dir() {
        std::fs::remove_dir_all(path).map_err(|e| format!("Could not delete: {e}"))
    } else {
        std::fs::remove_file(path).map_err(|e| format!("Could not delete: {e}"))
    }
}

/// Ensure a path stays inside the workspace root. Returns the canonical path.
pub fn contained(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let canonical_root = root.canonicalize().map_err(|e| format!("Workspace unavailable: {e}"))?;
    let candidate = if path.is_absolute() { path.to_path_buf() } else { canonical_root.join(path) };
    let canonical = match candidate.canonicalize() {
        Ok(existing) => existing,
        // The path does not exist yet (e.g. a file about to be created). Resolve
        // `..`/`.` lexically, then canonicalize the deepest existing ancestor so
        // neither `../` segments nor symlinked parents can escape the root.
        Err(_) => {
            let normalized = normalize_lexically(&candidate);
            let mut ancestor = normalized.as_path();
            let mut rest = Vec::new();
            loop {
                if let Ok(real) = ancestor.canonicalize() {
                    let mut resolved = real;
                    for part in rest.iter().rev() {
                        resolved.push(part);
                    }
                    break resolved;
                }
                match (ancestor.parent(), ancestor.file_name()) {
                    (Some(parent), Some(name)) => {
                        rest.push(name.to_os_string());
                        ancestor = parent;
                    }
                    _ => break normalized.clone(),
                }
            }
        }
    };
    if !canonical.starts_with(&canonical_root) {
        return Err("Path escapes the workspace.".to_string());
    }
    Ok(canonical)
}

fn normalize_lexically(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut i = 0;
    while value >= 1024.0 && i < UNITS.len() - 1 {
        value /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[i]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_to_escape_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        assert!(contained(root, Path::new("a.txt")).is_ok());
        assert!(contained(root, Path::new("../etc/passwd")).is_err());
    }

    #[test]
    fn applescript_paths_cannot_close_their_string() {
        assert_eq!(applescript_string("plain.txt"), "plain.txt");
        let mut input = "bad".to_string();
        input.push('\\');
        input.push('"');
        input.push_str("name.txt");
        let mut expected = "bad".to_string();
        expected.push('\\');
        expected.push('\\');
        expected.push('\\');
        expected.push('"');
        expected.push_str("name.txt");
        assert_eq!(applescript_string(&input), expected);
    }

    #[test]
    fn duplicate_picks_a_new_name() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("file.txt");
        std::fs::write(&p, "hello").unwrap();
        let dup = duplicate(&p).unwrap();
        assert!(dup.exists());
        assert_ne!(dup, p);
    }
}
