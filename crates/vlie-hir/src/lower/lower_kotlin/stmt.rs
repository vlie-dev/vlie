// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement lowering for Kotlin.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::AstNode;
use vlie_parser::SyntaxNode;
use vlie_parser::ast::kotlin::{
    HasBlock, HasParam, KtCatchClause, KtDestructuringDecl, KtForStmt, KtTryExpr, KtWhenEntry,
    KtWhenExpr,
};

use super::super::{LoweringCtx, child_node, node_ident_range, node_ident_text, ptr_of};
use super::expr::lower_expr;
use super::kind::{is_kt_assign_op, is_kt_type, kt_compound_assign_op, kt_type_ref};
use super::{
    lower_kt_block, lower_kt_block_contents_then, lower_kt_destructuring_component,
    lower_kt_property_decl, lower_kt_property_decl_destructuring, lower_param, lower_stmt_or_expr,
};
use crate::{
    Binding, CatchClause, Expr, ExprId, Literal, LiteralKind, MatchArm, Pat, PatId, Path, Stmt,
    StmtId, UnaryOp,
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
/// `Body::loop_condition_tests`: the statement a `while`, a `do`-`while` and
/// a `for` leave their [`Expr::Loop`] through.
fn break_unless<'db>(ctx: &mut LoweringCtx<'db>, cond: ExprId<'db>) -> StmtId<'db> {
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
    ctx.alloc_stmt(Stmt::Expr(if_break), None)
}

pub(super) fn lower_kt_for_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // for (x in collection) { body }
    // Desugar to: { let $iter = collection.iterator(); loop { if
    // (!$iter.hasNext()) break; let x = $iter.next(); body } }, the
    // `if (!cond) break` shape `lower_kt_while_stmt` uses, so the CFG has the
    // edge that leaves the loop when the iterator is exhausted and the code
    // after the loop is reachable. Both steps read the `$iter` binding, so
    // `collection` is evaluated once, before the loop.
    // Claim an enclosing `label@` for this loop before its body is lowered.
    let loop_label = ctx.pending_loop_label.take();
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
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    ctx.loop_depth += 1;
    ctx.push_scope(crate::scopes::ScopeKind::For);
    let body_node = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_BLOCK)
        .or_else(|| {
            // Single-statement body without braces: second non-KT_PARAM child (first is iterable).
            node.children()
                .filter(|c| c.kind() != SyntaxKind::KT_PARAM)
                .nth(1)
        });
    let body = if let Some(b) = body_node {
        match b.kind() {
            SyntaxKind::KT_BLOCK => lower_kt_block(ctx, &b),
            _ => lower_stmt_or_expr(ctx, &b),
        }
    } else {
        // No body node — `for (x in xs);` case (see `empty_block` for rationale).
        empty_block(ctx)
    };
    ctx.loop_depth -= 1;
    // For scope stays open: the loop variable binding (allocated below, from
    // `param_node`/`destr_node`) must land in it, not the enclosing scope.

    // iterator() call — shared across all paths.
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
    // The iterator is bound once, before the loop, to a binding no name
    // lookup finds, so a source `` `$iter` `` still names its own local; each
    // step reads the binding and reports at the iterable, the source text it
    // stands for.
    let iter_binding = ctx.alloc_synthetic_binding(Binding {
        name: SmolStr::new_inline("$iter"),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let iter_pat = ctx.alloc_pat(
        Pat::Bind {
            binding: iter_binding,
            subpat: None,
        },
        None,
    );
    let let_iter = ctx.alloc_stmt(
        Stmt::Let {
            pat: iter_pat,
            type_ref: None,
            initializer: Some(iter_call),
            delegate: None,
            is_mutable: false,
        },
        None,
    );
    let iter_ref = ctx.alloc_expr(Expr::LocalRef(iter_binding), None);
    let step_call = |ctx: &mut LoweringCtx<'db>, name: &'static str| {
        let call = Expr::Call {
            receiver: Some(iter_ref),
            method_name: SmolStr::new_inline(name),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        };
        match iterable_node.as_ref() {
            Some(site) => ctx.alloc_expr_reported_at(call, site),
            None => ctx.alloc_expr(call, None),
        }
    };
    // $iter.next() — shared receiver for all component accesses when destructuring.
    let next_call = step_call(ctx, "next");
    let has_next_call = step_call(ctx, "hasNext");
    let exit_test = break_unless(ctx, has_next_call);

    let loop_inner_stmts = if let Some(destr) = destr_node {
        // Destructuring for-parameter: for ([a, b] in xs) or for ((val a = x, val b = y) in xs).
        let mut comp_stmts: Vec<StmtId<'db>> = vec![exit_test];
        for (i, comp) in destr.destructuring_components().enumerate() {
            lower_kt_destructuring_component(
                ctx,
                comp.syntax(),
                Some(next_call),
                i,
                false,
                &mut comp_stmts,
            );
        }
        let body_stmt = ctx.alloc_stmt(Stmt::Expr(body), None);
        comp_stmts.push(body_stmt);
        comp_stmts
    } else {
        // Simple for-parameter: for (x in xs).
        let param = param_node
            .map(|p| lower_param(ctx, p.syntax()))
            .unwrap_or_else(|| ctx.alloc_pat_with_ptr(Pat::Missing, node));
        let let_x = ctx.alloc_stmt(
            Stmt::Let {
                pat: param,
                type_ref: None,
                initializer: Some(next_call),
                delegate: None,
                is_mutable: false,
            },
            None,
        );
        let body_stmt = ctx.alloc_stmt(Stmt::Expr(body), None);
        vec![exit_test, let_x, body_stmt]
    };

    let loop_body = ctx.alloc_expr(
        Expr::Block {
            stmts: loop_inner_stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        None,
    );
    let loop_expr = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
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
    let loop_label = ctx.pending_loop_label.take();
    let mut children = node.children();
    let cond = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    ctx.loop_depth += 1;
    // `while (cond);` has no body node — parse_control_body skips `;` without producing one.
    let body_inner = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| empty_block(ctx));
    ctx.loop_depth -= 1;

    let if_stmt = break_unless(ctx, cond);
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
    let loop_label = ctx.pending_loop_label.take();
    // `do while (cond);` has no body node — parse_control_body skips `;`
    // without producing one, so the only child present is the condition.
    let mut children: Vec<SyntaxNode> = node.children().collect();
    let cond_node = children.pop();
    // The condition is lowered once the body is, outside the loop's own depth.
    let lower_cond = |ctx: &mut LoweringCtx<'db>| {
        ctx.loop_depth -= 1;
        cond_node
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node))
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

    let body_stmt = ctx.alloc_stmt(Stmt::Expr(body_inner), None);
    let if_stmt = break_unless(ctx, cond);
    let loop_block = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([body_stmt, if_stmt]),
            tail: None,
            label: None,
        },
        None,
    );
    // See `Body::do_while_loops`: this loop's `body` puts the condition test
    // *after* the body (unlike `while`'s), so the CFG builder needs to know
    // to give `continue` a target distinct from the loop header.
    let loop_expr = ctx.alloc_expr_with_ptr(
        Expr::Loop {
            body: loop_block,
            label: loop_label,
        },
        node,
    );
    ctx.do_while_loops.push(loop_expr);
    loop_expr
}

