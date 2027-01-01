// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Request-local syntax for completion in an incomplete buffer.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_parse_queries::queries::ParseResult;
use vlie_parse_queries::token_cache::{Edit, TokenCache, TokenSnapshot};
use vlie_parse_queries::{
    ParseMode, SyntaxNode, SyntaxToken, TextEdit, incremental_reparse, parse_text,
};
use vlie_syntax_kind::SyntaxKind;

const MARKER: &str = "__VLIE_CURSOR__";
const FALLBACK_SUFFIX: &str = " }";
const MAX_ERRORS_BEFORE_CURSOR: usize = 3;

/// The request's syntax anchor, its preceding token, and the source mapping.
pub(super) struct CursorSyntax {
    pub(super) before: Option<SyntaxToken>,
    marker: Option<SyntaxToken>,
    detached_prefix: Option<SyntaxToken>,
    offsets: SourceOffsets,
}

impl CursorSyntax {
    pub(super) fn new(
        root: &SyntaxNode,
        parse: &ParseResult,
        tokens: &Arc<TokenSnapshot>,
        replace: TextRange,
    ) -> Self {
        let parsed = parse_cursor(parse, tokens, replace.end());
        if let Some((marker, offsets)) = parsed
            // Inserting after a complete keyword can turn it into part of the
            // marker's identifier. Keep the original keyword as context.
            && marker.text_range().start() >= replace.start()
        {
            // The fallback's space can make a written member name look like
            // a type and the marker look like its declared variable name.
            let detached_prefix = if matches!(offsets, SourceOffsets::Truncated(_))
                && !replace.is_empty()
            {
                vlie_parse_queries::positioning::token_at_offset(root, replace.end()).left_biased()
            } else {
                None
            };
            let name = detached_prefix.as_ref().unwrap_or(&marker);
            let before =
                std::iter::successors(name.prev_token(), SyntaxToken::prev_token).find(|token| {
                    token.text_range().end() <= replace.start() && !token.kind().is_trivia()
                });
            return Self {
                before,
                marker: Some(marker),
                detached_prefix,
                offsets,
            };
        }
        Self::original(root, replace.start())
    }

    pub(super) fn original(root: &SyntaxNode, offset: TextSize) -> Self {
        Self {
            before: vlie_parse_queries::positioning::significant_token_before(root, offset),
            marker: None,
            detached_prefix: None,
            offsets: SourceOffsets::Original,
        }
    }

    pub(super) fn anchor(&self) -> Option<&SyntaxToken> {
        self.marker.as_ref().or(self.before.as_ref())
    }

    /// The name whose surrounding syntax determines what can be completed.
    pub(super) fn context_anchor(&self) -> Option<&SyntaxToken> {
        self.detached_prefix.as_ref().or_else(|| self.anchor())
    }

    /// Projects a node that can contain the inserted identifier, such as a
    /// call whose argument list spans the cursor.
    pub(super) fn source_range(&self, range: TextRange) -> Option<TextRange> {
        self.offsets.project(range)
    }

    /// Projects syntax that must come entirely from the original text, such
    /// as a declared type or receiver.
    pub(super) fn written_range(&self, range: TextRange) -> Option<TextRange> {
        if let SourceOffsets::Inserted(marker) = self.offsets
            && range.start() < marker.end()
            && marker.start() < range.end()
        {
            return None;
        }
        self.source_range(range)
    }
}

#[derive(Copy, Clone)]
enum SourceOffsets {
    Original,
    Inserted(TextRange),
    Truncated(TextSize),
}

impl SourceOffsets {
    fn project(self, range: TextRange) -> Option<TextRange> {
        match self {
            Self::Original => Some(range),
            Self::Truncated(cutoff) => (range.end() <= cutoff).then_some(range),
            Self::Inserted(marker) => {
                let offset = |at: TextSize| {
                    if at <= marker.start() {
                        Some(at)
                    } else if at >= marker.end() {
                        Some(at - marker.len())
                    } else {
                        None
                    }
                };
                Some(TextRange::new(offset(range.start())?, offset(range.end())?))
            }
        }
    }
}

/// The syntax of the text of `tokens`, whose full parse is `base`, with the
/// marker put in at `offset`.
fn parse_cursor(
    base: &ParseResult,
    tokens: &Arc<TokenSnapshot>,
    offset: TextSize,
) -> Option<(SyntaxToken, SourceOffsets)> {
    let source = tokens.source();
    let language = tokens.language();
    let parse_language = match language {
        Language::Java => Language::Java,
        Language::Kotlin | Language::KotlinScript => Language::Kotlin,
        _ => return None,
    };
    let (prefix, suffix) = source.split_at_checked(usize::from(offset))?;
    // Rowan uses 32-bit byte offsets, including for the extra text.
    let capacity = source.len().checked_add(MARKER.len())?;
    u32::try_from(capacity).ok()?;
    // The marker is an ordinary insertion for the reparser. Keep the
    // enclosing declarations and all unrelated bodies from the open tree.
    // Scripts use the regular Kotlin recovery grammar, so their script
    // tree cannot be the base of that splice.
    let mut buffer = String::with_capacity(capacity);
    buffer.push_str(prefix);
    buffer.push_str(MARKER);
    buffer.push_str(suffix);
    let buffer: Arc<str> = buffer.into();
    let reparsed = if language == parse_language {
        let edit = TextEdit::new(TextRange::empty(offset), MARKER);
        let mut cache = TokenCache::from_snapshot(Arc::clone(tokens));
        cache.edit(Arc::clone(&buffer), &[Edit::of(&edit)?]);
        incremental_reparse(
            base.green(),
            &base.errors,
            source,
            &edit,
            cache.snapshot(),
            ParseMode::Full,
        )
    } else {
        None
    };
    let parsed = reparsed
        .map(|(green, errors)| ParseResult::new(green, errors.into()))
        .unwrap_or_else(|| parse_text("", &buffer, parse_language, ParseMode::Full));
    if parsed
        .errors
        .iter()
        .filter(|error| error.range.start() < offset)
        .nth(MAX_ERRORS_BEFORE_CURSOR)
        .is_some()
    {
        drop(parsed);
        let fallback_len = prefix
            .len()
            .checked_add(1 + MARKER.len() + FALLBACK_SUFFIX.len())?;
        u32::try_from(fallback_len).ok()?;
        let mut buffer = String::with_capacity(fallback_len);
        buffer.push_str(prefix);
        buffer.push(' ');
        buffer.push_str(MARKER);
        buffer.push_str(FALLBACK_SUFFIX);
        let fallback = parse_text("", &buffer, parse_language, ParseMode::Full);
        let marker = TextRange::at(offset + TextSize::of(' '), TextSize::of(MARKER));
        return Some((
            marker_token(&fallback, marker)?,
            SourceOffsets::Truncated(offset),
        ));
    }
    let marker = TextRange::at(offset, TextSize::of(MARKER));
    Some((
        marker_token(&parsed, marker)?,
        SourceOffsets::Inserted(marker),
    ))
}

fn marker_token(parse: &ParseResult, range: TextRange) -> Option<SyntaxToken> {
    let root = parse.cst();
    let token =
        vlie_parse_queries::positioning::token_at_offset(&root, range.start()).right_biased()?;
    (token.kind() == SyntaxKind::IDENT && token.text_range().contains_range(range)).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
