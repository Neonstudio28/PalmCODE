//! Workspace index: file names, symbols, and lightweight project structure.
//! The implementation is filled in by the indexing layer; these types are the
//! stable contract used by the UI.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ignore::WalkBuilder;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

const MAX_FILES: usize = 20_000;
const MAX_FILE_SIZE: u64 = 5 * 1024 * 1024;
const MAX_SYMBOL_FILE_SIZE: u64 = 1024 * 1024;
const MAX_SYMBOLS_PER_FILE: usize = 500;
const CANCEL_CHECK_INTERVAL: usize = 64;
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "build",
    "dist",
    ".next",
    "vendor",
    "bin",
    "obj",
    "Pods",
    "DerivedData",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub path: String,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Type,
    Struct,
    Class,
    Enum,
    Trait,
    Protocol,
    Interface,
    Constant,
    Variable,
    Module,
    Other,
}

impl SymbolKind {
    pub fn label(self) -> &'static str {
        match self {
            SymbolKind::Function => "func",
            SymbolKind::Type => "type",
            SymbolKind::Struct => "struct",
            SymbolKind::Class => "class",
            SymbolKind::Enum => "enum",
            SymbolKind::Trait => "trait",
            SymbolKind::Protocol => "protocol",
            SymbolKind::Interface => "interface",
            SymbolKind::Constant => "const",
            SymbolKind::Variable => "var",
            SymbolKind::Module => "module",
            SymbolKind::Other => "symbol",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexedFile {
    pub path: String,
    pub size: u64,
    pub modified: Option<i64>,
    pub language: String,
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceIndex {
    pub root: PathBuf,
    pub files: Vec<IndexedFile>,
    pub symbols: Vec<Symbol>,
    pub generated_at: Option<std::time::SystemTime>,
}

impl WorkspaceIndex {
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }
    pub fn contains(&self, path: &str) -> bool {
        self.files.iter().any(|f| f.path == path)
    }

    pub fn search_paths(&self, query: &str, limit: usize) -> Vec<&IndexedFile> {
        crate::core::index::fuzzy_files(self, query, limit)
    }

    pub fn search_symbols(&self, query: &str, limit: usize) -> Vec<&Symbol> {
        crate::core::index::fuzzy_symbols(self, query, limit)
    }

    pub fn definition_of(&self, word: &str) -> Option<&Symbol> {
        self.symbols.iter().find(|s| s.name == word)
    }
}

pub fn workspace_name(root: &Path) -> String {
    root.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| root.display().to_string())
}

/// Build (or rebuild) an index synchronously. Call from a blocking task.
pub fn build_index(root: &Path, cancel: &std::sync::atomic::AtomicBool) -> WorkspaceIndex {
    crate::core::index::build_index_impl(root, cancel)
}

pub fn build_index_impl(root: &Path, cancel: &AtomicBool) -> WorkspaceIndex {
    let mut index = WorkspaceIndex {
        root: root.to_path_buf(),
        files: Vec::new(),
        symbols: Vec::new(),
        generated_at: Some(SystemTime::now()),
    };
    if !root.is_dir() {
        return index;
    }

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(true)
        .ignore(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .parents(true)
        .require_git(false)
        .follow_links(false);
    builder.filter_entry(should_descend);

    if cancel.load(Ordering::Relaxed) {
        return index;
    }

    let mut added = 0usize;
    for entry in builder.build() {
        let Ok(entry) = entry else { continue };
        if entry.depth() == 0 {
            continue;
        }
        let Some(file_type) = entry.file_type() else { continue };
        // Regular files only: symlinks, directories, sockets, etc. are skipped.
        if !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else { continue };
        let size = metadata.len();
        if size > MAX_FILE_SIZE {
            continue;
        }
        let Some(rel_path) = relative_slash_path(root, path) else { continue };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        if size <= MAX_SYMBOL_FILE_SIZE {
            extract_symbols(path, &rel_path, &mut index.symbols);
        }
        index.files.push(IndexedFile {
            path: rel_path,
            size,
            modified,
            language: language_for(path).to_string(),
        });
        added += 1;
        if added >= MAX_FILES {
            break;
        }
        if added % CANCEL_CHECK_INTERVAL == 0 && cancel.load(Ordering::Relaxed) {
            break;
        }
    }

    index.files.sort_by(|a, b| a.path.cmp(&b.path));
    index.symbols.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| kind_code(a.kind).cmp(&kind_code(b.kind)))
    });
    index
}

