// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use unicode_general_category::{GeneralCategory as G, get_general_category};

use vlie_core::{
    is_java_identifier_chars, is_java_identifier_ignorable, is_java_identifier_part,
    is_java_identifier_start,
};

/// The ASCII fast paths give the answer the general category table gives
/// for each of the 128 ASCII characters.
#[test]
fn the_ascii_fast_path_agrees_with_the_category_table() {
    for c in (0u8..128).map(char::from) {
        let category = get_general_category(c);
        let start = matches!(
            category,
            G::UppercaseLetter
                | G::LowercaseLetter
                | G::TitlecaseLetter
                | G::ModifierLetter
                | G::OtherLetter
                | G::LetterNumber
                | G::CurrencySymbol
                | G::ConnectorPunctuation
        );
        let ignorable = matches!(c, '\u{0000}'..='\u{0008}' | '\u{000E}'..='\u{001B}' | '\u{007F}'..='\u{009F}')
            || category == G::Format;
        let part = start
            || matches!(
                category,
                G::DecimalNumber | G::NonspacingMark | G::SpacingMark
            )
            || ignorable;
        assert_eq!(is_java_identifier_start(c), start, "start {c:?}");
        assert_eq!(
            is_java_identifier_ignorable(c),
            ignorable,
            "ignorable {c:?}"
        );
        assert_eq!(is_java_identifier_part(c), part, "part {c:?}");
    }
}

/// Rust's predicates and Java's differ outside ASCII in both directions.
#[test]
fn an_identifier_follows_the_java_character_classes() {
    for name in [
        "a",
        "$a_1",
        "class",
        "\u{20ac}uro",
        "\u{2160}x",
        "a\u{0301}",
    ] {
        assert!(is_java_identifier_chars(name), "{name:?}");
    }
    // A circled letter is alphabetic to Rust and a symbol to Java, and a
    // superscript digit is numeric to Rust alone.
    for name in ["", "1a", "a-b", "a.b", "\u{24b6}", "a\u{00b2}"] {
        assert!(!is_java_identifier_chars(name), "{name:?}");
    }
}
