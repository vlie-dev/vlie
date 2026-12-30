// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Complete expression selection and conservative movement checks.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_common::{ContentHash, Language, SyntaxKind::*};
use vlie_hir::DefKind;
use vlie_parser::{
    AstNode, SyntaxNode,
    ast::{java::Expr, kotlin::KtExpr},
    positioning::significant_range,
};
use vlie_salsa::{Db, SourceFile};

/// A complete expression and the statement before which it can be moved.
#[derive(Clone)]
pub(super) struct Selection {
    /// Original CST expression, retaining internal trivia.
    pub node: SyntaxNode,
    /// Significant expression text in the source.
    pub range: TextRange,
    /// Direct child of the insertion block.
    pub statement: SyntaxNode,
}

fn expression(node: &SyntaxNode, language: Language) -> bool {
    if language.is_kotlin() {
        KtExpr::cast(node.clone()).is_some()
    } else {
        Expr::cast(node.clone()).is_some()
    }
}

/// Locate a complete expression without imposing a destination or edit.
pub(super) fn pick_expression(
    root: &SyntaxNode,
    language: Language,
    range: TextRange,
) -> Option<(SyntaxNode, TextRange)> {
    if !root.text_range().contains_range(range) {
        return None;
    }
    let wanted = if range.is_empty() {
        range
    } else {
        significant_range(root, range)
    };
    let sites: Vec<_> = if wanted.is_empty() {
        let tokens = vlie_parser::positioning::token_at_offset(root, wanted.start());
        tokens.filter_map(|token| token.parent()).collect()
    } else {
        let element = root.covering_element(wanted);
        vec![match element {
            rowan::NodeOrToken::Node(node) => node,
            rowan::NodeOrToken::Token(token) => token.parent()?,
        }]
    };
    let mut node = sites
        .into_iter()
        .flat_map(|site| site.ancestors())
        .filter(|node| expression(node, language))
        .filter(|node| {
            let actual = significant_range(root, node.text_range());
            if wanted.is_empty() {
                actual.contains_range(wanted)
            } else {
                actual == wanted
            }
        })
        .min_by_key(|node| node.text_range().len())?;
    if wanted.is_empty()
        && let Some(parent) = node.parent()
        && matches!(parent.kind(), CALL_EXPR | KT_CALL_EXPR)
        && parent.first_child().as_ref() == Some(&node)
    {
        node = parent;
    }
    // Kotlin's selector has meaning only together with its receiver.
    if wanted.is_empty() {
        while let Some(parent) = node.parent().filter(|parent| {
            matches!(parent.kind(), KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR)
                && parent.last_child().as_ref() == Some(&node)
        }) {
            node = parent;
        }
    }
    let actual = significant_range(root, node.text_range());
    if node.descendants().any(|child| child.kind() == ERROR) {
        return None;
    }
    Some((node, actual))
}

/// Select a complete movable expression from a range or cursor.
pub(super) fn pick(root: &SyntaxNode, language: Language, range: TextRange) -> Option<Selection> {
    let (node, range) = pick_expression(root, language, range)?;
    let statement = statement(&node, language, true)?;
    Some(Selection {
        node,
        range,
        statement,
    })
}

/// Resolve an expression's original range only when the text still has the
/// same hash and forms one complete expression at exactly that range.
pub(super) fn anchored_expression(
    root: &SyntaxNode,
    language: Language,
    source: &str,
    start: u32,
    end: u32,
    hash: ContentHash,
) -> Option<(SyntaxNode, TextRange)> {
    let text = source.get(start as usize..end as usize)?;
    if text.is_empty() || ContentHash::of(text) != hash {
        return None;
    }
    let range = TextRange::new(start.into(), end.into());
    let (node, actual) = pick_expression(root, language, range)?;
    (range == actual).then_some((node, actual))
}

/// Recheck the range anchor and the current insertion point for extraction.
pub(super) fn anchored(
    root: &SyntaxNode,
    language: Language,
    source: &str,
    start: u32,
    end: u32,
    hash: ContentHash,
) -> Option<Selection> {
    let (node, range) = anchored_expression(root, language, source, start, end, hash)?;
    let statement = statement(&node, language, true)?;
    Some(Selection {
        node,
        range,
        statement,
    })
}

