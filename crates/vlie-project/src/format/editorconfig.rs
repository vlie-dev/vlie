// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `.editorconfig` lookup: the files above a source file, their sections
//! matched by EditorConfig glob, and the formatter properties they set.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use regex_lite::Regex;
use vlie_common::IndentStyle;

use super::{
    FormatOverrides, INDENT_WIDTH_RANGE, LINE_WIDTH_RANGE, normalize_path, parse_indent_style,
};

const EDITORCONFIG_FILE_NAME: &str = ".editorconfig";

/// Reads the formatter properties the `.editorconfig` files above `path`
/// set for it (`indent_style`, `indent_size`, `tab_width`, and
/// `max_line_length`). Files nearer the source win, and a file with
/// `root = true` ends the search. A value outside the range the formatter
/// accepts is ignored, as the EditorConfig specification asks of a value a
/// tool cannot use.
#[must_use]
pub fn editorconfig_overrides(path: &Path) -> FormatOverrides {
    let path = normalize_path(path);
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    for dir in path.ancestors().skip(1) {
        if vlie_common::filesystem::check_workspace(dir).is_err() {
            break;
        }
        let config = dir.join(EDITORCONFIG_FILE_NAME);
        let Ok(text) = vlie_common::filesystem::check_workspace(&config)
            .and_then(|()| fs::read_to_string(&config))
        else {
            continue;
        };
        let root = is_root(&text);
        files.push((dir.to_path_buf(), text));
        if root {
            break;
        }
    }
    let mut properties: BTreeMap<String, String> = BTreeMap::new();
    for (dir, text) in files.iter().rev() {
        apply_sections(text, dir, &path, &mut properties);
    }
    overrides_of(&properties)
}

fn is_root(text: &str) -> bool {
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with('[') {
            return false;
        }
        if let Some((key, value)) = split_property(line)
            && key == "root"
        {
            return value.eq_ignore_ascii_case("true");
        }
    }
    false
}

fn split_property(line: &str) -> Option<(String, &str)> {
    if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    Some((key.trim().to_ascii_lowercase(), value.trim()))
}

fn apply_sections(text: &str, dir: &Path, file: &Path, properties: &mut BTreeMap<String, String>) {
    let mut matching = false;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            matching = section_matches(header, dir, file);
        } else if matching && let Some((key, value)) = split_property(line) {
            let value = value.to_ascii_lowercase();
            if value == "unset" {
                properties.remove(&key);
            } else {
                properties.insert(key, value);
            }
        }
    }
}

/// Whether the section `header` of the `.editorconfig` in `dir` covers
/// `file`. A pattern without `/` matches the file name in any directory
/// under `dir`; one with `/` is anchored at `dir`.
fn section_matches(header: &str, dir: &Path, file: &Path) -> bool {
    let Ok(relative) = file.strip_prefix(dir) else {
        return false;
    };
    let Some(relative) = relative.to_str() else {
        return false;
    };
    let relative = relative.replace('\\', "/");
    let Some(matcher) = section_regex(header) else {
        return false;
    };
    matcher.is_match(&relative)
}

/// The regular expression that matches the relative paths the section
/// `header` covers.
pub(super) fn section_regex(header: &str) -> Option<Regex> {
    let (anchored, glob) = match header.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (header.contains('/'), header),
    };
    let chars: Vec<char> = glob.chars().collect();
    let mut body = String::new();
    translate_glob(&chars, &mut body)?;
    let prefix = if anchored { "" } else { "(?:.*/)?" };
    Regex::new(&format!("^{prefix}{body}$")).ok()
}

/// The most values a `{n1..n2}` range expands to; a larger range matches
/// nothing.
const MAX_RANGE_VALUES: i64 = 1024;