pub fn fuzzy_files<'a>(index: &'a WorkspaceIndex, query: &str, limit: usize) -> Vec<&'a IndexedFile> {
    if limit == 0 {
        return Vec::new();
    }
    let query = query.trim();
    if query.is_empty() {
        let mut files: Vec<&IndexedFile> = index.files.iter().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files.truncate(limit);
        return files;
    }
    let query_lower = query.to_lowercase();
    let mut scored: Vec<(i64, &IndexedFile)> = index
        .files
        .iter()
        .filter_map(|file| score_file(&file.path, &query_lower).map(|score| (score, file)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    scored.truncate(limit);
    scored.into_iter().map(|(_, file)| file).collect()
}

pub fn fuzzy_symbols<'a>(index: &'a WorkspaceIndex, query: &str, limit: usize) -> Vec<&'a Symbol> {
    if limit == 0 {
        return Vec::new();
    }
    let query = query.trim();
    if query.is_empty() {
        return index.symbols.iter().take(limit).collect();
    }
    let query_lower = query.to_lowercase();
    let mut scored: Vec<(i64, &Symbol)> = index
        .symbols
        .iter()
        .filter_map(|symbol| score_symbol(symbol, &query_lower).map(|score| (score, symbol)))
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.name.cmp(&b.1.name))
            .then_with(|| a.1.path.cmp(&b.1.path))
            .then_with(|| a.1.line.cmp(&b.1.line))
    });
    scored.truncate(limit);
    scored.into_iter().map(|(_, symbol)| symbol).collect()
}

fn should_descend(entry: &ignore::DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let Some(file_type) = entry.file_type() else { return true };
    if file_type.is_symlink() {
        return false;
    }
    if !file_type.is_dir() {
        return true;
    }
    let name = entry.file_name();
    let name = name.to_string_lossy();
    !SKIP_DIRS.iter().any(|dir| name.as_ref() == *dir)
}

fn relative_slash_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn kind_code(kind: SymbolKind) -> u8 {
    match kind {
        SymbolKind::Function => 0,
        SymbolKind::Type => 1,
        SymbolKind::Struct => 2,
        SymbolKind::Class => 3,
        SymbolKind::Enum => 4,
        SymbolKind::Trait => 5,
        SymbolKind::Protocol => 6,
        SymbolKind::Interface => 7,
        SymbolKind::Constant => 8,
        SymbolKind::Variable => 9,
        SymbolKind::Module => 10,
        SymbolKind::Other => 11,
    }
}

fn length_bonus(len: usize) -> i64 {
    100i64.saturating_sub(len.min(100) as i64)
}

fn earlier_bonus(position: usize) -> i64 {
    80i64.saturating_sub(position.min(80) as i64)
}

fn is_word_boundary(text: &str, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    match text[..index].chars().next_back() {
        Some(ch) => !ch.is_alphanumeric(),
        None => true,
    }
}

fn is_segment_boundary(text: &str, index: usize) -> bool {
    index == 0 || text.as_bytes().get(index.wrapping_sub(1)) == Some(&b'/')
}

struct SubsequenceMatch {
    start: usize,
    boundary_hits: usize,
}

fn subsequence_match(haystack: &str, needle: &str) -> Option<SubsequenceMatch> {
    if needle.is_empty() {
        return Some(SubsequenceMatch { start: 0, boundary_hits: 0 });
    }
    let mut chars = haystack.char_indices().peekable();
    let mut start = None;
    let mut boundary_hits = 0;
    for wanted in needle.chars() {
        loop {
            let (index, ch) = chars.next()?;
            if ch == wanted {
                if start.is_none() {
                    start = Some(index);
                }
                if is_word_boundary(haystack, index) {
                    boundary_hits += 1;
                }
                break;
            }
        }
    }
    Some(SubsequenceMatch { start: start.unwrap_or(0), boundary_hits })
}

fn substring_count(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    haystack.match_indices(needle).count()
}

fn segment_prefix_position(path_lower: &str, query: &str) -> Option<usize> {
    path_lower
        .match_indices(query)
        .map(|(index, _)| index)
        .find(|index| is_segment_boundary(path_lower, *index))
}