fn statement(node: &SyntaxNode, language: Language, moving: bool) -> Option<SyntaxNode> {
    if matches!(
        node.kind(),
        ASSIGN_EXPR
            | POSTFIX_EXPR
            | LAMBDA_EXPR
            | METHOD_REF_EXPR
            | ARRAY_INIT_EXPR
            | KT_LAMBDA_EXPR
            | KT_JUMP_EXPR
            | KT_CALLABLE_REF
            | KT_POSTFIX_EXPR
            | SUPER_EXPR
            | KT_SUPER_EXPR
            | KT_SPREAD_EXPR
            | KT_COLLECTION_LITERAL_EXPR
    ) {
        return None;
    }
    if node
        .descendants()
        .any(|part| matches!(part.kind(), TYPE_PATTERN | RECORD_PATTERN | UNNAMED_PATTERN))
    {
        return None;
    }
    if node
        .descendants_with_tokens()
        .filter_map(|it| it.into_token())
        .any(|token| matches!(token.kind(), PLUS_PLUS | MINUS_MINUS))
    {
        return None;
    }
    let mut child = node.clone();
    while let Some(parent) = child.parent() {
        if matches!(parent.kind(), BLOCK | KT_BLOCK)
            || (language == Language::KotlinScript && parent.kind() == KT_SOURCE_FILE)
        {
            if child.kind() == KT_CALL_EXPR && child != *node {
                return Some(child);
            }
            return matches!(
                child.kind(),
                RETURN_STMT
                    | LOCAL_VAR_DECL
                    | KT_PROPERTY_DECL
                    | KT_JUMP_EXPR
                    | EXPR_STMT
                    | IF_STMT
                    | KT_IF_EXPR
                    | KT_ASSIGNMENT_STMT
            )
            .then_some(child);
        }
        match parent.kind() {
            RETURN_STMT | KT_JUMP_EXPR | KT_PROPERTY_DECL | DECLARATOR | PAREN_EXPR
            | KT_PAREN_EXPR => {}
            LOCAL_VAR_DECL => {
                if moving
                    && parent
                        .children()
                        .find(|part| part.kind() == DECLARATOR)
                        .as_ref()
                        != Some(&child)
                {
                    return None;
                }
            }
            ASSIGN_EXPR | KT_ASSIGNMENT_STMT => {
                let target = parent.first_child()?;
                if target == child
                    || !matches!(target.kind(), NAME_EXPR | KT_NAME_EXPR)
                    || !parent
                        .children_with_tokens()
                        .filter_map(|it| it.into_token())
                        .any(|token| token.kind() == EQ)
                {
                    return None;
                }
            }
            IF_STMT | KT_IF_EXPR | TERNARY_EXPR | KT_ELVIS_EXPR => {
                if parent.first_child().as_ref() != Some(&child) {
                    return None;
                }
            }
            BINARY_EXPR | KT_BINARY_EXPR => {
                let left = parent.children().next()?;
                if left != child
                    && (parent
                        .children_with_tokens()
                        .filter_map(|it| it.into_token())
                        .any(|token| matches!(token.kind(), AMP_AMP | PIPE_PIPE))
                        || (moving && !literal_expression(&left)))
                {
                    return None;
                }
            }
            ARG_LIST | KT_VALUE_ARG_LIST => {
                if moving
                    && parent
                        .children()
                        .take_while(|part| *part != child)
                        .any(|part| !literal_expression(&part))
                {
                    return None;
                }
            }
            KT_VALUE_ARG => {}
            CALL_EXPR | KT_CALL_EXPR => {
                let callee = parent.first_child()?;
                if callee == child || !matches!(callee.kind(), NAME_EXPR | KT_NAME_EXPR) {
                    return None;
                }
                if callee
                    .descendants_with_tokens()
                    .filter_map(|it| it.into_token())
                    .any(|token| {
                        matches!(token.kind(), THIS_KW | SUPER_KW | KT_THIS_KW | KT_SUPER_KW)
                    })
                {
                    return None;
                }
            }
            EXPR_STMT => {
                if child == *node {
                    return None;
                }
            }
            _ => return None,
        }
        child = parent;
    }
    None
}

fn literal_expression(node: &SyntaxNode) -> bool {
    node.descendants().all(|child| {
        matches!(
            child.kind(),
            LITERAL_EXPR | KT_LITERAL_EXPR | PAREN_EXPR | KT_PAREN_EXPR
        )
    })
}

pub(super) fn primitive(db: &dyn Db, ty: vlie_types::Type<'_>) -> bool {
    if ty.nullability(db) != vlie_types::Nullability::NotNull {
        return false;
    }
    match ty.kind(db) {
        vlie_types::TypeKind::Primitive(_) | vlie_types::TypeKind::IntegerLiteral(_) => true,
        vlie_types::TypeKind::Applied { base, .. } => {
            let name = base.fqn(db);
            name.package == "kotlin"
                && name.class_path.len() == 1
                && matches!(
                    name.class_path[0].as_str(),
                    "Boolean"
                        | "Byte"
                        | "Short"
                        | "Int"
                        | "Long"
                        | "Float"
                        | "Double"
                        | "Char"
                        | "UByte"
                        | "UShort"
                        | "UInt"
                        | "ULong"
                )
        }
        _ => false,
    }
}

