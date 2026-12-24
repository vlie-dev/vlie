// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Request-local syntax for completion in an incomplete buffer.

use rowan::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_parser::{AstNode, Parse, ParseMode, SyntaxNode, SyntaxToken, parse_java, parse_kotlin};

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
        source: &str,
        replace: TextRange,
        language: Language,
    ) -> Self {
        let parsed = match language {
            Language::Java => parse_cursor(source, replace.end(), parse_java),
            Language::Kotlin | Language::KotlinScript => {
                parse_cursor(source, replace.end(), parse_kotlin)
            }
            _ => None,
        };
        if let Some((marker, offsets)) = parsed
            // Inserting after a complete keyword can turn it into part of the
            // marker's identifier. Keep the original keyword as context.
            && marker.text_range().start() >= replace.start()
        {
            // The fallback's space can make a written member name look like
            // a type and the marker look like its declared variable name.
            let detached_prefix =
                if matches!(offsets, SourceOffsets::Truncated(_)) && !replace.is_empty() {
                    vlie_parser::positioning::token_at_offset(root, replace.end()).left_biased()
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
            before: vlie_parser::positioning::significant_token_before(root, offset),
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

fn parse_cursor<T: AstNode>(
    source: &str,
    offset: TextSize,
    parse: fn(&str, ParseMode) -> Parse<T>,
) -> Option<(SyntaxToken, SourceOffsets)> {
    let (prefix, suffix) = source.split_at_checked(usize::from(offset))?;
    // Rowan uses 32-bit byte offsets, including for the extra text.
    let capacity = source.len().checked_add(MARKER.len())?;
    u32::try_from(capacity).ok()?;
    let mut buffer = String::with_capacity(capacity);
    buffer.push_str(prefix);
    buffer.push_str(MARKER);
    buffer.push_str(suffix);
    let parsed = parse(&buffer, ParseMode::Full);
    if parsed
        .errors()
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
        buffer.truncate(prefix.len());
        buffer.push(' ');
        buffer.push_str(MARKER);
        buffer.push_str(FALLBACK_SUFFIX);
        let fallback = parse(&buffer, ParseMode::Full);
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

fn marker_token<T: AstNode>(parse: &Parse<T>, range: TextRange) -> Option<SyntaxToken> {
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = vlie_parser::positioning::token_at_offset(&root, range.start()).right_biased()?;
    (token.kind() == SyntaxKind::IDENT && token.text_range().contains_range(range)).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let (marker, offsets) = parse_cursor(&source, offset, parse_java).unwrap();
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
        assert!(parse_cursor(source, TextSize::of("// cursor "), parse_java).is_none());
    }

    #[test]
    fn an_error_at_the_cursor_keeps_the_suffix() {
        let prefix = "class {} class {} class {} ";
        let tail = " class A {}";
        let offset = TextSize::of(prefix);
        let ordinary = parse_java(&format!("{prefix}{MARKER}{tail}"), ParseMode::Full);
        assert!(
            ordinary
                .errors()
                .iter()
                .any(|error| error.range.start() == offset)
        );
        let (_, offsets) = parse_cursor(&format!("{prefix}{tail}"), offset, parse_java).unwrap();
        assert!(matches!(offsets, SourceOffsets::Inserted(_)));
    }
}
