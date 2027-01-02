// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin CST → HIR lowering.

use rowan::NodeOrToken;
use rowan::TextRange;
use smol_str::SmolStr;
use vlie_parse_queries::ast::kotlin::{HasParams, KtParamList};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{LoweringCtx, child_node, node_ident_range, node_ident_text, ptr_of};
use crate::{
    Binding, BindingId, ConventionSiteKind, Expr, ExprId, FunctionSignature, Pat, PatId, Stmt,
    StmtId,
};

pub mod driver;
pub mod expr;
mod kind;
pub mod members;
pub mod sites;
mod stmt;
mod when;

// ── Entry points ──────────────────────────────────────────────────────────────

/// Lower Kotlin function parameters to HIR PatId list.
pub fn lower_params<'db>(ctx: &mut LoweringCtx<'db>, func_node: &SyntaxNode) -> Box<[PatId<'db>]> {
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

/// Lower named context parameters into the declaration's lexical scope.
/// Legacy unnamed context receivers have no named parameter binding.
pub fn lower_context_params<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> Box<[(PatId<'db>, vlie_item_tree::TypeRef)]> {
    let in_parameter_list = node
        .children()
        .filter(|child| child.kind() == SyntaxKind::KT_PARAM_LIST)
        .flat_map(|list| list.children());
    node.children()
        .chain(in_parameter_list)
        .filter(|child| child.kind() == SyntaxKind::KT_CONTEXT_RECEIVER_LIST)
        .flat_map(|list| list.children())
        .filter(|param| {
            param.kind() == SyntaxKind::KT_PARAM
                && param
                    .children_with_tokens()
                    .any(|child| child.kind() == SyntaxKind::COLON)
        })
        .filter_map(|param| {
            let ty = param
                .children()
                .find(|child| kind::is_kt_type(child.kind()))?;
            let anonymous = param.children_with_tokens().any(|child| {
                child
                    .as_token()
                    .is_some_and(|token| token.kind() == SyntaxKind::IDENT && token.text() == "_")
            });
            let pat = if anonymous {
                ctx.alloc_pat_with_ptr(Pat::Wild, &param)
            } else {
                alloc_param_binding_pat(ctx, &param)
            };
            Some((pat, kind::kt_type_ref(&ty)))
        })
        .collect()
}

/// Each parameter's own declared type — `Some` for a KT_PARAM's explicit
/// `: Type` (Kotlin requires this for a named function's parameters, unlike
/// a lambda literal's implicit-typed `x -> ...` form), `None` if absent.
/// One entry per parameter — see `lower_kt_fun_decl_as_lambda`'s doc
/// comment for why this must line up with `params.len()`.
pub(crate) fn lower_param_types(func_node: &SyntaxNode) -> Box<[Option<vlie_item_tree::TypeRef>]> {
    let Some(param_list) =
        child_node(func_node, SyntaxKind::KT_PARAM_LIST).and_then(KtParamList::cast)
    else {
        return Box::new([]);
    };
    param_list
        .params()
        .map(|p| kind::kt_type_after_colon(p.syntax()))
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// Allocate the binding and `Pat::Bind` for parameter `node` without
/// lowering any default-value expression.
pub(super) fn alloc_param_binding_pat<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> PatId<'db> {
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
    ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        node,
    )
}

/// Lower the parameter `node`, and its default value, which may read it and
/// the parameters before it, to [`LoweringCtx::param_defaults`]. A
/// constructor's `var` can be assigned in the class's initializers, which
/// name the property it declares.
pub(super) fn lower_param<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> PatId<'db> {
    let pat = alloc_param_binding_pat(ctx, node);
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
pub fn lower_function_body<'db>(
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
    // Only treat an ERROR child as a missing body when it appears in body
    // position (after the parameter list and any return type) and the
    // declaration is not header-only (`abstract`, `expect`, `external`, or
    // an interface member without `=` or `{`).
    if !is_header_only_fun(func_node)
        && let Some(error) = trailing_body_error(func_node)
    {
        return Some(ctx.alloc_expr_with_ptr(Expr::Missing, &error));
    }
    // No body marker at all — truly declaration-only (abstract / expect / etc.) or
    // CST mismatch. Return None.
    None
}

/// Whether `func_node` is a header-only declaration (`abstract`, `expect`,
/// `external`, or a member of an interface) that does not require a body.
fn is_header_only_fun(func_node: &SyntaxNode) -> bool {
    let has_header_only_mod =
        child_node(func_node, SyntaxKind::KT_MODIFIER_LIST).is_some_and(|modifiers| {
            modifiers
                .children_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .any(|token| matches!(token.text(), "abstract" | "expect" | "external"))
        });
    if has_header_only_mod {
        return true;
    }
    func_node
        .parent()
        .filter(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY)
        .and_then(|body| body.parent())
        .filter(|class| class.kind() == SyntaxKind::KT_CLASS_DECL)
        .is_some_and(|class| {
            class
                .children_with_tokens()
                .any(|child| child.kind() == SyntaxKind::KT_INTERFACE_KW)
        })
}

