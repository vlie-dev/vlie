// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;
use std::path::Path;
use vlied_output::output::fix_lines::{shell_quote, write_text_fix_lines};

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
    assert_eq!(lines[3], " (1 more code action: --format json lists them)");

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
