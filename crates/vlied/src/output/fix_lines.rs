// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shell-safe `fix:` command lines emitted under diagnostics in `text` output
//! (`SPC-0760`, `REQ-0733`).

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::Path;

/// Maximum number of `fix:` command lines printed under each diagnostic in
/// `text` output (`REQ-0733`).
pub(crate) const MAX_TEXT_FIX_LINES: usize = 3;

/// Single-quote `word` when it is empty or contains any POSIX shell-special
/// character, so pasted commands run unchanged in sh, bash, zsh, and fish
/// (`REQ-0733`).
pub(crate) fn shell_quote(word: &str) -> Cow<'_, str> {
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
pub(crate) fn write_text_fix_lines(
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
        let noun = if extra == 1 { "fix" } else { "fixes" };
        let _ = writeln!(out, " ({extra} more {noun}: --format json lists them)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// POSIX single-quote unquoting for verifying `shell_quote` round-trips.
    fn posix_unquote(quoted: &str) -> String {
        if !quoted.starts_with('\'') {
            return quoted.to_owned();
        }
        let inner = quoted
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .expect("quoted word must start and end with single quote");
        inner.replace("'\\''", "'")
    }

    #[test]
    fn fix_lines_edge_cases_cover_empty_missing_id_threshold_and_hyphen_paths() {
        // Empty word must be quoted as `''`.
        assert_eq!(shell_quote(""), "''");
        assert!(matches!(shell_quote(""), Cow::Owned(_)));
        assert!(matches!(shell_quote("src/Foo.java:1:1"), Cow::Borrowed(_)));

        // Missing or non-string `"id"` entries are skipped.
        let mut out = String::new();
        let fixes = [
            serde_json::json!({"title": "no id"}),
            serde_json::json!({"id": 42, "title": "numeric id"}),
            serde_json::json!({"id": "fix-1"}),
            serde_json::json!({"id": "fix-2"}),
            serde_json::json!({"id": "fix-3"}),
        ];
        write_text_fix_lines(&mut out, Path::new("-rel/A.java"), 1, 1, &fixes, None);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "exactly 3 valid fixes, no overflow: {out}");
        assert!(lines[0].contains("./-rel/A.java:1:1"));

        // 4 valid fixes emit singular overflow line.
        let mut four = fixes.to_vec();
        four.push(serde_json::json!({"id": "fix-4"}));
        out.clear();
        write_text_fix_lines(
            &mut out,
            Path::new("/abs/-dir/A.java"),
            2,
            3,
            &four,
            Some(Path::new("-proj")),
        );
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 4, "3 fixes + 1 overflow: {out}");
        assert!(
            lines[0].contains("--project-dir ./-proj /abs/-dir/A.java:2:3"),
            "{}",
            lines[0]
        );
        assert_eq!(lines[3], " (1 more fix: --format json lists them)");

        // No valid fix ids -> nothing written.
        out.clear();
        write_text_fix_lines(
            &mut out,
            Path::new("A.java"),
            1,
            1,
            &[serde_json::json!({"title": "no id"})],
            None,
        );
        assert!(out.is_empty());
    }

    #[test]
    fn shell_quote_property_round_trips_arbitrary_strings() {
        let chars = [
            'a', 'Z', '0', '.', '/', '_', '-', ':', '@', '+', ',', ' ', '\'', '"', '$', '`', '\\',
            '\n', '\r', '\t', ';', '|', '&', '(', ')', '*', '?', 'é',
        ];
        let mut state: u64 = 0x1234_5678_9ABC_DEF0;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..400 {
            let len = (next() % 20) as usize;
            let mut word = String::new();
            for _ in 0..len {
                word.push(chars[(next() as usize) % chars.len()]);
            }
            let quoted = shell_quote(&word);
            assert!(!quoted.is_empty());
            assert_eq!(
                posix_unquote(&quoted),
                word,
                "failed for {word:?} -> {quoted:?}"
            );
        }
    }
}
