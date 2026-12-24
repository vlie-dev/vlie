// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement lowering for Kotlin.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::AstNode;
use vlie_parser::SyntaxNode;
use vlie_parser::ast::kotlin::labels::{ReturnTarget, return_target};
use vlie_parser::ast::kotlin::{
    HasBlock, HasParam, KtCatchClause, KtDestructuringDecl, KtForStmt, KtTryExpr, KtWhenEntry,
    KtWhenExpr,
};

use super::super::{LoweringCtx, child_node, node_ident_range, node_ident_text, ptr_of};
use super::expr::lower_expr;
use super::kind::{is_kt_type, kt_compound_assign_op, kt_type_ref};
use super::{
    Destructured, lower_kt_block, lower_kt_block_contents_then, lower_kt_destructuring_component,
    lower_kt_property_decl, lower_kt_property_decl_destructuring, lower_param, lower_stmt_or_expr,
    significant_range,
};
use crate::{
    Binding, CatchClause, ConventionSiteKind, Expr, ExprId, Literal, LiteralKind, MatchArm, Pat,
    PatId, Stmt, StmtId, UnaryOp,
};

/// Allocate an empty `Expr::Block` with no source pointer, used as the HIR body for
/// control structures whose body is syntactically absent (`if (c);`, `while (c);`, etc.).
pub(super) fn empty_block<'db>(ctx: &mut LoweringCtx<'db>) -> ExprId<'db> {
    ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([]),
            tail: None,
            label: None,
        },
        None,
    )
}

/// The loop's own exit test `if (!cond) break`, recorded in
/// `Body::loop_condition_tests`: what a `while`, a `do`-`while` and a `for`
/// leave their [`Expr::Loop`] through.
fn break_unless<'db>(ctx: &mut LoweringCtx<'db>, cond: ExprId<'db>) -> ExprId<'db> {
    let break_expr = ctx.alloc_expr(
        Expr::Break {
            label: None,
            value: None,
        },
        None,
    );
    let not_cond = ctx.alloc_expr(
        Expr::UnaryOp {
            expr: cond,
            op: UnaryOp::Not,
        },
        None,
    );
    let if_break = ctx.alloc_expr(
        Expr::If {
            condition: not_cond,
            then_branch: break_expr,
            else_branch: None,
        },
        None,
    );
    ctx.loop_condition_tests.push(if_break);
    if_break
}