pub(super) fn lower_kt_assignment_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let mut children = node.children();
    let target = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let op_token = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if is_kt_assign_op(t.kind()) => Some(t.kind()),
        _ => None,
    });
    let value = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    if let Some(op_kind) = op_token {
        // op_kind was gated by is_kt_assign_op, so kt_compound_assign_op is always Some.
        let op = kt_compound_assign_op(op_kind).expect("invariant: op_kind passes is_kt_assign_op");
        ctx.alloc_expr_with_ptr(Expr::CompoundAssign { target, value, op }, node)
    } else {
        ctx.alloc_expr_with_ptr(Expr::Assign { target, value }, node)
    }
}

pub(super) fn lower_kt_if_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let condition = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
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

    let let_stmts: Vec<StmtId<'db>> = match subject.as_ref() {
        Some(s) if s.kind() == SyntaxKind::KT_PROPERTY_DECL => {
            let mut stmts = Vec::new();
            if is_destructuring {
                lower_kt_property_decl_destructuring(ctx, s, &mut stmts);
            } else {
                lower_kt_property_decl(ctx, s, &mut stmts);
            }
            stmts
        }
        _ => Vec::new(),
    };

    let scrutinee = if is_destructuring {
        ctx.alloc_expr(
            Expr::Literal(Literal {
                kind: LiteralKind::Bool(true),
            }),
            None,
        )
    } else if let Some(s) = subject.as_ref().filter(|_| !let_stmts.is_empty()) {
        let name = node_ident_text(s).unwrap_or_else(|| SmolStr::new_inline("_"));
        ctx.alloc_expr(
            Expr::Path(Path {
                segments: Box::new([name]),
            }),
            None,
        )
    } else if let Some(s) = &subject {
        lower_expr(ctx, s)
    } else {
        ctx.alloc_expr(
            Expr::Literal(Literal {
                kind: LiteralKind::Bool(true),
            }),
            None,
        )
    };

    let arms: Vec<MatchArm<'db>> = match kt_when.as_ref() {
        Some(w) => w
            .when_entries()
            .filter_map(|e| lower_kt_when_entry(ctx, e.syntax()))
            .collect(),
        None => Vec::new(),
    };

    let match_expr = ctx.alloc_expr_with_ptr(
        Expr::Match {
            scrutinee,
            arms: arms.into_boxed_slice(),
            // Kotlin `when` expression/statement position is refined when the
            // Kotlin reachability theme lands; the Java-only switch-expression
            // flow diagnostics gate on `is_java_file`, so `false` is sound here.
            is_expression: false,
        },
        node,
    );

    let result = if let_stmts.is_empty() {
        match_expr
    } else {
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

fn lower_kt_when_entry<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> Option<MatchArm<'db>> {
    let entry = KtWhenEntry::cast(node.clone());
    let conditions: Vec<_> = entry
        .iter()
        .flat_map(KtWhenEntry::when_conditions)
        .map(|condition| lower_kt_when_condition(ctx, condition.syntax()))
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
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    Some(MatchArm {
        pat,
        guard,
        body,
        falls_through: false,
    })
}

