// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Range formatting (`REQ-1424`, `REQ-8206`) and formatter-backed line
//! indentation (`REQ-9860`, `REQ-9972`) built on [`crate::Printed::source_map`].

use text_size::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_parser::{ParseMode, SyntaxNode};

use crate::comments::Comments;
use crate::{FormatError, FormatOptions, SourceMapEntry, TextEdit, format_node_with_source};

/// Sentinel comment inserted in memory when probing indentation of an empty
/// line (`line_indentation`).
const INDENT_PROBE: &str = "// __vlie_indent_probe__";

/// Formats the enclosing syntactic container covering `range` and returns a
/// single [`TextEdit`] scoped strictly to that container, or `None` when the
/// container is already formatted (`REQ-1424`, `REQ-8206`).
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_range(
    root: &SyntaxNode,
    source: &str,
    range: TextRange,
    language: Language,
    options: &FormatOptions,
) -> Result<Option<TextEdit>, FormatError> {
    Ok(format_ranges(root, source, &[range], language, options)?.pop())
}

/// Formats all selections from one print pass. Overlapping expanded spans
/// share one edit so no replacement can invalidate another.
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for unsupported languages.
pub fn format_ranges(
    root: &SyntaxNode,
    source: &str,
    ranges: &[TextRange],
    language: Language,
    options: &FormatOptions,
) -> Result<Vec<TextEdit>, FormatError> {
    if ranges.is_empty() {
        return Ok(Vec::new());
    }
    let source_len = root.text_range().end();
    let comments = Comments::from_root(root);
    let printed = crate::format_with_comments(root, source, language, options, &comments)?;
    if source == printed.code {
        return Ok(Vec::new());
    }

    let mut spans = Vec::with_capacity(ranges.len());
    for range in ranges {
        let clamped = TextRange::new(range.start().min(source_len), range.end().min(source_len));
        match resolve_container_span(root, &comments, clamped, source_len) {
            Some(span) if !span.is_root => spans.push(span.range),
            _ => {
                return Ok(vec![TextEdit {
                    range: TextRange::up_to(source_len),
                    new_text: printed.code,
                }]);
            }
        }
    }

    spans.sort_unstable_by_key(|span| span.start());
    let mut merged: Vec<TextRange> = Vec::new();
    for span in spans {
        if let Some(last) = merged.last_mut()
            && span.start() < last.end()
        {
            *last = last.cover(span);
        } else {
            merged.push(span);
        }
    }
    Ok(merged
        .into_iter()
        .filter_map(|span| slice_edit(source, &printed, span))
        .collect())
}

fn slice_edit(source: &str, printed: &crate::Printed, range: TextRange) -> Option<TextEdit> {
    // A line suffix may print after the last token in the selection. Bound
    // the output by fully contained spans. A selection inside a verbatim
    // element has no independent mapping and must leave that element intact.
    let (spans, _) = printed.source_map.as_chunks::<2>();
    let first = spans.partition_point(|[start, _]| start.source_offset < range.start());
    let after = spans.partition_point(|[_, end]| end.source_offset <= range.end());
    let selected = spans.get(first..after)?;
    let mut last = selected.last()?[1];
    let output = selected
        .iter()
        .map(|[start, end]| TextRange::new(start.output_offset, end.output_offset))
        .reduce(TextRange::cover)?;

    let mut src_start = usize::from(range.start());
    let mut mapped_start = usize::from(output.start());
    let mapped_end = usize::from(output.end());

    // A separator owned by the parent (e.g. an enum comma) can move inside
    // the output span. Replace its original occurrence too.
    for [_, end] in &spans[after..] {
        if end.output_offset > output.end() {
            break;
        }
        last = *end;
    }
    let edit_end = last.source_offset.max(range.end());
    let src_end = usize::from(edit_end);

    if !source.is_char_boundary(src_start)
        || !source.is_char_boundary(src_end)
        || !printed.code.is_char_boundary(mapped_start)
        || !printed.code.is_char_boundary(mapped_end)
    {
        return None;
    }

    // When both original and formatted containers start on their own line
    // (preceded only by horizontal indentation), include the leading
    // indentation so range formatting corrects indentation too.
    if let (Some(src_line_start), Some(out_line_start)) = (
        leading_indent_line_start(source, src_start),
        leading_indent_line_start(&printed.code, mapped_start),
    ) {
        src_start = src_line_start;
        mapped_start = out_line_start;
    }

    let original_slice = &source[src_start..src_end];
    let formatted_slice = &printed.code[mapped_start..mapped_end];
    if original_slice == formatted_slice {
        return None;
    }

    let mut new_text = formatted_slice.to_owned();
    // Keep unselected code on the separator's line out of the moved comment.
    if last.output_offset < output.end()
        && source[src_end..]
            .lines()
            .next()
            .is_some_and(|line| !line.trim().is_empty())
    {
        new_text.push('\n');
    }
    Some(TextEdit {
        range: TextRange::new(TextSize::try_from(src_start).ok()?, edit_end),
        new_text,
    })
}

