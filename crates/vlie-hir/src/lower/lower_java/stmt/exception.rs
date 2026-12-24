// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java exception, jump, assert, synchronized, and labeled statement lowering.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::AstNode;
use vlie_parser::SyntaxNode;
use vlie_parser::ast::java::{HasBlock, TryStmt};

use super::super::LoweringCtx;
use super::super::declarator_initializer;
use super::super::extract_java_type_ref;
use super::super::is_java_type;
use super::super::lower_block;
use super::super::lower_expr;
use super::super::lower_stmt_or_expr;
use super::super::ptr_of;
use super::super::{child_node, child_nodes, node_ident_range, node_ident_text};
use super::lower_stmt_or_block;
use crate::lower::annotations;
use crate::scopes::ScopeKind;
use crate::{
    BinaryOp, Binding, CatchClause, Expr, ExprId, Literal, LiteralKind, Pat, Stmt, StmtId,
};

pub(crate) fn lower_return_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Raw first-child walk, not `ReturnStmt::expr()`: a malformed operand is an
    // `ERROR` node that the typed accessor skips, which would collapse `return
    // <bad>;` into a value-less `return;` and drop the recovery pointer. The raw
    // walk keeps the distinction — bare `return;` has no child (`None`), a
    // malformed value lowers to `Missing` with a pointer.
    let value = node.children().next().map(|c| lower_expr(ctx, &c));
    ctx.alloc_expr_with_ptr(
        Expr::Return {
            value,
            target: None,
        },
        node,
    )
}

pub(crate) fn lower_throw_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Raw first-child walk (see `lower_return_stmt`): keeps the recovery pointer
    // for a malformed `throw <bad>;` operand that `ThrowStmt::expr()` would skip.
    let expr = node
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.alloc_expr_with_ptr(Expr::Throw(expr), node)
}

pub(crate) fn lower_try_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // try { body } catch (E e) { handler } finally { finally }
    // try-with-resources: try (resource) { body } ...
    let try_stmt = TryStmt::cast(node.clone());
    if let Some(resource_list) = try_stmt.as_ref().and_then(|t| t.resource_list()) {
        return lower_try_with_resources(ctx, node, resource_list.syntax());
    }

    let body = try_stmt
        .as_ref()
        .and_then(|t| t.body())
        .map(|b| lower_block(ctx, b.syntax()))
        .unwrap_or_else(|| ctx.absent_expr(node));

    let mut catches: Vec<CatchClause<'db>> = Vec::new();
    if let Some(t) = try_stmt.as_ref() {
        for cc in t.catch_clauses() {
            catches.push(lower_catch_clause(ctx, cc.syntax()));
        }
    }

    let finally = try_stmt
        .as_ref()
        .and_then(|t| t.finally_clause())
        .and_then(|f| f.block())
        .map(|b| lower_block(ctx, b.syntax()));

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

/// The name of the synthetic variable an expression resource's value is held
/// in, which no Java identifier can spell, so no source name resolves to it.
const EXPRESSION_RESOURCE: &str = "<resource>";

