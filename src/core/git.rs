//! Git operations, backed by the user's git binary for fidelity and speed.
//!
//! This module is intentionally UI-free and async. It is replaced/augmented by
//! `core/git.rs` implementation.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
    TypeChanged,
}

impl ChangeKind {
    pub fn letter(&self) -> &'static str {
        match self {
            ChangeKind::Modified => "M",
            ChangeKind::Added => "A",
            ChangeKind::Deleted => "D",
            ChangeKind::Renamed => "R",
            ChangeKind::Untracked => "U",
            ChangeKind::Conflicted => "C",
            ChangeKind::TypeChanged => "T",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitChange {
    pub path: String,
    pub old_path: Option<String>,
    pub kind: ChangeKind,
    pub staged: bool,
}

impl GitChange {
    /// The last part of the path. Git lists an untracked folder as
    /// "src/build/", and that folder keeps its own name here rather than
    /// the empty piece after the slash.
    pub fn file_name(&self) -> &str {
        let path = self.path.trim_end_matches('/');
        path.rsplit('/').next().unwrap_or(path)
    }
    pub fn directory(&self) -> &str {
        self.path.trim_end_matches('/').rsplit_once('/').map(|(d, _)| d).unwrap_or("")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<GitChange>,
    pub has_repo: bool,
    /// Lines added and removed in the working tree against HEAD, untracked
    /// text files counting as all added.
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
}

impl GitStatus {
    pub fn staged(&self) -> impl Iterator<Item = &GitChange> {
        self.changes.iter().filter(|c| c.staged)
    }
    pub fn unstaged(&self) -> impl Iterator<Item = &GitChange> {
        self.changes.iter().filter(|c| !c.staged)
    }
    pub fn count(&self) -> usize {
        self.changes.len()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitCommit {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitBranch {
    pub name: String,
    pub current: bool,
    pub remote: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffMode {
    Working,
    Staged,
}

#[derive(Debug, Clone, Default)]
pub struct GitService;

impl GitService {
    pub fn new() -> Self {
        Self
    }

    pub fn is_repo(&self, root: &Path) -> bool {
        root.join(".git").exists() || self.toplevel_sync(root).is_some()
    }

    fn toplevel_sync(&self, root: &Path) -> Option<PathBuf> {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path.is_empty() { None } else { Some(PathBuf::from(path)) }
    }

    pub async fn status(&self, root: &Path) -> Result<GitStatus, String> {
        let mut status = GitStatus::default();
        let out = crate::core::git::run_git(root, &["status", "--porcelain=v1", "-z", "--branch"]).await?;
        status.has_repo = true;
        let mut parts = out.split('\0');
        while let Some(entry) = parts.next() {
            if entry.is_empty() {
                continue;
            }
            if let Some(rest) = entry.strip_prefix("## ") {
                let branch = rest.split("...").next().unwrap_or(rest).trim();
                status.branch = Some(branch.to_string());
                if let Some(ahead) = rest.split("ahead ").nth(1) {
                    status.ahead = ahead.split(',').next().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
                }
                if let Some(behind) = rest.split("behind ").nth(1) {
                    status.behind = behind.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0);
                }
                continue;
            }
            if entry.len() < 3 {
                continue;
            }
            let index = entry.as_bytes()[0] as char;
            let worktree = entry.as_bytes()[1] as char;
            let path = entry[3..].to_string();
            let mut old_path = None;
            if index == 'R' || index == 'C' || worktree == 'R' || worktree == 'C' {
                old_path = parts.next().map(|s| s.to_string());
            }
            let kind = match if index != ' ' && index != '?' { index } else { worktree } {
                'M' => ChangeKind::Modified,
                'A' => ChangeKind::Added,
                'D' => ChangeKind::Deleted,
                'R' => ChangeKind::Renamed,
                'C' => ChangeKind::Added,
                '?' => ChangeKind::Untracked,
                'U' => ChangeKind::Conflicted,
                'T' => ChangeKind::TypeChanged,
                _ => ChangeKind::Modified,
            };
            if index != ' ' && index != '?' {
                status.changes.push(GitChange { path: path.clone(), old_path: old_path.clone(), kind: kind.clone(), staged: true });
            }
            if worktree != ' ' || index == '?' {
                status.changes.push(GitChange { path, old_path, kind, staged: false });
            }
        }
        if !status.changes.is_empty() {
            // Against HEAD covers staged and unstaged together; a repository
            // with no commit yet has only the index to compare with.
            let numstat = match crate::core::git::run_git(root, &["diff", "--numstat", "HEAD"]).await {
                Ok(out) => out,
                Err(_) => crate::core::git::run_git(root, &["diff", "--numstat", "--cached"]).await.unwrap_or_default(),
            };
            let (added, removed) = sum_numstat(&numstat);
            status.added = added;
            status.removed = removed;
            let untracked: Vec<&GitChange> = status.changes.iter().filter(|c| c.kind == ChangeKind::Untracked && !c.path.ends_with('/')).take(400).collect();
            for change in untracked {
                status.added = status.added.saturating_add(count_lines(&root.join(&change.path)));
            }
        }
        Ok(status)
    }

    pub async fn diff(&self, root: &Path, path: Option<&str>, mode: DiffMode) -> Result<String, String> {
        let mut args = vec!["diff", "--no-color", "--unified=3"];
        if mode == DiffMode::Staged {
            args.push("--cached");
        }
        if let Some(p) = path {
            args.push("--");
            args.push(p);
        }
        run_git(root, &args).await
    }

    pub async fn stage(&self, root: &Path, paths: &[String]) -> Result<(), String> {
        let mut args = vec!["add", "--"];
        args.extend(paths.iter().map(String::as_str));
        run_git(root, &args).await.map(|_| ())
    }

    pub async fn unstage(&self, root: &Path, paths: &[String]) -> Result<(), String> {
        let mut args = vec!["reset", "HEAD", "--"];
        args.extend(paths.iter().map(String::as_str));
        run_git(root, &args).await.map(|_| ())
    }

    pub async fn commit(&self, root: &Path, message: &str) -> Result<String, String> {
        run_git(root, &["commit", "-m", message]).await
    }

    pub async fn push(&self, root: &Path) -> Result<String, String> {
        run_git(root, &["push"]).await
    }
    pub async fn pull(&self, root: &Path) -> Result<String, String> {
        run_git(root, &["pull", "--ff-only"]).await
    }
    pub async fn fetch(&self, root: &Path) -> Result<String, String> {
        run_git(root, &["fetch", "--all", "--prune"]).await
    }

    pub async fn branches(&self, root: &Path) -> Result<Vec<GitBranch>, String> {
        let out = run_git(root, &["branch", "--format=%(HEAD)%(refname:short)"]).await?;
        Ok(out
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                let current = l.starts_with('*');
                let name = l.trim_start_matches('*').trim().to_string();
                GitBranch { name, current, remote: false }
            })
            .collect())
    }

    pub async fn checkout(&self, root: &Path, branch: &str) -> Result<String, String> {
        run_git(root, &["checkout", branch]).await
    }
    pub async fn create_branch(&self, root: &Path, name: &str) -> Result<String, String> {
        run_git(root, &["checkout", "-b", name]).await
    }
    pub async fn delete_branch(&self, root: &Path, name: &str) -> Result<String, String> {
        run_git(root, &["branch", "-d", name]).await
    }

    pub async fn log(&self, root: &Path, limit: usize) -> Result<Vec<GitCommit>, String> {
        let out = run_git(
            root,
            &["log", &format!("-{limit}"), "--pretty=format:%H%x1f%h%x1f%an%x1f%ar%x1f%s"],
        )
        .await?;
        Ok(out
            .lines()
            .filter_map(|line| {
                let mut p = line.split('\u{1f}');
                Some(GitCommit {
                    hash: p.next()?.to_string(),
                    short_hash: p.next()?.to_string(),
                    author: p.next()?.to_string(),
                    date: p.next()?.to_string(),
                    subject: p.next()?.to_string(),
                })
            })
            .collect())
    }

    pub async fn stash(&self, root: &Path) -> Result<String, String> {
        run_git(root, &["stash", "push", "-u"]).await
    }
    pub async fn stash_pop(&self, root: &Path) -> Result<String, String> {
        run_git(root, &["stash", "pop"]).await
    }
}

pub async fn run_git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = tokio::process::Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .await
        .map_err(|e| format!("Could not run git: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

/// Totals of `git diff --numstat` (binary files show "-" and count nothing).
pub fn sum_numstat(out: &str) -> (u32, u32) {
    let mut added = 0u32;
    let mut removed = 0u32;
    for line in out.lines() {
        let mut parts = line.split('\t');
        let a = parts.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
        let r = parts.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
        added = added.saturating_add(a);
        removed = removed.saturating_add(r);
    }
    (added, removed)
}

/// Lines in a small text file; 0 for large or binary ones.
fn count_lines(path: &Path) -> u32 {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 2_000_000 => {}
        _ => return 0,
    }
    let Ok(bytes) = std::fs::read(path) else { return 0 };
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return 0;
    }
    let newlines = bytes.iter().filter(|b| **b == b'\n').count() as u32;
    newlines + u32::from(!bytes.is_empty() && bytes.last() != Some(&b'\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str) -> GitChange {
        GitChange { path: path.into(), old_path: None, kind: ChangeKind::Untracked, staged: false }
    }

    #[test]
    fn numstat_totals_skip_binary_files() {
        assert_eq!(sum_numstat("12\t3\tsrc/a.rs\n-\t-\tlogo.png\n0\t7\tREADME.md\n"), (12, 10));
        assert_eq!(sum_numstat(""), (0, 0));
    }

    #[test]
    fn new_files_count_every_line() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "one\ntwo\nthree").unwrap();
        assert_eq!(count_lines(&a), 3);
        let b = dir.path().join("b.bin");
        std::fs::write(&b, [0u8, 1, 2, b'\n']).unwrap();
        assert_eq!(count_lines(&b), 0);
    }

    #[test]
    fn untracked_folders_keep_their_name() {
        assert_eq!(change("src/__pycache__/").file_name(), "__pycache__");
        assert_eq!(change("src/__pycache__/").directory(), "src");
        assert_eq!(change("build/").file_name(), "build");
        assert_eq!(change("build/").directory(), "");
        assert_eq!(change("src/greet.py").file_name(), "greet.py");
        assert_eq!(change("src/greet.py").directory(), "src");
        assert_eq!(change("README.md").directory(), "");
    }
}
