// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin CST → HIR lowering.

use rowan::NodeOrToken;
use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::ast::kotlin::KtParamList;
use vlie_parser::{AstNode, SyntaxNode};

use super::{LoweringCtx, annotations, child_node, node_ident_range, node_ident_text, ptr_of};
use crate::{
    Binding, BindingId, ConventionSiteKind, Expr, ExprId, FunctionSignature, Pat, PatId, Stmt,
    StmtId,
};

#[cfg(test)]
mod absent_operator_tests;
pub(super) mod expr;
mod jump;
mod kind;
pub(crate) mod members;
pub(crate) mod sites;
mod stmt;
mod when;

// ── Entry points ──────────────────────────────────────────────────────────────

/// Lower Kotlin function parameters to HIR PatId list.
pub(crate) fn lower_params<'db>(
    ctx: &mut LoweringCtx<'db>,
    func_node: &SyntaxNode,
) -> Box<[PatId<'db>]> {
    let Some(param_list) =
        child_node(func_node, SyntaxKind::KT_PARAM_LIST).and_then(KtParamList::cast)
    else {
        return Box::new([]);
    };
    param_list
        .params()
        .map(|p| lower_param(ctx, p.syntax()))
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// Each parameter's own declared type — `Some` for a KT_PARAM's explicit
/// `: Type` (Kotlin requires this for a named function's parameters, unlike
/// a lambda literal's implicit-typed `x -> ...` form), `None` if absent.
/// One entry per parameter — see [`lower_kt_fun_decl_as_lambda`]'s doc
/// comment for why this must line up with `params.len()`.
pub(crate) fn lower_param_types(func_node: &SyntaxNode) -> Box<[Option<vlie_def::TypeRef>]> {
    let Some(param_list) =
        child_node(func_node, SyntaxKind::KT_PARAM_LIST).and_then(KtParamList::cast)
    else {
        return Box::new([]);
    };
    param_list
        .params()
        .map(|p| {
            p.syntax()
                .children()
                .find(|c| kind::is_kt_type(c.kind()))
                .map(|t| kind::kt_type_ref(&t))
        })
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// Lower the parameter `node`, and its default value, which may read it and
/// the parameters before it, to [`LoweringCtx::param_defaults`]. A
/// constructor's `var` can be assigned in the class's initializers, which
/// name the property it declares.
pub(super) fn lower_param<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> PatId<'db> {
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    let is_mutable = node
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::KT_VAR_KW);
    let binding = ctx.alloc_binding(
        Binding {
            name,
            is_mutable,
            annotations: Box::new([]),
        },
        Some(ptr_of(node)),
        node_ident_range(node),
    );
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        node,
    );
    if let Some(default) = param_default_node(node) {
        let default = expr::lower_expr(ctx, &default);
        ctx.param_defaults.push((pat, default));
    }
    pat
}

/// The expression after `=` in the parameter `node`.
pub(in crate::lower) fn param_default_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children_with_tokens()
        .skip_while(|child| child.kind() != SyntaxKind::EQ)
        .find_map(|child| child.into_node())
}

/// Lower the body of a Kotlin function.
/// Returns `None` for declaration-only functions (abstract, `expect`, primary constructors,
/// operator declarations, etc. — no block or expression body in the CST).
/// Returns `Some(id)` when a body was found and lowered.
pub(crate) fn lower_function_body<'db>(
    ctx: &mut LoweringCtx<'db>,
    func_node: &SyntaxNode,
    has_expression_body: bool,
) -> Option<ExprId<'db>> {
    // In diet mode, expression body is EXPRESSION_BODY_STUB as direct child.
    if let Some(stub) = child_node(func_node, SyntaxKind::EXPRESSION_BODY_STUB) {
        return Some(if let Some(child) = stub.children().next() {
            expr::lower_expr(ctx, &child)
        } else {
            ctx.absent_expr(&stub)
        });
    }
    // Full parse: expression body has EQ and expression as direct children of function.
    if has_expression_body {
        let mut after_eq = false;
        for child in func_node.children_with_tokens() {
            match child {
                NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ => {
                    after_eq = true;
                }
                NodeOrToken::Node(n) if after_eq => {
                    return Some(expr::lower_expr(ctx, &n));
                }
                NodeOrToken::Token(t) if after_eq && t.kind() != SyntaxKind::EQ => {
                    // For simple literals, the expression might be a token
                    // but we only handle Node children here
                }
                _ => {}
            }
        }
        return Some(ctx.absent_expr(func_node));
    }
    // Fallback: KT_BLOCK directly as child (can happen in some CST variants).
    if let Some(block) = child_node(func_node, SyntaxKind::KT_BLOCK) {
        return Some(lower_kt_block(ctx, &block));
    }
    // No KT_BLOCK or expression body found.
    // If there is an ERROR node child, the parser marked this as a no-body function;
    // return Some(Missing) so the HIR reflects the absent-but-expected-body position.
    if let Some(error) = func_node
        .children()
        .find(|child| child.kind() == SyntaxKind::ERROR)
    {
        return Some(ctx.alloc_expr_with_ptr(Expr::Missing, &error));
    }
    // No body marker at all — truly declaration-only (abstract / expect / etc.) or
    // CST mismatch. Return None.
    None
}

