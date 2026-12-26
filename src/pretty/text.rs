//! Text: syntax colours, line numbers, re-indented JSON, CSV tables.

use std::borrow::Cow;
use std::io::Write;
use std::path::Path;

use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, FontStyle, Style};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

use super::table::Table;
use super::{DIM, Pretty, RESET, colour_params, count, human_size};
use crate::detect;
use crate::input::{Fail, Input};
use crate::term::Depth;

pub type ThemeName = EmbeddedThemeName;

/// Uses the terminal's own sixteen colours, so it reads well on light and dark
/// backgrounds alike.
pub const DEFAULT_THEME: ThemeName = EmbeddedThemeName::Ansi;

/// Past these sizes highlighting costs more time than it is worth.
const MAX_HIGHLIGHT_BYTES: usize = 2 * 1024 * 1024;
const MAX_HIGHLIGHT_LINE: usize = 16 * 1024;

pub struct Highlighter {
    syntaxes: SyntaxSet,
    themes: EmbeddedLazyThemeSet,
    theme: ThemeName,
}

pub fn theme_names() -> impl Iterator<Item = &'static str> {
    EmbeddedLazyThemeSet::theme_names()
        .iter()
        .map(|t| t.as_name())
}

pub fn theme_by_name(name: &str) -> Option<ThemeName> {
    EmbeddedLazyThemeSet::theme_names()
        .iter()
        .copied()
        .find(|t| t.as_name().eq_ignore_ascii_case(name))
}

/// File names and extensions the bundled grammars do not claim themselves.
fn alias(file: &str, ext: &str) -> Option<&'static str> {
    Some(match (file, ext) {
        ("Cargo.lock" | "poetry.lock" | "uv.lock", _) => "toml",
        ("go.sum" | "go.work", _) => "go.mod",
        (_, "jsonl" | "ndjson" | "geojson" | "webmanifest" | "jsonc" | "json5") => "json",
        (_, "plist" | "xsd" | "xsl" | "xslt" | "csproj" | "iml") => "xml",
        (_, "mjs" | "cjs") => "js",
        (_, "mts" | "cts") => "ts",
        (_, "zsh" | "zshrc" | "bashrc" | "profile" | "envrc") => "sh",
        (_, "tf" | "tfvars") => "hcl",
        (_, "markdown" | "mdx") => "md",
        _ => return None,
    })
}

impl Highlighter {
    pub fn new(theme: ThemeName) -> Highlighter {
        Highlighter {
            syntaxes: two_face::syntax::extra_newlines(),
            themes: two_face::theme::extra(),
            theme,
        }
    }

    pub fn syntaxes(&self) -> &SyntaxSet {
        &self.syntaxes
    }

    /// A language by the name or extension the user gave to `--language`.
    pub fn by_name(&self, name: &str) -> Option<&SyntaxReference> {
        self.syntaxes.find_syntax_by_token(name).or_else(|| {
            alias("", &name.to_ascii_lowercase())
                .and_then(|a| self.syntaxes.find_syntax_by_token(a))
        })
    }

    /// The grammar for a file: its whole name first (`Makefile`, `Dockerfile`),
    /// then its extension, then its first line (`#!/usr/bin/env python`).
    pub fn find(&self, path: Option<&Path>, text: &str, forced: Option<&str>) -> &SyntaxReference {
        let ss = &self.syntaxes;
        if let Some(name) = forced
            && let Some(syntax) = self.by_name(name)
        {
            return syntax;
        }
        if let Some(path) = path {
            let file = path
                .file_name()
                .map(|f| f.to_string_lossy())
                .unwrap_or_default();
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let found = ss
                .find_syntax_by_extension(&file)
                .or_else(|| alias(&file, &ext).and_then(|a| ss.find_syntax_by_token(a)))
                .or_else(|| ss.find_syntax_by_extension(&ext))
                .or_else(|| {
                    // ".bashrc" has no extension as far as Path is concerned.
                    let bare = file.trim_start_matches('.');
                    alias(&file, bare).and_then(|a| ss.find_syntax_by_token(a))
                });
            if let Some(syntax) = found {
                return syntax;
            }
        }
        let first = text.lines().next().unwrap_or("");
        ss.find_syntax_by_first_line(first)
            .unwrap_or_else(|| ss.find_syntax_plain_text())
    }
}