fn lower_kt_when_condition<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> PatId<'db> {
    // is Type, !is Type, in range, !in range, or expression.
    // Skip trivia (whitespace/newlines) to find the first meaningful token — without
    // this, leading whitespace inside the KT_WHEN_CONDITION node would be matched
    // instead of KT_IS_KW or KT_IN_KW, causing is/in checks to fall through to the
    // default expression path and producing Expr::Missing.
    let first_tok = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if !t.kind().is_trivia() => Some(t),
        _ => None,
    });
    match first_tok.map(|t| t.kind()) {
        Some(SyntaxKind::KT_IS_KW) => {
            let type_ref = node
                .children()
                .find(|c| is_kt_type(c.kind()))
                .map(|t| kt_type_ref(&t))
                .unwrap_or(TypeRef::Error);
            ctx.alloc_pat(
                Pat::TypeTest {
                    type_ref,
                    binding: None,
                },
                None,
            )
        }
        Some(SyntaxKind::BANG) => {
            // `!is Type` or `!in range` — both negate the check.
            // For HIR we represent `!is T` as a negated type test via Pat::TypeTest
            // (negation is handled by the enclosing match arm guard or type inference),
            // and `!in range` as Pat::Literal of a BinaryOp::NotIn expression.
            let second_tok = node
                .children_with_tokens()
                .filter_map(|it| match it {
                    rowan::NodeOrToken::Token(t) if !t.kind().is_trivia() => Some(t.kind()),
                    _ => None,
                })
                .nth(1);
            match second_tok {
                Some(SyntaxKind::KT_IS_KW) => {
                    let type_ref = node
                        .children()
                        .find(|c| is_kt_type(c.kind()))
                        .map(|t| kt_type_ref(&t))
                        .unwrap_or(TypeRef::Error);
                    ctx.alloc_pat(
                        Pat::TypeTest {
                            type_ref,
                            binding: None,
                        },
                        None,
                    )
                }
                Some(SyntaxKind::KT_IN_KW) => {
                    let range_expr = node
                        .children()
                        .next()
                        .map(|c| lower_expr(ctx, &c))
                        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
                    ctx.alloc_pat(Pat::Literal(range_expr), None)
                }
                _ => {
                    let expr = node
                        .children()
                        .next()
                        .map(|c| lower_expr(ctx, &c))
                        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
                    ctx.alloc_pat(Pat::Literal(expr), None)
                }
            }
        }
        Some(SyntaxKind::KT_IN_KW) => {
            // `in range` — lower range as expression, wrap as Literal pat.
            let range_expr = node
                .children()
                .next()
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
            ctx.alloc_pat(Pat::Literal(range_expr), None)
        }
        _ => {
            // Default: expression condition (e.g. boolean expression, value equality).
            let expr = node
                .children()
                .next()
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
            ctx.alloc_pat(Pat::Literal(expr), None)
        }
    }
}

