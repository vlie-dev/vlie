// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `when` lowering for Kotlin.

use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::ast::kotlin::{KtWhenEntry, KtWhenExpr};
use vlie_parser::{AstNode, SyntaxNode};

use super::super::{LoweringCtx, child_node};
use super::expr::lower_expr;
use super::kind::{is_kt_type, kt_type_ref};
use super::stmt::lower_stmt_or_block;
use super::{lower_kt_property_decl, lower_kt_property_decl_destructuring};
use crate::{Expr, ExprId, Literal, LiteralKind, MatchArm, Pat, PatId, StmtId};

pub(super) fn lower_kt_when_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    ctx.push_scope(crate::scopes::ScopeKind::When);
    // when (scrutinee) { cond -> body \n else -> body }
    // For `when {}` without a subject, Kotlin evaluates each condition as a boolean
    // against an implicit `true`. Use Literal(true) as the sentinel so the HIR match
    // is well-formed and the corpus checker does not flag it as unexpected Missing.
    // Skip KT_MODIFIER_LIST (annotations on the subject such as `when (@Ann foo()) {}`)
    // to find the actual subject node — property declaration or expression.
    let kt_when = KtWhenExpr::cast(node.clone());
    let subject = kt_when
        .as_ref()
        .and_then(|w| w.when_subject())
        .and_then(|s| {
            s.syntax()
                .children()
                .find(|n| n.kind() != SyntaxKind::KT_MODIFIER_LIST)
        });

    // `when (val result = expr)` declares a binding scoped to the when expression,
    // visible from every arm body (e.g. `else -> result`). Emit it as a Stmt::Let
    // ahead of the match and wrap both in a synthetic block.
    //
    // `when (val (a, b) = expr)` is the destructuring variant — illegal in Kotlin
    // (ILLEGAL_DECLARATION_IN_WHEN_SUBJECT) since there is no single bound name to use
    // as the scrutinee, but we still lower the bindings as `Stmt::Let`s and fall back
    // to the `Literal(true)` sentinel for the scrutinee, same as a subject-less `when`.
    let is_destructuring = subject
        .as_ref()
        .is_some_and(|s| child_node(s, SyntaxKind::KT_DESTRUCTURING_DECL).is_some());

    let declares_subject = subject
        .as_ref()
        .is_some_and(|s| s.kind() == SyntaxKind::KT_PROPERTY_DECL);
    let mut let_stmts: Vec<StmtId<'db>> = Vec::new();
    let scrutinee = match &subject {
        Some(s) if declares_subject => {
            if is_destructuring {
                lower_kt_property_decl_destructuring(ctx, s, &mut let_stmts);
                subject_true(ctx)
            } else {
                let binding = lower_kt_property_decl(ctx, s, &mut let_stmts);
                ctx.alloc_expr_reported_at(Expr::LocalRef(binding), s)
            }
        }
        Some(s) => lower_expr(ctx, s),
        None => subject_true(ctx),
    };

    let arms: Vec<MatchArm<'db>> = match kt_when.as_ref() {
        Some(w) => w
            .when_entries()
            .filter_map(|e| lower_kt_when_entry(ctx, e.syntax(), scrutinee))
            .collect(),
        None => Vec::new(),
    };

    let match_expr = ctx.alloc_expr_with_ptr(
        Expr::Match {
            scrutinee,
            arms: arms.into_boxed_slice(),
            is_expression: is_used_as_expression(node),
        },
        node,
    );
    if let Some(keyword) = node
        .children_with_tokens()
        .find(|c| c.kind() == SyntaxKind::KT_WHEN_KW)
    {
        ctx.source_map
            .statement_keywords
            .insert(match_expr, keyword.text_range());
    }

    let result = if let_stmts.is_empty() {
        match_expr
    } else {
        ctx.pop_scope(); // The subject declaration's own scope
        ctx.alloc_expr_reported_at(
            Expr::Block {
                stmts: let_stmts.into_boxed_slice(),
                tail: Some(match_expr),
                label: None,
            },
            node,
        )
    };
    ctx.pop_scope(); // When scope
    result
}

/// The `true` a `when` with no subject value compares its conditions with.
fn subject_true<'db>(ctx: &mut LoweringCtx<'db>) -> ExprId<'db> {
    ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Bool(true),
        }),
        None,
    )
}