pub(super) fn lower_kt_for_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // for (x in collection) { body }
    // Desugar to: { let $iter = collection.iterator(); loop { if
    // (!$iter.hasNext()) break; let x = $iter.next(); body } }, the
    // `if (!cond) break` shape `lower_kt_while_stmt` uses, so the CFG has the
    // edge that leaves the loop when the iterator is exhausted and the code
    // after the loop is reachable. Both steps read the `$iter` binding, so
    // `collection` is evaluated once, before the loop. A destructured element
    // is bound the same way, for its components to read.
    // Claim an enclosing `label@` for this loop before its body is lowered.
    let loop_label = ctx.pending_label.take();
    let param_node = KtForStmt::cast(node.clone()).and_then(|f| f.param());
    let destr_node = param_node
        .as_ref()
        .and_then(|p| child_node(p.syntax(), SyntaxKind::KT_DESTRUCTURING_DECL))
        .and_then(KtDestructuringDecl::cast);

    // The iterable is the expression that is NOT the parameter and NOT the block.
    let iterable_node = node
        .children()
        .find(|c| !matches!(c.kind(), SyntaxKind::KT_PARAM | SyntaxKind::KT_BLOCK));
    let iterable = iterable_node
        .as_ref()
        .map(|c| lower_expr(ctx, c))
        .unwrap_or_else(|| ctx.absent_expr(node));

    let iter_call = ctx.alloc_expr(
        Expr::Call {
            receiver: Some(iterable),
            method_name: SmolStr::new_inline("iterator"),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        },
        None,
    );
    let iterable_range = iterable_node.as_ref().and_then(significant_range);
    let call_site = |ctx: &mut LoweringCtx<'db>, call: ExprId<'db>| {
        if let Some(range) = iterable_range {
            ctx.record_convention_site(call, range, ConventionSiteKind::Unnamed);
        }
    };
    call_site(ctx, iter_call);
    // The iterator is bound once, before the loop, to a binding no name
    // lookup finds, so a source `` `$iter` `` still names its own local; each
    // step reads the binding and reports at the iterable, the source text it
    // stands for.
    let (iter_binding, let_iter) = ctx.alloc_synthetic_let("$iter", iter_call);
    let step_call = |ctx: &mut LoweringCtx<'db>, name: &'static str| {
        let iterator = ctx.alloc_expr(Expr::LocalRef(iter_binding), None);
        let call = Expr::Call {
            receiver: Some(iterator),
            method_name: SmolStr::new_inline(name),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        };
        let call = match iterable_node.as_ref() {
            Some(site) => ctx.alloc_expr_reported_at(call, site),
            None => ctx.alloc_expr(call, None),
        };
        call_site(ctx, call);
        call
    };
    let has_next_call = step_call(ctx, "hasNext");
    let test = break_unless(ctx, has_next_call);
    let mut loop_stmts: Vec<StmtId<'db>> = vec![ctx.alloc_stmt(Stmt::Expr(test), None)];
    let next_call = step_call(ctx, "next");

    // The loop variable is declared before the body, which sees it.
    ctx.push_scope(crate::scopes::ScopeKind::For);
    if let Some(destr) = destr_node {
        // Destructuring for-parameter: for ([a, b] in xs) or for ((val a = x, val b = y) in xs).
        let (binding, let_value) = ctx.alloc_synthetic_let("$destructured", next_call);
        loop_stmts.push(let_value);
        let value = Destructured {
            binding,
            site: iterable_node.clone(),
        };
        for (i, comp) in destr.destructuring_components().enumerate() {
            lower_kt_destructuring_component(
                ctx,
                comp.syntax(),
                Some(&value),
                i,
                false,
                &mut loop_stmts,
            );
        }
    } else {
        let type_ref = param_node
            .as_ref()
            .and_then(|p| p.syntax().children().find(|c| is_kt_type(c.kind())))
            .map(|t| kt_type_ref(&t));
        let param = param_node
            .map(|p| lower_param(ctx, p.syntax()))
            .unwrap_or_else(|| ctx.absent_pat(node));
        loop_stmts.push(ctx.alloc_stmt(
            Stmt::Let {
                pat: param,
                type_ref,
                initializer: Some(next_call),
                delegate: None,
                is_mutable: false,
            },
            None,
        ));
    }

    ctx.loop_depth += 1;
    // A body without braces is the second child after the loop variable, the
    // first being the iterable.
    let body = node
        .children()
        .filter(|c| c.kind() != SyntaxKind::KT_PARAM)
        .nth(1)
        .map(|b| lower_stmt_or_block(ctx, &b))
        // `for (x in xs);` has no body node (see `empty_block`).
        .unwrap_or_else(|| empty_block(ctx));
    ctx.loop_depth -= 1;
    loop_stmts.push(ctx.alloc_stmt(Stmt::Expr(body), None));

    let loop_body = ctx.alloc_expr(
        Expr::Block {
            stmts: loop_stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        None,
    );
    let loop_expr = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
            step: None,
            label: loop_label,
        },
        None,
    );
    let loop_stmt = ctx.alloc_stmt(Stmt::Expr(loop_expr), None);

    let result = ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: Box::new([let_iter, loop_stmt]),
            tail: None,
            label: None,
        },
        node,
    );
    ctx.pop_scope(); // For scope
    result
}