/// Lower `try (R r = init; S s = ..) { body } catch (..) { .. } finally { .. }`
/// to the translation JLS 14.20.3 gives (ADR-0534):
///
/// ```text
/// try {
///     R r = init;
///     try {
///         S s = ..;
///         try { body } finally { if (s != null) s.close(); }
///     } finally { if (r != null) r.close(); }
/// } catch (..) { .. } finally { .. }
/// ```
///
/// Each resource is closed whatever the ones after it do, and one whose
/// initializer throws isn't. The inner `try`s name their resource, since
/// what a close throws is suppressed while an exception is on its way
/// (`Expr::Try::resource`). An expression resource, `try (ac)`, is held in a
/// synthetic variable, as javac's `Lower` holds it, so it is closed like a
/// declared one. Each close reports at its resource and is recorded in
/// `BodySourceMap::resource_closes`.
fn lower_try_with_resources<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    resource_list: &SyntaxNode,
) -> ExprId<'db> {
    ctx.push_scope(ScopeKind::TryResource);
    // ── 1. Lower each resource declaration ────────────────────────────────
    struct ResInfo<'db> {
        binding: crate::BindingId<'db>,
        /// The resource as written, where its close reports.
        site: SyntaxNode,
        /// The expression an expression resource names, or `None` for a
        /// resource that declares its variable.
        value: Option<ExprId<'db>>,
    }

    let mut resources: Vec<ResInfo<'db>> = Vec::new();
    let mut resource_stmts: Vec<StmtId<'db>> = Vec::new();

    for resource in resource_list.children() {
        annotations::lower_on_java(ctx, &resource);
        if !matches!(resource.kind(), SyntaxKind::LOCAL_VAR_DECL) {
            // An expression resource names an effectively final variable
            // (JLS 14.20.3); its value is held in a synthetic variable.
            let value = lower_expr(ctx, &resource);
            let initializer = Some(value);
            let binding = ctx.alloc_binding(
                Binding {
                    name: SmolStr::new_static(EXPRESSION_RESOURCE),
                    is_mutable: false,
                    annotations: Box::new([]),
                },
                None,
                None,
            );
            let pat = ctx.alloc_pat(
                Pat::Bind {
                    binding,
                    subpat: None,
                },
                None,
            );
            resource_stmts.push(ctx.alloc_stmt_with_ptr(
                Stmt::Let {
                    pat,
                    type_ref: None,
                    initializer,
                    delegate: None,
                    is_mutable: false,
                },
                &resource,
            ));
            resources.push(ResInfo {
                binding,
                site: resource.clone(),
                value: Some(value),
            });
            continue;
        }

        let type_ref = extract_java_type_ref(&resource);

        // Try DECLARATOR children first (multi-declarator form).
        let declarators: Vec<SyntaxNode> = resource
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            .collect();

        if declarators.is_empty() {
            // Single-declarator flat layout.
            let name = node_ident_text(&resource).unwrap_or_else(|| SmolStr::new_inline("_"));
            let initializer = resource
                .children()
                .find(|c| c.kind() != SyntaxKind::MODIFIER_LIST && !is_java_type(c.kind()))
                .map(|init| lower_expr(ctx, &init));

            let binding = ctx.alloc_binding(
                Binding {
                    name,
                    is_mutable: false,
                    annotations: Box::new([]),
                },
                Some(ptr_of(&resource)),
                node_ident_range(&resource),
            );
            let pat = ctx.alloc_pat_with_ptr(
                Pat::Bind {
                    binding,
                    subpat: None,
                },
                &resource,
            );
            let stmt = ctx.alloc_stmt_with_ptr(
                Stmt::Let {
                    pat,
                    type_ref,
                    initializer,
                    delegate: None,
                    is_mutable: false,
                },
                &resource,
            );
            resource_stmts.push(stmt);
            resources.push(ResInfo {
                binding,
                site: resource.clone(),
                value: None,
            });
        } else {
            for decl in &declarators {
                let name = node_ident_text(decl).unwrap_or_else(|| SmolStr::new_inline("_"));
                let initializer = declarator_initializer(decl).map(|init| lower_expr(ctx, &init));

                let binding = ctx.alloc_binding(
                    Binding {
                        name,
                        is_mutable: false,
                        annotations: Box::new([]),
                    },
                    Some(ptr_of(decl)),
                    node_ident_range(decl),
                );
                let pat = ctx.alloc_pat_with_ptr(
                    Pat::Bind {
                        binding,
                        subpat: None,
                    },
                    decl,
                );
                let stmt = ctx.alloc_stmt_with_ptr(
                    Stmt::Let {
                        pat,
                        type_ref: type_ref.clone(),
                        initializer,
                        delegate: None,
                        is_mutable: false,
                    },
                    decl,
                );
                resource_stmts.push(stmt);
                resources.push(ResInfo {
                    binding,
                    site: decl.clone(),
                    value: None,
                });
            }
        }
    }

    // ── 2. Lower the original try body ────────────────────────────────────
    let original_body = child_node(node, SyntaxKind::BLOCK)
        .map(|b| lower_block(ctx, &b))
        .unwrap_or_else(|| ctx.absent_expr(node));

    // ── 3. Wrap it per resource, the last one innermost ───────────────────
    let mut inner = original_body;
    for (res, declaration) in resources.iter().zip(resource_stmts).rev() {
        let close = close_unless_null(ctx, res.binding, res.value, &res.site);
        let guarded = ctx.alloc_expr(
            Expr::Try {
                body: inner,
                catches: Box::new([]),
                finally: Some(close),
                resource: Some(res.binding),
            },
            None,
        );
        let guarded = ctx.alloc_stmt(Stmt::Expr(guarded), None);
        inner = ctx.alloc_expr(
            Expr::Block {
                stmts: Box::new([declaration, guarded]),
                tail: None,
                label: None,
            },
            None,
        );
    }
    // The resources are in scope in the block and the closes only, not in
    // the statement's catches or finally (JLS 6.3).
    ctx.pop_scope(); // TryResource scope

    let catches: Vec<CatchClause<'db>> = child_nodes(node, SyntaxKind::CATCH_CLAUSE)
        .iter()
        .map(|cc| lower_catch_clause(ctx, cc))
        .collect();
    let finally = node
        .children()
        .find(|c| c.kind() == SyntaxKind::FINALLY_CLAUSE)
        .and_then(|f| child_node(&f, SyntaxKind::BLOCK))
        .map(|b| lower_block(ctx, &b));

    ctx.alloc_expr_with_ptr(
        Expr::Try {
            body: inner,
            catches: catches.into_boxed_slice(),
            finally,
            resource: None,
        },
        node,
    )
}

