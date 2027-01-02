// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which files carry a header, and the edit that completes one.

use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::bytes::Regex;

const SPDX: &[u8] = b"SPDX-License-Identifier:";
const COPYRIGHT: &[u8] = b"SPDX-FileCopyrightText:";
const LICENSE: &[u8] = b"Apache-2.0";
const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

static PYTHON_ENCODING: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?-u)^\s*#.*?coding[:=]\s*[-\w.]+"));
static LUA_BLOCK: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u)^--\[(=*)\["));
static ATTRIBUTION: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i-u)^(?:copyright\b|\xc2\xa9|licensed under\b|permission is hereby granted\b)")
});

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern compiles")
}

/// The line-comment marker of a file that needs a header.
fn comment_for(path: &Path) -> Option<&'static [u8]> {
    let parts: Vec<_> = path.iter().filter_map(|part| part.to_str()).collect();
    if parts.first() == Some(&"tests") || parts.starts_with(&["grammars", "corpus"]) {
        return None;
    }
    if parts
        .iter()
        .any(|part| ["fixtures", "test-fixtures", "third-party", "vendor"].contains(part))
    {
        return None;
    }
    if path.parent() == Some(Path::new(".githooks")) {
        return Some(b"#");
    }
    match path.extension()?.to_str()? {
        "c" | "gradle" | "java" | "kt" | "kts" | "mjs" | "rs" | "ts" | "ungram" => Some(b"//"),
        "py" | "sh" | "star" => Some(b"#"),
        "el" => Some(b";;"),
        "lua" => Some(b"--"),
        _ => None,
    }
}

fn is_space(byte: u8) -> bool {
    byte.is_ascii_whitespace() || byte == b'\x0b'
}

fn trim_start(mut text: &[u8], drop: impl Fn(u8) -> bool) -> &[u8] {
    while let [first, rest @ ..] = text
        && drop(*first)
    {
        text = rest;
    }
    text
}

fn trim_end(mut text: &[u8]) -> &[u8] {
    while let [rest @ .., last] = text
        && is_space(*last)
    {
        text = rest;
    }
    text
}

fn find(text: &[u8], needle: &[u8]) -> Option<usize> {
    text.windows(needle.len()).position(|at| at == needle)
}

/// The text of each line of the comments that open the file.
fn leading_comments(lines: &[&[u8]], comment: &[u8]) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    // The closing delimiter of the block comment the line is in.
    let mut end: Option<Vec<u8>> = None;
    for line in lines {
        let mut text = trim_end(trim_start(line, is_space));
        if end.is_none() {
            if text.is_empty() {
                continue;
            }
            if comment == b"//" && text.starts_with(b"/*") {
                text = &text[2..];
                end = Some(b"*/".to_vec());
            } else if comment == b"--"
                && let Some(block) = LUA_BLOCK.captures(text)
            {
                text = &text[block[0].len()..];
                end = Some([b"]", &block[1], b"]"].concat());
            } else if comment == b";;" && text.starts_with(b";") {
                found.push(trim_start(text, |b| b"; \t".contains(&b)).to_vec());
                continue;
            } else if let Some(mut content) = text.strip_prefix(comment) {
                if comment == b"//" && matches!(content.first(), Some(b'!' | b'/')) {
                    content = &content[1..];
                }
                found.push(trim_start(content, is_space).to_vec());
                continue;
            } else {
                break;
            }
        }

        let delimiter = end.clone().unwrap_or_default();
        let at = find(text, &delimiter);
        let content = &text[..at.unwrap_or(text.len())];
        found.push(trim_end(trim_start(content, |b| b" *\t".contains(&b))).to_vec());
        if let Some(at) = at {
            end = None;
            if !trim_start(&text[at + delimiter.len()..], is_space).is_empty() {
                break;
            }
        }
    }
    found
}

/// Splits after each `\n`, `\r\n` or `\r`, keeping the terminators.
fn split_lines(mut contents: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    while !contents.is_empty() {
        let mut end = contents
            .iter()
            .position(|&b| b == b'\n' || b == b'\r')
            .map_or(contents.len(), |at| at + 1);
        if contents[..end].ends_with(b"\r") && contents.get(end) == Some(&b'\n') {
            end += 1;
        }
        let (line, rest) = contents.split_at(end);
        lines.push(line);
        contents = rest;
    }
    lines
}