pub(super) fn lower_kt_while_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Claim an enclosing `label@` for this loop before its body is lowered.
    let loop_label = ctx.pending_label.take();
    let mut children = node.children();
    let cond = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));

    ctx.loop_depth += 1;
    // `while (cond);` has no body node — parse_control_body skips `;` without producing one.
    let body_inner = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| empty_block(ctx));
    ctx.loop_depth -= 1;

    let test = break_unless(ctx, cond);
    let if_stmt = ctx.alloc_stmt(Stmt::Expr(test), None);
    let body_stmt = ctx.alloc_stmt(Stmt::Expr(body_inner), None);
    let loop_block = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([if_stmt, body_stmt]),
            tail: None,
            label: None,
        },
        None,
    );
    ctx.alloc_expr_with_ptr(
        Expr::Loop {
            body: loop_block,
            step: None,
            label: loop_label,
        },
        node,
    )
}

pub(super) fn lower_kt_do_while_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Claim an enclosing `label@` for this loop before its body is lowered.
    let loop_label = ctx.pending_label.take();
    // `do while (cond);` has no body node — parse_control_body skips `;`
    // without producing one, so the only child present is the condition.
    let mut children: Vec<SyntaxNode> = node.children().collect();
    let cond_node = children.pop();
    // The condition is lowered once the body is, outside the loop's own depth.
    let lower_cond = |ctx: &mut LoweringCtx<'db>| {
        ctx.loop_depth -= 1;
        cond_node
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.absent_expr(node))
    };
    ctx.loop_depth += 1;
    let (body_inner, cond) = match children.into_iter().next() {
        // The condition of a `do`-`while` sees the locals its body's block
        // declares, so it is lowered before the block's scopes close.
        Some(block) if block.kind() == SyntaxKind::KT_BLOCK => {
            let (stmts, tail, cond) = lower_kt_block_contents_then(ctx, &block, lower_cond);
            let body = ctx.alloc_expr_with_ptr(
                Expr::Block {
                    stmts: stmts.into_boxed_slice(),
                    tail,
                    label: None,
                },
                &block,
            );
            super::record_brace(ctx, body, &block);
            (body, cond)
        }
        Some(statement) => {
            let body = lower_stmt_or_expr(ctx, &statement);
            (body, lower_cond(ctx))
        }
        None => {
            let body = empty_block(ctx);
            (body, lower_cond(ctx))
        }
    };

    let test = break_unless(ctx, cond);
    ctx.alloc_expr_with_ptr(
        Expr::Loop {
            body: body_inner,
            step: Some(test),
            label: loop_label,
        },
        node,
    )
}

pub(super) fn lower_kt_assignment_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let mut children = node.children();
    let target = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let value = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let compound = node
        .children_with_tokens()
        .filter_map(|it| it.into_token())
        .find_map(|t| kt_compound_assign_op(t.kind()));
    let expr = match compound {
        Some(op) => Expr::CompoundAssign { target, value, op },
        None => Expr::Assign { target, value },
    };
    ctx.alloc_expr_with_ptr(expr, node)
}

pub(super) fn lower_kt_if_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let condition = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    // `if (cond);` has no then-body node — parse_control_body skips `;`.
    let then_branch = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| empty_block(ctx));
    let else_branch = children.next().map(|c| lower_stmt_or_block(ctx, &c));
    ctx.alloc_expr_with_ptr(
        Expr::If {
            condition,
            then_branch,
            else_branch,
        },
        node,
    )
}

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

    let result = if let_stmts.is_empty() {
        match_expr
    } else {
        ctx.pop_scope(); // The subject declaration's own scope
        ctx.alloc_expr(
            Expr::Block {
                stmts: let_stmts.into_boxed_slice(),
                tail: Some(match_expr),
                label: None,
            },
            None,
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

pub(super) fn lower_kt_try_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let kt_try = KtTryExpr::cast(node.clone());
    let body = kt_try
        .as_ref()
        .and_then(|t| t.block())
        .map(|b| lower_kt_block(ctx, b.syntax()))
        .unwrap_or_else(|| ctx.absent_expr(node));

    let catches: Vec<CatchClause<'db>> = match kt_try.as_ref() {
        Some(t) => t
            .catch_clauses()
            .map(|cc| lower_kt_catch_clause(ctx, cc.syntax()))
            .collect(),
        None => Vec::new(),
    };

    let finally = kt_try
        .as_ref()
        .and_then(|t| t.finally_clause())
        .and_then(|f| f.block())
        .map(|b| lower_kt_block(ctx, b.syntax()));

    ctx.alloc_expr_with_ptr(
        Expr::Try {
            body,
            catches: catches.into_boxed_slice(),
            finally,
            resource: None,
        },
        node,
    )
}