// ── Block ─────────────────────────────────────────────────────────────────────

pub(super) fn lower_kt_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let stmts_and_tail = lower_kt_block_contents(ctx, node);
    let block = ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: stmts_and_tail.0.into_boxed_slice(),
            tail: stmts_and_tail.1,
            label: None,
        },
        node,
    );
    record_brace(ctx, block, node);
    block
}

/// Lower executable script statements in file scope. Declarations have their
/// own bodies and remain available through the script's file-level resolver.
pub(super) fn lower_script_statements<'db>(
    ctx: &mut LoweringCtx<'db>,
    root: &SyntaxNode,
) -> ExprId<'db> {
    let mut stmts = Vec::new();
    for child in root.children().filter(|node| {
        vlie_parser::ast::kotlin::KtExpr::cast(node.clone()).is_some()
            || matches!(
                node.kind(),
                SyntaxKind::KT_ASSIGNMENT_STMT
                    | SyntaxKind::KT_FOR_STMT
                    | SyntaxKind::KT_WHILE_STMT
                    | SyntaxKind::KT_DO_WHILE_STMT
            )
    }) {
        let expr = lower_stmt_or_expr(ctx, &child);
        stmts.push(ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), &child));
    }
    ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        root,
    )
}

/// Record where the `{` of `block`, lowered from the `KT_BLOCK` `node`, stands.
pub(super) fn record_brace<'db>(ctx: &mut LoweringCtx<'db>, block: ExprId<'db>, node: &SyntaxNode) {
    if let Some(brace) = node
        .children_with_tokens()
        .find(|child| child.kind() == SyntaxKind::L_BRACE)
    {
        ctx.source_map
            .block_braces
            .insert(block, brace.text_range().start());
    }
}

/// Returns (stmts, tail_expr).
pub(super) fn lower_kt_block_contents<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> (Vec<StmtId<'db>>, Option<ExprId<'db>>) {
    let (stmts, tail, ()) = lower_kt_block_contents_then(ctx, node, |_| ());
    (stmts, tail)
}