/// The license header required for a repository source file.
pub struct Header<'a> {
    path: &'a Path,
    comment: &'static [u8],
}

impl<'a> Header<'a> {
    /// Selects source files and their comment syntax, excluding third-party
    /// files and fixtures.
    pub fn for_path(path: &'a Path) -> Option<Self> {
        Some(Self {
            path,
            comment: comment_for(path)?,
        })
    }

    /// Returns the original contents with a complete header, preserving
    /// existing notices and the source's line endings.
    ///
    /// # Errors
    /// Rejects conflicting licenses, existing non-SPDX notices, and a missing
    /// copyright tag without a replacement notice.
    pub fn update(&self, contents: &[u8], copyright: Option<&str>) -> Result<Vec<u8>> {
        if copyright.is_some_and(|notice| !super::is_one_line_notice(notice)) {
            bail!("copyright must be a non-empty single-line notice");
        }
        change(
            self.path,
            contents,
            self.comment,
            copyright.map(|notice| notice.trim_matches(super::is_blank)),
        )
    }
}

fn change(
    path: &Path,
    contents: &[u8],
    comment: &[u8],
    copyright: Option<&str>,
) -> Result<Vec<u8>> {
    let lines = split_lines(contents.strip_prefix(UTF8_BOM).unwrap_or(contents));
    let first = lines.first().copied().unwrap_or_default();
    let newline: &[u8] = if first.ends_with(b"\r\n") {
        b"\r\n"
    } else if first.ends_with(b"\r") {
        b"\r"
    } else {
        b"\n"
    };
    let extension = path.extension().and_then(|e| e.to_str());
    let line = |at: usize| lines.get(at).copied().unwrap_or_default();
    let mut start = 0;
    if line(0).starts_with(b"#!") && !line(0).starts_with(b"#![") {
        start = 1;
    }
    if extension == Some("el") && line(0).starts_with(b";;; ") {
        start = 1;
    }
    if extension == Some("py") {
        let opening = trim_start(line(0), is_space);
        if PYTHON_ENCODING.is_match(line(0)) {
            start = 1;
        } else if lines.len() > 1
            && (opening.is_empty() || opening.starts_with(b"#"))
            && PYTHON_ENCODING.is_match(line(1))
        {
            start = 2;
        }
    }

    let (mut found_license, mut found_copyright, mut existing_notice) = (false, false, false);
    for text in leading_comments(&lines[start..], comment) {
        if let Some(license) = text.strip_prefix(SPDX) {
            let license = trim_end(trim_start(license, is_space));
            if license != LICENSE {
                bail!(
                    "existing license '{}' needs review",
                    String::from_utf8_lossy(license)
                );
            }
            found_license = true;
        } else if let Some(holder) = text.strip_prefix(COPYRIGHT) {
            if trim_start(holder, is_space).is_empty() {
                bail!("empty SPDX-FileCopyrightText needs review");
            }
            found_copyright = true;
        } else {
            existing_notice |= ATTRIBUTION.is_match(&text);
        }
    }
    if found_license && found_copyright {
        return Ok(contents.to_vec());
    }
    if existing_notice {
        bail!("existing attribution or license notice needs review");
    }

    let mut additions = Vec::new();
    if !found_copyright {
        let Some(copyright) = copyright else {
            bail!("missing SPDX-FileCopyrightText; run `mise run add-license-headers`");
        };
        additions.push([COPYRIGHT, b" ", copyright.as_bytes()].concat());
    }
    if !found_license {
        additions.push([SPDX, b" ", LICENSE].concat());
    }

    let mut result = Vec::new();
    if contents.starts_with(UTF8_BOM) {
        result.extend_from_slice(UTF8_BOM);
    }
    let prefix = lines[..start].concat();
    result.extend_from_slice(&prefix);
    if !prefix.is_empty() && !prefix.ends_with(b"\n") && !prefix.ends_with(b"\r") {
        result.extend_from_slice(newline);
    }
    for tag in additions {
        result.extend([comment, b" ", &tag, newline].concat());
    }
    let trailer = lines[start..].concat();
    if !trailer.is_empty() && !(found_license || found_copyright) {
        result.extend_from_slice(newline);
    }
    result.extend(trailer);
    Ok(result)
}