/// Translates an EditorConfig glob into regular-expression syntax: `*`
/// matches any characters but `/`, `**` any characters, `?` one character
/// but `/`, `[seq]` and `[!seq]` a character class, `{a,b}` alternatives,
/// and `{n1..n2}` an integer range. Returns `None` for a glob it cannot
/// express.
fn translate_glob(glob: &[char], out: &mut String) -> Option<()> {
    let mut i = 0;
    while i < glob.len() {
        match glob[i] {
            '\\' => {
                i += 1;
                push_literal(out, *glob.get(i)?);
            }
            '*' if glob.get(i + 1) == Some(&'*') => {
                out.push_str(".*");
                i += 1;
            }
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '[' => match glob[i + 1..].iter().position(|&c| c == ']') {
                Some(len) if len > 0 => {
                    let class = &glob[i + 1..i + 1 + len];
                    let (negated, class) = match class.split_first() {
                        Some(('!', rest)) => (true, rest),
                        _ => (false, class),
                    };
                    out.push_str(if negated { "[^/" } else { "[" });
                    for &c in class {
                        if matches!(c, '\\' | '[' | ']' | '^') {
                            out.push('\\');
                        }
                        out.push(c);
                    }
                    out.push(']');
                    i += len + 1;
                }
                _ => out.push_str("\\["),
            },
            '{' => match closing_brace(glob, i) {
                Some(close) => {
                    let inner = &glob[i + 1..close];
                    translate_group(inner, out)?;
                    i = close;
                }
                None => out.push_str("\\{"),
            },
            c => push_literal(out, c),
        }
        i += 1;
    }
    Some(())
}

fn push_literal(out: &mut String, c: char) {
    if c.is_ascii_alphanumeric() || c == '_' || c == '/' || !c.is_ascii() {
        out.push(c);
    } else {
        out.push('\\');
        out.push(c);
    }
}

/// The index of the `}` that closes the `{` at `open`.
fn closing_brace(glob: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < glob.len() {
        match glob[i] {
            '\\' => i += 1,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Translates the inside of a brace group: alternatives, an integer range,
/// or, for a single entry, literal braces.
fn translate_group(inner: &[char], out: &mut String) -> Option<()> {
    let mut parts: Vec<&[char]> = Vec::new();
    let (mut depth, mut start, mut i) = (0usize, 0, 0);
    while i < inner.len() {
        match inner[i] {
            '\\' => i += 1,
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&inner[start..]);
    if parts.len() > 1 {
        out.push_str("(?:");
        for (n, part) in parts.iter().enumerate() {
            if n > 0 {
                out.push('|');
            }
            translate_glob(part, out)?;
        }
        out.push(')');
        return Some(());
    }
    let text: String = inner.iter().collect();
    if let Some((lo, hi)) = text.split_once("..")
        && let (Ok(lo), Ok(hi)) = (lo.parse::<i64>(), hi.parse::<i64>())
    {
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        if hi - lo >= MAX_RANGE_VALUES {
            return None;
        }
        let values: Vec<String> = (lo..=hi).map(|n| n.to_string()).collect();
        out.push_str("(?:");
        out.push_str(&values.join("|"));
        out.push(')');
        return Some(());
    }
    out.push_str("\\{");
    translate_glob(inner, out)?;
    out.push_str("\\}");
    Some(())
}

fn overrides_of(properties: &BTreeMap<String, String>) -> FormatOverrides {
    let get = |key: &str| properties.get(key).map(String::as_str);
    let indent_style = get("indent_style").and_then(parse_indent_style);
    let tab_width = get("tab_width").and_then(width);
    let indent_width = match get("indent_size") {
        Some("tab") => tab_width,
        Some(raw) => width(raw),
        None if indent_style == Some(IndentStyle::Tabs) => tab_width,
        None => None,
    };
    let line_width = get("max_line_length")
        .and_then(|raw| raw.parse::<u16>().ok())
        .filter(|n| LINE_WIDTH_RANGE.contains(n));
    FormatOverrides {
        indent_style,
        indent_width,
        line_width,
        ..FormatOverrides::default()
    }
}

fn width(raw: &str) -> Option<u8> {
    raw.parse::<u8>()
        .ok()
        .filter(|n| INDENT_WIDTH_RANGE.contains(n))
}