// Only primitive operations on literals or resolved local bindings can be
// shared. Calls, property getters, and overloaded operators are excluded.
fn reads<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    node: &SyntaxNode,
) -> Option<FxHashSet<DefKind<'db>>> {
    let mut reads = FxHashSet::default();
    for child in node.descendants() {
        match child.kind() {
            NAME_EXPR | KT_NAME_EXPR => {
                let at = significant_range(root, child.text_range()).start();
                let resolved @ DefKind::Local {
                    body_owner,
                    binding,
                } = crate::navigation::symbol_at(db, file, at)?
                else {
                    return None;
                };
                if file.language(db).is_kotlin() {
                    let body = vlie_hir::function_body(db, body_owner);
                    if body
                        .source_map
                        .binding_source(binding)
                        .and_then(Option::as_ref)
                        .and_then(|ptr| {
                            ptr.node_in_file(root, vlie_hir::body_base_offset(db, body_owner))
                        })
                        .is_some_and(|node| {
                            node.ancestors()
                                .take_while(|ancestor| {
                                    !matches!(ancestor.kind(), KT_BLOCK | KT_FUN_DECL)
                                })
                                .any(|ancestor| {
                                    ancestor.kind() == KT_PROPERTY_DECL
                                        && ancestor
                                            .children()
                                            .any(|child| child.kind() == KT_PROPERTY_DELEGATE)
                                })
                        })
                    {
                        return None;
                    }
                }
                reads.insert(resolved);
                let ty = crate::expression_types::expression_type(
                    db,
                    file,
                    significant_range(root, child.text_range()),
                )?;
                if !primitive(db, ty) {
                    return None;
                }
            }
            BINARY_EXPR | KT_BINARY_EXPR => {
                let ty = crate::expression_types::expression_type(
                    db,
                    file,
                    significant_range(root, child.text_range()),
                )?;
                if !primitive(db, ty) {
                    return None;
                }
            }
            NAME_REF | KT_NAME_REF | LITERAL_EXPR | KT_LITERAL_EXPR | PAREN_EXPR
            | KT_PAREN_EXPR => {}
            _ => return None,
        }
    }
    Some(reads)
}

/// The blocks that can execute this statement once on a path through their
/// enclosing block. Stop at loops, deferred bodies and exception boundaries.
fn containing_blocks(statement: &SyntaxNode, language: Language) -> Vec<SyntaxNode> {
    let mut blocks = Vec::new();
    let mut statement = statement.clone();
    while let Some(block) = statement.parent().filter(|node| is_block(node, language)) {
        blocks.push(block.clone());
        let Some(parent) = block.parent() else { break };
        if is_block(&parent, language) {
            statement = block;
        } else if matches!(parent.kind(), IF_STMT | KT_IF_EXPR) {
            statement = parent;
        } else {
            break;
        }
    }
    blocks
}

fn is_block(node: &SyntaxNode, language: Language) -> bool {
    matches!(node.kind(), BLOCK | KT_BLOCK)
        || (language == Language::KotlinScript && node.kind() == KT_SOURCE_FILE)
}

/// The direct child of `block` that executes this occurrence, provided the
/// path crosses only ordinary blocks or conditional branches.
fn child_in_block(
    statement: &SyntaxNode,
    block: &SyntaxNode,
    language: Language,
) -> Option<SyntaxNode> {
    let mut child = statement.clone();
    while let Some(parent) = child.parent() {
        if parent == *block {
            return Some(child);
        }
        if !is_block(&parent, language) && !matches!(parent.kind(), IF_STMT | KT_IF_EXPR) {
            return None;
        }
        child = parent;
    }
    None
}

/// Hoisting through a bare block is safe if the occurrence is reached before
/// any other statement. Conditional branches never supply an outer initializer.
fn insertion_in_block(
    statement: &SyntaxNode,
    block: &SyntaxNode,
    language: Language,
) -> Option<SyntaxNode> {
    let mut child = statement.clone();
    while let Some(parent) = child.parent() {
        if parent == *block {
            return Some(child);
        }
        if !is_block(&parent, language) || parent.children().next().as_ref() != Some(&child) {
            return None;
        }
        child = parent;
    }
    None
}

