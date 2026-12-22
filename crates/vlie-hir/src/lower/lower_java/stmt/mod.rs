// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

use super::LoweringCtx;
use super::introduced_when;
use super::lower_block;
use super::lower_expr;
use super::lower_local_var_decl;
use super::lower_stmt_or_expr;
use super::ptr_of;
use crate::lower::ctx::Introduced;
use crate::scopes::{IntroductionRule, PatternIntroduction, ScopeKind};
use crate::{Binding, BindingId, Expr, ExprId, Pat, Stmt, StmtId, UnaryOp};

mod exception;
pub(crate) use exception::*;

pub(super) fn lower_if_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Positional child walk (not typed accessors): on missing-body recovery the
    // branch slot is an ERROR node, which the type-filtering then_branch()/
    // else_branch() accessors skip — dropping the recovery source pointer.
    let mut children = node.children();
    let condition = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    // JLS 6.3.2.2: the then branch sees what the condition introduces when
    // true, and the else branch what it introduces when false.
    let when_true = introduced_when(ctx, condition, true);
    let when_false = introduced_when(ctx, condition, false);
    let pushed = ctx.push_pattern_scope(&when_true);
    let then_branch = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.pop_pattern_scope(pushed);
    let else_branch = children.next().map(|c| {
        let pushed = ctx.push_pattern_scope(&when_false);
        let branch = lower_stmt_or_block(ctx, &c);
        ctx.pop_pattern_scope(pushed);
        branch
    });

    let id = ctx.alloc_expr_with_ptr(
        Expr::If {
            condition,
            then_branch,
            else_branch,
        },
        node,
    );
    // After the statement, the when-false bindings when the then branch
    // can't complete normally and the else branch, if any, can, and the
    // when-true bindings when the else branch can't and the then branch can.
    let mut introduced = vec![(
        when_false,
        IntroductionRule::If {
            abrupt: then_branch,
            normal: else_branch,
        },
    )];
    if let Some(else_branch) = else_branch {
        introduced.push((
            when_true,
            IntroductionRule::If {
                abrupt: else_branch,
                normal: Some(then_branch),
            },
        ));
    }
    record_introductions(ctx, id, introduced);
    id
}

/// Records what the statement `id` introduces into the rest of its block
/// under each rule, leaving out a rule with nothing to introduce.
fn record_introductions<'db>(
    ctx: &mut LoweringCtx<'db>,
    id: ExprId<'db>,
    introduced: Vec<(SmallVec<[BindingId<'db>; 4]>, IntroductionRule<'db>)>,
) {
    let introduced: Vec<Introduced<'db>> = introduced
        .into_iter()
        .filter(|(bindings, _)| !bindings.is_empty())
        .map(|(bindings, rule)| Introduced {
            bindings,
            introduction: PatternIntroduction {
                rule,
                labeled: SmallVec::new(),
            },
        })
        .collect();
    if !introduced.is_empty() {
        ctx.statement_introductions.insert(id, introduced);
    }
}

/// A loop introduces what its condition introduces when false, when no
/// reachable `break` targets it (JLS 6.3.2.3 to 6.3.2.5).
fn record_loop_introductions<'db>(
    ctx: &mut LoweringCtx<'db>,
    id: ExprId<'db>,
    loop_expr: ExprId<'db>,
    condition: Option<ExprId<'db>>,
) {
    if let Some(condition) = condition {
        let when_false = introduced_when(ctx, condition, false);
        record_introductions(
            ctx,
            id,
            vec![(when_false, IntroductionRule::Loop(loop_expr))],
        );
    }
}

pub(super) fn lower_stmt_or_block<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    if node.kind() == SyntaxKind::BLOCK {
        lower_block(ctx, node)
    } else {
        lower_stmt_or_expr(ctx, node)
    }
}