fn lower_kt_catch_clause<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> CatchClause<'db> {
    ctx.push_scope(crate::scopes::ScopeKind::Catch);
    // The parameter is in a list of its own, `(e: Exception)`.
    let param = child_node(node, SyntaxKind::KT_PARAM_LIST)
        .and_then(|list| child_node(&list, SyntaxKind::KT_PARAM));
    let name = param
        .as_ref()
        .and_then(node_ident_text)
        .unwrap_or_else(|| SmolStr::new_inline("_"));
    let exception_types: Box<[TypeRef]> = param
        .iter()
        .flat_map(|param| param.children())
        .filter(|c| is_kt_type(c.kind()))
        .map(|t| kt_type_ref(&t))
        .collect::<Vec<_>>()
        .into_boxed_slice();

    let binding = ctx.alloc_binding(
        Binding {
            name,
            is_mutable: false,
            annotations: Box::new([]),
        },
        Some(ptr_of(param.as_ref().unwrap_or(node))),
        param.as_ref().and_then(node_ident_range),
    );
    let body = KtCatchClause::cast(node.clone())
        .and_then(|c| c.block())
        .map(|b| lower_kt_block(ctx, b.syntax()))
        .unwrap_or_else(|| {
            // Incomplete catch with no body block; recover as an empty block rather
            // than Missing so the CST ERROR (if present) does not float to @None.
            ctx.alloc_expr_with_ptr(
                Expr::Block {
                    stmts: Box::new([]),
                    tail: None,
                    label: None,
                },
                node,
            )
        });
    ctx.pop_scope();

    CatchClause {
        binding,
        exception_types,
        body,
    }
}

pub(super) fn lower_kt_jump_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // return, break, continue, throw
    let kw = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t)
            if matches!(
                t.kind(),
                SyntaxKind::KT_RETURN_KW
                    | SyntaxKind::KT_BREAK_KW
                    | SyntaxKind::KT_CONTINUE_KW
                    | SyntaxKind::KT_THROW_KW
            ) =>
        {
            Some(t.kind())
        }
        _ => None,
    });

    // Optional label after @ for return@label, break@label, continue@label.
    let label_name = child_node(node, SyntaxKind::KT_LABEL).and_then(|l| node_ident_text(&l));
    let label = label_name.as_deref().and_then(|n| ctx.resolve_label(n));

    // A label with no `label@` in scope names a function: `return@f` in `f`
    // is a plain `return`, and `return@forEach` leaves the lambda given to
    // `forEach`, which inference finds by the name kept here. No label is
    // allocated for a name that nothing in the source declares.
    let unresolved_label_name = label_name.filter(|name| {
        label.is_none()
            && !matches!(
                return_target(node, name),
                ReturnTarget::Function(function)
                    if function.kind() != SyntaxKind::KT_LAMBDA_EXPR
            )
    });

    match kw {
        Some(SyntaxKind::KT_RETURN_KW) => {
            // Skip KT_LABEL — it carries the `@label` target, not the return value.
            let value = node
                .children()
                .find(|c| c.kind() != SyntaxKind::KT_LABEL)
                .map(|c| lower_expr(ctx, &c));
            let id = ctx.alloc_expr_with_ptr(
                Expr::Return {
                    value,
                    target: label,
                },
                node,
            );
            if let Some(name) = unresolved_label_name {
                ctx.source_map.unresolved_jump_labels.insert(id, name);
            }
            id
        }
        Some(SyntaxKind::KT_BREAK_KW) => {
            // break-outside-loop is caught by the syntax analysis (K19001); not duplicated here.
            let id = ctx.alloc_expr_with_ptr(Expr::Break { label, value: None }, node);
            if let Some(name) = unresolved_label_name {
                ctx.source_map.unresolved_jump_labels.insert(id, name);
            }
            id
        }
        Some(SyntaxKind::KT_CONTINUE_KW) => {
            // continue-outside-loop is caught by the syntax analysis (K19002); not duplicated here.
            let id = ctx.alloc_expr_with_ptr(Expr::Continue { label }, node);
            if let Some(name) = unresolved_label_name {
                ctx.source_map.unresolved_jump_labels.insert(id, name);
            }
            id
        }
        Some(SyntaxKind::KT_THROW_KW) => {
            let expr = node
                .children()
                .next()
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.absent_expr(node));
            ctx.alloc_expr_with_ptr(Expr::Throw(expr), node)
        }
        _ => ctx.alloc_expr_with_ptr(Expr::Missing, node),
    }
}

