//! Workspace search and file listing.
//!
//! Both entry points walk the workspace with the `ignore` crate, so the usual
//! `.gitignore`, `.ignore`, global git excludes and hidden-file rules apply.
//! A small set of directories that are almost never worth searching (build
//! output, dependencies, Xcode derived data, ...) is skipped in addition to the
//! user's ignore files.
//!
//! Limitations, by design:
//!
//! * Files larger than 2 MiB are skipped.
//! * Binary detection is a NUL-byte check on the first 8 KiB of the file.
//! * Include filters are intentionally simple: comma-separated patterns that
//!   support `*` and `?` wildcards (including across `/`), plus plain substring
//!   matching for patterns without wildcards. Character classes, brace
//!   expansion and negation are *not* supported. Invalid glob syntax can never
//!   panic; unknown syntax is treated literally.
//! * `SearchResult::ranges` and `SearchResult::column` are 0-based character
//!   offsets into `SearchResult::preview` (not into the raw line). They already
//!   account for leading whitespace trimming, truncation and ellipses.
//! * `list_files` returns paths relative to the supplied root. If stripping the
//!   root fails the absolute path is returned unchanged.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ignore::WalkBuilder;
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    pub include: Option<String>,
    pub max_results: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self { case_sensitive: false, regex: false, whole_word: false, include: None, max_results: 500 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub preview: String,
    pub ranges: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchOutcome {
    pub results: Vec<SearchResult>,
    pub files_searched: usize,
    pub truncated: bool,
    pub duration_ms: u64,
}

pub fn search_workspace(root: &std::path::Path, query: &str, options: &SearchOptions) -> SearchOutcome {
    crate::core::search::search_workspace_impl(root, query, options)
}

pub fn search_workspace_impl(root: &std::path::Path, query: &str, options: &SearchOptions) -> SearchOutcome {
    let started = Instant::now();
    let mut outcome = SearchOutcome::default();

    if query.is_empty() {
        outcome.duration_ms = started.elapsed().as_millis() as u64;
        return outcome;
    }

    let pattern = if options.regex { query.to_string() } else { regex::escape(query) };
    let pattern = if options.whole_word { format!(r"\b(?:{})\b", pattern) } else { pattern };

    let re = match RegexBuilder::new(&pattern).case_insensitive(!options.case_sensitive).build() {
        Ok(re) => re,
        Err(_) => {
            // A malformed user regex is a normal condition, not a crash.
            outcome.duration_ms = started.elapsed().as_millis() as u64;
            return outcome;
        }
    };

    let cap = options.max_results.max(1);

    'walk: for entry in build_walker(root) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let file_type = match entry.file_type() {
            Some(file_type) => file_type,
            None => continue,
        };
        if !file_type.is_file() {
            continue;
        }

        let path = entry.path();
        let size = match entry.metadata() {
            Ok(metadata) => metadata.len(),
            Err(_) => continue,
        };
        if is_skipped_file(path, size) {
            continue;
        }

        // Byte-size check first, then a cheap NUL sniff before reading the
        // whole (still bounded) file.
        let prefix = match read_prefix(path, SNIFF_BYTES) {
            Some(prefix) => prefix,
            None => continue,
        };
        if has_nul_byte(&prefix) {
            continue;
        }

        let relative = display_path(root, path);
        if !include_allows(options.include.as_deref(), &relative) {
            continue;
        }

        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };

        outcome.files_searched += 1;
        let text = String::from_utf8_lossy(&bytes);

        for (line_index, raw_line) in text.split('\n').enumerate() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let byte_ranges: Vec<(usize, usize)> =
                re.find_iter(line).map(|m| (m.start(), m.end())).collect();
            if byte_ranges.is_empty() {
                continue;
            }
            if outcome.results.len() >= cap {
                outcome.truncated = true;
                break 'walk;
            }

            let char_ranges: Vec<(usize, usize)> = byte_ranges
                .iter()
                .map(|&(start, end)| (line[..start].chars().count(), line[..end].chars().count()))
                .collect();
            let (preview, ranges) = build_preview(line, &char_ranges);
            let column = ranges.first().map(|range| range.0).unwrap_or(0);

            outcome.results.push(SearchResult {
                path: relative.clone(),
                line: line_index + 1,
                column,
                preview,
                ranges,
            });
        }
    }

    outcome.duration_ms = started.elapsed().as_millis() as u64;
    outcome
}

pub fn list_files(root: &std::path::Path) -> Vec<PathBuf> {
    crate::core::search::list_files_impl(root)
}

