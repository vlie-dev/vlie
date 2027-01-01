// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Header annotation values shared by the Java and Kotlin collectors.

use smol_str::SmolStr;
use text_size::TextRange;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::{Annotation, java, kotlin};

pub(super) fn number(value: &SyntaxNode) -> Option<SmolStr> {
    let mut tokens = value
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let first = tokens.next()?;
    let (sign, token) = if matches!(first.text(), "-" | "+") {
        (first.text(), tokens.next()?)
    } else {
        ("", first)
    };
    if tokens.next().is_some()
        || !matches!(
            token.kind(),
            SyntaxKind::INT_LITERAL
                | SyntaxKind::LONG_LITERAL
                | SyntaxKind::UINT_LITERAL
                | SyntaxKind::ULONG_LITERAL
                | SyntaxKind::FLOAT_LITERAL
                | SyntaxKind::DOUBLE_LITERAL
                | SyntaxKind::BIG_INT_LITERAL
        )
    {
        return None;
    }
    Some(smol_str::format_smolstr!("{sign}{}", token.text()))
}

pub(super) fn unescape(text: &str, java: bool) -> Option<SmolStr> {
    if !text.contains('\\') {
        return Some(text.into());
    }
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            'b' => '\u{8}',
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            'f' if java => '\u{c}',
            's' if java => ' ',
            c @ ('\\' | '"' | '\'') => c,
            '$' if !java => '$',
            'u' => {
                if java {
                    while chars.next_if_eq(&'u').is_some() {}
                }
                let mut code = 0;
                for _ in 0..4 {
                    code = code * 16 + chars.next()?.to_digit(16)?;
                }
                char::from_u32(code)?
            }
            digit @ '0'..='7' if java => {
                let mut code = digit.to_digit(8)?;
                for _ in 0..if code < 4 { 2 } else { 1 } {
                    let Some(c) = chars.next_if(|c| c.is_digit(8)) else {
                        break;
                    };
                    code = code * 8 + c.to_digit(8)?;
                }
                char::from_u32(code)?
            }
            _ => return None,
        });
    }
    Some(out.into())
}

/// Type-use annotations and the source ranges of the types they annotate.
pub fn type_annotations(root: &SyntaxNode) -> Box<[(TextRange, Annotation)]> {
    let mut annotations = Vec::new();
    let mut walk = root.preorder();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(node) = event else {
            continue;
        };
        match node.kind() {
            SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK | SyntaxKind::EXPRESSION_BODY_STUB => {
                walk.skip_subtree();
            }
            SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION => {
                let Some(parent) = node.parent() else {
                    continue;
                };
                let is_type = |n: &SyntaxNode| {
                    java::class::is_java_type(n.kind())
                        || matches!(
                            n.kind(),
                            SyntaxKind::KT_USER_TYPE
                                | SyntaxKind::KT_FUNCTION_TYPE
                                | SyntaxKind::KT_NULLABLE_TYPE
                                | SyntaxKind::KT_PAREN_TYPE
                                | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
                        )
                };
                let target = if is_type(&parent) {
                    Some(parent)
                } else {
                    node.next_sibling().filter(is_type)
                };
                if let Some(target) = target {
                    let range = target.text_range();
                    if node.kind() == SyntaxKind::ANNOTATION {
                        if let Some(a) = java::attr::java_annotation(&node) {
                            annotations.push((range, a));
                        }
                    } else {
                        annotations.extend(
                            kotlin::annot::kt_annotation_entries(&node)
                                .into_iter()
                                .map(|a| (range, a)),
                        );
                    }
                }
                walk.skip_subtree();
            }
            _ => {}
        }
    }
    annotations.into_boxed_slice()
}