/// Find equivalent expressions dominated by a movable first evaluation.
/// The earliest safe evaluation supplies the initializer in the narrowest
/// block that contains all replacements. Branches may reuse an earlier
/// evaluation, but cannot move a conditional evaluation out of its branch.
pub(super) fn occurrences(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    selection: &Selection,
    accepts: &dyn Fn(&Selection) -> bool,
) -> Vec<Selection> {
    let language = file.language(db);
    let Some(bindings) = reads(db, file, root, &selection.node) else {
        return vec![selection.clone()];
    };
    let blocks = containing_blocks(&selection.statement, language);
    let Some(outer) = blocks.last() else {
        return vec![selection.clone()];
    };
    let text = selection.node.text().to_string();
    let mut candidates: Vec<_> = outer
        .descendants()
        .filter(|node| {
            node.kind() == selection.node.kind() && node.text().to_string().trim() == text.trim()
        })
        .filter_map(|node| {
            let range = significant_range(root, node.text_range());
            let (node, range) = pick_expression(root, language, range)?;
            let statement = statement(&node, language, false)?;
            child_in_block(&statement, outer, language)?;
            Some(Selection {
                node,
                range,
                statement,
            })
        })
        .filter(|candidate| {
            accepts(candidate) && reads(db, file, root, &candidate.node).as_ref() == Some(&bindings)
        })
        .collect();
    candidates.push(selection.clone());
    candidates.sort_by_key(|candidate| candidate.range.start());
    candidates.dedup_by_key(|candidate| candidate.range);
    let barriers: Vec<_> = if bindings.is_empty() {
        Vec::new()
    } else {
        outer
            .descendants()
            .filter(|node| writes_binding(db, file, root, node, &bindings))
            .map(|node| significant_range(root, node.text_range()))
            .collect()
    };
    // Search from the innermost block outward. An outer plan must actually
    // dominate the selected evaluation and improve on the narrower plan.
    let mut best = vec![selection.clone()];
    for block in blocks {
        for first in candidates
            .iter()
            .filter(|candidate| candidate.range.start() <= selection.range.start())
        {
            let Some(movable) = statement(&first.node, language, true) else {
                continue;
            };
            let Some(insertion) = insertion_in_block(&movable, &block, language) else {
                continue;
            };
            let Some(selected_child) = child_in_block(&selection.statement, &block, language)
            else {
                continue;
            };
            if selected_child.text_range().start() < insertion.text_range().start() {
                continue;
            }
            let mut choices: Vec<_> = candidates
                .iter()
                .filter(|candidate| {
                    candidate.range.start() >= first.range.start()
                        && child_in_block(&candidate.statement, &block, language).is_some_and(
                            |child| child.text_range().start() >= insertion.text_range().start(),
                        )
                        && (candidate.range == first.range
                            || !barriers.iter().any(|barrier| {
                                barrier.start() < candidate.range.start()
                                    && barrier.end() >= first.range.end()
                            }))
                })
                .cloned()
                .collect();
            if choices.len() > best.len()
                && choices
                    .iter()
                    .any(|candidate| candidate.range == selection.range)
            {
                choices[0].statement = insertion;
                best = choices;
            }
        }
    }
    best
}

fn writes_binding<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    node: &SyntaxNode,
    bindings: &FxHashSet<DefKind<'db>>,
) -> bool {
    match node.kind() {
        ASSIGN_EXPR | KT_ASSIGNMENT_STMT => {}
        POSTFIX_EXPR | KT_POSTFIX_EXPR | UNARY_EXPR | KT_UNARY_EXPR => {
            if !node
                .children_with_tokens()
                .filter_map(|it| it.into_token())
                .any(|token| matches!(token.kind(), PLUS_PLUS | MINUS_MINUS))
            {
                return false;
            }
        }
        CALL_EXPR | KT_CALL_EXPR | NEW_EXPR => return file.language(db).is_kotlin(),
        _ => return false,
    }
    let Some(mut target) = node.first_child() else {
        return true;
    };
    while matches!(target.kind(), PAREN_EXPR | KT_PAREN_EXPR) {
        let Some(inner) = target.first_child() else {
            return true;
        };
        target = inner;
    }
    if !matches!(target.kind(), NAME_EXPR | KT_NAME_EXPR) {
        return file.language(db).is_kotlin();
    }
    let at = significant_range(root, target.text_range()).start();
    crate::navigation::symbol_at(db, file, at).is_none_or(|binding| {
        bindings.contains(&binding)
            || (file.language(db).is_kotlin() && !matches!(binding, DefKind::Local { .. }))
    })
}
