//! Unified diff parsing and generation for the review surface.
//! Implementation is isolated here so both Git diffs and agent patches share a
//! single, well-tested representation.
//!
//! Parsing is deliberately forgiving: malformed or truncated input yields
//! fewer files/hunks rather than a panic. Files are only emitted when a path is
//! known; a bare hunk with no `diff --git` / `---` / `+++` headers produces an
//! empty result.
//!
//! Generation always uses `a/{path}` and `b/{path}` headers (it does not emit
//! `/dev/null` headers), but uses standard zero-count hunk ranges such as
//! `@@ -0,0 +1,3 @@` when one side is empty.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hunk {
    pub header: String,
    pub old_start: usize,
    pub new_start: usize,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub hunks: Vec<Hunk>,
    pub added: usize,
    pub removed: usize,
    pub is_new: bool,
    pub is_deleted: bool,
}

pub fn parse_diff(text: &str) -> Vec<FileDiff> {
    parse_diff_impl(text)
}

pub fn parse_diff_impl(text: &str) -> Vec<FileDiff> {
    let mut files = Vec::new();
    let mut builder: Option<FileBuilder> = None;

    let mut in_hunk = false;
    let mut old_remaining = 0i64;
    let mut new_remaining = 0i64;
    let mut old_cursor = 0usize;
    let mut new_cursor = 0usize;

    for raw_line in text.split('\n') {
        // Normalise CRLF input. Generated CRLF diffs keep the CR as part of the
        // content line, so this only strips the line terminator.
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);

        if in_hunk {
            if old_remaining <= 0 && new_remaining <= 0 {
                in_hunk = false;
            } else if line.is_empty() {
                // Some tools omit the leading space on blank context lines.
                continue;
            } else {
                match line.as_bytes()[0] {
                    b' ' => {
                        let pushed = push_hunk_line(
                            &mut builder,
                            DiffLine {
                                kind: DiffLineKind::Context,
                                text: line[1..].to_string(),
                                old_line: Some(old_cursor),
                                new_line: Some(new_cursor),
                            },
                        );
                        if !pushed {
                            in_hunk = false;
                            continue;
                        }
                        old_cursor += 1;
                        new_cursor += 1;
                        old_remaining -= 1;
                        new_remaining -= 1;
                        continue;
                    }
                    b'+' => {
                        let pushed = push_hunk_line(
                            &mut builder,
                            DiffLine {
                                kind: DiffLineKind::Added,
                                text: line[1..].to_string(),
                                old_line: None,
                                new_line: Some(new_cursor),
                            },
                        );
                        if !pushed {
                            in_hunk = false;
                            continue;
                        }
                        new_cursor += 1;
                        new_remaining -= 1;
                        continue;
                    }
                    b'-' => {
                        let pushed = push_hunk_line(
                            &mut builder,
                            DiffLine {
                                kind: DiffLineKind::Removed,
                                text: line[1..].to_string(),
                                old_line: Some(old_cursor),
                                new_line: None,
                            },
                        );
                        if !pushed {
                            in_hunk = false;
                            continue;
                        }
                        old_cursor += 1;
                        old_remaining -= 1;
                        continue;
                    }
                    b'\\' => {
                        // "\ No newline at end of file" is metadata.
                        continue;
                    }
                    _ => {
                        // A new header or metadata line ended the hunk.
                        in_hunk = false;
                    }
                }
            }
        }

        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_builder(&mut builder, &mut files);
            let (old_path, new_path) = parse_git_paths(rest);
            let mut next = FileBuilder::default();
            next.old_path = old_path;
            next.new_path = new_path;
            builder = Some(next);
            in_hunk = false;
            continue;
        }

        if let Some(rest) = line.strip_prefix("--- ") {
            let needs_new_file = builder
                .as_ref()
                .map(|current| current.old_seen || !current.hunks.is_empty())
                .unwrap_or(true);
            if needs_new_file {
                flush_builder(&mut builder, &mut files);
                builder = Some(FileBuilder::default());
            }

            let current = builder.get_or_insert_with(FileBuilder::default);
            current.old_seen = true;
            match parse_diff_path(rest, "a/") {
                HeaderPath::Null => {
                    current.old_is_null = true;
                    current.old_path = None;
                }
                HeaderPath::Path(path) => {
                    current.old_is_null = false;
                    current.old_path = Some(path);
                }
            }
            in_hunk = false;
            continue;
        }

        if let Some(rest) = line.strip_prefix("+++ ") {
            let current = builder.get_or_insert_with(FileBuilder::default);
            current.new_seen = true;
            match parse_diff_path(rest, "b/") {
                HeaderPath::Null => {
                    current.new_is_null = true;
                    current.new_path = None;
                }
                HeaderPath::Path(path) => {
                    current.new_is_null = false;
                    current.new_path = Some(path);
                }
            }
            in_hunk = false;
            continue;
        }

        if line.starts_with("@@") {
            let Some(parsed) = parse_hunk_header(line) else {
                continue;
            };
            let Some(current) = builder.as_mut() else {
                // Hunks without any preceding file header are not a diff we can
                // attribute to a path. Ignore them rather than inventing one.
                continue;
            };
            current.hunks.push(Hunk {
                header: line.to_string(),
                old_start: parsed.old_start,
                new_start: parsed.new_start,
                lines: Vec::new(),
            });
            old_cursor = parsed.old_start;
            new_cursor = parsed.new_start;
            old_remaining = parsed.old_count as i64;
            new_remaining = parsed.new_count as i64;
            in_hunk = true;
            continue;
        }

        // Everything else (index, mode, rename/binary metadata, timestamps,
        // commit headers, plain prose) is ignored.
    }

    flush_builder(&mut builder, &mut files);
    files
}

