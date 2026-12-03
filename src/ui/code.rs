//! Read-only code: language detection and syntax colouring for file
//! previews and diffs. (Palm no longer ships a text editor; projects open in
//! your own editor, and the agent does the typing.)

use std::path::Path;

use eframe::egui;
use egui::{Color32, FontId};

// ---------------------------------------------------------------------------
// Language model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Swift,
    Go,
    Java,
    Kotlin,
    C,
    Cpp,
    CSharp,
    Ruby,
    Php,
    Shell,
    Html,
    Css,
    Json,
    Yaml,
    Toml,
    Markdown,
    Sql,
    Lua,
    Dart,
    Plain,
}

impl Lang {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match ext.as_str() {
            "rs" => Lang::Rust,
            "py" | "pyi" => Lang::Python,
            "js" | "mjs" | "cjs" => Lang::JavaScript,
            "jsx" => Lang::JavaScript,
            "ts" | "tsx" | "mts" | "cts" => Lang::TypeScript,
            "swift" => Lang::Swift,
            "go" => Lang::Go,
            "java" => Lang::Java,
            "kt" | "kts" => Lang::Kotlin,
            "c" | "h" => Lang::C,
            "cc" | "cpp" | "cxx" | "hpp" | "hxx" | "mm" => Lang::Cpp,
            "cs" => Lang::CSharp,
            "rb" => Lang::Ruby,
            "php" => Lang::Php,
            "sh" | "bash" | "zsh" | "fish" => Lang::Shell,
            "html" | "htm" | "vue" | "svelte" => Lang::Html,
            "css" | "scss" | "sass" | "less" => Lang::Css,
            "json" | "jsonc" => Lang::Json,
            "yaml" | "yml" => Lang::Yaml,
            "toml" => Lang::Toml,
            "md" | "markdown" | "mdx" => Lang::Markdown,
            "sql" => Lang::Sql,
            "lua" => Lang::Lua,
            "dart" => Lang::Dart,
            _ => {
                if name.eq_ignore_ascii_case("Dockerfile") {
                    Lang::Shell
                } else if name.eq_ignore_ascii_case("Makefile") {
                    Lang::Shell
                } else if name.starts_with('.') && name.len() > 1 {
                    Lang::Shell
                } else {
                    Lang::Plain
                }
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::Python => "Python",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript => "TypeScript",
            Lang::Swift => "Swift",
            Lang::Go => "Go",
            Lang::Java => "Java",
            Lang::Kotlin => "Kotlin",
            Lang::C => "C",
            Lang::Cpp => "C++",
            Lang::CSharp => "C#",
            Lang::Ruby => "Ruby",
            Lang::Php => "PHP",
            Lang::Shell => "Shell",
            Lang::Html => "HTML",
            Lang::Css => "CSS",
            Lang::Json => "JSON",
            Lang::Yaml => "YAML",
            Lang::Toml => "TOML",
            Lang::Markdown => "Markdown",
            Lang::Sql => "SQL",
            Lang::Lua => "Lua",
            Lang::Dart => "Dart",
            Lang::Plain => "Plain Text",
        }
    }

