// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Properties of the Java and Kotlin lexers that hold for any input: tokens
//! cover the text on character boundaries, diagnostics point at whole
//! characters, and the cost grows with the length of the input.

use proptest::prelude::*;
use vlie_parse_queries::lexer::{LexOutput, java, kotlin};

/// Fragments that open a literal, an escape or a comment without closing it.
const FRAGMENTS: &[&str] = &[
    "\"", "\"\"\"", "'", "`", "$", "$$", "${", "{", "}", "\\", "\\u", "\\u00e9", "\\uD83D", "/*",
    "*/", "//", "\n", "\r", "\r\n", " ", "x", "é", "中", "🦀", "٤", "½", "1", "0x", ".", "_", "p",
    "\u{FEFF}", "\u{1A}", "\0", "#!",
];

fn check(name: &str, input: &str, output: &LexOutput) {
    let mut offset = 0usize;
    for token in &output.tokens {
        assert!(
            token.len > 0,
            "{name}: empty token at {offset} in {input:?}"
        );
        offset += token.len as usize;
        assert!(
            input.is_char_boundary(offset),
            "{name}: a token of {input:?} ends inside a character at {offset}"
        );
    }
    assert_eq!(offset, input.len(), "{name}: tokens of {input:?} miss text");
    for diagnostic in &output.diagnostics {
        let start = usize::from(diagnostic.range.start());
        let end = usize::from(diagnostic.range.end());
        assert!(
            start < end && input.get(start..end).is_some(),
            "{name}: {diagnostic:?} covers no whole character of {input:?}"
        );
    }
}

proptest! {
    #[test]
    fn tokens_and_diagnostics_stay_on_character_boundaries(
        parts in prop::collection::vec(prop::sample::select(FRAGMENTS), 0..40)
    ) {
        let input = parts.concat();
        check("java", &input, &java::token_stream(&input));
        check("kotlin", &input, &kotlin::token_stream(&input));
    }
}

/// Text that repeats an unfinished construct costs a pass over the text, not
/// a pass for each repetition. A lexer that scans ahead again from every
/// repetition does not finish these inputs.
#[test]
fn a_repeated_unfinished_construct_is_read_once() {
    const REPEATS: usize = 300_000;
    for unit in ["\\u ", "\\\"\"\"\n"] {
        let input = unit.repeat(REPEATS);
        check("java", &input, &java::token_stream(&input));
    }
    for unit in ["`a` ", "$", "`\n", "\"$", "\"${"] {
        let input = unit.repeat(REPEATS);
        check("kotlin", &input, &kotlin::token_stream(&input));
    }
}