pub fn make_unified_diff(old: &str, new: &str, path: &str) -> String {
    make_unified_diff_impl(old, new, path)
}

pub fn make_unified_diff_impl(old: &str, new: &str, path: &str) -> String {
    if old == new {
        return String::new();
    }

    let old_lines = split_lines(old);
    let new_lines = split_lines(new);

    let records = if old_lines.len() + new_lines.len() > MAX_INPUT_LINES {
        coarse_records(&old_lines, &new_lines)
    } else {
        match myers_ops(&old_lines, &new_lines) {
            Some(ops) => build_records(&old_lines, &new_lines, &ops),
            // Too many edits for the memory/time guard: emit a correct (if
            // coarse) whole-file replacement.
            None => coarse_records(&old_lines, &new_lines),
        }
    };

    format_diff(&records, path)
}

// ---------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------

const CONTEXT_LINES: usize = 3;
const MAX_INPUT_LINES: usize = 20_000;
/// Cap on the Myers edit distance. Beyond this we fall back to a whole-file
/// replacement hunk, which bounds both runtime and trace memory.
const MYERS_MAX_D: usize = 2048;

#[derive(Default)]
struct FileBuilder {
    old_path: Option<String>,
    new_path: Option<String>,
    old_seen: bool,
    new_seen: bool,
    old_is_null: bool,
    new_is_null: bool,
    hunks: Vec<Hunk>,
}

impl FileBuilder {
    fn finish(self) -> Option<FileDiff> {
        let path = if self.new_is_null {
            self.old_path.clone()
        } else {
            self.new_path.clone().or_else(|| self.old_path.clone())
        }?;
        if path.is_empty() {
            return None;
        }

        let old_path = if self.old_is_null {
            None
        } else {
            self.old_path.clone().filter(|old| old != &path)
        };

        let mut added = 0usize;
        let mut removed = 0usize;
        for hunk in &self.hunks {
            for line in &hunk.lines {
                match line.kind {
                    DiffLineKind::Added => added += 1,
                    DiffLineKind::Removed => removed += 1,
                    DiffLineKind::Context => {}
                }
            }
        }

        Some(FileDiff {
            path,
            old_path,
            hunks: self.hunks,
            added,
            removed,
            is_new: self.old_is_null,
            is_deleted: self.new_is_null,
        })
    }
}

enum HeaderPath {
    Null,
    Path(String),
}

struct ParsedHunk {
    old_start: usize,
    old_count: usize,
    new_start: usize,
    new_count: usize,
}

fn flush_builder(builder: &mut Option<FileBuilder>, files: &mut Vec<FileDiff>) {
    if let Some(current) = builder.take() {
        if let Some(file) = current.finish() {
            files.push(file);
        }
    }
}

fn push_hunk_line(builder: &mut Option<FileBuilder>, line: DiffLine) -> bool {
    if let Some(current) = builder.as_mut() {
        if let Some(hunk) = current.hunks.last_mut() {
            hunk.lines.push(line);
            return true;
        }
    }
    false
}

fn strip_diff_prefix(value: &str, prefix: &str) -> String {
    value.strip_prefix(prefix).unwrap_or(value).to_string()
}