/// Lower a block's statements, then run `in_scope` while the locals the
/// block declares are still in scope, and return (stmts, tail_expr, its
/// result). A `do`-`while` lowers its condition this way, because the
/// condition sees the locals of the loop's body.
pub(super) fn lower_kt_block_contents_then<'db, R>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    in_scope: impl FnOnce(&mut LoweringCtx<'db>) -> R,
) -> (Vec<StmtId<'db>>, Option<ExprId<'db>>, R) {
    let children: Vec<SyntaxNode> = node.children().collect();
    let mut stmts: Vec<StmtId<'db>> = Vec::new();
    let mut tail: Option<ExprId<'db>> = None;
    // Each `val`/`var` declaration below opens one new scope of its own
    // (see `lower_kt_property_decl`'s doc comment) that stays open for every
    // statement after it — closed here, all at once, once the block ends.
    let mut opened_for_locals = 0usize;

    for (i, child) in children.iter().enumerate() {
        let is_last = i == children.len() - 1;
        if matches!(
            child.kind(),
            SyntaxKind::KT_PROPERTY_DECL
                | SyntaxKind::KT_DESTRUCTURING_DECL
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_TYPEALIAS_DECL
        ) {
            annotations::lower_on_kotlin(ctx, child);
        }
        match child.kind() {
            SyntaxKind::KT_PROPERTY_DECL => {
                // `val (x, y) = expr` parses as KT_PROPERTY_DECL wrapping KT_DESTRUCTURING_DECL.
                // Detect and delegate so the components are bound correctly.
                if child_node(child, SyntaxKind::KT_DESTRUCTURING_DECL).is_some() {
                    lower_kt_property_decl_destructuring(ctx, child, &mut stmts);
                } else {
                    lower_kt_property_decl(ctx, child, &mut stmts);
                }
                opened_for_locals += 1;
            }
            SyntaxKind::KT_DESTRUCTURING_DECL => {
                lower_kt_destructuring_decl(ctx, child, &mut stmts);
                opened_for_locals += 1;
            }
            // Local function declarations — lower as `let name = fun(...) { body }`.
            // The binding makes the name visible in scope for subsequent expressions.
            SyntaxKind::KT_FUN_DECL => {
                // A statement-scope declaration is available from its own
                // body onward. Earlier statements still see outer names.
                ctx.push_kotlin_declaration_scope();
                opened_for_locals += 1;
                lower_kt_local_fun(ctx, child, &mut stmts);
            }
            // A local class or object is an item, not an expression: its
            // record in the body is what `Local()` resolves to.
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL => {
                ctx.record_unlowered_capture_names(child);
                members::register_local_class(ctx, child, None, None);
            }
            SyntaxKind::KT_TYPEALIAS_DECL => ctx.record_unlowered_capture_names(child),
            _ => {
                let expr = lower_stmt_or_expr(ctx, child);
                if is_last {
                    // The last expression in a Kotlin block is the tail (return value).
                    tail = Some(expr);
                } else {
                    let stmt = ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), child);
                    stmts.push(stmt);
                }
            }
        }
    }
    let result = in_scope(ctx);
    for _ in 0..opened_for_locals {
        ctx.pop_scope();
    }
    (stmts, tail, result)
}

/// Lower a Kotlin local function declaration (`fun a(x: Int) = x + 1` inside a block)
/// as a `Stmt::Let` binding: `let a = fun(x) { x + 1 }`.
/// The block walk opens the declaration scope before lowering the lambda.
fn lower_kt_local_fun<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) {
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    // The function's own body may call it, so its name is bound first.
    let binding = ctx.alloc_binding(
        Binding {
            name,
            is_mutable: false,
            annotations: Box::new([]),
        },
        Some(ptr_of(node)),
        node_ident_range(node),
    );
    let lambda = lower_kt_fun_decl_as_lambda(ctx, node);
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        node,
    );
    let stmt = ctx.alloc_stmt_with_ptr(
        Stmt::Let {
            pat,
            type_ref: None,
            initializer: Some(lambda),
            delegate: None,
            is_mutable: false,
        },
        node,
    );
    stmts.push(stmt);
}

/// Lower a `fun` written in a body to an `Expr::Lambda`: a local function
/// declaration (`lower_kt_local_fun`), an anonymous function `fun(x: Int) = x`,
/// and a named function literal in expression position, e.g.
/// `val x = fun named(x: Int): Int { return 1 }` — legal but unusual Kotlin syntax
/// that the real compiler flags as an error; the parser still produces a plain
/// `KT_FUN_DECL` node in the initializer slot.
pub(super) fn lower_kt_fun_decl_as_lambda<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let label = ctx.pending_label.take();
    // A return type is the node that follows the `:` after the parameters,
    // which types the function's calls as a top-level function's does.
    let return_type = kind::kt_type_after_colon(node);
    ctx.push_scope(crate::scopes::ScopeKind::Lambda);
    let outer_defaults = ctx.param_defaults.len();
    let params = lower_params(ctx, node);
    let param_defaults = ctx.param_defaults.split_off(outer_defaults);
    let signature = function_signature(node, &params, param_defaults);
    let param_types = lower_param_types(node);
    // Detect expression body from the CST directly (no ItemTree for local fns):
    // a `= expr` body has an EQ token as a direct child of the function node.
    let has_expression_body = node
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::EQ);
    let body = lower_function_body(ctx, node, has_expression_body).unwrap_or_else(|| {
        // A function with no body, which kotlinc rejects with
        // `NON_MEMBER_FUNCTION_NO_BODY`, recovers as an empty block.
        ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: Box::new([]),
                tail: None,
                label: None,
            },
            node,
        )
    });
    let result = ctx.alloc_expr_with_ptr(
        Expr::Lambda {
            params,
            param_types,
            return_type,
            body,
            label,
            signature,
        },
        node,
    );
    ctx.source_map.local_funs.insert(result);
    if has_expression_body && !states_return_type(node) {
        ctx.source_map
            .implicit_return_funs
            .insert(result, param_list_end(node));
    }
    ctx.pop_scope(); // Lambda scope
    result
}