/// Whether the value of `node`, an expression with branches, is used. The
/// last statement of a lambda's block or of a branch is that block's value,
/// so it is used when the lambda's or the branching expression's value is.
fn is_used_as_expression(node: &SyntaxNode) -> bool {
    let mut value = node.clone();
    while let Some(parent) = value.parent() {
        match parent.kind() {
            SyntaxKind::KT_BLOCK => {
                let is_last = parent.children().last().as_ref() == Some(&value);
                let holder = parent.parent();
                match holder.map(|h| h.kind()) {
                    _ if !is_last => return false,
                    Some(SyntaxKind::KT_LAMBDA_EXPR) => return true,
                    Some(
                        SyntaxKind::KT_IF_EXPR
                        | SyntaxKind::KT_WHEN_ENTRY
                        | SyntaxKind::KT_TRY_EXPR
                        | SyntaxKind::KT_CATCH_CLAUSE,
                    ) => {}
                    _ => return false,
                }
            }
            // The condition of an `if` is its first child.
            SyntaxKind::KT_IF_EXPR if parent.children().next().as_ref() == Some(&value) => {
                return true;
            }
            // A loop's body is its last child, and a `do`-`while`'s its first.
            SyntaxKind::KT_FOR_STMT | SyntaxKind::KT_WHILE_STMT => {
                return parent.children().last().as_ref() != Some(&value);
            }
            SyntaxKind::KT_DO_WHILE_STMT => {
                return parent.children().last().as_ref() == Some(&value);
            }
            SyntaxKind::KT_IF_EXPR
            | SyntaxKind::KT_WHEN_ENTRY
            | SyntaxKind::KT_WHEN_EXPR
            | SyntaxKind::KT_TRY_EXPR
            | SyntaxKind::KT_CATCH_CLAUSE
            | SyntaxKind::KT_LABELED_EXPR
            | SyntaxKind::KT_ANNOTATED_EXPR
            | SyntaxKind::KT_PAREN_EXPR => {}
            SyntaxKind::KT_SOURCE_FILE => return false,
            _ => return true,
        }
        value = parent;
    }
    false
}

fn lower_kt_when_entry<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    subject: ExprId<'db>,
) -> Option<MatchArm<'db>> {
    let entry = KtWhenEntry::cast(node.clone());
    let conditions: Vec<_> = entry
        .iter()
        .flat_map(KtWhenEntry::when_conditions)
        .map(|condition| lower_kt_when_condition(ctx, condition.syntax(), subject))
        .collect();
    let pat = match conditions.as_slice() {
        [] => ctx.alloc_pat(Pat::Wild, None),
        [only] => *only,
        _ => ctx.alloc_pat(Pat::Or(conditions.into_boxed_slice()), None),
    };

    let guard = entry
        .as_ref()
        .and_then(|e| e.when_guard())
        .and_then(|g| g.syntax().children().next())
        .map(|c| lower_expr(ctx, &c));

    let body = node
        .children()
        .find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_WHEN_CONDITION | SyntaxKind::KT_WHEN_GUARD
            )
        })
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));

    Some(MatchArm {
        pat,
        guard,
        body,
        falls_through: false,
    })
}

/// Lower one condition of a `when` entry: `is T` or `!is T`, `in c` or
/// `!in c`, which tests `subject`, or an expression.
fn lower_kt_when_condition<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    subject: ExprId<'db>,
) -> PatId<'db> {
    // Leading trivia sits inside the condition node, so the first tokens
    // that aren't trivia say which form it is.
    let mut tokens = node.children_with_tokens().filter_map(|it| match it {
        rowan::NodeOrToken::Token(t) if !t.kind().is_trivia() => Some(t.kind()),
        _ => None,
    });
    let first = tokens.next();
    let negated = first == Some(SyntaxKind::BANG);
    let keyword = if negated { tokens.next() } else { first };
    if keyword == Some(SyntaxKind::KT_IS_KW) {
        let type_ref = node
            .children()
            .find(|c| is_kt_type(c.kind()))
            .map(|t| kt_type_ref(&t))
            .unwrap_or(TypeRef::Error);
        return ctx.alloc_pat_with_ptr(
            Pat::TypeTest {
                type_ref,
                binding: None,
                negated,
            },
            node,
        );
    }
    let mut operand = node
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    if keyword == Some(SyntaxKind::KT_IN_KW) {
        operand = ctx.alloc_expr_with_ptr(
            Expr::WhenIn {
                subject,
                container: operand,
                negated,
            },
            node,
        );
    }
    ctx.alloc_pat_with_ptr(Pat::Literal(operand), node)
}