    fn line_comment(self) -> Option<&'static str> {
        match self {
            Lang::Rust
            | Lang::JavaScript
            | Lang::TypeScript
            | Lang::Swift
            | Lang::Go
            | Lang::Java
            | Lang::Kotlin
            | Lang::C
            | Lang::Cpp
            | Lang::CSharp
            | Lang::Dart => Some("//"),
            Lang::Python | Lang::Ruby | Lang::Shell | Lang::Yaml | Lang::Toml => Some("#"),
            Lang::Php => Some("//"),
            Lang::Sql => Some("--"),
            Lang::Lua => Some("--"),
            _ => None,
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Lang::Rust => &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
                "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
                "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
                "super", "trait", "true", "type", "unsafe", "use", "where", "while", "union",
            ],
            Lang::Python => &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
                "elif", "else", "except", "False", "finally", "for", "from", "global", "if",
                "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise",
                "return", "True", "try", "while", "with", "yield", "match", "case",
            ],
            Lang::JavaScript | Lang::TypeScript => &[
                "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
                "debugger", "default", "delete", "do", "else", "export", "extends", "false",
                "finally", "for", "from", "function", "get", "if", "import", "in", "instanceof",
                "interface", "let", "new", "null", "of", "return", "set", "static", "super",
                "switch", "this", "throw", "true", "try", "type", "typeof", "undefined", "var",
                "void", "while", "with", "yield", "enum", "implements", "private", "protected",
                "public", "readonly", "declare", "namespace", "abstract", "satisfies", "keyof",
            ],
            Lang::Swift => &[
                "associatedtype", "class", "deinit", "enum", "extension", "fileprivate", "func",
                "import", "init", "inout", "internal", "let", "open", "operator", "private",
                "protocol", "public", "static", "struct", "subscript", "typealias", "var", "break",
                "case", "continue", "default", "defer", "do", "else", "fallthrough", "for", "guard",
                "if", "in", "repeat", "return", "switch", "where", "while", "as", "Any", "catch",
                "false", "is", "nil", "rethrows", "super", "self", "Self", "throw", "throws",
                "true", "try", "async", "await", "some", "any", "actor", "nonisolated",
            ],
            Lang::Go => &[
                "break", "case", "chan", "const", "continue", "default", "defer", "else",
                "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map",
                "package", "range", "return", "select", "struct", "switch", "type", "var", "nil",
                "true", "false", "iota", "any", "error", "string", "int", "bool", "byte", "rune",
            ],
            Lang::Java | Lang::Kotlin | Lang::CSharp | Lang::Dart => &[
                "abstract", "as", "async", "await", "break", "case", "catch", "class", "const",
                "continue", "default", "delegate", "delete", "do", "else", "enum", "extends",
                "false", "final", "finally", "for", "foreach", "fun", "if", "implements", "import",
                "in", "interface", "internal", "is", "let", "namespace", "new", "null", "object",
                "override", "package", "private", "protected", "public", "readonly", "record",
                "return", "sealed", "static", "struct", "super", "switch", "this", "throw", "true",
                "try", "typealias", "val", "var", "virtual", "void", "when", "while", "yield",
            ],
            Lang::C | Lang::Cpp => &[
                "auto", "break", "case", "catch", "class", "const", "constexpr", "continue",
                "default", "delete", "do", "else", "enum", "explicit", "extern", "false", "for",
                "friend", "goto", "if", "inline", "mutable", "namespace", "new", "noexcept",
                "nullptr", "operator", "private", "protected", "public", "register", "return",
                "sizeof", "static", "struct", "switch", "template", "this", "throw", "true", "try",
                "typedef", "typename", "union", "using", "virtual", "void", "volatile", "while",
                "int", "char", "float", "double", "bool", "long", "short", "unsigned", "signed",
            ],
            Lang::Ruby => &[
                "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else",
                "elsif", "end", "ensure", "false", "for", "if", "in", "module", "next", "nil",
                "not", "or", "redo", "rescue", "retry", "return", "self", "super", "then", "true",
                "undef", "unless", "until", "when", "while", "yield", "require", "attr_accessor",
            ],
            Lang::Php => &[
                "abstract", "and", "array", "as", "break", "callable", "case", "catch", "class",
                "clone", "const", "continue", "declare", "default", "do", "echo", "else",
                "elseif", "empty", "enddeclare", "endfor", "endforeach", "endif", "endswitch",
                "endwhile", "enum", "eval", "exit", "extends", "false", "final", "finally", "fn",
                "for", "foreach", "function", "global", "goto", "if", "implements", "include",
                "instanceof", "insteadof", "interface", "isset", "list", "match", "namespace",
                "new", "null", "or", "print", "private", "protected", "public", "readonly",
                "require", "return", "static", "switch", "throw", "trait", "true", "try", "unset",
                "use", "var", "while", "yield",
            ],
            Lang::Shell => &[
                "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case",
                "esac", "function", "in", "select", "time", "export", "local", "readonly",
                "return", "break", "continue", "exit", "set", "unset", "shift", "eval", "exec",
                "trap", "alias", "source",
            ],
            Lang::Sql => &[
                "add", "all", "alter", "and", "as", "asc", "between", "by", "case", "check",
                "column", "constraint", "create", "database", "default", "delete", "desc",
                "distinct", "drop", "else", "end", "exists", "foreign", "from", "full", "group",
                "having", "in", "index", "inner", "insert", "into", "is", "join", "key", "left",
                "like", "limit", "not", "null", "on", "or", "order", "outer", "primary",
                "references", "right", "select", "set", "table", "then", "union", "unique",
                "update", "values", "view", "when", "where", "with",
            ],
            Lang::Lua => &[
                "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto",
                "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true",
                "until", "while",
            ],
            _ => &[],
        }
    }

    fn types(self) -> &'static [&'static str] {
        match self {
            Lang::Rust => &[
                "bool", "char", "f32", "f64", "i8", "i16", "i32", "i64", "i128", "isize", "str",
                "u8", "u16", "u32", "u64", "u128", "usize", "String", "Vec", "Option", "Result",
                "Box", "Arc", "Rc", "HashMap", "HashSet", "PathBuf", "Path", "Self",
            ],
            Lang::Python => &[
                "int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object",
                "Exception", "BaseException", "None",
            ],
            Lang::JavaScript | Lang::TypeScript => &[
                "string", "number", "boolean", "object", "any", "unknown", "never", "void",
                "Array", "Promise", "Map", "Set", "Date", "RegExp", "Error", "Record", "Partial",
                "Readonly", "Pick", "Omit", "JSON",
            ],
            Lang::Swift => &[
                "Int", "Double", "Float", "String", "Bool", "Character", "Array", "Dictionary",
                "Set", "Optional", "Result", "Error", "Void", "AnyObject", "Data", "Date", "URL",
            ],
            Lang::Go => &[
                "string", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16",
                "uint32", "uint64", "float32", "float64", "bool", "byte", "rune", "error", "any",
            ],
            Lang::Java | Lang::Kotlin | Lang::CSharp | Lang::Dart => &[
                "String", "Int", "Long", "Double", "Float", "Boolean", "Char", "Byte", "Short",
                "List", "Map", "Set", "Object", "Any", "Unit", "Nothing", "Array", "Exception",
            ],
            Lang::C | Lang::Cpp => &[
                "int", "char", "float", "double", "void", "bool", "long", "short", "unsigned",
                "signed", "size_t", "std", "string", "vector", "map", "unique_ptr", "shared_ptr",
            ],
            Lang::Ruby => &["String", "Integer", "Float", "Array", "Hash", "Symbol", "Object", "NilClass", "TrueClass", "FalseClass"],
            Lang::Php => &["int", "float", "string", "bool", "array", "object", "mixed", "void", "null", "callable", "iterable"],
            Lang::Sql => &["int", "integer", "bigint", "smallint", "text", "varchar", "char", "boolean", "date", "timestamp", "decimal", "numeric", "uuid", "jsonb"],
            _ => &[],
        }
    }
}