/// Whether the function `node` writes a return type after a `:`.
fn states_return_type(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::COLON)
}

/// The end of the parameter list of the function `node`.
fn param_list_end(node: &SyntaxNode) -> Option<rowan::TextSize> {
    child_node(node, SyntaxKind::KT_PARAM_LIST).map(|list| list.text_range().end())
}

/// [`crate::BodySourceMap::implicit_return_anchor`] of the declaration
/// `node`, which has an expression body when `has_expression_body`.
pub(crate) fn implicit_return_anchor(
    node: &SyntaxNode,
    has_expression_body: bool,
) -> Option<rowan::TextSize> {
    (node.kind() == SyntaxKind::KT_FUN_DECL && has_expression_body && !states_return_type(node))
        .then(|| param_list_end(node))
        .flatten()
}

/// The receiver type, type parameters, parameter defaults and `vararg` that
/// `node`, whose parameters are `params`, writes, if it writes any.
fn function_signature<'db>(
    node: &SyntaxNode,
    params: &[PatId<'db>],
    param_defaults: Vec<(PatId<'db>, ExprId<'db>)>,
) -> Option<Box<FunctionSignature<'db>>> {
    let receiver_type = child_node(node, SyntaxKind::KT_RECEIVER_TYPE)
        .and_then(|receiver| receiver.children().find(|c| kind::is_kt_type(c.kind())))
        .map(|t| kind::kt_type_ref(&t));
    let type_params = child_node(node, SyntaxKind::KT_TYPE_PARAM_LIST)
        .map(|list| vlie_def::kotlin_type_params(&list))
        .unwrap_or_default();
    let vararg = child_node(node, SyntaxKind::KT_PARAM_LIST)
        .and_then(KtParamList::cast)
        .and_then(|list| list.params().position(|param| is_vararg(param.syntax())))
        .and_then(|index| params.get(index).copied());
    if receiver_type.is_none()
        && type_params.is_empty()
        && param_defaults.is_empty()
        && vararg.is_none()
    {
        return None;
    }
    let type_params = match child_node(node, SyntaxKind::KT_TYPE_CONSTRAINT_LIST) {
        Some(list) => vlie_def::kotlin_merge_where_constraints(type_params.into_vec(), &list)
            .into_boxed_slice(),
        None => type_params,
    };
    Some(Box::new(FunctionSignature {
        receiver_type,
        type_params,
        param_defaults: param_defaults.into_boxed_slice(),
        vararg,
    }))
}

/// Whether the parameter `param` has the modifier `vararg`.
fn is_vararg(param: &SyntaxNode) -> bool {
    child_node(param, SyntaxKind::KT_MODIFIER_LIST).is_some_and(|modifiers| {
        modifiers
            .children_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .any(|token| token.text() == "vararg")
    })
}

pub(super) fn lower_stmt_or_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    match node.kind() {
        SyntaxKind::KT_FOR_STMT => stmt::lower_kt_for_stmt(ctx, node),
        SyntaxKind::KT_WHILE_STMT => stmt::lower_kt_while_stmt(ctx, node),
        SyntaxKind::KT_DO_WHILE_STMT => stmt::lower_kt_do_while_stmt(ctx, node),
        SyntaxKind::KT_ASSIGNMENT_STMT => stmt::lower_kt_assignment_stmt(ctx, node),
        SyntaxKind::KT_IF_EXPR => stmt::lower_kt_if_expr(ctx, node),
        SyntaxKind::KT_WHEN_EXPR => when::lower_kt_when_expr(ctx, node),
        SyntaxKind::KT_TRY_EXPR => stmt::lower_kt_try_expr(ctx, node),
        SyntaxKind::KT_JUMP_EXPR => jump::lower_kt_jump_expr(ctx, node),
        SyntaxKind::KT_LABELED_EXPR => jump::lower_kt_labeled_expr(ctx, node),
        SyntaxKind::KT_BLOCK => lower_kt_block(ctx, node),
        _ => expr::lower_expr(ctx, node),
    }
}