/// Bytes to text. UTF-16 with a byte-order mark is converted; anything else is
/// read as UTF-8, with stray bytes shown as U+FFFD.
pub fn decode(raw: &[u8]) -> Cow<'_, str> {
    if detect::has_utf16_bom(raw) {
        let big_endian = raw[0] == 0xFE;
        let units = raw[2..].as_chunks::<2>().0.iter().map(|pair| {
            if big_endian {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        });
        let text: String = char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        return Cow::Owned(text);
    }
    let raw = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    String::from_utf8_lossy(raw)
}

/// Minified JSON: everything on one line, or lines too long to read.
fn is_minified(text: &str) -> bool {
    let mut lines = text.lines();
    match (lines.next(), lines.next()) {
        (Some(_), None) => true,
        _ => text.lines().any(|l| l.len() > 200),
    }
}

/// Re-indent JSON without touching a single token: strings, numbers, key
/// order and duplicate keys come out exactly as they went in. Only the
/// whitespace between tokens changes. Returns `None` if the text is not JSON.
fn reindent_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;

    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    let mut chars = text.trim().chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                out.push(ch);
                let mut escaped = false;
                for c in chars.by_ref() {
                    out.push(c);
                    match c {
                        _ if escaped => escaped = false,
                        '\\' => escaped = true,
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '{' | '[' => {
                out.push(ch);
                while chars.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                    chars.next();
                }
                // Keep empty containers on one line: {} and [].
                if matches!(chars.peek(), Some('}' | ']')) {
                    out.push(chars.next()?);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(ch);
            }
            ',' => {
                out.push(ch);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_ascii_whitespace() => {}
            c => out.push(c),
        }
    }
    out.push('\n');
    Some(out)
}

pub fn render(
    p: &Pretty,
    hl: &Highlighter,
    out: &mut dyn Write,
    input: &Input,
    raw: &[u8],
) -> Result<(), Fail> {
    let decoded = decode(raw);
    let size = human_size(raw.len() as u64);
    let forced = p.cli.language.as_deref();
    let syntax = hl.find(input.path.as_deref(), &decoded, forced);

    // Delimited data becomes a table when it fits the terminal; a table that
    // wraps is worse than the raw lines, which is what it falls back to.
    let (label, delimiter) = match syntax.name.as_str() {
        "Plain Text" => ("text", None),
        "Separated Values" | "Comma Separated Values" => ("CSV", Some(',')),
        "Semi-Colon Separated Values" => ("CSV", Some(';')),
        "Tab Separated Values" => ("TSV", Some('\t')),
        name => (name, None),
    };
    if let Some(delimiter) = delimiter
        && let Some(table) = Table::parse(&decoded, delimiter)
        && table.width() <= p.term.cols
    {
        let meta = [
            label.to_string(),
            format!(
                "{} × {}",
                count(table.rows.len() - 1, "row", "rows"),
                count(table.columns, "column", "columns")
            ),
            size,
        ];
        p.header(out, &input.name, &meta)?;
        p.rule(out, None, '─')?;
        table.render(out, p.color)?;
        p.rule(out, None, '─')?;
        return Ok(());
    }

    let mut meta = vec![label.to_string()];

    let mut text = decoded;
    if syntax.name == "JSON"
        && is_minified(&text)
        && let Some(pretty) = reindent_json(&text)
    {
        // The file on disk does not look like this; say so.
        meta.push("re-indented".into());
        text = Cow::Owned(pretty);
    }

    let lines = text.lines().count();
    meta.push(count(lines, "line", "lines"));
    meta.push(size);

    let too_large =
        text.len() > MAX_HIGHLIGHT_BYTES || text.lines().any(|l| l.len() > MAX_HIGHLIGHT_LINE);
    let highlight = p.color && !too_large && syntax.name != "Plain Text";
    if p.color && too_large && syntax.name != "Plain Text" {
        meta.push("too large to colour".into());
    }

    let numbers = !p.cli.no_numbers;
    let gutter = lines.max(1).to_string().len().max(3);
    let joint = numbers.then_some(gutter + 1);
    p.header(out, &input.name, &meta)?;
    p.rule(out, joint, '┬')?;

    let theme = hl.themes.get(hl.theme);
    let mut highlighter = highlight.then(|| HighlightLines::new(syntax, theme));
    let (dim, reset) = (p.sgr(DIM), p.sgr(RESET));
    let mut line_out = String::new();

    for (index, line) in LinesWithEndings::from(&text).enumerate() {
        line_out.clear();
        if numbers {
            line_out.push_str(&format!("{dim}{:>gutter$} │{reset} ", index + 1));
        }
        let styled = highlighter
            .as_mut()
            .and_then(|h| h.highlight_line(line, &hl.syntaxes).ok());
        match styled {
            Some(pieces) => {
                for (style, piece) in pieces {
                    let piece = piece.trim_end_matches(['\n', '\r']);
                    if piece.is_empty() {
                        continue;
                    }
                    let codes = sgr_for(style, p.term.depth);
                    if codes.is_empty() || piece.trim().is_empty() {
                        line_out.push_str(piece);
                    } else {
                        line_out.push_str(&format!("\x1b[{codes}m{piece}{RESET}"));
                    }
                }
            }
            None => line_out.push_str(line.trim_end_matches(['\n', '\r'])),
        }
        line_out.push('\n');
        out.write_all(line_out.as_bytes())?;
    }

    p.rule(out, joint, '┴')?;
    Ok(())
}

