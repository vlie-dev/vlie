// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completion before inference (SPC-0300): the candidates the open file's
//! syntax tree gives, at `OpenFilesParsed` and `FullyParsed`.
//!
//! The position comes from the syntax alone, as [`position`] tells
//! it: an import or a qualified name needs the packages and the receiver's
//! type, so it offers nothing yet, an annotation offers the file's
//! annotation types, a type position the file's types, and any other name
//! the keywords, the locals and parameters in scope, the members of the
//! classes around the cursor, top-level declarations and the file's types.

use rowan::{TextRange, TextSize};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use crate::navigation::{header_name, is_type_declaration};

use super::context::{Position, position, statement_start};
use super::items::simple_item;
use super::names::{JAVA_KEYWORDS, KOTLIN_KEYWORDS, still_declaring};
use super::ranking::{GATHERED, capped, name_score, rank_candidates};
use super::{CompletionItem, CompletionKind, Completions};

/// The completions at the cursor, after the token `before`, from the syntax
/// tree `root` alone, for the typed `prefix` that `replace` spans.
pub(super) fn syntax_candidates(
    db: &dyn Db,
    root: &SyntaxNode,
    before: Option<&SyntaxToken>,
    kotlin: bool,
    prefix: &str,
    replace: TextRange,
) -> Completions {
    let at = replace.start();
    let position = position(before, at);
    let lower = prefix.to_lowercase();
    let candidate = |name: &str, kind| {
        let score = name_score(name, prefix, &lower)?;
        Some(CompletionItem {
            score,
            ..simple_item(name.to_owned(), kind)
        })
    };
    // Gather keywords first so the gathering cap cannot exclude one.
    let keywords = match position {
        Position::Name if kotlin => KOTLIN_KEYWORDS,
        Position::Name => JAVA_KEYWORDS,
        _ => &[],
    };
    let mut gathered: Vec<_> = keywords
        .iter()
        .filter_map(|name| candidate(name, CompletionKind::Keyword))
        .collect();
    if !matches!(position, Position::Import | Position::Qualified) {
        let declarations = root.descendants().filter_map(|node| {
            let kind = name_kind(&node)?;
            if (position != Position::Name && kind != CompletionKind::Class)
                || (position == Position::Annotation && !is_annotation(&node))
            {
                return None;
            }
            db.unwind_if_revision_cancelled();
            // Most names don't match, and the walk to the scope is longer.
            let item = candidate(header_name(&node)?.text(), kind)?;
            visible(&node, kind, at, before).then_some(item)
        });
        gathered.extend(declarations.take(GATHERED - gathered.len()));
    }
    let start = position == Position::Name && statement_start(before, at);
    let (required, rest) = rank_candidates(gathered, start, kotlin);
    Completions {
        items: capped(rest, required),
        replace,
        incomplete: true,
    }
}

/// What a plain name could complete to at the declaration `node`, if it
/// declares a name.
fn name_kind(node: &SyntaxNode) -> Option<CompletionKind> {
    let kind = match node.kind() {
        SyntaxKind::PARAM
        | SyntaxKind::KT_PARAM
        | SyntaxKind::KT_LAMBDA_PARAM
        | SyntaxKind::CATCH_CLAUSE => CompletionKind::Parameter,
        SyntaxKind::DECLARATOR
            if node
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::FIELD_DECL) =>
        {
            CompletionKind::Field
        }
        SyntaxKind::DECLARATOR | SyntaxKind::FOR_EACH_STMT => CompletionKind::Variable,
        SyntaxKind::KT_PROPERTY_DECL
            if node
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::KT_BLOCK) =>
        {
            CompletionKind::Variable
        }
        SyntaxKind::KT_PROPERTY_DECL | SyntaxKind::KT_CLASS_PARAM => CompletionKind::Property,
        SyntaxKind::METHOD_DECL => CompletionKind::Method,
        SyntaxKind::KT_FUN_DECL => CompletionKind::Function,
        k if is_type_declaration(k) => CompletionKind::Class,
        _ => return None,
    };
    Some(kind)
}

/// Whether the declaration `node` of a `kind` name is visible at `at`, the
/// token `before` typed last. A local class or function belongs to its
/// block, even when the block itself is inside a class.
fn visible(
    node: &SyntaxNode,
    kind: CompletionKind,
    at: TextSize,
    before: Option<&SyntaxToken>,
) -> bool {
    match kind {
        CompletionKind::Parameter | CompletionKind::Variable => {
            node.text_range().start() < at
                && in_scope(node, at)
                && !before.is_some_and(|last| still_declaring(node, last, at))
        }
        _ => {
            for scope in node.ancestors().skip(1) {
                if matches!(scope.kind(), SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK) {
                    return node.text_range().start() < at && scope.text_range().contains(at);
                }
                // An anonymous class has a body and no declaration.
                if is_type_declaration(scope.kind())
                    || matches!(
                        scope.kind(),
                        SyntaxKind::CLASS_BODY | SyntaxKind::KT_CLASS_BODY
                    )
                {
                    return scope.text_range().contains(at);
                }
            }
            true
        }
    }
}

/// Whether the type declaration `node` declares an annotation: a Java
/// `@interface` or a Kotlin `annotation class`.
fn is_annotation(node: &SyntaxNode) -> bool {
    if node.kind() == SyntaxKind::ANNOTATION_DECL {
        return true;
    }
    let name = header_name(node).map(|t| t.text_range().start());
    node.descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .take_while(|t| Some(t.text_range().start()) < name)
        .any(|t| t.text() == "annotation")
}

fn in_scope(node: &SyntaxNode, at: TextSize) -> bool {
    if matches!(
        node.kind(),
        SyntaxKind::CATCH_CLAUSE | SyntaxKind::FOR_EACH_STMT
    ) {
        return node.text_range().contains(at);
    }
    let scope = node.ancestors().skip(1).find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::BLOCK
                | SyntaxKind::KT_BLOCK
                | SyntaxKind::METHOD_DECL
                | SyntaxKind::CONSTRUCTOR_DECL
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::LAMBDA_EXPR
                | SyntaxKind::KT_LAMBDA_EXPR
                | SyntaxKind::FOR_STMT
                | SyntaxKind::FOR_EACH_STMT
                | SyntaxKind::KT_FOR_STMT
                | SyntaxKind::CATCH_CLAUSE
        )
    });
    scope.is_some_and(|s| s.text_range().contains(at))
}