// ── Local declarations ────────────────────────────────────────────────────────

/// The initializer of the property `decl`, the expression after its `=` or
/// after its explicit backing field's. An accessor's own `=` is inside the
/// accessor.
fn property_initializer_node(decl: &SyntaxNode) -> Option<SyntaxNode> {
    if let Some(field) = child_node(decl, SyntaxKind::KT_BACKING_FIELD) {
        return field
            .children_with_tokens()
            .skip_while(|c| c.kind() != SyntaxKind::EQ)
            .find_map(|c| c.into_node());
    }
    decl.children().find(|c| {
        !matches!(
            c.kind(),
            // Skip structural metadata: modifiers, name, accessors, delegate.
            SyntaxKind::KT_MODIFIER_LIST
                | SyntaxKind::KT_NAME
                | SyntaxKind::KT_GETTER
                | SyntaxKind::KT_SETTER
                | SyntaxKind::KT_PROPERTY_DELEGATE
                | SyntaxKind::KT_RECEIVER_TYPE
                | SyntaxKind::KT_TYPE_CONSTRAINT_LIST
                | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
                // Annotations on the type position appear as bare KT_ANNOTATION siblings
                // outside KT_MODIFIER_LIST.
                | SyntaxKind::KT_ANNOTATION
                // Illegal but structurally-representable type parameter list on a local
                // property (M6: `val <T> x = 0`). Skip the list to reach the initializer.
                | SyntaxKind::KT_TYPE_PARAM_LIST
        ) && !kind::is_kt_type(c.kind())
    })
}

/// Lower a property declared in a body, open the scope what follows it sees
/// it in, and return its binding. A member property
/// ([`LoweringCtx::declares_members`]) opens no scope: its class declares it.
pub(super) fn lower_kt_property_decl<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) -> BindingId<'db> {
    // What a lambda in the property's value declares is local to the lambda.
    let is_member = std::mem::take(&mut ctx.declares_members);
    let is_var = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_VAR_KW));
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    let type_ref = child_node(node, SyntaxKind::KT_BACKING_FIELD)
        .and_then(|field| kind::kt_type_after_colon(&field))
        .or_else(|| kind::kt_type_after_colon(node));
    let initializer = property_initializer_node(node).map(|c| expr::lower_expr(ctx, &c));
    let delegate = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE)
        .and_then(|d| lower_delegate(ctx, &d));

    // Unlike Java's `int x = x;` (JLS §6.3: a local's scope begins at its own
    // declarator, so a self-reference resolves to the local itself, then
    // fails definite assignment), Kotlin's `val x = x` — with no other `x`
    // already in scope — is an unresolved reference: a `val`/`var`'s own
    // initializer must never see the binding it declares. Pushed only now,
    // after the initializer and delegate are already lowered against the
    // scope as it stood *before* this declaration, so only the statements
    // that follow see the new binding — popped by the block-lowering loop
    // in `lower_kt_block_contents` once the block ends. Without this, every
    // local shared the block's one flat scope, so `val mock = mock(x)`
    // resolved the call `mock(...)` to the local `mock` being declared
    // instead of the imported function `mock` — mockito's own
    // `mock(SomeType::class.java)` idiom, in every test method using it.
    let declared = Binding {
        name,
        is_mutable: is_var,
        annotations: Box::new([]),
    };
    let binding = if is_member {
        ctx.alloc_synthetic_binding(declared)
    } else {
        ctx.push_kotlin_declaration_scope();
        let local = ctx.alloc_binding(declared, Some(ptr_of(node)), node_ident_range(node));
        if is_lateinit(node) {
            ctx.lateinit_locals.push(local);
        }
        local
    };
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        node,
    );
    let stmt = ctx.alloc_stmt_with_ptr(
        Stmt::Let {
            pat,
            type_ref,
            initializer,
            delegate,
            is_mutable: is_var,
        },
        node,
    );
    stmts.push(stmt);
    binding
}