fn parse_diff_path(value: &str, prefix: &str) -> HeaderPath {
    let value = value.strip_suffix('\r').unwrap_or(value);

    if value.starts_with('"') {
        if let Some((unquoted, _)) = parse_quoted(value) {
            if unquoted == "/dev/null" {
                return HeaderPath::Null;
            }
            return HeaderPath::Path(strip_diff_prefix(&unquoted, prefix));
        }
    }

    // Plain unified diffs may append a timestamp after a tab.
    let raw = match value.find('\t') {
        Some(index) => &value[..index],
        None => value,
    };

    if raw == "/dev/null" {
        HeaderPath::Null
    } else {
        HeaderPath::Path(strip_diff_prefix(raw, prefix))
    }
}

fn parse_git_paths(rest: &str) -> (Option<String>, Option<String>) {
    let rest = rest.strip_suffix('\r').unwrap_or(rest);

    if rest.starts_with('"') {
        if let Some((first, consumed)) = parse_quoted(rest) {
            let remainder = rest[consumed..].trim_start();
            let second = if remainder.starts_with('"') {
                parse_quoted(remainder).map(|(value, _)| value)
            } else if remainder.is_empty() {
                None
            } else {
                Some(remainder.to_string())
            };
            return (
                Some(strip_diff_prefix(&first, "a/")),
                second.map(|value| strip_diff_prefix(&value, "b/")),
            );
        }
    }

    // Git does not quote spaces, so the last " b/" is the most reliable split
    // for the common `a/<path> b/<path>` form.
    if let Some(index) = rest.rfind(" b/") {
        let old = &rest[..index];
        let new = &rest[index + 1..];
        return (Some(strip_diff_prefix(old, "a/")), Some(strip_diff_prefix(new, "b/")));
    }

    let mut parts = rest.splitn(2, ' ');
    let old = parts.next().filter(|part| !part.is_empty());
    let new = parts.next().filter(|part| !part.is_empty());
    (
        old.map(|value| strip_diff_prefix(value, "a/")),
        new.map(|value| strip_diff_prefix(value, "b/")),
    )
}

/// Parse a git C-style quoted path. Returns the unescaped value and the byte
/// offset just past the closing quote. Unterminated input is accepted
/// best-effort instead of failing.
fn parse_quoted(value: &str) -> Option<(String, usize)> {
    let mut chars = value.char_indices();
    match chars.next() {
        Some((_, '"')) => {}
        _ => return None,
    }

    let mut out = String::new();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '"' => return Some((out, index + 1)),
            '\\' => match chars.next() {
                Some((_, 't')) => out.push('\t'),
                Some((_, 'n')) => out.push('\n'),
                Some((_, 'r')) => out.push('\r'),
                Some((_, '"')) => out.push('"'),
                Some((_, '\\')) => out.push('\\'),
                Some((_, 'a')) => out.push('\x07'),
                Some((_, 'b')) => out.push('\x08'),
                Some((_, 'f')) => out.push('\x0c'),
                Some((_, 'v')) => out.push('\x0b'),
                Some((_, first)) if ('0'..='7').contains(&first) => {
                    let mut value = first.to_digit(8).unwrap_or(0);
                    let mut consumed = 0;
                    while consumed < 2 {
                        match chars.clone().next() {
                            Some((_, next)) if ('0'..='7').contains(&next) => {
                                value = value * 8 + next.to_digit(8).unwrap_or(0);
                                chars.next();
                                consumed += 1;
                            }
                            _ => break,
                        }
                    }
                    if let Some(ch) = char::from_u32(value) {
                        out.push(ch);
                    }
                }
                Some((_, other)) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }

    Some((out, value.len()))
}

fn parse_hunk_header(line: &str) -> Option<ParsedHunk> {
    let rest = line.strip_prefix("@@")?.trim_start();
    let body = match rest.find("@@") {
        Some(index) => &rest[..index],
        None => rest,
    };

    let mut old_range = None;
    let mut new_range = None;
    for token in body.split_whitespace() {
        if let Some(value) = token.strip_prefix('-') {
            old_range = parse_hunk_range(value);
        } else if let Some(value) = token.strip_prefix('+') {
            new_range = parse_hunk_range(value);
        }
    }

    let (old_start, old_count) = old_range?;
    let (new_start, new_count) = new_range?;
    Some(ParsedHunk { old_start, old_count, new_start, new_count })
}

fn parse_hunk_range(value: &str) -> Option<(usize, usize)> {
    let mut parts = value.split(',');
    let start = parts.next()?.parse::<usize>().ok()?;
    let count = match parts.next() {
        Some(count) => count.parse::<usize>().ok()?,
        None => 1,
    };
    Some((start, count))
}

// ---------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line<'a> {
    text: &'a str,
    has_newline: bool,
}

#[derive(Debug, Clone, Copy)]
enum EditOp {
    Keep(usize, usize),
    Delete(usize),
    Insert(usize),
}