/// An `ERROR` direct child of `func_node` in body position (after its
/// parameter list and any declared return type).
fn trailing_body_error(func_node: &SyntaxNode) -> Option<SyntaxNode> {
    let mut past_params = false;
    let mut expecting_return_type = false;
    for child in func_node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_PARAM_LIST => {
                past_params = true;
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::R_PAREN => {
                past_params = true;
            }
            NodeOrToken::Token(t) if past_params && t.kind() == SyntaxKind::COLON => {
                expecting_return_type = true;
            }
            NodeOrToken::Node(n) if expecting_return_type && kind::is_kt_type(n.kind()) => {
                expecting_return_type = false;
            }
            NodeOrToken::Node(n)
                if past_params && !expecting_return_type && n.kind() == SyntaxKind::ERROR =>
            {
                return Some(n);
            }
            _ => {}
        }
    }
    None
}

// ── Block ─────────────────────────────────────────────────────────────────────

pub(super) fn lower_kt_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    driver::run_block(ctx, node)
}

/// Lower executable script statements in file scope. Declarations have their
/// own bodies and remain available through the script's file-level resolver.
pub fn lower_script_statements<'db>(ctx: &mut LoweringCtx<'db>, root: &SyntaxNode) -> ExprId<'db> {
    let mut stmts = Vec::new();
    let mut opened = 0usize;
    for child in root.children() {
        match child.kind() {
            SyntaxKind::KT_DESTRUCTURING_DECL => {
                super::annotations::lower_on_kotlin(ctx, &child);
                opened += driver::run_destructuring_decl(ctx, &child, &mut stmts);
            }
            SyntaxKind::KT_PROPERTY_DECL
                if child_node(&child, SyntaxKind::KT_DESTRUCTURING_DECL).is_some() =>
            {
                super::annotations::lower_on_kotlin(ctx, &child);
                opened += driver::run_destructuring_decl(ctx, &child, &mut stmts);
            }
            SyntaxKind::KT_ASSIGNMENT_STMT
            | SyntaxKind::KT_FOR_STMT
            | SyntaxKind::KT_WHILE_STMT
            | SyntaxKind::KT_DO_WHILE_STMT
            | SyntaxKind::KT_BLOCK
            | SyntaxKind::ERROR => {
                let expr = lower_stmt_or_expr(ctx, &child);
                stmts.push(ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), &child));
            }
            _ if vlie_parse_queries::ast::kotlin::KtExpr::cast(child.clone()).is_some() => {
                let expr = lower_stmt_or_expr(ctx, &child);
                stmts.push(ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), &child));
            }
            _ => {}
        }
    }
    for _ in 0..opened {
        ctx.pop_scope();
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
    driver::run_block_contents(ctx, node)
}

/// Whether the function `node` writes a return type after a `:`.
pub(super) fn states_return_type(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::COLON)
}

/// The end of the parameter list of the function `node`.
pub(super) fn param_list_end(node: &SyntaxNode) -> Option<rowan::TextSize> {
    child_node(node, SyntaxKind::KT_PARAM_LIST).map(|list| list.text_range().end())
}

/// The implicit return anchor of the declaration
/// `node`, which has an expression body when `has_expression_body`.
pub fn implicit_return_anchor(
    node: &SyntaxNode,
    has_expression_body: bool,
) -> Option<rowan::TextSize> {
    (node.kind() == SyntaxKind::KT_FUN_DECL && has_expression_body && !states_return_type(node))
        .then(|| param_list_end(node))
        .flatten()
}