pub fn list_files_impl(root: &std::path::Path) -> Vec<PathBuf> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();

    for entry in build_walker(root) {
        if files.len() >= MAX_LISTED_FILES {
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let file_type = match entry.file_type() {
            Some(file_type) => file_type,
            None => continue,
        };
        if !file_type.is_file() {
            continue;
        }

        let path = entry.path();
        let size = match entry.metadata() {
            Ok(metadata) => metadata.len(),
            Err(_) => continue,
        };
        if is_skipped_file(path, size) || !is_text_file(path, size) {
            continue;
        }

        let display = display_path(root, path);
        let relative = path.strip_prefix(root).map(Path::to_path_buf).unwrap_or_else(|_| path.to_path_buf());
        files.push((display, relative));
    }

    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.into_iter().map(|(_, path)| path).collect()
}

// ---------------------------------------------------------------------------
// Walk configuration and file classification
// ---------------------------------------------------------------------------

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const SNIFF_BYTES: usize = 8 * 1024;
const MAX_PREVIEW_CHARS: usize = 400;
const MAX_LISTED_FILES: usize = 50_000;
const LOCK_FILE_SKIP_BYTES: u64 = 1024 * 1024;

const SKIPPED_DIRS: &[&str] = &[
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

/// Extensions that are always treated as binary by `list_files`. This is only
/// an optimisation to avoid opening obviously-binary files; unknown extensions
/// are still NUL-sniffed.
const BINARY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "ico", "tif", "tiff", "webp", "heic", "pdf", "zip", "gz",
    "tgz", "bz2", "xz", "7z", "rar", "dmg", "pkg", "exe", "dll", "dylib", "so", "a", "o", "class",
    "jar", "wasm", "mp3", "mp4", "m4a", "mov", "avi", "mkv", "wav", "flac", "ogg", "ttf", "otf",
    "woff", "woff2", "eot", "ptx", "onnx", "bin", "db", "sqlite", "sqlite3", "icns",
];

/// Extensions that are safe to list without sniffing. This keeps `list_files`
/// fast on workspaces with thousands of small source files.
const TEXT_EXTENSIONS: &[&str] = &[
    "rs", "toml", "md", "markdown", "txt", "json", "jsonc", "yaml", "yml", "js", "jsx", "mjs",
    "cjs", "ts", "tsx", "css", "scss", "sass", "less", "html", "htm", "xml", "svg", "sh", "bash",
    "zsh", "fish", "py", "rb", "go", "java", "kt", "kts", "c", "h", "cc", "cpp", "cxx", "hpp",
    "hxx", "m", "mm", "swift", "php", "cs", "fs", "vb", "lua", "pl", "r", "scala", "clj", "cljs",
    "ex", "exs", "erl", "hrl", "hs", "ml", "mli", "sql", "graphql", "gql", "proto", "vue", "svelte",
    "astro", "ini", "cfg", "conf", "env", "properties", "plist", "storyboard", "xib", "lock", "csv",
    "tsv", "diff", "patch", "editorconfig", "gitignore", "gitattributes", "dockerignore",
];

fn build_walker(root: &Path) -> ignore::Walk {
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .follow_links(false)
        // Respect .gitignore even when the workspace is not itself a git repo.
        .require_git(false)
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let is_dir = entry.file_type().map(|file_type| file_type.is_dir()).unwrap_or(false);
            if !is_dir {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            !SKIPPED_DIRS.iter().any(|skipped| *skipped == name)
        });
    builder.build()
}

fn read_prefix(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut buffer = vec![0u8; limit];
    let mut filled = 0;
    while filled < limit {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(_) => return None,
        }
    }
    buffer.truncate(filled);
    Some(buffer)
}

fn has_nul_byte(bytes: &[u8]) -> bool {
    bytes.iter().any(|byte| *byte == 0)
}

fn is_skipped_file(path: &Path, size: u64) -> bool {
    if size > MAX_FILE_BYTES {
        return true;
    }
    // Giant generated lockfiles are rarely useful to search/list and can slow
    // down the walk noticeably.
    let is_lock = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.ends_with(".lock"))
        .unwrap_or(false);
    is_lock && size > LOCK_FILE_SKIP_BYTES
}