#[derive(Debug, Clone, Copy)]
struct Record<'a> {
    kind: DiffLineKind,
    text: &'a str,
    has_newline: bool,
    old_line: Option<usize>,
    new_line: Option<usize>,
}

/// Split into lines while preserving each line's terminator information.
/// `text` excludes the `\n` but keeps a preceding `\r`, so CRLF patches carry
/// the CR through to the generated diff. The final line without a trailing
/// newline is marked accordingly.
fn split_lines(text: &str) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    for (index, ch) in text.char_indices() {
        if ch == '\n' {
            lines.push(Line { text: &text[start..index], has_newline: true });
            start = index + 1;
        }
    }
    if start < text.len() {
        lines.push(Line { text: &text[start..], has_newline: false });
    }
    lines
}

fn myers_ops(old: &[Line<'_>], new: &[Line<'_>]) -> Option<Vec<EditOp>> {
    let n = old.len();
    let m = new.len();
    let max = n + m;
    if max == 0 {
        return Some(Vec::new());
    }

    let cap = max.min(MYERS_MAX_D);
    let offset = max as isize;
    let mut v = vec![0isize; 2 * max + 1];
    let mut trace: Vec<Vec<isize>> = Vec::with_capacity(cap + 1);
    let mut found: Option<usize> = None;

    'search: for d in 0..=cap {
        let d_i = d as isize;

        // Snapshot only the diagonals that have been visited so far. Storing
        // just [-d, d] keeps memory proportional to d^2 instead of d * (n+m).
        let mut snapshot = Vec::with_capacity(2 * d + 1);
        for k in -d_i..=d_i {
            snapshot.push(v[(k + offset) as usize]);
        }
        trace.push(snapshot);

        for k in (-d_i..=d_i).step_by(2) {
            let index = (k + offset) as usize;
            let mut x = if k == -d_i || (k != d_i && v[index - 1] < v[index + 1]) {
                v[index + 1]
            } else {
                v[index - 1] + 1
            };
            let mut y = x - k;
            while x >= 0
                && y >= 0
                && (x as usize) < n
                && (y as usize) < m
                && old[x as usize] == new[y as usize]
            {
                x += 1;
                y += 1;
            }
            v[index] = x;
            if x >= n as isize && y >= m as isize {
                found = Some(d);
                break 'search;
            }
        }
    }

    let final_d = found?;
    let mut x = n as isize;
    let mut y = m as isize;
    let mut reversed: Vec<EditOp> = Vec::with_capacity(n + m);

    for d in (0..=final_d).rev() {
        let d_i = d as isize;
        let snapshot = &trace[d];
        let k = x - y;
        let get = |diagonal: isize| -> isize {
            let index = diagonal + d_i;
            if index >= 0 && index < snapshot.len() as isize {
                snapshot[index as usize]
            } else {
                0
            }
        };

        let prev_k = if k == -d_i || (k != d_i && get(k - 1) < get(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = get(prev_k);
        let prev_y = prev_x - prev_k;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            if x >= 0 && y >= 0 {
                reversed.push(EditOp::Keep(x as usize, y as usize));
            }
        }

        if d > 0 {
            if x == prev_x {
                if prev_y >= 0 {
                    reversed.push(EditOp::Insert(prev_y as usize));
                }
            } else if prev_x >= 0 {
                reversed.push(EditOp::Delete(prev_x as usize));
            }
        }

        x = prev_x;
        y = prev_y;
    }

    reversed.reverse();
    Some(reversed)
}

fn build_records<'text, 'slice>(
    old: &'slice [Line<'text>],
    new: &'slice [Line<'text>],
    ops: &[EditOp],
) -> Vec<Record<'text>> {
    let mut records = Vec::with_capacity(ops.len());
    for op in ops {
        match *op {
            EditOp::Keep(old_index, new_index) => {
                let line = old[old_index];
                records.push(Record {
                    kind: DiffLineKind::Context,
                    text: line.text,
                    has_newline: line.has_newline,
                    old_line: Some(old_index + 1),
                    new_line: Some(new_index + 1),
                });
            }
            EditOp::Delete(old_index) => {
                let line = old[old_index];
                records.push(Record {
                    kind: DiffLineKind::Removed,
                    text: line.text,
                    has_newline: line.has_newline,
                    old_line: Some(old_index + 1),
                    new_line: None,
                });
            }
            EditOp::Insert(new_index) => {
                let line = new[new_index];
                records.push(Record {
                    kind: DiffLineKind::Added,
                    text: line.text,
                    has_newline: line.has_newline,
                    old_line: None,
                    new_line: Some(new_index + 1),
                });
            }
        }
    }
    records
}