fn score_file(path: &str, query_lower: &str) -> Option<i64> {
    if query_lower.is_empty() {
        return Some(0);
    }
    let path_lower = path.to_lowercase();
    let file_start = path_lower.rfind('/').map(|i| i + 1).unwrap_or(0);
    let file_name = &path_lower[file_start..];
    let stem = match file_name.rsplit_once('.') {
        Some((stem, _)) => stem,
        None => file_name,
    };
    let len_bonus = length_bonus(path_lower.len());

    if file_name == query_lower {
        return Some(10_000 + len_bonus);
    }
    if stem == query_lower {
        return Some(9_000 + len_bonus);
    }
    if file_name.starts_with(query_lower) {
        return Some(
            8_000
                + if query_lower.len() == file_name.len() { 0 } else { 120 }
                + earlier_bonus(0)
                + len_bonus,
        );
    }
    if let Some(position) = segment_prefix_position(&path_lower, query_lower) {
        return Some(7_000 + earlier_bonus(position) + len_bonus);
    }
    if let Some(position) = file_name.find(query_lower) {
        let occurrences = substring_count(file_name, query_lower).min(5) as i64;
        return Some(
            6_500
                + earlier_bonus(position)
                + len_bonus
                + occurrences * 40
                + if is_word_boundary(file_name, position) { 100 } else { 0 },
        );
    }
    if let Some(position) = path_lower.find(query_lower) {
        let occurrences = substring_count(&path_lower, query_lower).min(5) as i64;
        return Some(
            5_000
                + earlier_bonus(position)
                + len_bonus
                + occurrences * 30
                + if is_word_boundary(&path_lower, position) { 100 } else { 0 },
        );
    }
    let matched = subsequence_match(&path_lower, query_lower)?;
    Some(
        1_000
            + matched.boundary_hits.min(6) as i64 * 50
            + earlier_bonus(matched.start)
            + len_bonus,
    )
}

fn symbol_name_score(name_lower: &str, query_lower: &str) -> Option<i64> {
    if name_lower == query_lower {
        return Some(10_000);
    }
    if name_lower.starts_with(query_lower) {
        return Some(8_000 + length_bonus(name_lower.len()));
    }
    if let Some(position) = name_lower.find(query_lower) {
        return Some(6_000 + earlier_bonus(position) + length_bonus(name_lower.len()));
    }
    let matched = subsequence_match(name_lower, query_lower)?;
    Some(
        1_000
            + matched.boundary_hits.min(6) as i64 * 50
            + earlier_bonus(matched.start)
            + length_bonus(name_lower.len()),
    )
}

fn kind_label_score(label: &str, query_lower: &str) -> Option<i64> {
    if label == query_lower {
        return Some(5_500);
    }
    if label.starts_with(query_lower) {
        return Some(4_500);
    }
    if let Some(position) = label.find(query_lower) {
        return Some(3_500 - position as i64);
    }
    subsequence_match(label, query_lower).map(|_| 500)
}

fn score_symbol(symbol: &Symbol, query_lower: &str) -> Option<i64> {
    if query_lower.is_empty() {
        return Some(0);
    }
    let name_lower = symbol.name.to_lowercase();
    let label = symbol.kind.label();
    let name_score = symbol_name_score(&name_lower, query_lower);
    let label_score = kind_label_score(label, query_lower);
    match (name_score, label_score) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CodeLang {
    Rust,
    JavaScript,
    Python,
    Swift,
    Go,
    Jvm,
    CFamily,
    Ruby,
    Php,
}

fn code_language_for(path: &Path) -> Option<CodeLang> {
    let ext = path.extension().and_then(|e| e.to_str())?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => CodeLang::Rust,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" | "cts" => CodeLang::JavaScript,
        "py" | "pyi" => CodeLang::Python,
        "swift" => CodeLang::Swift,
        "go" => CodeLang::Go,
        "java" | "kt" | "kts" | "cs" => CodeLang::Jvm,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "m" | "mm" => CodeLang::CFamily,
        "rb" => CodeLang::Ruby,
        "php" => CodeLang::Php,
        _ => return None,
    })
}

struct LineMap {
    newlines: Vec<usize>,
}

impl LineMap {
    fn new(text: &str) -> Self {
        let newlines = text
            .bytes()
            .enumerate()
            .filter_map(|(index, byte)| (byte == b'\n').then_some(index))
            .collect();
        Self { newlines }
    }

    fn line_at(&self, offset: usize) -> usize {
        self.newlines.partition_point(|&position| position < offset) + 1
    }
}

