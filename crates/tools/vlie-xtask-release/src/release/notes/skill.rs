// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validate and stamp the canonical skill frontmatter entry.

use anyhow::{Result, ensure};
use regex::Regex;
use std::path::Path;

fn scan(text: &str, stack: &mut Vec<char>, quote: &mut Option<char>) -> bool {
    let mut chars = text.chars().peekable();
    let mut token_start = true;
    let mut previous = ' ';
    while let Some(ch) = chars.next() {
        if let Some(q) = *quote {
            if q == '"' && ch == '\\' || q == '\'' && ch == '\'' && chars.peek() == Some(&'\'') {
                chars.next();
            } else if ch == q {
                *quote = None;
                token_start = false;
            }
        } else {
            match ch {
                '#' if matches!(previous, ' ' | '\t') => break,
                ' ' | '\t' => (),
                '"' | '\'' if token_start => {
                    *quote = Some(ch);
                    token_start = false;
                }
                '[' | '{' if token_start || !stack.is_empty() => {
                    stack.push(if ch == '[' { ']' } else { '}' });
                    token_start = true;
                }
                ']' | '}' => {
                    if stack.pop() != Some(ch) {
                        return false;
                    }
                    token_start = false;
                }
                ',' if !stack.is_empty() => token_start = true,
                _ => token_start = false,
            }
        }
        previous = ch;
    }
    true
}

pub(super) fn update(path: &Path, text: &str, version: &str) -> Result<String> {
    let front = Regex::new(r"(?s)^(---\r?\n)(.*?\r?\n)(---(?:\r?\n|$))")?;
    let key = Regex::new(
        r#"^(?:"([^"\\]*(?:\\.[^"\\]*)*)"|'([^']*(?:''[^']*)*)'|([^:#\[\]{}"'\s][^:]*?))[ \t]*:(?:[ \t]+(.*)|[ \t]*)$"#,
    )?;
    let block = Regex::new(r"^[>|][+-]?\d*(?:[ \t]+#.*)?$")?;
    let name = path.display();
    let Some(m) = front.captures(text) else {
        anyhow::bail!("{name} has no YAML frontmatter")
    };
    let mut lines: Vec<_> = m[2].split_inclusive('\n').map(str::to_owned).collect();
    let mut stack = Vec::new();
    let mut quote = None;
    let mut in_block = false;
    let mut current = None;
    let mut index = None;
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim_end_matches(['\r', '\n']);
        if in_block {
            if line.trim().is_empty() || line.starts_with(' ') {
                continue;
            }
            in_block = false;
        }
        if !stack.is_empty() {
            ensure!(
                scan(line, &mut stack, &mut quote),
                "{name} has malformed YAML frontmatter"
            );
            continue;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        ensure!(
            !line.starts_with('\t'),
            "{name} has malformed YAML frontmatter"
        );
        if line.starts_with(' ') {
            ensure!(current.is_some(), "{name} has malformed YAML frontmatter");
            ensure!(
                current != Some("vlie-skill-version"),
                "{name} must use a single-line vlie-skill-version entry"
            );
            ensure!(
                scan(line.trim_start_matches(' '), &mut stack, &mut quote)
                    && (!stack.is_empty() || quote.is_none()),
                "{name} has malformed YAML frontmatter"
            );
            continue;
        }
        let Some(entry) = key.captures(line) else {
            anyhow::bail!("{name} has malformed YAML frontmatter")
        };
        current = (1..=3).find_map(|i| entry.get(i).map(|m| m.as_str().trim_end()));
        let value = entry.get(4).map_or("", |m| m.as_str().trim());
        if current == Some("vlie-skill-version") {
            ensure!(
                entry.get(3).is_some(),
                "{name} must use an unquoted vlie-skill-version key"
            );
            ensure!(
                !value.is_empty() && !block.is_match(value) && !value.starts_with(['[', '{']),
                "{name} must use a single-line vlie-skill-version entry"
            );
            ensure!(
                index.replace(i).is_none(),
                "{name} has duplicate vlie-skill-version in frontmatter"
            );
        }
        if block.is_match(value) {
            in_block = true;
            continue;
        }
        ensure!(
            scan(value, &mut stack, &mut quote) && (!stack.is_empty() || quote.is_none()),
            "{name} has malformed YAML frontmatter"
        );
    }
    ensure!(
        stack.is_empty() && quote.is_none() && current.is_some(),
        "{name} has malformed YAML frontmatter"
    );
    let Some(i) = index else {
        anyhow::bail!("{name} has no vlie-skill-version in frontmatter")
    };
    let eol = if lines[i].ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    lines[i] = format!("vlie-skill-version: {version}{eol}");
    let end = m.get(0).map_or(0, |m| m.end());
    Ok(format!(
        "{}{}{}{}",
        &m[1],
        lines.concat(),
        &m[3],
        &text[end..]
    ))
}
