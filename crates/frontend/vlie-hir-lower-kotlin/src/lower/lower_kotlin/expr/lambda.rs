// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive helpers for Kotlin lambda parameters, anonymous classes, and
//! generic type operands.

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::super::super::{LoweringCtx, child_node, node_ident_range, node_ident_text, ptr_of};
use super::super::kind::{is_kt_type, kt_type_after_colon, kt_type_args, kt_type_ref};
use super::super::{
    Destructured, destructured_component, lower_ignored_component, lower_kt_destructuring_component,
};
use crate::source_map::CstPtr;
use crate::{Binding, ConventionSiteKind, Expr, ExprId, Pat, PatId, Stmt, StmtId};

/// Lower one `KT_LAMBDA_PARAM`. A destructuring lambda parameter (`(a, b)`,
/// `[a, b]`, or name-based forms) binds a synthetic anonymous parameter and
/// pushes one `Stmt::Let` per component into `pre_stmts`.
pub(in crate::lower::lower_kotlin) fn lower_kt_lambda_param<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    index: usize,
    pre_stmts: &mut Vec<StmtId<'db>>,
) -> (PatId<'db>, Option<TypeRef>) {
    let Some(destr) = child_node(node, SyntaxKind::KT_DESTRUCTURING_DECL) else {
        let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
        let binding = ctx.alloc_binding(
            Binding {
                name,
                is_mutable: false,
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
        return (pat, kt_type_after_colon(node));
    };

    let binding = ctx.alloc_binding(
        Binding {
            name: smol_str::format_smolstr!("$destructured{index}"),
            is_mutable: false,
            annotations: Box::new([]),
        },
        Some(ptr_of(&destr)),
        None,
    );
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        &destr,
    );
    let value = Destructured {
        binding,
        site: None,
    };
    lower_kt_lambda_destructuring_components(ctx, &destr, &value, pre_stmts);
    (pat, None)
}

fn lower_kt_lambda_destructuring_components<'db>(
    ctx: &mut LoweringCtx<'db>,
    destr: &SyntaxNode,
    value: &Destructured<'db>,
    stmts: &mut Vec<StmtId<'db>>,
) {
    let mut components = destr
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        .peekable();
    if components.peek().is_none() {
        let tokens: Vec<_> = destr
            .children_with_tokens()
            .filter(|element| {
                !element.kind().is_trivia()
                    && !matches!(
                        element.kind(),
                        SyntaxKind::L_PAREN
                            | SyntaxKind::L_BRACKET
                            | SyntaxKind::R_PAREN
                            | SyntaxKind::R_BRACKET
                    )
            })
            .collect();
        for (index, group) in tokens
            .split(|element| element.kind() == SyntaxKind::COMMA)
            .filter(|group| !group.is_empty())
            .enumerate()
        {
            lower_lambda_destructuring_component(ctx, group, index, value, stmts);
        }
        return;
    }
    for (index, component) in components.enumerate() {
        lower_kt_destructuring_component(ctx, &component, Some(value), index, false, stmts);
    }
}

fn lower_lambda_destructuring_component<'db>(
    ctx: &mut LoweringCtx<'db>,
    group: &[rowan::NodeOrToken<SyntaxNode, vlie_parse_queries::SyntaxToken>],
    index: usize,
    value: &Destructured<'db>,
    stmts: &mut Vec<StmtId<'db>>,
) {
    let mut idents = group.iter().filter_map(|e| match e {
        rowan::NodeOrToken::Node(n)
            if matches!(n.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF) =>
        {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| {
                    (
                        SmolStr::new(vlie_parse_queries::identifier_name(t.text())),
                        t.text_range(),
                    )
                })
        }
        rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some((
            SmolStr::new(vlie_parse_queries::identifier_name(t.text())),
            t.text_range(),
        )),
        _ => None,
    });
    let Some((binding_name, binding_range)) = idents.next() else {
        return;
    };
    let selected_name = idents.next().map(|(name, _)| name);
    let is_mutable = group.iter().any(|e| match e {
        rowan::NodeOrToken::Token(t) => t.kind() == SyntaxKind::KT_VAR_KW,
        rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_MODIFIER_LIST => n
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_VAR_KW),
        rowan::NodeOrToken::Node(_) => false,
    });
    let type_ref = group.iter().enumerate().find_map(|(i, e)| {
        if !matches!(e, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON) {
            return None;
        }
        match group.get(i + 1) {
            Some(rowan::NodeOrToken::Node(n)) if is_kt_type(n.kind()) => Some(kt_type_ref(n)),
            _ => None,
        }
    });
    if binding_name == "_" && type_ref.is_none() {
        if selected_name.is_none() {
            lower_ignored_component(ctx, value, index, binding_range, stmts);
        }
        return;
    }

    let binding_ptr = CstPtr::new(binding_range, SyntaxKind::IDENT);
    let pattern = if binding_name == "_" {
        Pat::Wild
    } else {
        let binding = ctx.alloc_binding(
            Binding {
                name: binding_name,
                is_mutable,
                annotations: Box::new([]),
            },
            Some(binding_ptr.clone()),
            Some(binding_range),
        );
        Pat::Bind {
            binding,
            subpat: None,
        }
    };
    let pat = ctx.alloc_pat(pattern, Some(binding_ptr.clone()));
    let access = destructured_component(ctx, value, index, selected_name);
    if matches!(ctx.exprs[access], Expr::Call { .. }) {
        ctx.record_convention_site(access, binding_range, ConventionSiteKind::Unnamed);
    }
    stmts.push(ctx.alloc_stmt(
        Stmt::Let {
            pat,
            type_ref,
            initializer: Some(access),
            delegate: None,
            is_mutable,
        },
        Some(binding_ptr),
    ));
}