/// `if (resource != null) resource.close()`, which reports at `site`, the
/// resource as written. `value` is the expression an expression resource
/// names.
fn close_unless_null<'db>(
    ctx: &mut LoweringCtx<'db>,
    resource: crate::BindingId<'db>,
    value: Option<ExprId<'db>>,
    site: &SyntaxNode,
) -> ExprId<'db> {
    let held = ctx.alloc_expr(Expr::LocalRef(resource), None);
    let null = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Null,
        }),
        None,
    );
    let open = ctx.alloc_expr(
        Expr::BinaryOp {
            lhs: held,
            rhs: null,
            op: BinaryOp::Ne,
        },
        None,
    );
    let receiver = ctx.alloc_expr(Expr::LocalRef(resource), None);
    let close = ctx.alloc_expr_reported_at(
        Expr::Call {
            receiver: Some(receiver),
            method_name: SmolStr::new_inline("close"),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        },
        site,
    );
    let closes = match value {
        None => crate::ResourceClose::Declared(resource),
        Some(value) => crate::ResourceClose::Expression(value),
    };
    ctx.source_map.resource_closes.insert(close, closes);
    let close = ctx.alloc_stmt(Stmt::Expr(close), None);
    let then_branch = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([close]),
            tail: None,
            label: None,
        },
        None,
    );
    ctx.alloc_expr(
        Expr::If {
            condition: open,
            then_branch,
            else_branch: None,
        },
        None,
    )
}

pub(crate) fn lower_catch_clause<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> CatchClause<'db> {
    annotations::lower_on_java(ctx, node);
    ctx.push_scope(ScopeKind::Catch);
    // A `CATCH_CLAUSE` has no `PARAM` wrapper: the caught type(s) and the
    // variable name are *direct* children — a `CLASS_TYPE` (or several, for a
    // multi-catch `A | B e`) plus a `NAME`. Reading them here is what binds the
    // catch variable so `e` resolves and `e.member` types against the caught
    // type instead of falling back to `Object`.
    let name_node = child_node(node, SyntaxKind::NAME);
    let name = name_node
        .as_ref()
        .and_then(|n| {
            n.children_with_tokens().find_map(|it| match it {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                    Some(SmolStr::new(t.text()))
                }
                _ => None,
            })
        })
        .or_else(|| node_ident_text(node))
        .unwrap_or_else(|| SmolStr::new_inline("_"));

    let exception_types: Box<[TypeRef]> = node
        .children()
        .filter(|c| is_java_type(c.kind()))
        .map(|t| super::super::java_type_ref(&t))
        .collect::<Vec<_>>()
        .into_boxed_slice();

    // JLS §14.20: a *multi*-catch parameter (`catch (A | B e)`) is implicitly
    // final. A single-type one is an ordinary local variable, final only when
    // declared so.
    let is_final = child_node(node, SyntaxKind::MODIFIER_LIST)
        .into_iter()
        .flat_map(|modifiers| modifiers.children_with_tokens())
        .any(|e| e.kind() == SyntaxKind::FINAL_KW);
    let binding = ctx.alloc_binding(
        Binding {
            name,
            is_mutable: !is_final && exception_types.len() <= 1,
            annotations: Box::new([]),
        },
        name_node.as_ref().map(ptr_of),
        name_node.as_ref().and_then(node_ident_range),
    );
    if let Some(keyword) = node
        .children_with_tokens()
        .filter_map(|it| it.into_token())
        .find(|t| t.kind() == SyntaxKind::CATCH_KW)
    {
        ctx.source_map
            .catch_keywords
            .insert(binding, keyword.text_range());
    }
    let body = child_node(node, SyntaxKind::BLOCK)
        .map(|b| lower_block(ctx, &b))
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.pop_scope();

    CatchClause {
        binding,
        exception_types,
        body,
    }
}