/// Computes the formatter's target leading indentation string for the line
/// containing `offset` (`REQ-9860`, `REQ-9972`).
///
/// Returns `None` when `language` is unsupported or when `offset` lies inside
/// an `ERROR` subtree where verbatim recovery preserves user whitespace.
pub fn line_indentation(
    root: &SyntaxNode,
    source: &str,
    offset: TextSize,
    language: Language,
    options: &FormatOptions,
) -> Option<String> {
    if !matches!(
        language,
        Language::Java | Language::Kotlin | Language::KotlinScript
    ) {
        return None;
    }

    let byte_offset = usize::from(offset).min(source.len());
    let line_start = source
        .get(..byte_offset)?
        .rfind('\n')
        .map_or(0, |at| at + 1);
    let line_end = source[line_start..]
        .find('\n')
        .map_or(source.len(), |rel| line_start + rel);
    let line = source[line_start..line_end].trim_end_matches('\r');
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent_len..];

    let line_start_ts = TextSize::try_from(line_start).ok()?;
    if inside_error_node(root, line_start_ts) {
        return None;
    }

    if rest.is_empty() {
        // Blank line: probe indentation by formatting a transient in-memory
        // copy with a line comment placed at `line_start`.
        let mut probed = String::with_capacity(source.len() + INDENT_PROBE.len() + 1);
        probed.push_str(&source[..line_start]);
        probed.push_str(INDENT_PROBE);
        probed.push_str(&source[line_start..]);

        let green = match language {
            Language::Java => vlie_parser::parse_java(&probed, ParseMode::Full)
                .green()
                .clone(),
            Language::Kotlin | Language::KotlinScript => {
                vlie_parser::parse_kotlin(&probed, ParseMode::Full)
                    .green()
                    .clone()
            }
            _ => return None,
        };
        let probe_root = SyntaxNode::new_root(green);
        if inside_error_node(&probe_root, line_start_ts) {
            return None;
        }
        let printed = format_node_with_source(&probe_root, &probed, language, options).ok()?;
        let out_offset = map_start_offset(&printed.source_map, line_start_ts)?;
        return Some(indent_of_line_at(&printed.code, usize::from(out_offset)));
    }

    // Non-empty line: format the document and inspect the indentation of the
    // line containing the first non-whitespace token of the target line.
    let first_non_ws = TextSize::try_from(line_start + indent_len).ok()?;
    let printed = format_node_with_source(root, source, language, options).ok()?;
    let out_offset = map_start_offset(&printed.source_map, first_non_ws)?;
    Some(indent_of_line_at(&printed.code, usize::from(out_offset)))
}

struct ContainerSpan {
    range: TextRange,
    is_root: bool,
}

/// Expands `requested` to the enclosing statement/declaration container
/// boundaries (including attached leading and same-line trailing comments),
/// or slices to the covered sibling statements inside a block/body list
/// (`REQ-1424`, `REQ-8206`).
fn resolve_container_span(
    root: &SyntaxNode,
    comments: &Comments,
    requested: TextRange,
    source_len: TextSize,
) -> Option<ContainerSpan> {
    if requested.start() == TextSize::from(0) && requested.end() >= source_len {
        return Some(ContainerSpan {
            range: TextRange::new(TextSize::from(0), source_len),
            is_root: true,
        });
    }

    let covering = covering_node(root, requested)?;

    // Walk up until we hit either a list container (where we can select only
    // the touched direct children) or a formattable statement/declaration.
    for ancestor in covering.ancestors() {
        if is_list_container(ancestor.kind()) {
            let mut first_start: Option<TextSize> = None;
            let mut last_end: Option<TextSize> = None;
            for child in ancestor.children() {
                if !is_formattable_unit(child.kind(), ancestor.kind()) {
                    continue;
                }
                let Some(start) = comments.start_with_leading(&child) else {
                    continue;
                };
                let Some(end) = comments.end_with_same_line_trailing(&child) else {
                    continue;
                };
                let span = TextRange::new(start, end);
                if ranges_touch(span, requested) {
                    first_start = Some(first_start.map_or(start, |s| s.min(start)));
                    last_end = Some(last_end.map_or(end, |e| e.max(end)));
                }
            }
            if let (Some(s), Some(e)) = (first_start, last_end) {
                return Some(ContainerSpan {
                    range: TextRange::new(s, e),
                    is_root: false,
                });
            }
            // If the selection touched braces or empty space of a non-root
            // block/body, format the enclosing statement/declaration.
            if matches!(
                ancestor.kind(),
                SyntaxKind::SOURCE_FILE | SyntaxKind::KT_SOURCE_FILE
            ) {
                return Some(ContainerSpan {
                    range: TextRange::new(TextSize::from(0), source_len),
                    is_root: true,
                });
            }
            continue;
        }

        if is_statement_or_decl(ancestor.kind())
            && let (Some(start), Some(end)) = (
                comments.start_with_leading(&ancestor),
                comments.end_with_same_line_trailing(&ancestor),
            )
        {
            return Some(ContainerSpan {
                range: TextRange::new(start, end),
                is_root: false,
            });
        }
    }

    Some(ContainerSpan {
        range: TextRange::new(TextSize::from(0), source_len),
        is_root: true,
    })
}