fn extract_symbols(path: &Path, rel_path: &str, out: &mut Vec<Symbol>) {
    let Some(language) = code_language_for(path) else { return };
    let Ok(bytes) = fs::read(path) else { return };
    if bytes.len() > MAX_SYMBOL_FILE_SIZE as usize {
        return;
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = text.as_ref();
    let lines = LineMap::new(text);
    let mut found = Vec::new();
    match language {
        CodeLang::Rust => collect_patterns(&RUST_SYMBOLS, text, rel_path, &lines, &mut found),
        CodeLang::JavaScript => collect_patterns(&JS_SYMBOLS, text, rel_path, &lines, &mut found),
        CodeLang::Python => {
            collect_patterns(&PYTHON_SYMBOLS, text, rel_path, &lines, &mut found);
            collect_python_assignments(text, rel_path, &lines, &mut found);
        }
        CodeLang::Swift => collect_patterns(&SWIFT_SYMBOLS, text, rel_path, &lines, &mut found),
        CodeLang::Go => {
            collect_patterns(&GO_SYMBOLS, text, rel_path, &lines, &mut found);
            collect_go_block(&GO_CONST_BLOCK, SymbolKind::Constant, text, rel_path, &lines, &mut found);
            collect_go_block(&GO_VAR_BLOCK, SymbolKind::Variable, text, rel_path, &lines, &mut found);
        }
        CodeLang::Jvm => collect_patterns(&JVM_SYMBOLS, text, rel_path, &lines, &mut found),
        CodeLang::CFamily => {
            collect_patterns(&C_SYMBOLS, text, rel_path, &lines, &mut found);
            collect_c_functions(text, rel_path, &lines, &mut found);
        }
        CodeLang::Ruby => collect_patterns(&RUBY_SYMBOLS, text, rel_path, &lines, &mut found),
        CodeLang::Php => collect_patterns(&PHP_SYMBOLS, text, rel_path, &lines, &mut found),
    }

    found.sort_by(|a, b| {
        a.line
            .cmp(&b.line)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| kind_code(a.kind).cmp(&kind_code(b.kind)))
    });
    found.dedup_by(|a, b| a.name == b.name && a.line == b.line && a.kind == b.kind);
    found.truncate(MAX_SYMBOLS_PER_FILE);
    out.extend(found);
}

fn collect_patterns(
    patterns: &[(Regex, SymbolKind)],
    text: &str,
    rel_path: &str,
    lines: &LineMap,
    out: &mut Vec<Symbol>,
) {
    for (regex, kind) in patterns {
        for captures in regex.captures_iter(text) {
            let Some(name) = captures.get(1) else { continue };
            let value = name.as_str();
            if value.is_empty() {
                continue;
            }
            out.push(Symbol {
                name: value.to_string(),
                kind: *kind,
                path: rel_path.to_string(),
                line: lines.line_at(name.start()),
            });
        }
    }
}

fn collect_python_assignments(text: &str, rel_path: &str, lines: &LineMap, out: &mut Vec<Symbol>) {
    for captures in PYTHON_ASSIGN.captures_iter(text) {
        let Some(name) = captures.get(1) else { continue };
        let value = name.as_str();
        let kind = if is_constant_name(value) {
            SymbolKind::Constant
        } else {
            SymbolKind::Variable
        };
        out.push(Symbol {
            name: value.to_string(),
            kind,
            path: rel_path.to_string(),
            line: lines.line_at(name.start()),
        });
    }
}

fn is_constant_name(name: &str) -> bool {
    let mut has_alpha = false;
    for ch in name.chars() {
        if ch.is_alphabetic() {
            has_alpha = true;
            if ch.is_lowercase() {
                return false;
            }
        }
    }
    has_alpha
}

fn collect_go_block(
    regex: &Regex,
    kind: SymbolKind,
    text: &str,
    rel_path: &str,
    lines: &LineMap,
    out: &mut Vec<Symbol>,
) {
    for captures in regex.captures_iter(text) {
        let Some(body) = captures.get(1) else { continue };
        let base_line = lines.line_at(body.start());
        for (offset, line) in body.as_str().lines().enumerate() {
            let Some(name) = leading_identifier(line) else { continue };
            if name == "_" {
                continue;
            }
            out.push(Symbol {
                name,
                kind,
                path: rel_path.to_string(),
                line: base_line + offset,
            });
        }
    }
}

fn leading_identifier(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with("//") {
        return None;
    }
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let mut name = String::new();
    name.push(first);
    for ch in chars {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            name.push(ch);
        } else {
            break;
        }
    }
    Some(name)
}

