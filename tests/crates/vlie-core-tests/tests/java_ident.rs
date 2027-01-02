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

/// One character of each general category, with what `java.lang.Character`
/// answers: whether it starts an identifier, continues one, and is ignored in
/// one.
#[test]
fn a_character_outside_ascii_is_classified_by_its_category() {
    for (c, category, start, part, ignorable) in [
        ('\u{c4}', "uppercase letter", true, true, false),
        ('\u{df}', "lowercase letter", true, true, false),
        ('\u{1c5}', "titlecase letter", true, true, false),
        ('\u{2b0}', "modifier letter", true, true, false),
        ('\u{5d0}', "other letter", true, true, false),
        ('\u{1d4b3}', "supplementary letter", true, true, false),
        ('\u{2167}', "letter number", true, true, false),
        ('\u{a3}', "currency symbol", true, true, false),
        ('\u{203f}', "connector", true, true, false),
        ('\u{663}', "decimal number", false, true, false),
        ('\u{300}', "nonspacing mark", false, true, false),
        ('\u{93e}', "spacing mark", false, true, false),
        ('\u{ad}', "format, soft hyphen", false, true, true),
        ('\u{feff}', "format, byte order mark", false, true, true),
        ('\u{80}', "first control", false, true, true),
        ('\u{9f}', "last control", false, true, true),
        ('\u{a0}', "space", false, false, false),
        ('\u{20dd}', "enclosing mark", false, false, false),
        ('\u{b2}', "other number", false, false, false),
        ('\u{2028}', "line separator", false, false, false),
        ('\u{2014}', "dash", false, false, false),
        ('\u{d7}', "math symbol", false, false, false),
        ('\u{1f600}', "other symbol", false, false, false),
        ('\u{e000}', "private use", false, false, false),
        ('\u{378}', "unassigned", false, false, false),
    ] {
        assert_eq!(is_java_identifier_start(c), start, "start: {category}");
        assert_eq!(is_java_identifier_part(c), part, "part: {category}");
        assert_eq!(
            is_java_identifier_ignorable(c),
            ignorable,
            "ignorable: {category}"
        );
    }
}

/// Every character after the first is checked, and an ignorable one counts.
#[test]
fn each_character_of_an_identifier_has_its_place() {
    for (text, expected) in [
        ("x\u{ad}", true),
        ("\u{ad}x", false),
        ("\u{300}a", false),
        ("a1", true),
        ("a1 ", false),
        ("a\u{1f600}", false),
        ("_", true),
        ("true", true),
        ("a\0", true),
        ("a\t", false),
    ] {
        assert_eq!(is_java_identifier_chars(text), expected, "{text:?}");
    }
}
