// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_parse_queries::{ParseMode, SyntaxToken, parse_text};
use vlie_parse_queries::token_cache::TokenSnapshot;
use vlie_ide_completion::completion::cursor::*;

fn java_cursor(source: &str, offset: TextSize) -> Option<(SyntaxToken, SourceOffsets)> {
    let base = parse_text("", source, Language::Java, ParseMode::Full);
    let tokens = TokenSnapshot::lex(Language::Java, source.into());
    parse_cursor(&base, &tokens, offset)
}

#[test]
fn a_fourth_earlier_error_discards_the_suffix() {
    let declaration = "class {} ";
    for earlier in [3, 4] {
        let prefix = format!(
            "{}class A {{ void f() {{ call(",
            declaration.repeat(earlier)
        );
        let offset = TextSize::of(prefix.as_str());
        let source = format!("{prefix}); }} }} {declaration}{declaration}");
        let (marker, offsets) = java_cursor(&source, offset).unwrap();
        if earlier == 3 {
            assert!(matches!(offsets, SourceOffsets::Inserted(_)));
            assert_eq!(marker.text_range().start(), offset);
            let shifted = marker.text_range().end();
            assert_eq!(
                offsets.project(TextRange::at(shifted, TextSize::of(")"))),
                Some(TextRange::at(offset, TextSize::of(")")))
            );
        } else {
            assert!(matches!(offsets, SourceOffsets::Truncated(_)));
            assert_eq!(marker.text_range().start(), offset + TextSize::of(' '));
            assert_eq!(offsets.project(marker.text_range()), None);
        }
    }
}

#[test]
fn insertion_without_an_identifier_has_no_marker() {
    let source = "// cursor Goes here";
    assert!(java_cursor(source, TextSize::of("// cursor ")).is_none());
}

#[test]
fn an_error_at_the_cursor_keeps_the_suffix() {
    let prefix = "class {} class {} class {} ";
    let tail = " class A {}";
    let offset = TextSize::of(prefix);
    let ordinary = parse_text(
        "",
        &format!("{prefix}{MARKER}{tail}"),
        Language::Java,
        ParseMode::Full,
    );
    assert!(
        ordinary
            .errors
            .iter()
            .any(|error| error.range.start() == offset)
    );
    let (_, offsets) = java_cursor(&format!("{prefix}{tail}"), offset).unwrap();
    assert!(matches!(offsets, SourceOffsets::Inserted(_)));
}

/// REQ-8758: marker recovery inside a method has the same surrounding
/// syntax and coordinates as a whole parse, including a nested call
/// with a later argument and a declaration after the method.
#[test]
fn marker_splice_matches_whole_cursor_parse() {
    for (language, source) in [
        (
            Language::Java,
            "class A { void f() { call(inner(1), value, 3); } int after; }",
        ),
        (
            Language::Kotlin,
            "class A { fun f() { call(inner(1), value, 3) } val after = 1 }",
        ),
    ] {
        let offset = TextSize::of(&source[..source.find("value,").unwrap() + "value".len()]);
        let base = parse_text("", source, language, ParseMode::Full);
        let tokens = TokenSnapshot::lex(language, source.into());
        let (marker, offsets) = parse_cursor(&base, &tokens, offset).unwrap();
        assert!(
            matches!(offsets, SourceOffsets::Inserted(_)),
            "{language:?}"
        );
        let (prefix, suffix) = source.split_at(usize::from(offset));
        let fresh = parse_text(
            "",
            &format!("{prefix}{MARKER}{suffix}"),
            language,
            ParseMode::Full,
        );
        let root = marker.parent_ancestors().last().unwrap();
        assert_eq!(root.green(), &**fresh.green(), "{language:?}");
        assert_eq!(
            offsets.project(marker.text_range()),
            Some(TextRange::new(offset - TextSize::of("value"), offset)),
            "{language:?}"
        );
    }
}