pub(super) fn lower_kt_labeled_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // label@ expr — the label name is a KT_NAME child (older shapes used KT_LABEL).
    let label_name = child_node(node, SyntaxKind::KT_NAME)
        .or_else(|| child_node(node, SyntaxKind::KT_LABEL))
        .and_then(|l| node_ident_text(&l))
        .or_else(|| node_ident_text(node))
        .unwrap_or_else(|| SmolStr::new_inline("__label__"));
    let label_id = ctx.alloc_label(label_name.clone());
    ctx.named_labels.push((label_name, label_id));

    let inner_node = node
        .children()
        .find(|c| !matches!(c.kind(), SyntaxKind::KT_LABEL | SyntaxKind::KT_NAME));
    // The label belongs to the loop, the target of `break@label` and
    // `continue@label`, or to the function literal, the target of
    // `return@label`, so it goes to that expression's lowering, which takes
    // it. Offered only when that is what is labeled, as `lower_labeled_stmt`
    // does for Java.
    let takes_label = inner_node.as_ref().is_some_and(|labeled| {
        let annotated = std::iter::successors(Some(labeled.clone()), |n| {
            (n.kind() == SyntaxKind::KT_ANNOTATED_EXPR)
                .then(|| n.children().last())
                .flatten()
        });
        annotated.last().is_some_and(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_FOR_STMT
                    | SyntaxKind::KT_WHILE_STMT
                    | SyntaxKind::KT_DO_WHILE_STMT
                    | SyntaxKind::KT_LAMBDA_EXPR
                    | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
                    | SyntaxKind::KT_FUN_DECL
            )
        })
    });
    let prev_pending = std::mem::replace(&mut ctx.pending_label, takes_label.then_some(label_id));
    let inner = inner_node
        .map(|c| {
            // Label on a property declaration (e.g. `L@ val fn = {}`) is syntactically
            // accepted but semantically invalid. Extract the initializer as the expression.
            if c.kind() == SyntaxKind::KT_PROPERTY_DECL {
                lower_kt_property_initializer_expr(ctx, &c).unwrap_or_else(|| ctx.absent_expr(node))
            } else {
                lower_stmt_or_expr(ctx, &c)
            }
        })
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.pending_label = prev_pending;
    ctx.named_labels.pop();
    inner
}

/// Extract and lower the initializer from a property declaration as an expression.
/// Returns `None` when the property has no initializer.
fn lower_kt_property_initializer_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> Option<ExprId<'db>> {
    node.children()
        .find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_MODIFIER_LIST
                    | SyntaxKind::KT_NAME
                    | SyntaxKind::KT_GETTER
                    | SyntaxKind::KT_SETTER
                    | SyntaxKind::KT_PROPERTY_DELEGATE
                    | SyntaxKind::KT_ANNOTATION
                    | SyntaxKind::KT_DESTRUCTURING_DECL
                    | SyntaxKind::KT_TYPE_PARAM_LIST
            ) && !is_kt_type(c.kind())
        })
        .map(|c| lower_expr(ctx, &c))
}

fn lower_stmt_or_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    if node.kind() == SyntaxKind::KT_BLOCK {
        lower_kt_block(ctx, node)
    } else {
        lower_stmt_or_expr(ctx, node)
    }
}