fn covering_node(root: &SyntaxNode, range: TextRange) -> Option<SyntaxNode> {
    if range.is_empty() {
        let token = root
            .token_at_offset(range.start())
            .right_biased()
            .or_else(|| root.token_at_offset(range.start()).left_biased())?;
        return token.parent();
    }
    match root.covering_element(range) {
        rowan::NodeOrToken::Node(n) => Some(n),
        rowan::NodeOrToken::Token(t) => t.parent(),
    }
}

fn ranges_touch(a: TextRange, b: TextRange) -> bool {
    if b.is_empty() {
        a.contains_inclusive(b.start())
    } else {
        a.start() < b.end() && b.start() < a.end()
    }
}

fn is_list_container(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SOURCE_FILE
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::MODULE_BODY
            | SyntaxKind::BLOCK
            | SyntaxKind::SWITCH_BODY
            | SyntaxKind::KT_SOURCE_FILE
            | SyntaxKind::KT_CLASS_BODY
            | SyntaxKind::KT_BLOCK
            | SyntaxKind::KT_WHEN_EXPR
    )
}

fn is_formattable_unit(child_kind: SyntaxKind, parent_kind: SyntaxKind) -> bool {
    if is_statement_or_decl(child_kind) {
        return true;
    }
    // In Kotlin, any expression directly inside a block or source file acts as
    // a statement.
    matches!(
        parent_kind,
        SyntaxKind::KT_BLOCK | SyntaxKind::KT_SOURCE_FILE
    ) && child_kind.is_kotlin_node()
}

fn is_statement_or_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PACKAGE_DECL
            | SyntaxKind::IMPORT_DECL
            | SyntaxKind::IMPORT_MODULE_DECL
            | SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::MODULE_DECL
            | SyntaxKind::MODULE_DIRECTIVE
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::INITIALIZER_BLOCK
            | SyntaxKind::ENUM_CONSTANT
            | SyntaxKind::LOCAL_VAR_DECL
            | SyntaxKind::IF_STMT
            | SyntaxKind::FOR_STMT
            | SyntaxKind::FOR_EACH_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::DO_WHILE_STMT
            | SyntaxKind::SWITCH_STMT
            | SyntaxKind::SWITCH_CASE
            | SyntaxKind::SWITCH_RULE
            | SyntaxKind::RETURN_STMT
            | SyntaxKind::THROW_STMT
            | SyntaxKind::TRY_STMT
            | SyntaxKind::BREAK_STMT
            | SyntaxKind::CONTINUE_STMT
            | SyntaxKind::ASSERT_STMT
            | SyntaxKind::SYNCHRONIZED_STMT
            | SyntaxKind::LABELED_STMT
            | SyntaxKind::EXPR_STMT
            | SyntaxKind::EMPTY_STMT
            | SyntaxKind::YIELD_STMT
            | SyntaxKind::KT_PACKAGE_DIRECTIVE
            | SyntaxKind::KT_IMPORT_DIRECTIVE
            | SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_PROPERTY_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_INIT_BLOCK
            | SyntaxKind::KT_ENUM_ENTRY
            | SyntaxKind::KT_FOR_STMT
            | SyntaxKind::KT_WHILE_STMT
            | SyntaxKind::KT_DO_WHILE_STMT
            | SyntaxKind::KT_ASSIGNMENT_STMT
            | SyntaxKind::KT_WHEN_ENTRY
    )
}

// Adjacent tokens can share a source offset. For indentation use the token
// starting there, after any whitespace inserted by the printer.
fn map_start_offset(map: &[SourceMapEntry], target: TextSize) -> Option<TextSize> {
    let after = map.partition_point(|entry| entry.source_offset <= target);
    let prior = map[..after]
        .last()
        .filter(|entry| entry.source_offset == target);
    prior
        .or_else(|| map.get(after))
        .map(|entry| entry.output_offset)
}

/// If only spaces/tabs precede `offset` on its line in `text`, returns the
/// byte offset of that line's start.
fn leading_indent_line_start(text: &str, offset: usize) -> Option<usize> {
    let prefix = text.get(..offset)?;
    let line_start = prefix.rfind('\n').map_or(0, |at| at + 1);
    let before = &prefix[line_start..];
    before
        .bytes()
        .all(|b| b == b' ' || b == b'\t')
        .then_some(line_start)
}

fn indent_of_line_at(text: &str, offset: usize) -> String {
    let clamped = offset.min(text.len());
    let line_start = text[..clamped].rfind('\n').map_or(0, |at| at + 1);
    let line = &text[line_start..];
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    line[..indent_len].to_owned()
}

fn inside_error_node(root: &SyntaxNode, offset: TextSize) -> bool {
    let Some(token) = root
        .token_at_offset(offset)
        .right_biased()
        .or_else(|| root.token_at_offset(offset).left_biased())
    else {
        return false;
    };
    token
        .parent_ancestors()
        .any(|ancestor| ancestor.kind() == SyntaxKind::ERROR)
}