fn collect_c_functions(text: &str, rel_path: &str, lines: &LineMap, out: &mut Vec<Symbol>) {
    const NON_FUNCTION_STARTS: &[&str] = &[
        "return", "if", "else", "while", "for", "switch", "case", "throw", "do", "delete", "new",
        "sizeof", "using", "typedef", "namespace", "template",
    ];
    for captures in C_FUNCTION.captures_iter(text) {
        let Some(full) = captures.get(0) else { continue };
        let line_start = text[..full.start()].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let first = text[line_start..].split_whitespace().next().unwrap_or("");
        if NON_FUNCTION_STARTS.contains(&first) {
            continue;
        }
        let Some(name) = captures.get(1) else { continue };
        out.push(Symbol {
            name: name.as_str().to_string(),
            kind: SymbolKind::Function,
            path: rel_path.to_string(),
            line: lines.line_at(name.start()),
        });
    }
}

static RUST_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    let prefix = r#"(?:pub(?:[ \t]*\([^)]*\))?[ \t]+)?(?:const[ \t]+)?(?:async[ \t]+)?(?:unsafe[ \t]+)?(?:extern[ \t]+"[^"]*"[ \t]+)?"#;
    vec![
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}fn[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}struct[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Struct,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}enum[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Enum,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}trait[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Trait,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}type[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Type,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*(?:pub(?:[ \t]*\([^)]*\))?[ \t]+)?(?:const|static(?:[ \t]+mut)?)[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]*:"
            ))
            .unwrap(),
            SymbolKind::Constant,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}mod[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Module,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*(?:pub(?:[ \t]*\([^)]*\))?[ \t]+)?macro_rules![ \t]*([A-Za-z_][A-Za-z0-9_]*)"
            ))
            .unwrap(),
            SymbolKind::Other,
        ),
    ]
});

static JS_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    let export = r"(?:export[ \t]+(?:default[ \t]+)?)?";
    let arrow = r"(?:<[^>\n]*>[ \t]*)?(?:\([^)\n]*\)|[A-Za-z_$][A-Za-z0-9_$]*)";
    vec![
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{export}(?:async[ \t]+)?function[ \t]*\*?[ \t]*([A-Za-z_$][A-Za-z0-9_$]*)"
            ))
            .unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{export}(?:const|let|var)[ \t]+([A-Za-z_$][A-Za-z0-9_$]*)[ \t]*(?::[^=\n]+)?=[ \t]*(?:async[ \t]+)?(?:function\b|{arrow}[ \t]*=>)"
            ))
            .unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{export}(?:abstract[ \t]+)?class[ \t]+([A-Za-z_$][A-Za-z0-9_$]*)"
            ))
            .unwrap(),
            SymbolKind::Class,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{export}interface[ \t]+([A-Za-z_$][A-Za-z0-9_$]*)"
            ))
            .unwrap(),
            SymbolKind::Interface,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{export}(?:const[ \t]+)?enum[ \t]+([A-Za-z_$][A-Za-z0-9_$]*)"
            ))
            .unwrap(),
            SymbolKind::Enum,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{export}type[ \t]+([A-Za-z_$][A-Za-z0-9_$]*)[ \t]*(?:<[^>\n]*>)?[ \t]*="
            ))
            .unwrap(),
            SymbolKind::Type,
        ),
    ]
});

static PYTHON_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    vec![
        (
            Regex::new(r"(?m)^[ \t]*(?:async[ \t]+)?def[ \t]+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(r"(?m)^[ \t]*class[ \t]+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
            SymbolKind::Class,
        ),
    ]
});

static PYTHON_ASSIGN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^([A-Za-z_][A-Za-z0-9_]*)[ \t]*(?::[^=\n]+)?=(?:[^=]|$)").unwrap());