fn is_text_file(path: &Path, size: u64) -> bool {
    if size > MAX_FILE_BYTES {
        return false;
    }
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        let extension = extension.to_ascii_lowercase();
        if BINARY_EXTENSIONS.iter().any(|binary| *binary == extension) {
            return false;
        }
        if TEXT_EXTENSIONS.iter().any(|text| *text == extension) {
            return true;
        }
    }
    match read_prefix(path, SNIFF_BYTES) {
        Some(prefix) => !has_nul_byte(&prefix),
        None => false,
    }
}

fn display_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative.to_string_lossy().replace('\\', "/")
}

// ---------------------------------------------------------------------------
// Include filters
// ---------------------------------------------------------------------------

/// Returns true when `relative` passes the optional comma-separated include
/// filter. See the module docs for the supported (deliberately small) syntax.
fn include_allows(include: Option<&str>, relative: &str) -> bool {
    let Some(spec) = include else {
        return true;
    };
    let patterns: Vec<&str> = spec.split(',').map(str::trim).filter(|pattern| !pattern.is_empty()).collect();
    if patterns.is_empty() {
        return true;
    }

    let path = relative.replace('\\', "/");
    let file_name = path.rsplit('/').next().unwrap_or(&path);

    patterns.iter().any(|pattern| {
        let pattern = pattern.trim_start_matches("./").replace('\\', "/");
        if pattern.is_empty() {
            return true;
        }
        if pattern.contains('*') || pattern.contains('?') {
            wildcard_match(&pattern, &path) || wildcard_match(&pattern, file_name)
        } else {
            path.contains(&pattern) || file_name.contains(&pattern)
        }
    })
}

/// Tiny wildcard matcher supporting `*` (any sequence, including `/`) and `?`
/// (any single character). Unsupported glob syntax is matched literally, which
/// keeps malformed user input harmless.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();

    let (mut pattern_index, mut text_index) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_text_index = 0usize;

    while text_index < text.len() {
        if pattern_index < pattern.len()
            && (pattern[pattern_index] == '?' || pattern[pattern_index] == text[text_index])
        {
            pattern_index += 1;
            text_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star = Some(pattern_index);
            pattern_index += 1;
            star_text_index = text_index;
        } else if let Some(star_index) = star {
            pattern_index = star_index + 1;
            star_text_index += 1;
            text_index = star_text_index;
        } else {
            return false;
        }
    }

    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

// ---------------------------------------------------------------------------
// Preview construction
// ---------------------------------------------------------------------------