/// The receiver type, type parameters, parameter defaults and `vararg` that
/// `node`, whose parameters are `params`, writes, if it writes any.
pub(super) fn function_signature<'db>(
    node: &SyntaxNode,
    params: &[PatId<'db>],
    context_params: Box<[(PatId<'db>, vlie_item_tree::TypeRef)]>,
    param_defaults: Vec<(PatId<'db>, ExprId<'db>)>,
) -> Option<Box<FunctionSignature<'db>>> {
    let receiver_type = child_node(node, SyntaxKind::KT_RECEIVER_TYPE)
        .and_then(|receiver| receiver.children().find(|c| kind::is_kt_type(c.kind())))
        .map(|t| kind::kt_type_ref(&t));
    let type_params = child_node(node, SyntaxKind::KT_TYPE_PARAM_LIST)
        .map(|list| vlie_item_tree::kotlin_type_params(&list))
        .unwrap_or_default();
    let vararg = child_node(node, SyntaxKind::KT_PARAM_LIST)
        .and_then(KtParamList::cast)
        .and_then(|list| list.params().position(|param| is_vararg(param.syntax())))
        .and_then(|index| params.get(index).copied());
    if receiver_type.is_none()
        && context_params.is_empty()
        && type_params.is_empty()
        && param_defaults.is_empty()
        && vararg.is_none()
    {
        return None;
    }
    let type_params = match child_node(node, SyntaxKind::KT_TYPE_CONSTRAINT_LIST) {
        Some(list) => vlie_item_tree::kotlin_merge_where_constraints(type_params.into_vec(), &list)
            .into_boxed_slice(),
        None => type_params,
    };
    Some(Box::new(FunctionSignature {
        receiver_type,
        context_params,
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
    driver::run_stmt_or_expr(ctx, node)
}

// ── Local declarations ────────────────────────────────────────────────────────

/// The initializer of the property `decl`, the expression after its `=` or
/// after its explicit backing field's. An accessor's own `=` is inside the
/// accessor.
pub(super) fn property_initializer_node(decl: &SyntaxNode) -> Option<SyntaxNode> {
    if let Some(field) = child_node(decl, SyntaxKind::KT_BACKING_FIELD) {
        return field
            .children_with_tokens()
            .skip_while(|c| c.kind() != SyntaxKind::EQ)
            .find_map(|c| c.into_node());
    }
    decl.children().find(|c| {
        !matches!(
            c.kind(),
            SyntaxKind::KT_MODIFIER_LIST
                | SyntaxKind::KT_NAME
                | SyntaxKind::KT_GETTER
                | SyntaxKind::KT_SETTER
                | SyntaxKind::KT_PROPERTY_DELEGATE
                | SyntaxKind::KT_RECEIVER_TYPE
                | SyntaxKind::KT_TYPE_CONSTRAINT_LIST
                | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
                | SyntaxKind::KT_ANNOTATION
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
    driver::run_property_decl(ctx, node, stmts)
}

/// Whether the property `decl` has the modifier `lateinit`.
pub(super) fn is_lateinit(decl: &SyntaxNode) -> bool {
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

/// The delegate expression inside a `KT_PROPERTY_DELEGATE` (`by <expr>`) — its
/// first non-token child (skipping the `by` soft-keyword token itself).
pub(super) fn delegate_expr_node(property_delegate: &SyntaxNode) -> Option<SyntaxNode> {
    property_delegate.children().next()
}

/// The value a destructuring declaration takes apart. It is evaluated once,
/// into `binding`, and every component reads that.
pub(super) struct Destructured<'db> {
    pub(super) binding: BindingId<'db>,
    /// The source expression that gives the value, where a component call the
    /// value doesn't have is reported.
    pub(super) site: Option<SyntaxNode>,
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
    match &value.site {
        Some(site) => ctx.alloc_expr_reported_at(access, site),
        None => ctx.alloc_expr(access, None),
    }
}

/// Retain the receiving temporary and lexical scope for an ignored
/// destructuring position, without lowering a component call or a binding.
fn lower_ignored_component<'db>(
    ctx: &mut LoweringCtx<'db>,
    value: &Destructured<'db>,
    index: usize,
    range: TextRange,
    stmts: &mut Vec<StmtId<'db>>,
) {
    let receiver = ctx.alloc_expr(Expr::LocalRef(value.binding), None);
    ctx.source_map
        .ignored_component_sites
        .push(crate::source_map::IgnoredComponentSite {
            receiver,
            name: smol_str::format_smolstr!("component{}", index + 1),
            range,
        });
    // Reading the temporary has no effect on the already evaluated value.
    // It supplies the wildcard's receiver type to opt-in type observations.
    let pat = ctx.alloc_pat(Pat::Wild, None);
    stmts.push(ctx.alloc_stmt(
        Stmt::Let {
            pat,
            type_ref: None,
            initializer: Some(receiver),
            delegate: None,
            is_mutable: false,
        },
        None,
    ));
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
                    .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
            }
            rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::IDENT => Some(
                SmolStr::new(vlie_parse_queries::identifier_name(token.text())),
            ),
            _ => None,
        });
    let Some(binding_name) = names.next() else {
        return;
    };

    // An untyped wildcard creates no component call. A typed wildcard
    // still constrains the component's type.
    let type_ref = kind::kt_type_after_colon(component);
    let selected_name = names.next();
    if binding_name == "_" && type_ref.is_none() {
        if selected_name.is_none()
            && let (Some(value), Some(range)) = (destructured, node_ident_range(component))
        {
            lower_ignored_component(ctx, value, index, range, stmts);
        }
        return;
    }

    let is_mutable = declaration_is_mutable
        || component.descendants_with_tokens().any(|child| {
            matches!(child, rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::KT_VAR_KW)
        });
    let pattern = if binding_name == "_" {
        Pat::Wild
    } else {
        let binding = ctx.alloc_binding(
            Binding {
                name: binding_name,
                is_mutable,
                annotations: Box::new([]),
            },
            Some(ptr_of(component)),
            node_ident_range(component),
        );
        Pat::Bind {
            binding,
            subpat: None,
        }
    };
    let pat = ctx.alloc_pat_with_ptr(pattern, component);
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
            type_ref,
            initializer: value,
            delegate: None,
            is_mutable,
        },
        component,
    ));
}