static SWIFT_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    let prefix = r"(?:@[A-Za-z_][A-Za-z0-9_]*(?:\([^)]*\))?[ \t]+)*(?:(?:public|private|internal|fileprivate|open|final|static|class|override|mutating|nonmutating|convenience|required|lazy|weak|unowned|dynamic|indirect|optional)[ \t]+)*";
    vec![
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}func[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}struct[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Struct,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}class[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Class,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}enum[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Enum,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}protocol[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Protocol,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}typealias[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Type,
        ),
        (
            Regex::new(&format!(r"(?m)^(?:{prefix})let[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Constant,
        ),
        (
            Regex::new(&format!(r"(?m)^(?:{prefix})var[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Variable,
        ),
    ]
});

static GO_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    vec![
        (
            Regex::new(r"(?m)^[ \t]*func[ \t]+(?:\([^)]*\)[ \t]*)?([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(r"(?m)^[ \t]*type[ \t]+([A-Za-z_][A-Za-z0-9_]*)(?:\[[^\]]*\])?[ \t]+struct\b")
                .unwrap(),
            SymbolKind::Struct,
        ),
        (
            Regex::new(
                r"(?m)^[ \t]*type[ \t]+([A-Za-z_][A-Za-z0-9_]*)(?:\[[^\]]*\])?[ \t]+interface\b",
            )
            .unwrap(),
            SymbolKind::Interface,
        ),
        (
            Regex::new(r"(?m)^[ \t]*type[ \t]+([A-Za-z_][A-Za-z0-9_]*)(?:\[[^\]]*\])?[ \t]*=")
                .unwrap(),
            SymbolKind::Type,
        ),
        (
            Regex::new(r"(?m)^[ \t]*const[ \t]+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
            SymbolKind::Constant,
        ),
        (
            Regex::new(r"(?m)^[ \t]*var[ \t]+([A-Za-z_][A-Za-z0-9_]*)").unwrap(),
            SymbolKind::Variable,
        ),
    ]
});

static GO_CONST_BLOCK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^[ \t]*const[ \t]*\(([^)]*)\)").unwrap());
static GO_VAR_BLOCK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^[ \t]*var[ \t]*\(([^)]*)\)").unwrap());

static JVM_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    let prefix = r"(?:@[A-Za-z_][A-Za-z0-9_]*(?:\([^)]*\))?[ \t]+)*(?:(?:public|private|protected|internal|static|final|abstract|sealed|open|data|inner|partial|readonly|unsafe|file|inline|value|annotation)[ \t]+)*";
    vec![
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}class[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Class,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{prefix}record(?:[ \t]+(?:struct|class))?[ \t]+([A-Za-z_][A-Za-z0-9_]*)"
            ))
            .unwrap(),
            SymbolKind::Class,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}interface[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Interface,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{prefix}(?:enum[ \t]+class|enum)[ \t]+([A-Za-z_][A-Za-z0-9_]*)"
            ))
            .unwrap(),
            SymbolKind::Enum,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{prefix}(?:fun|func)[ \t]+(?:<[^>\n]+>[ \t]*)?(?:[A-Za-z_][A-Za-z0-9_<>\[\]?,]*[ \t]*\.[ \t]*)?([A-Za-z_][A-Za-z0-9_]*)[ \t]*\("
            ))
            .unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}object[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Module,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}typealias[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Type,
        ),
    ]
});

static C_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    let prefix = r"(?:template[ \t]*<[^>\n]*>[ \t]*)?(?:typedef[ \t]+)?(?:(?:static|inline|extern|const|virtual|explicit|constexpr|friend)[ \t]+)*";
    vec![
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}class[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Class,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*{prefix}struct[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Struct,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{prefix}enum(?:[ \t]+(?:class|struct))?[ \t]+([A-Za-z_][A-Za-z0-9_]*)"
            ))
            .unwrap(),
            SymbolKind::Enum,
        ),
        (
            Regex::new(r"(?m)^[ \t]*typedef[ \t]+[^;{\n]*?([A-Za-z_][A-Za-z0-9_]*)[ \t]*;").unwrap(),
            SymbolKind::Type,
        ),
    ]
});

static C_FUNCTION: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?m)^[A-Za-z_][A-Za-z0-9_:<>,\*&\[\] \t]*?[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]*\([^)\n]*\)[^;\n]*(?:;|$)",
    )
    .unwrap()
});

static RUBY_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    vec![
        (
            Regex::new(r"(?m)^[ \t]*def[ \t]+(?:self\.)?([A-Za-z_][A-Za-z0-9_]*[?!=]?)").unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(r"(?m)^[ \t]*class[ \t]+([A-Z][A-Za-z0-9_]*(?:::[A-Z][A-Za-z0-9_]*)*)")
                .unwrap(),
            SymbolKind::Class,
        ),
        (
            Regex::new(r"(?m)^[ \t]*module[ \t]+([A-Z][A-Za-z0-9_]*(?:::[A-Z][A-Za-z0-9_]*)*)")
                .unwrap(),
            SymbolKind::Module,
        ),
    ]
});