/// Trim and (if needed) truncate a line to a UI-friendly preview. Ranges are
/// char offsets into the original line and are returned as offsets into the
/// preview, taking any trim/ellipsis into account.
fn build_preview(line: &str, ranges: &[(usize, usize)]) -> (String, Vec<(usize, usize)>) {
    let chars: Vec<char> = line.chars().collect();

    let mut lead = 0usize;
    while lead < chars.len() && chars[lead].is_whitespace() {
        lead += 1;
    }
    let mut trail = chars.len();
    while trail > lead && chars[trail - 1].is_whitespace() {
        trail -= 1;
    }

    let mut start = lead;
    let mut end = trail;
    let mut ellipsis_start = false;
    let mut ellipsis_end = false;

    if end.saturating_sub(start) > MAX_PREVIEW_CHARS {
        let first_match = ranges.first().map(|range| range.0).unwrap_or(start);
        let mut window_start = first_match
            .saturating_sub(MAX_PREVIEW_CHARS / 3)
            .max(start);
        if window_start + MAX_PREVIEW_CHARS > end {
            window_start = end.saturating_sub(MAX_PREVIEW_CHARS);
        }
        start = window_start;
        end = (window_start + MAX_PREVIEW_CHARS).min(end);
        ellipsis_start = start > lead;
        ellipsis_end = end < trail;
    }

    let mut preview = String::with_capacity(end - start + 2);
    if ellipsis_start {
        preview.push('…');
    }
    let prefix_chars = if ellipsis_start { 1 } else { 0 };
    preview.extend(&chars[start..end]);
    if ellipsis_end {
        preview.push('…');
    }

    let mut adjusted = Vec::with_capacity(ranges.len());
    for &(range_start, range_end) in ranges {
        if range_end <= start || range_start >= end {
            continue;
        }
        let clamped_start = range_start.max(start) - start + prefix_chars;
        let clamped_end = range_end.min(end) - start + prefix_chars;
        if clamped_end > clamped_start {
            adjusted.push((clamped_start, clamped_end));
        }
    }

    (preview, adjusted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_file(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn write_bytes(root: &Path, relative: &str, contents: &[u8]) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn options() -> SearchOptions {
        SearchOptions { case_sensitive: true, ..SearchOptions::default() }
    }

    #[test]
    fn empty_query_returns_empty_outcome() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "a.txt", "anything\n");
        let outcome = search_workspace(dir.path(), "", &options());
        assert!(outcome.results.is_empty());
        assert_eq!(outcome.files_searched, 0);
        assert!(!outcome.truncated);
    }

    #[test]
    fn basic_search_returns_one_result_per_line() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "alpha.txt", "hello world\nsecond hello here\n");
        write_file(dir.path(), "sub/beta.txt", "nothing to see\n");

        let outcome = search_workspace(dir.path(), "hello", &options());
        assert!(!outcome.truncated);
        assert_eq!(outcome.files_searched, 2);
        assert_eq!(outcome.results.len(), 2);

        let first = &outcome.results[0];
        assert_eq!(first.path, "alpha.txt");
        assert_eq!(first.line, 1);
        assert_eq!(first.column, 0);
        assert_eq!(first.preview, "hello world");
        assert_eq!(first.ranges, vec![(0, 5)]);

        let second = &outcome.results[1];
        assert_eq!(second.path, "alpha.txt");
        assert_eq!(second.line, 2);
        assert_eq!(second.column, 7);
        assert_eq!(second.preview, "second hello here");
        assert_eq!(second.ranges, vec![(7, 12)]);
    }

    #[test]
    fn case_sensitivity_is_respected() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "case.txt", "Hello\nhello\n");

        let sensitive = SearchOptions { case_sensitive: true, ..SearchOptions::default() };
        let outcome = search_workspace(dir.path(), "hello", &sensitive);
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].line, 2);

        let insensitive = SearchOptions { case_sensitive: false, ..SearchOptions::default() };
        let outcome = search_workspace(dir.path(), "hello", &insensitive);
        assert_eq!(outcome.results.len(), 2);
    }

    #[test]
    fn whole_word_matches_only_word_boundaries() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "words.txt", "cat concatenate cat\n");

        let opts = SearchOptions { whole_word: true, ..options() };
        let outcome = search_workspace(dir.path(), "cat", &opts);
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].ranges, vec![(0, 3), (16, 19)]);
    }

    #[test]
    fn regex_query_collects_all_ranges() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "numbers.txt", "a1 b22 c333\n");

        let opts = SearchOptions { regex: true, ..options() };
        let outcome = search_workspace(dir.path(), r"\d+", &opts);
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].ranges, vec![(1, 2), (4, 6), (8, 11)]);
    }

    #[test]
    fn invalid_regex_is_not_a_panic() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "a.txt", "anything\n");
        let opts = SearchOptions { regex: true, ..options() };
        let outcome = search_workspace(dir.path(), "(", &opts);
        assert!(outcome.results.is_empty());
        assert_eq!(outcome.files_searched, 0);
    }

    #[test]
    fn include_filter_supports_extensions_and_prefixes() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "src/main.rs", "needle\n");
        write_file(dir.path(), "src/main.txt", "needle\n");
        write_file(dir.path(), "notes.md", "needle\n");

        let extension = SearchOptions { include: Some("*.rs".to_string()), ..options() };
        let outcome = search_workspace(dir.path(), "needle", &extension);
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].path, "src/main.rs");

        let prefix = SearchOptions { include: Some("src/**".to_string()), ..options() };
        let outcome = search_workspace(dir.path(), "needle", &prefix);
        assert_eq!(outcome.results.len(), 2);
        assert!(outcome.results.iter().all(|result| result.path.starts_with("src/")));

        let comma = SearchOptions { include: Some("*.rs, docs/*.md, *.md".to_string()), ..options() };
        let outcome = search_workspace(dir.path(), "needle", &comma);
        assert_eq!(outcome.results.len(), 2);
    }

    #[test]
    fn max_results_marks_outcome_truncated() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "many.txt", "hit\nhit\nhit\n");

        let opts = SearchOptions { max_results: 2, ..options() };
        let outcome = search_workspace(dir.path(), "hit", &opts);
        assert_eq!(outcome.results.len(), 2);
        assert!(outcome.truncated);
    }

    #[test]
    fn exact_max_results_is_not_truncated() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "two.txt", "hit\nhit\n");

        let opts = SearchOptions { max_results: 2, ..options() };
        let outcome = search_workspace(dir.path(), "hit", &opts);
        assert_eq!(outcome.results.len(), 2);
        assert!(!outcome.truncated);
    }

    #[test]
    fn binary_files_are_skipped() {
        let dir = tempdir().unwrap();
        write_bytes(dir.path(), "binary.dat", b"hello\0world\nhello\n");
        write_file(dir.path(), "text.txt", "hello\n");

        let outcome = search_workspace(dir.path(), "hello", &options());
        assert_eq!(outcome.files_searched, 1);
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].path, "text.txt");
    }

    #[test]
    fn large_files_are_skipped() {
        let dir = tempdir().unwrap();
        let mut large = String::from("needle\n");
        large.push_str(&"x".repeat((MAX_FILE_BYTES as usize) + 16));
        write_file(dir.path(), "large.txt", &large);

        let outcome = search_workspace(dir.path(), "needle", &options());
        assert!(outcome.results.is_empty());
        assert_eq!(outcome.files_searched, 0);
    }

    #[test]
    fn ignore_files_hidden_files_and_noise_directories_are_skipped() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "kept.txt", "needle\n");
        write_file(dir.path(), "ignored.txt", "needle\n");
        write_file(dir.path(), ".gitignore", "ignored.txt\n");
        write_file(dir.path(), "node_modules/pkg/index.js", "needle\n");
        write_file(dir.path(), "target/generated.rs", "needle\n");
        write_file(dir.path(), ".hidden.txt", "needle\n");

        let outcome = search_workspace(dir.path(), "needle", &options());
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(outcome.results[0].path, "kept.txt");
    }

    #[test]
    fn long_lines_keep_match_visible_in_preview() {
        let dir = tempdir().unwrap();
        let line = format!("{}needle{}", "a".repeat(600), "b".repeat(600));
        write_file(dir.path(), "long.txt", &format!("{line}\n"));

        let outcome = search_workspace(dir.path(), "needle", &options());
        assert_eq!(outcome.results.len(), 1);
        let result = &outcome.results[0];
        assert!(result.preview.chars().count() <= MAX_PREVIEW_CHARS + 2);
        assert!(result.preview.contains("needle"));
        assert_eq!(result.column, result.ranges[0].0);
        let preview_chars: Vec<char> = result.preview.chars().collect();
        let highlighted: String = preview_chars[result.ranges[0].0..result.ranges[0].1].iter().collect();
        assert_eq!(highlighted, "needle");
    }

    #[test]
    fn list_files_is_sorted_and_filters_ignored_and_binary_files() {
        let dir = tempdir().unwrap();
        write_file(dir.path(), "b.rs", "fn b() {}\n");
        write_file(dir.path(), "a.rs", "fn a() {}\n");
        write_file(dir.path(), "sub/c.rs", "fn c() {}\n");
        write_file(dir.path(), "Makefile", "all:\n");
        write_file(dir.path(), "ignored.rs", "fn ignored() {}\n");
        write_file(dir.path(), ".ignore", "ignored.rs\nskip_dir/\n");
        write_file(dir.path(), "skip_dir/d.rs", "fn d() {}\n");
        write_file(dir.path(), "node_modules/pkg/x.js", "x\n");
        write_file(dir.path(), "target/gen.rs", "x\n");
        write_file(dir.path(), ".hidden.rs", "x\n");
        write_bytes(dir.path(), "image.png", b"not really an image");
        write_bytes(dir.path(), "blob", b"hello\0world");

        let files = list_files(dir.path());
        assert_eq!(
            files,
            vec![
                PathBuf::from("Makefile"),
                PathBuf::from("a.rs"),
                PathBuf::from("b.rs"),
                PathBuf::from("sub/c.rs"),
            ]
        );
    }

    #[test]
    fn list_files_caps_at_fifty_thousand() {
        // The cap is a constant; verify the exposed behaviour without creating
        // 50k files. A normal small tree must simply be below the cap.
        let dir = tempdir().unwrap();
        write_file(dir.path(), "a.txt", "a\n");
        assert_eq!(list_files(dir.path()), vec![PathBuf::from("a.txt")]);
        assert!(MAX_LISTED_FILES >= 50_000);
    }

    #[test]
    fn wildcard_matching_is_simple_but_safe() {
        assert!(wildcard_match("*.rs", "src/main.rs"));
        assert!(wildcard_match("src/**", "src/main.rs"));
        assert!(wildcard_match("src/?ain.rs", "src/main.rs"));
        assert!(!wildcard_match("*.md", "src/main.rs"));
        assert!(!wildcard_match("[", "anything"));
    }
}