/// Whether the property `decl` has the modifier `lateinit`.
fn is_lateinit(decl: &SyntaxNode) -> bool {
    child_node(decl, SyntaxKind::KT_MODIFIER_LIST).is_some_and(|modifiers| {
        modifiers
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .any(|t| t.text() == "lateinit")
    })
}

/// The range of `node` without the trivia around its tokens.
pub(super) fn significant_range(node: &SyntaxNode) -> Option<TextRange> {
    let mut tokens = node
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|token| !token.kind().is_trivia());
    let first = tokens.next()?.text_range();
    let last = tokens.last().map_or(first, |token| token.text_range());
    Some(first.cover(last))
}

/// Lower the delegate expression of the `KT_PROPERTY_DELEGATE`
/// `property_delegate`, whose `by` calls the delegate's accessor operators.
fn lower_delegate<'db>(
    ctx: &mut LoweringCtx<'db>,
    property_delegate: &SyntaxNode,
) -> Option<ExprId<'db>> {
    let delegate = expr::lower_expr(ctx, &delegate_expr_node(property_delegate)?);
    let by = property_delegate
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia());
    if let Some(by) = by {
        ctx.record_convention_site(delegate, by.text_range(), ConventionSiteKind::Delegate);
    }
    Some(delegate)
}

/// The delegate expression inside a `KT_PROPERTY_DELEGATE` (`by <expr>`) — its
/// first non-token child (skipping the `by` soft-keyword token itself).
fn delegate_expr_node(property_delegate: &SyntaxNode) -> Option<SyntaxNode> {
    property_delegate.children().next()
}

fn lower_kt_destructuring_decl<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) {
    // val (a, b) = pair → multiple Stmt::Let with destructured components
    let is_var = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_VAR_KW));
    let destructured = node
        .children()
        .find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_MODIFIER_LIST | SyntaxKind::KT_DESTRUCTURING_COMPONENT
            ) && !kind::is_kt_type(c.kind())
        })
        .map(|c| lower_destructured_value(ctx, &c, stmts));

    // See `lower_kt_property_decl`'s identical push: the initializer must
    // resolve against the pre-declaration scope, and only the components
    // bound below (plus later statements) see the new one.
    ctx.push_kotlin_declaration_scope();
    for (i, comp) in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        .enumerate()
    {
        lower_kt_destructuring_component(ctx, &comp, destructured.as_ref(), i, is_var, stmts);
    }
}

/// Lower `KT_PROPERTY_DECL` that wraps a `KT_DESTRUCTURING_DECL`:
///   `val (x, y, z) = D(1, 2, 3)` →
///   `KT_PROPERTY_DECL(KT_DESTRUCTURING_DECL, EQ, KT_CALL_EXPR)`
///
/// The parser creates a `KT_PROPERTY_DECL` wrapper so the accessor loop can check
/// for `get`/`set`. The initializer (`D(1, 2, 3)`) is a direct child of
/// `KT_PROPERTY_DECL`, not of `KT_DESTRUCTURING_DECL`.
pub(super) fn lower_kt_property_decl_destructuring<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) {
    let is_var = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_VAR_KW));
    // The initializer is in the property node, skipping the destructuring pattern and types.
    // `by` delegation is not a valid initializer for a destructuring declaration — Kotlin
    // requires `INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION` even when a (structurally
    // complete but semantically invalid) `KT_PROPERTY_DELEGATE` is present. Skip it like a
    // missing initializer so components get `init: None`, not `Expr::Missing`.
    let destructured = node
        .children()
        .find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_MODIFIER_LIST
                    | SyntaxKind::KT_DESTRUCTURING_DECL
                    | SyntaxKind::KT_PROPERTY_DELEGATE
            ) && !kind::is_kt_type(c.kind())
        })
        .map(|c| lower_destructured_value(ctx, &c, stmts));

    let Some(destr) = child_node(node, SyntaxKind::KT_DESTRUCTURING_DECL) else {
        return;
    };
    // See `lower_kt_property_decl`'s identical push.
    ctx.push_kotlin_declaration_scope();
    for (i, comp) in destr
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        .enumerate()
    {
        lower_kt_destructuring_component(ctx, &comp, destructured.as_ref(), i, is_var, stmts);
    }
}

