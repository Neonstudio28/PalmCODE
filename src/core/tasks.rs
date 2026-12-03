//! Run targets and diagnostics.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunTarget {
    pub name: String,
    pub kind: RunKind,
    pub command: String,
    pub cwd: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunKind {
    Run,
    Build,
    Test,
}

pub fn detect_targets(root: &Path) -> Vec<RunTarget> {
    let mut targets = Vec::new();
    let root_s = root.display().to_string();
    if root.join("Cargo.toml").exists() {
        targets.push(RunTarget { name: "Run".into(), kind: RunKind::Run, command: "cargo run".into(), cwd: root_s.clone() });
        targets.push(RunTarget { name: "Build".into(), kind: RunKind::Build, command: "cargo build".into(), cwd: root_s.clone() });
        targets.push(RunTarget { name: "Test".into(), kind: RunKind::Test, command: "cargo test".into(), cwd: root_s });
    } else if root.join("package.json").exists() {
        let script = |s: &str| -> Option<String> {
            let txt = std::fs::read_to_string(root.join("package.json")).ok()?;
            let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
            v.get("scripts")?.get(s)?.as_str().map(|x| x.to_string())
        };
        if let Some(dev) = script("dev").or_else(|| script("start")) {
            targets.push(RunTarget { name: "Run".into(), kind: RunKind::Run, command: format!("npm run {}", if script("dev").is_some() { "dev" } else { "start" }), cwd: root_s.clone() });
            let _ = dev;
        }
        targets.push(RunTarget { name: "Build".into(), kind: RunKind::Build, command: "npm run build".into(), cwd: root_s.clone() });
        targets.push(RunTarget { name: "Test".into(), kind: RunKind::Test, command: "npm test".into(), cwd: root_s });
    } else if root.join("Package.swift").exists() {
        targets.push(RunTarget { name: "Build".into(), kind: RunKind::Build, command: "swift build".into(), cwd: root_s.clone() });
        targets.push(RunTarget { name: "Test".into(), kind: RunKind::Test, command: "swift test".into(), cwd: root_s });
    } else if root.join("go.mod").exists() {
        targets.push(RunTarget { name: "Run".into(), kind: RunKind::Run, command: "go run .".into(), cwd: root_s.clone() });
        targets.push(RunTarget { name: "Build".into(), kind: RunKind::Build, command: "go build ./...".into(), cwd: root_s.clone() });
        targets.push(RunTarget { name: "Test".into(), kind: RunKind::Test, command: "go test ./...".into(), cwd: root_s });
    } else if root.join("Makefile").exists() {
        targets.push(RunTarget { name: "Build".into(), kind: RunKind::Build, command: "make".into(), cwd: root_s });
    }
    targets
}