pub(super) fn lower_for_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Claim an enclosing `label:` for this loop (JLS §14.15/§14.16).
    let loop_label = ctx.pending_loop_label.take();
    // Classic for: for (init; cond; update) body
    // Desugar to:
    //   { init; loop { if !cond break; body; update; } }
    //
    // Walk children_with_tokens using SEMICOLON tokens as section delimiters.
    // Structure: for ( [init_nodes...] ; [cond_node?] ; [update_nodes...] ) [body]
    let all: Vec<_> = node.children_with_tokens().collect();

    // Find the last child node (the body).
    let last_node_index = all
        .iter()
        .rposition(|item| matches!(item, rowan::NodeOrToken::Node(_)));

    let mut init_nodes: Vec<SyntaxNode> = Vec::new();
    let mut cond_node: Option<SyntaxNode> = None;
    let mut update_nodes: Vec<SyntaxNode> = Vec::new();
    let mut body_node: Option<SyntaxNode> = None;
    let mut semicolons_seen: u8 = 0;

    for (i, item) in all.iter().enumerate() {
        match item {
            rowan::NodeOrToken::Token(t) => {
                if t.kind() == SyntaxKind::SEMICOLON {
                    semicolons_seen = semicolons_seen.saturating_add(1);
                }
            }
            rowan::NodeOrToken::Node(n) => {
                if Some(i) == last_node_index {
                    body_node = Some(n.clone());
                } else {
                    match semicolons_seen {
                        0 => init_nodes.push(n.clone()),
                        1 => {
                            if cond_node.is_none() {
                                cond_node = Some(n.clone());
                            }
                        }
                        2 => update_nodes.push(n.clone()),
                        _ => {}
                    }
                }
            }
        }
    }

    // If no proper body was found (malformed input), emit missing.
    let Some(body_node) = body_node else {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    };

    // The init variable (e.g. `int i = 0`) is scoped to the entire for statement.
    // Push a For scope before lowering init so the binding lands in the right scope.
    ctx.push_scope(ScopeKind::For);

    // --- Lower init section ---
    let mut init_stmts: Vec<StmtId<'db>> = Vec::new();
    for init in &init_nodes {
        if init.kind() == SyntaxKind::LOCAL_VAR_DECL {
            lower_local_var_decl(ctx, init, &mut init_stmts);
        } else {
            let expr = lower_expr(ctx, init);
            ctx.statement_exprs.push(expr);
            init_stmts.push(ctx.alloc_stmt(Stmt::Expr(expr), Some(ptr_of(init))));
        }
    }

    // --- Lower condition ---
    let condition = cond_node.as_ref().map(|c| lower_expr(ctx, c));
    // JLS 6.3.2.5: the update and the body see what the condition
    // introduces when true.
    let when_true = condition
        .map(|c| introduced_when(ctx, c, true))
        .unwrap_or_default();
    let pushed = ctx.push_pattern_scope(&when_true);

    // --- Lower update ---
    let update_stmts: Vec<StmtId<'db>> = update_nodes
        .iter()
        .map(|u| {
            // Record the update's *whole* expression subtree as `ForUpdate`,
            // exempting it from the J20001 unreachable-statement check (see
            // `Body::for_update_exprs` — JLS §14.21: `ForUpdate` is a
            // `StatementExpressionList`, not a `Statement`). Every id the
            // subtree allocates is contiguous from here, so the range covers
            // it exactly; recording only the root left an operand of
            // `i = i + 1` to be reported instead of the update itself.
            let first = ctx.exprs.len() as u32;
            let expr = lower_expr(ctx, u);
            ctx.for_update_exprs.extend(
                (first..ctx.exprs.len() as u32)
                    .map(|raw| ExprId::from_raw(la_arena::RawIdx::from(raw))),
            );
            ctx.statement_exprs.push(expr);
            ctx.alloc_stmt(Stmt::Expr(expr), Some(ptr_of(u)))
        })
        .collect();

    // --- Lower body ---
    ctx.loop_depth += 1;
    let body_inner = lower_stmt_or_block(ctx, &body_node);
    ctx.loop_depth -= 1;
    ctx.pop_pattern_scope(pushed);

    // --- Build loop body: [if !cond break; body_inner; update...]
    let mut loop_stmts: Vec<StmtId<'db>> = Vec::new();
    if let Some(cond) = condition {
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
        loop_stmts.push(ctx.alloc_stmt(Stmt::Expr(if_break), None));
    }
    loop_stmts.push(ctx.alloc_stmt(Stmt::Expr(body_inner), None));
    loop_stmts.extend(update_stmts);

    let loop_body = ctx.alloc_expr(
        Expr::Block {
            stmts: loop_stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        None,
    );

    let loop_expr = ctx.alloc_expr_with_ptr(
        Expr::Loop {
            body: loop_body,
            label: loop_label,
        },
        node,
    );

    // Wrap init + loop in a synthetic block
    init_stmts.push(ctx.alloc_stmt(Stmt::Expr(loop_expr), None));
    let result = ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: init_stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        node,
    );
    ctx.pop_scope(); // For scope
    record_loop_introductions(ctx, result, loop_expr, condition);
    result
}