static PHP_SYMBOLS: Lazy<Vec<(Regex, SymbolKind)>> = Lazy::new(|| {
    let prefix = r"(?:(?:public|private|protected|static|final|abstract|readonly)[ \t]+)*";
    vec![
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*{prefix}function[ \t]+&?[ \t]*([A-Za-z_][A-Za-z0-9_]*)"
            ))
            .unwrap(),
            SymbolKind::Function,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*(?:(?:abstract|final|readonly)[ \t]+)*class[ \t]+([A-Za-z_][A-Za-z0-9_]*)"
            ))
            .unwrap(),
            SymbolKind::Class,
        ),
        (
            Regex::new(&format!(
                r"(?m)^[ \t]*(?:(?:abstract|final)[ \t]+)*interface[ \t]+([A-Za-z_][A-Za-z0-9_]*)"
            ))
            .unwrap(),
            SymbolKind::Interface,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*trait[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Trait,
        ),
        (
            Regex::new(&format!(r"(?m)^[ \t]*enum[ \t]+([A-Za-z_][A-Za-z0-9_]*)")).unwrap(),
            SymbolKind::Enum,
        ),
    ]
});

pub fn language_for(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "swift" => "Swift",
        "m" | "mm" => "Objective-C",
        "c" => "C",
        "h" | "hpp" => "C/C++ Header",
        "hh" | "hxx" => "C/C++ Header",
        "cc" | "cpp" | "cxx" => "C++",
        "rs" => "Rust",
        "go" => "Go",
        "py" | "pyi" => "Python",
        "js" | "mjs" | "cjs" => "JavaScript",
        "jsx" => "JavaScript React",
        "ts" => "TypeScript",
        "mts" | "cts" => "TypeScript",
        "tsx" => "TypeScript React",
        "html" | "htm" => "HTML",
        "css" => "CSS",
        "scss" | "sass" => "SCSS",
        "json" => "JSON",
        "yaml" | "yml" => "YAML",
        "toml" => "TOML",
        "md" | "markdown" => "Markdown",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "php" => "PHP",
        "rb" => "Ruby",
        "sh" | "bash" | "zsh" | "fish" => "Shell",
        "sql" => "SQL",
        "xml" => "XML",
        "dockerfile" => "Dockerfile",
        "lua" => "Lua",
        "r" => "R",
        "cs" => "C#",
        "fs" => "F#",
        "ex" | "exs" => "Elixir",
        "erl" => "Erlang",
        "dart" => "Dart",
        "vue" => "Vue",
        "svelte" => "Svelte",
        "lock" => "Lockfile",
        _ => "Plain Text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn build(root: &Path) -> WorkspaceIndex {
        build_index(root, &AtomicBool::new(false))
    }

    fn symbol<'a>(index: &'a WorkspaceIndex, name: &str) -> &'a Symbol {
        index.symbols.iter().find(|symbol| symbol.name == name).expect(name)
    }

    fn test_index() -> (tempfile::TempDir, WorkspaceIndex) {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "src/app.rs",
            "pub fn main() {}\n\nstruct App;\n\npub const LIMIT: usize = 3;\n",
        );
        write(
            root,
            "src/lib.py",
            "def greet(name):\n    return name\n\nclass Greeter:\n    pass\n\nMAX_SIZE = 10\n",
        );
        write(
            root,
            "web/app.js",
            "export function start() {}\nconst helper = () => 1;\nclass Widget {}\n",
        );
        write(root, "README.md", "# hello\n");
        write(root, "src/main.rs", "fn entry() {}\n");
        write(root, "node_modules/pkg/index.js", "function hidden() {}\n");
        write(root, "target/debug/out.rs", "fn hidden() {}\n");
        write(root, "ignored.rs", "fn ignored() {}\n");
        write(root, ".gitignore", "ignored.rs\n");
        write(root, ".hidden.rs", "fn hidden() {}\n");
        let index = build(root);
        (dir, index)
    }

    #[test]
    fn builds_index_with_languages_and_ignores() {
        let (_dir, index) = test_index();

        assert!(index.contains("src/app.rs"));
        assert!(index.contains("src/lib.py"));
        assert!(index.contains("web/app.js"));
        assert!(index.contains("README.md"));

        assert!(!index.contains("node_modules/pkg/index.js"));
        assert!(!index.contains("target/debug/out.rs"));
        assert!(!index.contains("ignored.rs"));
        assert!(!index.contains(".hidden.rs"));

        let find = |path: &str| index.files.iter().find(|file| file.path == path).unwrap();
        assert_eq!(find("src/app.rs").language, "Rust");
        assert_eq!(find("src/lib.py").language, "Python");
        assert_eq!(find("web/app.js").language, "JavaScript");
        assert_eq!(find("README.md").language, "Markdown");
        assert!(find("src/app.rs").size > 0);
        assert!(find("src/app.rs").modified.is_some());
        assert!(index.generated_at.is_some());

        for file in &index.files {
            assert!(!file.path.starts_with('/'));
            assert!(!file.path.contains('\\'));
        }

        assert_eq!(symbol(&index, "main").kind, SymbolKind::Function);
        assert_eq!(symbol(&index, "main").line, 1);
        assert_eq!(symbol(&index, "App").kind, SymbolKind::Struct);
        assert_eq!(symbol(&index, "LIMIT").kind, SymbolKind::Constant);
        assert_eq!(symbol(&index, "greet").kind, SymbolKind::Function);
        assert_eq!(symbol(&index, "Greeter").kind, SymbolKind::Class);
        assert_eq!(symbol(&index, "MAX_SIZE").kind, SymbolKind::Constant);
        assert_eq!(symbol(&index, "start").kind, SymbolKind::Function);
        assert_eq!(symbol(&index, "helper").kind, SymbolKind::Function);
        assert_eq!(symbol(&index, "Widget").kind, SymbolKind::Class);
    }

    #[test]
    fn cancellation_returns_partial_index() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        for i in 0..8 {
            write(root, &format!("src/file_{i}.rs"), "fn f() {}\n");
        }
        let cancel = AtomicBool::new(true);
        let index = build_index(root, &cancel);
        assert!(index.file_count() <= 8);
        assert_eq!(index.file_count(), 0);
        assert!(index.generated_at.is_some());
        assert_eq!(index.root, root);
    }

    #[test]
    fn fuzzy_files_ranks_exact_prefix_and_subsequence() {
        let (_dir, index) = test_index();

        let results = fuzzy_files(&index, "app", 10);
        assert_eq!(results.first().unwrap().path, "src/app.rs");
        assert_eq!(fuzzy_files(&index, "APP", 10).first().unwrap().path, "src/app.rs");

        let empty = fuzzy_files(&index, "", 2);
        assert_eq!(empty.len(), 2);
        assert_eq!(empty[0].path, "README.md");
        assert_eq!(empty[1].path, "src/app.rs");

        assert!(fuzzy_files(&index, "app", 0).is_empty());
        assert!(fuzzy_files(&index, "zzzz", 10).is_empty());

        // Subsequence matching: m-a-i-n is not required to be contiguous.
        let subsequence = fuzzy_files(&index, "mn", 10);
        assert!(subsequence.iter().any(|file| file.path == "src/main.rs"));
    }

    #[test]
    fn fuzzy_symbols_ranks_name_and_kind() {
        let (_dir, index) = test_index();

        let exact = fuzzy_symbols(&index, "Widget", 10);
        assert_eq!(exact.first().unwrap().name, "Widget");

        let prefix = fuzzy_symbols(&index, "mai", 10);
        assert_eq!(prefix.first().unwrap().name, "main");

        let by_kind = fuzzy_symbols(&index, "class", 10);
        assert!(!by_kind.is_empty());
        assert!(by_kind.iter().all(|symbol| symbol.kind == SymbolKind::Class));

        assert!(fuzzy_symbols(&index, "Widget", 0).is_empty());
        assert_eq!(fuzzy_symbols(&index, "", 3).len(), 3);
    }

    #[test]
    fn scoring_helpers_are_ordered() {
        let exact = score_file("src/app.rs", "app").unwrap();
        let prefix = score_file("src/apple.rs", "app").unwrap();
        let substring = score_file("src/myapp.rs", "app").unwrap();
        let subsequence = score_file("src/alpha_pipe.rs", "app").unwrap();
        assert!(exact > prefix);
        assert!(prefix > substring);
        assert!(substring > subsequence);
        assert!(score_file("src/app.rs", "zzzz").is_none());

        let symbol = |name: &str| Symbol {
            name: name.to_string(),
            kind: SymbolKind::Function,
            path: "src/app.rs".to_string(),
            line: 1,
        };
        assert!(score_symbol(&symbol("app"), "app") > score_symbol(&symbol("apple"), "app"));
        assert!(score_symbol(&symbol("apple"), "app") > score_symbol(&symbol("my_app"), "app"));
        assert!(score_symbol(&symbol("my_app"), "app") > score_symbol(&symbol("a_p_p"), "app"));
        assert!(score_symbol(&symbol("unrelated"), "zzzz").is_none());
    }
}