pub(crate) fn lower_break_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Undefined-label and break-outside-context are caught by the syntax analysis.
    let label = node_ident_text(node).and_then(|n| ctx.resolve_label(&n));
    ctx.alloc_expr_with_ptr(Expr::Break { label, value: None }, node)
}

pub(crate) fn lower_continue_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Undefined-label and continue-outside-loop are caught by the syntax analysis.
    let label = node_ident_text(node).and_then(|n| ctx.resolve_label(&n));
    ctx.alloc_expr_with_ptr(Expr::Continue { label }, node)
}

pub(crate) fn lower_assert_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Positional raw walk, not `AssertStmt::condition()`/`detail()`: those filter
    // to `Expr`-castable children and skip an `ERROR` recovery node, so a
    // malformed condition (`assert <bad> : msg;`) would make the *message* slide
    // into the condition slot and drop the detail. The raw walk keeps slot order
    // and the recovery pointer.
    let mut children = node.children();
    let cond = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let msg = children.next().map(|c| lower_expr(ctx, &c));

    ctx.alloc_expr_with_ptr(
        Expr::Assert {
            condition: cond,
            message: msg,
        },
        node,
    )
}

pub(crate) fn lower_synchronized_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let mut children = node.children();
    let lock = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let body = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let id = ctx.alloc_expr_with_ptr(Expr::Synchronized { lock, body }, node);
    if let Some(keyword) = node
        .children_with_tokens()
        .filter_map(|it| it.into_token())
        .find(|t| t.kind() == SyntaxKind::SYNCHRONIZED_KW)
    {
        ctx.source_map
            .statement_keywords
            .insert(id, keyword.text_range());
    }
    id
}

pub(crate) fn lower_labeled_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let label_name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("__label__"));
    let label_id = ctx.alloc_label(label_name.clone());
    ctx.named_labels.push((label_name, label_id));

    // Raw walk skipping the label NAME, not `LabeledStmt::stmt()`: the typed
    // accessor filters to `Stmt`-castable children and skips a malformed `ERROR`
    // inner statement, dropping its recovery pointer.
    let inner_node = node
        .children()
        .find(|c| !matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF));

    // `label: while (…) …` labels the *loop* (JLS §14.15/§14.16: `break
    // label` exits that loop, `continue label` continues it), so hand the
    // label to the loop desugaring, which takes it. Offered only when the
    // labeled statement *is* the loop: `outer: { for (…) … }` labels the
    // block, and letting the nested `for` claim it would make `break outer`
    // exit the loop instead of the block.
    let labels_a_loop = inner_node.as_ref().is_some_and(|n| {
        matches!(
            n.kind(),
            SyntaxKind::WHILE_STMT
                | SyntaxKind::DO_WHILE_STMT
                | SyntaxKind::FOR_STMT
                | SyntaxKind::FOR_EACH_STMT
        )
    });
    let prev_pending = if labels_a_loop {
        ctx.pending_label.replace(label_id)
    } else {
        ctx.pending_label.take()
    };
    let inner = inner_node
        .map(|c| lower_stmt_or_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.pending_label = prev_pending;

    ctx.named_labels.pop();

    // Wrap the labeled statement in a labeled block.
    let stmt = ctx.alloc_stmt(Stmt::Expr(inner), None);
    let block = ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: Box::new([stmt]),
            tail: None,
            label: Some(label_id),
        },
        node,
    );
    // JLS 6.3.2.7: a labeled statement introduces what its statement does,
    // unless a reachable `break` leaves it.
    if let Some(mut introduced) = ctx.statement_introductions.remove(&inner) {
        for each in &mut introduced {
            each.introduction.labeled.push(block);
        }
        ctx.statement_introductions.insert(block, introduced);
    }
    block
}