/// The SGR parameters for a syntect style. Only the foreground and the font
/// style are used; the terminal keeps its own background.
fn sgr_for(style: Style, depth: Depth) -> String {
    let mut codes = Vec::new();
    if style.font_style.contains(FontStyle::BOLD) {
        codes.push("1".to_string());
    }
    if style.font_style.contains(FontStyle::ITALIC) {
        codes.push("3".to_string());
    }
    if style.font_style.contains(FontStyle::UNDERLINE) {
        codes.push("4".to_string());
    }
    if let Some(fg) = foreground(style.foreground, depth) {
        codes.push(fg);
    }
    codes.join(";")
}

/// Themes that follow the terminal's palette (ansi, base16, base16-256) hide
/// a palette index in the colour: alpha 0 means "palette entry number `r`",
/// alpha 1 means "the terminal's default colour". This is bat's convention,
/// whose themes these are.
fn foreground(c: Color, depth: Depth) -> Option<String> {
    match c.a {
        0 => Some(match c.r {
            n @ 0..=7 => (30 + n).to_string(),
            n @ 8..=15 => (90 + n - 8).to_string(),
            n => format!("38;5;{n}"),
        }),
        1 => None,
        _ => Some(colour_params(38, [c.r, c.g, c.b], depth)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_colours_use_basic_codes() {
        let c = |r, a| Color { r, g: 0, b: 0, a };
        assert_eq!(foreground(c(2, 0), Depth::True).as_deref(), Some("32"));
        assert_eq!(foreground(c(9, 0), Depth::True).as_deref(), Some("91"));
        assert_eq!(
            foreground(c(200, 0), Depth::True).as_deref(),
            Some("38;5;200")
        );
        assert_eq!(foreground(c(0, 1), Depth::True), None);
        assert_eq!(
            foreground(
                Color {
                    r: 1,
                    g: 2,
                    b: 3,
                    a: 255
                },
                Depth::True
            )
            .as_deref(),
            Some("38;2;1;2;3")
        );
    }

    #[test]
    fn decodes_utf16_and_strips_the_utf8_mark() {
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert_eq!(decode(&[0xFE, 0xFF, 0, b'h', 0, b'i']), "hi");
        assert_eq!(decode(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(decode(b"caf\xe9"), "caf\u{fffd}");
    }

    #[test]
    fn minified_json_is_reindented_token_for_token() {
        let text = r#"{"b":1,"a":[1,2],"n":1.0e5,"s":"a, \"b\": {c}","e":{},"l":[ ]}"#;
        assert!(is_minified(text));
        assert_eq!(
            reindent_json(text).unwrap(),
            r#"{
  "b": 1,
  "a": [
    1,
    2
  ],
  "n": 1.0e5,
  "s": "a, \"b\": {c}",
  "e": {},
  "l": []
}
"#
        );
        assert!(!is_minified("{\n  \"a\": 1\n}\n"));
        assert_eq!(reindent_json("{\"a\":1} trailing"), None);
        assert_eq!(reindent_json("not json"), None);
    }

    #[test]
    fn finds_grammars_by_name_extension_and_first_line() {
        let hl = Highlighter::new(DEFAULT_THEME);
        let name = |path: &str, text: &str| hl.find(Some(Path::new(path)), text, None).name.clone();
        assert_eq!(name("src/main.rs", ""), "Rust");
        assert_eq!(name("Makefile", ""), "Makefile");
        assert_eq!(name("Cargo.lock", ""), "TOML");
        assert_eq!(name("events.jsonl", ""), "JSON");
        assert_eq!(name("script", "#!/usr/bin/env python3\n"), "Python");
        assert_eq!(name("notes", "hello\n"), "Plain Text");
        assert_eq!(hl.find(None, "", Some("rust")).name, "Rust");
    }
}