/// The value a destructuring declaration takes apart. It is evaluated once,
/// into `binding`, and every component reads that.
pub(super) struct Destructured<'db> {
    pub(super) binding: BindingId<'db>,
    /// The source expression that gives the value, where a component call the
    /// value doesn't have is reported.
    pub(super) site: Option<SyntaxNode>,
}

/// Lower `value` into a synthetic local for the components of a destructuring
/// declaration to read.
fn lower_destructured_value<'db>(
    ctx: &mut LoweringCtx<'db>,
    value: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) -> Destructured<'db> {
    let initializer = expr::lower_expr(ctx, value);
    let (binding, stmt) = ctx.alloc_synthetic_let("$destructured", initializer);
    stmts.push(stmt);
    Destructured {
        binding,
        site: Some(value.clone()),
    }
}

/// `$destructured.componentN()`, or `$destructured.name` for a component that
/// names the property it takes.
pub(super) fn destructured_component<'db>(
    ctx: &mut LoweringCtx<'db>,
    value: &Destructured<'db>,
    index: usize,
    selected: Option<SmolStr>,
) -> ExprId<'db> {
    let read = Expr::LocalRef(value.binding);
    let receiver = match &value.site {
        Some(site) => ctx.alloc_expr_reported_at(read, site),
        None => ctx.alloc_expr(read, None),
    };
    let access = match selected {
        Some(name) => Expr::FieldAccess { receiver, name },
        None => Expr::Call {
            receiver: Some(receiver),
            method_name: smol_str::format_smolstr!("component{}", index + 1),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        },
    };
    ctx.alloc_expr(access, None)
}

pub(super) fn lower_kt_destructuring_component<'db>(
    ctx: &mut LoweringCtx<'db>,
    component: &SyntaxNode,
    destructured: Option<&Destructured<'db>>,
    index: usize,
    declaration_is_mutable: bool,
    stmts: &mut Vec<StmtId<'db>>,
) {
    // The binding name is a KT_NAME node and the optional rename target a KT_NAME_REF
    // node (`a = selectedProperty`); fall back to bare IDENT tokens for recovery shapes.
    let mut names = component
        .children_with_tokens()
        .filter_map(|child| match child {
            rowan::NodeOrToken::Node(n)
                if matches!(n.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF) =>
            {
                n.children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
            }
            rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::IDENT => {
                Some(SmolStr::new(vlie_parser::identifier_name(token.text())))
            }
            _ => None,
        });
    let Some(binding_name) = names.next() else {
        return;
    };

    // `_` suppresses both the binding and the corresponding component access.
    if binding_name == "_" {
        return;
    }

    let selected_name = names.next();
    let is_mutable = declaration_is_mutable
        || component.descendants_with_tokens().any(|child| {
            matches!(child, rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::KT_VAR_KW)
        });
    let binding = ctx.alloc_binding(
        Binding {
            name: binding_name,
            is_mutable,
            annotations: Box::new([]),
        },
        Some(ptr_of(component)),
        node_ident_range(component),
    );
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        component,
    );
    // `destructured` is `None` for a destructuring declaration with no `= expr` at all
    // (e.g. `val (a, b)`, missing INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION).
    // The CST is structurally complete — a syntax-analysis diagnostic owns that error, not
    // HIR — so each component's `Stmt::Let` gets `initializer: None`, not `Expr::Missing`.
    let value = destructured.map(|value| destructured_component(ctx, value, index, selected_name));
    if let Some(value) = value
        && matches!(ctx.exprs[value], Expr::Call { .. })
        && let Some(name) = node_ident_range(component)
    {
        ctx.record_convention_site(value, name, ConventionSiteKind::Unnamed);
    }
    stmts.push(ctx.alloc_stmt_with_ptr(
        Stmt::Let {
            pat,
            type_ref: kind::kt_type_after_colon(component),
            initializer: value,
            delegate: None,
            is_mutable,
        },
        component,
    ));
}