// ---------------------------------------------------------------------------
// Highlighting
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Tok {
    Plain,
    Keyword,
    Type,
    Str,
    Number,
    Comment,
    Function,
    Attribute,
    Macro,
    Punct,
}

fn token_color(tok: Tok, colors: &crate::theme::Colors, dark: bool) -> Color32 {
    if !dark {
        return match tok {
            Tok::Plain => colors.text,
            Tok::Keyword => Color32::from_rgb(112, 66, 168),
            Tok::Type => Color32::from_rgb(40, 100, 165),
            Tok::Str => Color32::from_rgb(58, 122, 70),
            Tok::Number => Color32::from_rgb(156, 93, 28),
            Tok::Comment => colors.text_tertiary,
            Tok::Function => Color32::from_rgb(145, 96, 18),
            Tok::Attribute => Color32::from_rgb(105, 88, 150),
            Tok::Macro => Color32::from_rgb(160, 72, 120),
            Tok::Punct => colors.text_secondary,
        };
    }
    match tok {
        Tok::Plain => colors.text,
        Tok::Keyword => Color32::from_rgb(198, 167, 255),
        Tok::Type => Color32::from_rgb(139, 199, 255),
        Tok::Str => Color32::from_rgb(178, 214, 156),
        Tok::Number => Color32::from_rgb(233, 191, 143),
        Tok::Comment => colors.text_tertiary,
        Tok::Function => Color32::from_rgb(240, 212, 160),
        Tok::Attribute => Color32::from_rgb(160, 190, 220),
        Tok::Macro => Color32::from_rgb(222, 160, 205),
        Tok::Punct => colors.text_secondary,
    }
}