pub(super) fn lower_kt_try_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let kt_try = KtTryExpr::cast(node.clone());
    let body = kt_try
        .as_ref()
        .and_then(|t| t.block())
        .map(|b| lower_kt_block(ctx, b.syntax()))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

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
        },
        node,
    )
}

fn lower_kt_catch_clause<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> CatchClause<'db> {
    ctx.push_scope(crate::scopes::ScopeKind::Catch);
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    let exception_types: Box<[TypeRef]> = node
        .children()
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
        Some(ptr_of(node)),
        node_ident_range(node),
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
    let _ptr = ptr_of(node);

    // For unresolved label names (`return@forEach` where `forEach` is an inline function name
    // rather than an explicit `label@ { }` marker): lower with label=None and record the
    // intended name in BodySourceMap.unresolved_jump_labels so type inference can resolve it
    // against the inline call site. No synthetic label ID is allocated — that would pollute
    // the labels arena with names that have no corresponding declaration in the CST.
    let unresolved_label_name = if label_name.is_some() && label.is_none() {
        label_name.as_deref().map(SmolStr::new)
    } else {
        None
    };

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
                .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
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
    // `label@ for (…) …` labels the loop, the target of `break@label` and
    // `continue@label`, so the label goes to the loop's lowering, which takes
    // it. Offered only when the labeled expression is the loop itself, as
    // `lower_labeled_stmt` does for Java.
    let labels_a_loop = inner_node.as_ref().is_some_and(|n| {
        matches!(
            n.kind(),
            SyntaxKind::KT_FOR_STMT | SyntaxKind::KT_WHILE_STMT | SyntaxKind::KT_DO_WHILE_STMT
        )
    });
    let prev_pending = if labels_a_loop {
        ctx.pending_loop_label.replace(label_id)
    } else {
        ctx.pending_loop_label.take()
    };
    let inner = inner_node
        .map(|c| {
            // Label on a property declaration (e.g. `L@ val fn = {}`) is syntactically
            // accepted but semantically invalid. Extract the initializer as the expression.
            if c.kind() == SyntaxKind::KT_PROPERTY_DECL {
                lower_kt_property_initializer_expr(ctx, &c)
                    .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node))
            } else {
                if matches!(
                    c.kind(),
                    SyntaxKind::KT_FOR_STMT
                        | SyntaxKind::KT_WHILE_STMT
                        | SyntaxKind::KT_DO_WHILE_STMT
                ) {
                    ctx.pending_loop_label = Some(label_id);
                }
                lower_stmt_or_expr(ctx, &c)
            }
        })
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.pending_loop_label = prev_pending;

    ctx.named_labels.pop();
    let mut target_expr = inner;
    while let Expr::Annotated { expr, .. } = &ctx.exprs[target_expr] {
        target_expr = *expr;
    }
    ctx.source_map.labeled_exprs.insert(target_expr, label_id);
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