fn coarse_records<'text, 'slice>(
    old: &'slice [Line<'text>],
    new: &'slice [Line<'text>],
) -> Vec<Record<'text>> {
    let mut ops = Vec::with_capacity(old.len() + new.len());
    for index in 0..old.len() {
        ops.push(EditOp::Delete(index));
    }
    for index in 0..new.len() {
        ops.push(EditOp::Insert(index));
    }
    build_records(old, new, &ops)
}

fn format_diff(records: &[Record<'_>], path: &str) -> String {
    let changes: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, record)| record.kind != DiffLineKind::Context)
        .map(|(index, _)| index)
        .collect();
    if changes.is_empty() {
        return String::new();
    }

    let mut hunk_ranges: Vec<(usize, usize)> = Vec::new();
    let mut start = changes[0].saturating_sub(CONTEXT_LINES);
    let mut end = (changes[0] + CONTEXT_LINES + 1).min(records.len());

    for &change in &changes[1..] {
        let candidate_start = change.saturating_sub(CONTEXT_LINES);
        if candidate_start <= end {
            end = (change + CONTEXT_LINES + 1).min(records.len());
        } else {
            hunk_ranges.push((start, end));
            start = candidate_start;
            end = (change + CONTEXT_LINES + 1).min(records.len());
        }
    }
    hunk_ranges.push((start, end));

    let mut out = String::new();
    out.push_str("--- a/");
    out.push_str(path);
    out.push('\n');
    out.push_str("+++ b/");
    out.push_str(path);
    out.push('\n');

    for (hunk_start, hunk_end) in hunk_ranges {
        let hunk = &records[hunk_start..hunk_end];
        let old_count = hunk.iter().filter(|record| record.old_line.is_some()).count();
        let new_count = hunk.iter().filter(|record| record.new_line.is_some()).count();

        let old_start = if old_count > 0 {
            hunk.iter().find_map(|record| record.old_line).unwrap_or(0)
        } else {
            records[..hunk_start]
                .iter()
                .rev()
                .find_map(|record| record.old_line)
                .unwrap_or(0)
        };
        let new_start = if new_count > 0 {
            hunk.iter().find_map(|record| record.new_line).unwrap_or(0)
        } else {
            records[..hunk_start]
                .iter()
                .rev()
                .find_map(|record| record.new_line)
                .unwrap_or(0)
        };

        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            old_start, old_count, new_start, new_count
        ));

        for record in hunk {
            out.push(match record.kind {
                DiffLineKind::Context => ' ',
                DiffLineKind::Added => '+',
                DiffLineKind::Removed => '-',
            });
            out.push_str(record.text);
            out.push('\n');
            if !record.has_newline {
                out.push_str("\\ No newline at end of file\n");
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines_of(text: &str) -> Vec<String> {
        if text.is_empty() {
            return Vec::new();
        }
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        if text.ends_with('\n') {
            lines.pop();
        }
        lines
    }

    /// Reconstruct the new file from a parsed diff plus the old lines. Used to
    /// verify generator/parser round-trips.
    fn apply_file(file: &FileDiff, old_lines: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        let mut cursor = 0usize;

        for hunk in &file.hunks {
            let old_count = hunk.lines.iter().filter(|line| line.old_line.is_some()).count();
            let start = if old_count > 0 {
                hunk.lines
                    .iter()
                    .find_map(|line| line.old_line)
                    .expect("non-empty hunk has an old line")
                    - 1
            } else {
                hunk.old_start
            };
            assert!(start >= cursor, "overlapping or out-of-order hunks");
            out.extend(old_lines[cursor..start].iter().cloned());

            for line in &hunk.lines {
                match line.kind {
                    DiffLineKind::Context => out.push(line.text.clone()),
                    DiffLineKind::Removed => {}
                    DiffLineKind::Added => out.push(line.text.clone()),
                }
            }
            cursor = start + old_count;
        }

        out.extend(old_lines[cursor..].iter().cloned());
        out
    }

    #[test]
    fn parses_simple_add_and_remove() {
        let text = "\
--- a/file.txt
+++ b/file.txt
@@ -1,3 +1,3 @@
 one
-two
+TWO
 three
";
        let files = parse_diff(text);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.path, "file.txt");
        assert_eq!(file.old_path, None);
        assert_eq!(file.added, 1);
        assert_eq!(file.removed, 1);
        assert!(!file.is_new);
        assert!(!file.is_deleted);
        assert_eq!(file.hunks.len(), 1);

        let hunk = &file.hunks[0];
        assert_eq!(hunk.header, "@@ -1,3 +1,3 @@");
        assert_eq!(hunk.old_start, 1);
        assert_eq!(hunk.new_start, 1);
        let kinds: Vec<DiffLineKind> = hunk.lines.iter().map(|line| line.kind).collect();
        assert_eq!(
            kinds,
            vec![
                DiffLineKind::Context,
                DiffLineKind::Removed,
                DiffLineKind::Added,
                DiffLineKind::Context,
            ]
        );
        let texts: Vec<&str> = hunk.lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, vec!["one", "two", "TWO", "three"]);
        assert_eq!(hunk.lines[0].old_line, Some(1));
        assert_eq!(hunk.lines[0].new_line, Some(1));
        assert_eq!(hunk.lines[1].old_line, Some(2));
        assert_eq!(hunk.lines[1].new_line, None);
        assert_eq!(hunk.lines[2].old_line, None);
        assert_eq!(hunk.lines[2].new_line, Some(2));
        assert_eq!(hunk.lines[3].old_line, Some(3));
        assert_eq!(hunk.lines[3].new_line, Some(3));
    }

    #[test]
    fn parses_multiple_hunks_and_counts_changes() {
        let text = "\
diff --git a/x.txt b/x.txt
index 1111111..2222222 100644
--- a/x.txt
+++ b/x.txt
@@ -1,3 +1,3 @@
 a
-b
+B
 c
@@ -10,3 +10,4 @@ section
 j
-k
+K
 l
+m
";
        let files = parse_diff(text);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.path, "x.txt");
        assert_eq!(file.hunks.len(), 2);
        assert_eq!(file.hunks[0].old_start, 1);
        assert_eq!(file.hunks[1].old_start, 10);
        assert_eq!(file.hunks[1].new_start, 10);
        assert_eq!(file.added, 3);
        assert_eq!(file.removed, 2);
        let second_texts: Vec<&str> = file.hunks[1].lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(second_texts, vec!["j", "k", "K", "l", "m"]);
    }

    #[test]
    fn parses_new_file_with_dev_null() {
        let text = "\
diff --git a/new.txt b/new.txt
new file mode 100644
index 0000000..e69de29
--- /dev/null
+++ b/new.txt
@@ -0,0 +1,2 @@
+hello
+world
";
        let files = parse_diff(text);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert!(file.is_new);
        assert!(!file.is_deleted);
        assert_eq!(file.path, "new.txt");
        assert_eq!(file.old_path, None);
        assert_eq!(file.added, 2);
        assert_eq!(file.removed, 0);
        assert_eq!(file.hunks[0].old_start, 0);
        assert_eq!(file.hunks[0].new_start, 1);
        assert!(file.hunks[0].lines.iter().all(|line| line.kind == DiffLineKind::Added));
    }

    #[test]
    fn parses_deleted_file_with_dev_null() {
        let text = "\
diff --git a/old.txt b/old.txt
deleted file mode 100644
index e69de29..0000000
--- a/old.txt
+++ /dev/null
@@ -1,2 +0,0 @@
-bye
-gone
";
        let files = parse_diff(text);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert!(file.is_deleted);
        assert!(!file.is_new);
        assert_eq!(file.path, "old.txt");
        assert_eq!(file.old_path, None);
        assert_eq!(file.added, 0);
        assert_eq!(file.removed, 2);
        assert_eq!(file.hunks[0].new_start, 0);
    }

    #[test]
    fn ignores_no_newline_markers() {
        let text = "\
--- a/x.txt
+++ b/x.txt
@@ -1 +1 @@
-old
\\ No newline at end of file
+new
\\ No newline at end of file
";
        let files = parse_diff(text);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.added, 1);
        assert_eq!(file.removed, 1);
        assert_eq!(file.hunks[0].lines.len(), 2);
    }

    #[test]
    fn parses_multiple_files_and_paths_with_spaces() {
        let text = "\
diff --git a/one.txt b/one.txt
--- a/one.txt
+++ b/one.txt
@@ -1 +1 @@
-a
+b
diff --git a/my file.txt b/my file.txt
--- a/my file.txt
+++ b/my file.txt
@@ -1 +1 @@
-c
+d
";
        let files = parse_diff(text);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "one.txt");
        assert_eq!(files[1].path, "my file.txt");
        assert_eq!(files[1].added, 1);
        assert_eq!(files[1].removed, 1);
    }

    #[test]
    fn parses_quoted_paths_and_timestamps() {
        let quoted = "\
diff --git \"a/foo\\tbar.txt\" \"b/foo\\tbar.txt\"
--- \"a/foo\\tbar.txt\"
+++ \"b/foo\\tbar.txt\"
@@ -1 +1 @@
-a
+b
";
        let files = parse_diff(quoted);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "foo\tbar.txt");

        let timestamped = "\
--- a/file.txt\t2024-01-01 00:00:00
+++ b/file.txt\t2024-01-01 00:00:00
@@ -1 +1 @@
-a
+b
";
        let files = parse_diff(timestamped);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "file.txt");
    }

    #[test]
    fn parses_renamed_file_old_path() {
        let text = "\
diff --git a/old name.txt b/new name.txt
similarity index 90%
rename from old name.txt
rename to new name.txt
--- a/old name.txt
+++ b/new name.txt
@@ -1 +1 @@
-a
+b
";
        let files = parse_diff(text);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "new name.txt");
        assert_eq!(files[0].old_path.as_deref(), Some("old name.txt"));
    }

    #[test]
    fn crlf_diff_text_is_normalised() {
        let text = "--- a/x.txt\r\n+++ b/x.txt\r\n@@ -1 +1 @@\r\n-a\r\n+b\r\n";
        let files = parse_diff(text);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].hunks[0].lines[0].text, "a");
        assert_eq!(files[0].hunks[0].lines[1].text, "b");
    }

    #[test]
    fn hunk_without_file_headers_is_ignored() {
        let files = parse_diff("@@ -1 +1 @@\n-a\n+b\n");
        assert!(files.is_empty());
    }

    #[test]
    fn malformed_input_never_panics() {
        let inputs = [
            "",
            "not a diff at all",
            "---",
            "+++",
            "--- a/x",
            "+++ b/x",
            "diff --git",
            "diff --git a/x",
            "@@",
            "@@ -1",
            "@@ -1, +1 @@",
            "@@ -1,2 +1,2 @@\n-a\n+b",
            "--- a/x\n+++ b/x\n@@ -999,999 +999,999 @@\n plain",
            "--- \"unterminated\n+++ \"also unterminated\n@@ -1 +1 @@\n-a\n+b",
            "diff --git \"a/x y\" b/z\n--- a/x\n+++ b/z\n@@ -1 +1 @@",
            "\0\0\0",
        ];
        for input in inputs {
            let _ = parse_diff(input);
        }
    }

    #[test]
    fn identical_inputs_produce_empty_diff() {
        assert_eq!(make_unified_diff("", "", "x.txt"), "");
        assert_eq!(make_unified_diff("a\nb\n", "a\nb\n", "x.txt"), "");
    }

    #[test]
    fn generates_exact_simple_replacement() {
        let diff = make_unified_diff("a\nb\nc\n", "a\nB\nc\n", "file.txt");
        assert_eq!(
            diff,
            "--- a/file.txt\n+++ b/file.txt\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n"
        );
    }

    #[test]
    fn generates_new_file_range_with_zero_old_count() {
        let diff = make_unified_diff("", "a\nb\n", "new.txt");
        assert!(diff.starts_with("--- a/new.txt\n+++ b/new.txt\n"));
        assert!(diff.contains("@@ -0,0 +1,2 @@\n+a\n+b\n"));

        let files = parse_diff(&diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].added, 2);
        assert_eq!(files[0].removed, 0);
        assert_eq!(files[0].hunks.len(), 1);
    }

    #[test]
    fn generates_deleted_file_range_with_zero_new_count() {
        let diff = make_unified_diff("a\nb\n", "", "gone.txt");
        assert!(diff.contains("@@ -1,2 +0,0 @@\n-a\n-b\n"));

        let files = parse_diff(&diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].added, 0);
        assert_eq!(files[0].removed, 2);
    }

    #[test]
    fn marks_missing_trailing_newlines() {
        let diff = make_unified_diff("a\nb", "a\nc", "x.txt");
        assert!(diff.contains("-b\n\\ No newline at end of file\n"));
        assert!(diff.contains("+c\n\\ No newline at end of file\n"));
        assert_eq!(diff.matches("\\ No newline at end of file").count(), 2);

        let files = parse_diff(&diff);
        assert_eq!(files[0].added, 1);
        assert_eq!(files[0].removed, 1);
    }

    #[test]
    fn detects_newline_only_change() {
        let diff = make_unified_diff("a", "a\n", "x.txt");
        assert!(diff.contains("-a\n\\ No newline at end of file\n"));
        assert!(diff.contains("+a\n"));
        let files = parse_diff(&diff);
        assert_eq!(files[0].added, 1);
        assert_eq!(files[0].removed, 1);
    }

    #[test]
    fn preserves_crlf_line_endings() {
        let diff = make_unified_diff("a\r\nb\r\n", "a\r\nc\r\n", "x.txt");
        assert!(diff.contains("-b\r\n"));
        assert!(diff.contains("+c\r\n"));

        // The parser normalises CRLF while retaining the content.
        let files = parse_diff(&diff);
        assert_eq!(files.len(), 1);
        let texts: Vec<&str> = files[0].hunks[0].lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, vec!["a", "b", "c"]);
    }

    #[test]
    fn generates_multiple_hunks_with_three_lines_of_context() {
        let old_lines: Vec<String> = (1..=20).map(|index| format!("line {index}")).collect();
        let mut new_lines = old_lines.clone();
        new_lines[1] = "changed 2".to_string();
        new_lines[17] = "changed 18".to_string();
        let old = format!("{}\n", old_lines.join("\n"));
        let new = format!("{}\n", new_lines.join("\n"));

        let diff = make_unified_diff(&old, &new, "file.txt");
        let files = parse_diff(&diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].hunks.len(), 2);
        assert_eq!(files[0].added, 2);
        assert_eq!(files[0].removed, 2);
        assert_eq!(apply_file(&files[0], &old_lines), new_lines);
    }

    #[test]
    fn round_trips_insertions_and_deletions() {
        let cases = [
            ("b\nc\n", "a\nb\nc\n"),
            ("a\nb\nc\n", "a\nc\n"),
            ("a\nb\n", "a\n"),
            ("a\n", "a\nb\n"),
            ("", "x\ny\n"),
            ("x\ny\n", ""),
            ("a\nb\nc\nd\n", "a\nB\nc\nD\n"),
        ];

        for (old, new) in cases {
            let diff = make_unified_diff(old, new, "round trip.txt");
            let files = parse_diff(&diff);
            assert_eq!(files.len(), 1, "diff was:\n{diff}");
            assert_eq!(files[0].path, "round trip.txt");
            let old_lines = lines_of(old);
            let new_lines = lines_of(new);
            assert_eq!(apply_file(&files[0], &old_lines), new_lines, "diff was:\n{diff}");
        }
    }

    #[test]
    fn generated_headers_round_trip_paths_with_spaces() {
        let diff = make_unified_diff("a\n", "b\n", "dir/my file.txt");
        assert!(diff.starts_with("--- a/dir/my file.txt\n"));
        let files = parse_diff(&diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "dir/my file.txt");
    }

    #[test]
    fn large_inputs_fall_back_to_one_whole_file_hunk() {
        let old: String = (0..10_001).map(|index| format!("old {index}\n")).collect();
        let new: String = (0..10_001).map(|index| format!("new {index}\n")).collect();
        let diff = make_unified_diff(&old, &new, "big.txt");
        let files = parse_diff(&diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].hunks.len(), 1);
        assert_eq!(files[0].added, 10_001);
        assert_eq!(files[0].removed, 10_001);
        assert!(diff.contains("@@ -1,10001 +1,10001 @@"));
    }

    #[test]
    fn myers_operations_reconstruct_the_new_sequence() {
        let cases: Vec<(Vec<&str>, Vec<&str>)> = vec![
            (vec!["a", "b", "c"], vec!["a", "x", "c"]),
            (vec!["a", "b", "c", "a", "b", "b", "a"], vec!["c", "b", "a", "b", "a", "c"]),
            (vec![], vec!["a", "b"]),
            (vec!["a", "b"], vec![]),
            (vec!["same"], vec!["same"]),
            (vec!["a", "b", "c", "d", "e"], vec!["e", "d", "c", "b", "a"]),
        ];

        for (old_text, new_text) in cases {
            let old: Vec<Line<'_>> = old_text
                .iter()
                .map(|text| Line { text, has_newline: true })
                .collect();
            let new: Vec<Line<'_>> = new_text
                .iter()
                .map(|text| Line { text, has_newline: true })
                .collect();
            let ops = myers_ops(&old, &new).expect("small diffs always fit the cap");

            let mut old_index = 0usize;
            let mut rebuilt: Vec<&str> = Vec::new();
            for op in ops {
                match op {
                    EditOp::Keep(oi, ni) => {
                        assert_eq!(oi, old_index);
                        assert_eq!(old[oi].text, new[ni].text);
                        rebuilt.push(new[ni].text);
                        old_index += 1;
                    }
                    EditOp::Delete(oi) => {
                        assert_eq!(oi, old_index);
                        old_index += 1;
                    }
                    EditOp::Insert(ni) => rebuilt.push(new[ni].text),
                }
            }
            assert_eq!(old_index, old.len());
            assert_eq!(rebuilt, new_text);
        }
    }
}
