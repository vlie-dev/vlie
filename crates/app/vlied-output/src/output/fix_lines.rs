// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shell-safe `fix:` command lines emitted under diagnostics in `text` output
//! (`SPC-0760`, `REQ-0733`).

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::Path;

/// Maximum number of `fix:` command lines printed under each diagnostic in
/// `text` output (`REQ-0733`).
pub const MAX_TEXT_FIX_LINES: usize = 3;

/// Single-quote `word` when it is empty or contains any POSIX shell-special
/// character, so pasted commands run unchanged in sh, bash, zsh, and fish
/// (`REQ-0733`).
pub fn shell_quote(word: &str) -> Cow<'_, str> {
    let safe = !word.is_empty()
        && word.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'.' | b'/' | b'_' | b'-' | b':' | b'@' | b'+' | b',')
        });
    if safe {
        return Cow::Borrowed(word);
    }
    let mut quoted = String::with_capacity(word.len() + 2);
    quoted.push('\'');
    for ch in word.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    Cow::Owned(quoted)
}

/// Normalize a relative path that starts with `-` by prefixing `./`, so `clap`
/// parses it as a positional argument or flag value rather than a flag.
fn safe_cli_path(path: &Path) -> String {
    let raw = path.display().to_string();
    if path.is_relative() && raw.starts_with('-') {
        format!("./{raw}")
    } else {
        raw
    }
}

/// Append up to [`MAX_TEXT_FIX_LINES`] `fix:` command lines (and an overflow
/// line when more fixes exist) for a diagnostic at 1-indexed `(line, col)`.
pub fn write_text_fix_lines(
    out: &mut String,
    path: &Path,
    line: u32,
    col: u32,
    fixes: &[serde_json::Value],
    project_dir: Option<&Path>,
) {
    let fix_ids: Vec<&str> = fixes
        .iter()
        .filter_map(|fix| fix.get("id").and_then(serde_json::Value::as_str))
        .collect();
    if fix_ids.is_empty() {
        return;
    }
    let target = format!("{}:{line}:{col}", safe_cli_path(path));
    let quoted_target = shell_quote(&target);
    let project_prefix = project_dir.map(|dir| {
        let safe_dir = safe_cli_path(dir);
        format!("--project-dir {} ", shell_quote(&safe_dir))
    });
    let prefix = project_prefix.as_deref().unwrap_or("");

    for id in fix_ids.iter().take(MAX_TEXT_FIX_LINES) {
        let _ = writeln!(
            out,
            " fix: vlie fix {prefix}{quoted_target} --fix {}",
            shell_quote(id)
        );
    }
    if fix_ids.len() > MAX_TEXT_FIX_LINES {
        let extra = fix_ids.len() - MAX_TEXT_FIX_LINES;
        let noun = if extra == 1 {
            "code action"
        } else {
            "code actions"
        };
        let _ = writeln!(out, " ({extra} more {noun}: --format json lists them)");
    }
}
