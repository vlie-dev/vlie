// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lexing::lexer::{is_kotlin_identifier_part, is_kotlin_identifier_start};

/// Verdicts of kotlinc 2.4.20 on `val a<c>b` and `val <c>`: whether each
/// character starts and continues a plain identifier.
#[test]
fn identifier_characters_match_kotlinc() {
    for (c, start, part) in [
        ('a', true, true),
        ('_', true, true),
        ('$', false, false),
        ('0', false, true),
        ('中', true, true),
        ('ʰ', true, true),
        ('\u{10400}', true, true),
        ('٤', false, true),
        ('½', false, false),
        ('Ⅷ', false, false),
        ('℘', false, false),
        ('\u{0301}', false, false),
        ('\u{093E}', false, false),
        ('\u{203F}', false, false),
        ('\u{00B7}', false, false),
        ('\u{200B}', false, false),
    ] {
        assert_eq!(is_kotlin_identifier_start(c), start, "start {c:?}");
        assert_eq!(is_kotlin_identifier_part(c), part, "part {c:?}");
    }
}