pub(crate) fn highlight_line(
    line: &str,
    lang: Lang,
    font: &FontId,
    colors: &crate::theme::Colors,
    dark: bool,
    row_h: f32,
    wrap_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    job.wrap.break_anywhere = false;

    let push = |job: &mut egui::text::LayoutJob, text: &str, tok: Tok| {
        append_tok(job, text, tok, font, colors, dark, row_h);
    };

    if line.trim().is_empty() {
        // Keep the row's height and make the caret behave normally.
        push(&mut job, line, Tok::Plain);
        return job;
    }

    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut plain_start = 0usize;
    let flush = |job: &mut egui::text::LayoutJob, start: usize, end: usize| {
        if end > start {
            push(job, &line[start..end], Tok::Punct);
        }
    };

    while i < bytes.len() {
        // Line comments.
        if let Some(marker) = lang.line_comment() {
            if line[i..].starts_with(marker) {
                flush(&mut job, plain_start, i);
                push(&mut job, &line[i..], Tok::Comment);
                return job;
            }
        }

        // Block comment (single-line support).
        if line[i..].starts_with("/*") {
            flush(&mut job, plain_start, i);
            if let Some(end) = line[i + 2..].find("*/") {
                push(&mut job, &line[i..i + 2 + end + 2], Tok::Comment);
                i += 2 + end + 2;
            } else {
                push(&mut job, &line[i..], Tok::Comment);
                return job;
            }
            plain_start = i;
            continue;
        }

        let ch = line[i..].chars().next().unwrap();
        // Strings.
        if ch == '"' || ch == '\'' || ch == '`' {
            // Rust lifetimes are not strings.
            if ch == '\'' && looks_like_lifetime(&line[i..]) {
                i += ch.len_utf8();
                continue;
            }
            flush(&mut job, plain_start, i);
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = line[i..].chars().next().unwrap();
                if c == '\\' {
                    i += c.len_utf8();
                    if i < bytes.len() {
                        i += line[i..].chars().next().unwrap().len_utf8();
                    }
                    continue;
                }
                i += c.len_utf8();
                if c == ch {
                    break;
                }
            }
            push(&mut job, &line[start..i], Tok::Str);
            plain_start = i;
            continue;
        }

        // Numbers.
        if ch.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
                    i += 1;
                } else {
                    break;
                }
            }
            // Don't swallow identifier text such as `2px`.
            flush(&mut job, plain_start, start);
            push(&mut job, &line[start..i], Tok::Number);
            plain_start = i;
            continue;
        }

        // Attributes.
        if ch == '@' && matches!(lang, Lang::Swift | Lang::Kotlin | Lang::Java | Lang::CSharp | Lang::Dart) {
            flush(&mut job, plain_start, i);
            let start = i;
            i += 1;
            i = take_ident(line, i);
            push(&mut job, &line[start..i], Tok::Attribute);
            plain_start = i;
            continue;
        }
        if ch == '#' && lang == Lang::Rust && line[i..].starts_with("#[") {
            flush(&mut job, plain_start, i);
            push(&mut job, &line[i..], Tok::Attribute);
            return job;
        }

        // Identifiers / keywords.
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            i = take_ident(line, i);
            let word = &line[start..i];
            let mut tok = Tok::Plain;
            if lang.keywords().contains(&word) {
                tok = Tok::Keyword;
            } else if lang.types().contains(&word) {
                tok = Tok::Type;
            } else if word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
                tok = Tok::Type;
            }
            let after = line[i..].trim_start();
            if after.starts_with('(') && tok == Tok::Plain {
                tok = Tok::Function;
            }
            if after.starts_with('!') && !after.starts_with("!=") {
                tok = Tok::Macro;
            }
            flush(&mut job, plain_start, start);
            push(&mut job, word, tok);
            plain_start = i;
            continue;
        }

        i += ch.len_utf8();
    }
    flush(&mut job, plain_start, bytes.len());
    job
}

fn append_tok(
    job: &mut egui::text::LayoutJob,
    text: &str,
    tok: Tok,
    font: &FontId,
    colors: &crate::theme::Colors,
    dark: bool,
    row_h: f32,
) {
    if text.is_empty() {
        return;
    }
    let mut fmt = egui::TextFormat {
        font_id: font.clone(),
        color: token_color(tok, colors, dark),
        line_height: Some(row_h),
        ..Default::default()
    };
    if tok == Tok::Comment {
        fmt.italics = true;
    }
    job.append(text, 0.0, fmt);
}

fn take_ident(line: &str, mut i: usize) -> usize {
    while i < line.len() {
        let c = line[i..].chars().next().unwrap();
        if c.is_alphanumeric() || c == '_' {
            i += c.len_utf8();
        } else {
            break;
        }
    }
    i
}

fn looks_like_lifetime(s: &str) -> bool {
    let mut chars = s.chars();
    if chars.next() != Some('\'') {
        return false;
    }
    let Some(c) = chars.next() else { return false };
    if !(c.is_alphabetic() || c == '_') {
        return false;
    }
    // A char literal closes with a quote; a lifetime runs to a non-identifier.
    for c in chars {
        if c == '\'' {
            return false;
        }
        if !(c.is_alphanumeric() || c == '_') {
            return true;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_resolve() {
        assert_eq!(Lang::from_path(Path::new("a.rs")), Lang::Rust);
        assert_eq!(Lang::from_path(Path::new("a.tsx")), Lang::TypeScript);
        assert_eq!(Lang::from_path(Path::new("Dockerfile")), Lang::Shell);
        assert_eq!(Lang::from_path(Path::new("README")), Lang::Plain);
    }

    #[test]
    fn highlight_does_not_panic() {
        let font = FontId::new(13.0, egui::FontFamily::Monospace);
        let ctx = egui::Context::default();
        let theme = crate::theme::Theme::resolve(&ctx, crate::theme::Appearance::Dark, 13.0);
        let colors = &theme.colors;
        let _ = highlight_line("let x = 42; // hi", Lang::Rust, &font, colors, true, 20.0, f32::INFINITY);
        let _ = highlight_line("def f(x): return \"s\"", Lang::Python, &font, colors, true, 20.0, f32::INFINITY);
    }
}
