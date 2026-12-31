// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The characters of Java identifiers (JLS 3.8), as `java.lang.Character`
//! classifies them. Rust's own `char` predicates follow other Unicode
//! properties, so nothing that reads a Java name uses them.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The ASCII fast paths agree with the Unicode general category table for all 128 ASCII characters. | a pure data structure or algorithm | — | `tests::the_ascii_fast_path_agrees_with_the_category_table` |
//! | Java identifier character classes follow JLS 3.8 outside ASCII and differ from Rust's own predicates. | a pure data structure or algorithm | — | `tests::an_identifier_follows_the_java_character_classes` |

#[cfg(test)]
use vlie_test_support as _;

/// Whether `c` may stand in a Java identifier without counting as part of
/// its name, as `Character.isIdentifierIgnorable` answers: U+0000-U+0008,
/// U+000E-U+001B, U+007F-U+009F and the format characters (Cf).
#[inline]
pub fn is_java_identifier_ignorable(c: char) -> bool {
    // ASCII holds no format character, so its answer needs no table.
    if c.is_ascii() {
        return matches!(c, '\u{0000}'..='\u{0008}' | '\u{000E}'..='\u{001B}' | '\u{007F}');
    }
    matches!(c, '\u{0080}'..='\u{009F}')
        || unicode_general_category::get_general_category(c)
            == unicode_general_category::GeneralCategory::Format
}

/// `Character.isJavaIdentifierStart` (JLS 3.8): a letter, a letter number
/// such as the Roman numeral `Ⅰ`, a currency symbol or a connector.
#[inline]
pub fn is_java_identifier_start(c: char) -> bool {
    // In ASCII the letters, `$`, the one currency symbol, and `_`, the one
    // connector, start an identifier. Nearly every character the lexer sees
    // is ASCII, and the general category table costs a lookup each time.
    if c.is_ascii() {
        return c.is_ascii_alphabetic() || c == '$' || c == '_';
    }
    matches!(
        unicode_general_category::get_general_category(c),
        unicode_general_category::GeneralCategory::UppercaseLetter
            | unicode_general_category::GeneralCategory::LowercaseLetter
            | unicode_general_category::GeneralCategory::TitlecaseLetter
            | unicode_general_category::GeneralCategory::ModifierLetter
            | unicode_general_category::GeneralCategory::OtherLetter
            | unicode_general_category::GeneralCategory::LetterNumber
            | unicode_general_category::GeneralCategory::CurrencySymbol
            | unicode_general_category::GeneralCategory::ConnectorPunctuation
    )
}

/// Whether `c` can follow the first character of a Java identifier, as
/// `Character.isJavaIdentifierPart` answers (JLS 3.8).
#[inline]
pub fn is_java_identifier_part(c: char) -> bool {
    if c.is_ascii() {
        return is_java_identifier_start(c)
            || c.is_ascii_digit()
            || is_java_identifier_ignorable(c);
    }
    is_java_identifier_start(c)
        || matches!(
            unicode_general_category::get_general_category(c),
            unicode_general_category::GeneralCategory::DecimalNumber
                | unicode_general_category::GeneralCategory::NonspacingMark
                | unicode_general_category::GeneralCategory::SpacingMark
        )
        || is_java_identifier_ignorable(c)
}

/// Whether `text` is a Java identifier by its characters, as
/// `SourceVersion.isIdentifier` answers: a keyword and a literal's name
/// count as well.
pub fn is_java_identifier_chars(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(is_java_identifier_start) && chars.all(is_java_identifier_part)
}

#[cfg(test)]
mod tests {
    use unicode_general_category::{GeneralCategory as G, get_general_category};

    use super::{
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
}