pub(super) fn lower_for_each_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Claim an enclosing `label:` for this loop (JLS §14.15/§14.16).
    let loop_label = ctx.pending_loop_label.take();
    // for ([final] [@ Anno] T x : iterable) body
    // CST structure (no PARAM node — the variable is a NAME node):
    //   FOR_EACH_STMT
    //     [MODIFIER_LIST]      ← optional: `final` or annotations
    //     <type node>          ← the declared type (PRIM_TYPE, CLASS_TYPE, etc.)
    //     NAME "x"             ← variable name (NAME node wrapping the IDENT)
    //     COLON ":"            ← separator token
    //     <iterable expr>      ← expression to iterate over
    //     <body>               ← BLOCK or single statement
    //
    // We use the COLON as a split point: nodes before it are header nodes
    // (modifier list + type), nodes after it are iterable + body.

    // Variable name: the NAME node before the COLON. Robust across modifier
    // lists and annotations.
    let name_node = node.children().find(|c| c.kind() == SyntaxKind::NAME);
    let var_name: SmolStr = name_node
        .as_ref()
        .and_then(|name_node| {
            name_node
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))
        })
        .unwrap_or_else(|| SmolStr::new_inline("_"));

    // Iterable and body: use COLON as the split point so that leading
    // MODIFIER_LIST / annotation nodes don't shift the positional indices.
    let mut after_colon = false;
    let mut nodes_after_colon: Vec<SyntaxNode> = Vec::new();
    for item in node.children_with_tokens() {
        match item {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => {
                after_colon = true;
            }
            rowan::NodeOrToken::Node(n) if after_colon => {
                nodes_after_colon.push(n);
            }
            _ => {}
        }
    }
    let mut post_colon = nodes_after_colon.into_iter();
    let iterable_node = post_colon.next();
    let iterable_expr = iterable_node.as_ref().map(|e| lower_expr(ctx, e));
    let body_node = post_colon.next();

    // The loop variable is scoped to the entire for-each statement, including
    // the iterable evaluation point conceptually, but Java only allows it to be
    // referenced from the body — push the For scope before allocating its binding.
    ctx.push_scope(ScopeKind::For);

    // Loop variable binding (no CstPtr — the name comes from a raw token).
    // Only a `final` loop variable is unassignable (JLS 14.14.2).
    let is_final = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|ml| ml.children_with_tokens())
        .any(|e| e.kind() == SyntaxKind::FINAL_KW);
    let binding = ctx.alloc_binding(
        Binding {
            name: var_name,
            is_mutable: !is_final,
            annotations: Box::new([]),
        },
        None,
        name_node.as_ref().map(|n| n.text_range()),
    );
    let binding_pat = ctx.alloc_pat(
        Pat::Bind {
            binding,
            subpat: None,
        },
        None,
    );

    ctx.loop_depth += 1;
    let body_expr = body_node
        .map(|b| lower_stmt_or_block(ctx, &b))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.loop_depth -= 1;
    ctx.pop_scope();

    // Synthetic iterator call expression, bound once before the loop starts
    // (not re-evaluated per iteration, and not aliased with the loop
    // variable — see the `$iter` binding below).
    let iter_call = if let Some(iter) = iterable_expr {
        ctx.alloc_expr(
            Expr::Call {
                receiver: Some(iter),
                method_name: SmolStr::new_inline("iterator"),
                args: Box::new([]),
                arg_names: Box::new([]),
                type_args: Box::new([]),
                outer: None,
            },
            None,
        )
    } else {
        ctx.alloc_expr_with_ptr(Expr::Missing, node)
    };

    let iter_binding = ctx.alloc_synthetic_binding(Binding {
        name: SmolStr::new_inline("$iter"),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let iter_ref = ctx.alloc_expr(Expr::LocalRef(iter_binding), None);

    // Desugar to: { let $iter = iterable.iterator(); loop { if !$iter.hasNext()
    // break; let x = $iter.next(); body; } } — the same "if !cond break" shape
    // `lower_while_stmt`/`lower_for_stmt` use, so the CFG sees a real
    // conditional exit instead of an unconditional infinite loop (which made
    // every statement after a for-each loop misreport as unreachable, J20001,
    // regardless of the loop body).
    let has_next_call = ctx.alloc_expr(
        Expr::Call {
            receiver: Some(iter_ref),
            method_name: SmolStr::new_inline("hasNext"),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        },
        None,
    );
    let break_expr = ctx.alloc_expr(
        Expr::Break {
            label: None,
            value: None,
        },
        None,
    );
    let not_has_next = ctx.alloc_expr(
        Expr::UnaryOp {
            expr: has_next_call,
            op: UnaryOp::Not,
        },
        None,
    );
    let if_break = ctx.alloc_expr(
        Expr::If {
            condition: not_has_next,
            then_branch: break_expr,
            else_branch: None,
        },
        None,
    );
    ctx.loop_condition_tests.push(if_break);
    let if_break_stmt = ctx.alloc_stmt(Stmt::Expr(if_break), None);

    // An element that doesn't convert to the declared type is reported at
    // the iterable, as javac does.
    let next = Expr::Call {
        receiver: Some(iter_ref),
        method_name: SmolStr::new_inline("next"),
        args: Box::new([]),
        arg_names: Box::new([]),
        type_args: Box::new([]),
        outer: None,
    };
    let next_call = match iterable_node.as_ref() {
        Some(node) => ctx.alloc_expr_reported_at(next, node),
        None => ctx.alloc_expr(next, None),
    };
    // The variable has its declared type, `int` over an `Iterable<Integer>`
    // included (JLS 14.14.2); only `var`, from the release that restricts
    // it, takes the element type, which inference decides.
    // Brackets after the name, annotated or not, add dimensions to it
    // (JLS 14.14.2, 10.2): `for (String a @A [] : rows)` declares a
    // `String[]`.
    let name_end = name_node.as_ref().map(|n| n.text_range().end());
    let extra_dims = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.kind() != SyntaxKind::COLON)
        .filter(|t| {
            t.kind() == SyntaxKind::L_BRACKET
                && name_end.is_some_and(|end| t.text_range().start() >= end)
        })
        .count();
    let declared_type = node
        .children()
        .find(|c| super::kind::is_java_type(c.kind()))
        .map(|t| vlie_def::java_type_ref(&t))
        .map(|t| {
            (0..extra_dims).fold(t, |element, _| vlie_def::TypeRef::Array {
                element: Box::new(element),
            })
        });
    let let_stmt = ctx.alloc_stmt(
        Stmt::Let {
            pat: binding_pat,
            type_ref: declared_type,
            initializer: Some(next_call),
            delegate: None,
            is_mutable: false,
        },
        None,
    );
    let body_stmt = ctx.alloc_stmt(Stmt::Expr(body_expr), None);
    let inner_block = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([if_break_stmt, let_stmt, body_stmt]),
            tail: None,
            label: None,
        },
        None,
    );

    let loop_expr = ctx.alloc_expr(
        Expr::Loop {
            body: inner_block,
            label: loop_label,
        },
        None,
    );

    let iter_binding_pat = ctx.alloc_pat(
        Pat::Bind {
            binding: iter_binding,
            subpat: None,
        },
        None,
    );
    let iter_let_stmt = ctx.alloc_stmt(
        Stmt::Let {
            pat: iter_binding_pat,
            type_ref: None,
            initializer: Some(iter_call),
            delegate: None,
            is_mutable: false,
        },
        None,
    );
    let loop_stmt = ctx.alloc_stmt(Stmt::Expr(loop_expr), None);

    ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: Box::new([iter_let_stmt, loop_stmt]),
            tail: None,
            label: None,
        },
        node,
    )
}