/// Lower the creation at `node` of an instance of an anonymous class with
/// the body `class_body`: an enum entry with a body.
pub(crate) fn lower_anonymous_class<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    class_body: Option<&SyntaxNode>,
    base_type: TypeRef,
    other_supertypes: Box<[TypeRef]>,
    args: Option<&SyntaxNode>,
) -> ExprId<'db> {
    let (args, _) = super::lower_value_args(ctx, args);
    if let Some(class_body) = class_body {
        ctx.record_unlowered_capture_names(class_body);
    }
    let (methods, bodies) = super::super::members::inner_bodies(node, class_body);
    let anon_index = ctx.anonymous_classes.len() as u32;
    let anonymous_type_id = ctx.alloc_anonymous_class(
        base_type.clone(),
        other_supertypes,
        false,
        node,
        methods,
        bodies,
    );
    if let Some(class_body) = class_body {
        let ann_args =
            super::super::members::register_member_types(ctx, class_body, None, Some(anon_index));
        if !ann_args.is_empty() {
            let values = super::super::driver::run_annotation_args(ctx, ann_args);
            ctx.annotation_values.extend(values);
        }
    }
    ctx.alloc_expr_with_ptr(
        Expr::NewAnonymous {
            base_type,
            args: args.into_boxed_slice(),
            type_args: Box::new([]),
            anonymous_type_id,
            outer: None,
        },
        node,
    )
}

/// The type `Array<Int>` names in `Array<Int>::class` or `Array<Int>::size`.
/// The parser reads the operand as an expression, where a name with type
/// arguments and no call's parentheses is a call node.
pub(in crate::lower::lower_kotlin) fn generic_type_operand(node: &SyntaxNode) -> Option<TypeRef> {
    let mut cur = node.clone();
    loop {
        let is_call = child_node(&cur, SyntaxKind::KT_VALUE_ARG_LIST).is_some()
            || child_node(&cur, SyntaxKind::KT_LAMBDA_EXPR).is_some();
        if cur.kind() != SyntaxKind::KT_CALL_EXPR || is_call {
            return None;
        }
        let callee = cur.children().next()?;
        if callee.kind() == SyntaxKind::KT_CALL_EXPR {
            cur = callee;
            continue;
        }
        let mut named = named_type_operand(&callee)?;
        if let TypeRef::Named { type_args, .. } = &mut named {
            *type_args = kt_type_args(&cur).into_boxed_slice();
        }
        return Some(named);
    }
}

/// A name or qualified name in an expression-shaped type operand.
pub(in crate::lower::lower_kotlin) fn named_type_operand(node: &SyntaxNode) -> Option<TypeRef> {
    let mut path = Vec::new();
    let mut callee = node.clone();
    while callee.kind() == SyntaxKind::KT_DOT_EXPR {
        path.push(node_ident_text(&callee)?);
        callee = callee.children().next()?;
    }
    if callee.kind() != SyntaxKind::KT_NAME_EXPR {
        return None;
    }
    path.push(node_ident_text(&callee)?);
    let mut path = path
        .iter()
        .rev()
        .map(|n| vlie_item_tree::Name::new(n.as_str()));
    let name = path.next_back()?;
    Some(TypeRef::named(path.collect::<Box<[_]>>(), name))
}