pub(super) fn lower_while_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Claim an enclosing `label:` for this loop (JLS §14.15/§14.16).
    let loop_label = ctx.pending_loop_label.take();
    // Positional child walk — see lower_if_stmt: type-filtering accessors would
    // skip an ERROR recovery node in the condition/body slot.
    let mut children = node.children();
    let cond = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    // JLS 6.3.2.3: the body sees what the condition introduces when true.
    let when_true = introduced_when(ctx, cond, true);
    let pushed = ctx.push_pattern_scope(&when_true);
    ctx.loop_depth += 1;
    let body_inner = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.loop_depth -= 1;
    ctx.pop_pattern_scope(pushed);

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
    let if_stmt = ctx.alloc_stmt(Stmt::Expr(if_break), None);
    let body_stmt = ctx.alloc_stmt(Stmt::Expr(body_inner), None);
    let loop_block = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([if_stmt, body_stmt]),
            tail: None,
            label: None,
        },
        None,
    );

    let loop_expr = ctx.alloc_expr_with_ptr(
        Expr::Loop {
            body: loop_block,
            label: loop_label,
        },
        node,
    );
    record_loop_introductions(ctx, loop_expr, loop_expr, Some(cond));
    loop_expr
}

pub(super) fn lower_do_while_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Claim an enclosing `label:` for this loop (JLS §14.15/§14.16).
    let loop_label = ctx.pending_loop_label.take();
    // Positional child walk — see lower_if_stmt: type-filtering accessors would
    // skip an ERROR recovery node in the body/condition slot.
    let mut children = node.children();
    ctx.loop_depth += 1;
    let body_inner = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.loop_depth -= 1;
    let cond = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    // do { body } while (cond) → loop { body; if !cond { break } }
    let body_stmt = ctx.alloc_stmt(Stmt::Expr(body_inner), None);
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
    let if_stmt = ctx.alloc_stmt(Stmt::Expr(if_break), None);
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
    // JLS 6.3.2.4: the body sees nothing the condition introduces, since it
    // runs before the condition does.
    record_loop_introductions(ctx, loop_expr, loop_expr, Some(cond));
    loop_expr
}
