// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive helpers for Kotlin lambda parameters, anonymous classes, and
//! generic type operands.

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::super::super::{LoweringCtx, child_node, node_ident_range, node_ident_text, ptr_of};
use super::super::kind::{kt_type_after_colon, kt_type_args};
use super::super::{Destructured, lower_kt_destructuring_component};
use crate::{Binding, Expr, ExprId, Pat, PatId, StmtId};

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

    let binding = ctx.alloc_synthetic_binding_with_ptr(
        Binding {
            name: smol_str::format_smolstr!("$destructured{index}"),
            is_mutable: false,
            annotations: Box::new([]),
        },
        ptr_of(&destr),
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
    for (index, component) in destr
        .children()
        .filter(|child| child.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        .enumerate()
    {
        lower_kt_destructuring_component(ctx, &component, Some(&value), index, false, pre_stmts);
    }
    (pat, kt_type_after_colon(node))
}

/// Lower the creation at `node` of an instance of an anonymous class with
/// the body `class_body`: an enum entry with a body.
pub(crate) fn lower_anonymous_class<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    class_body: &SyntaxNode,
    base_type: TypeRef,
    args: Option<&SyntaxNode>,
) -> ExprId<'db> {
    let (args, _) = super::lower_value_args(ctx, args);
    ctx.record_unlowered_capture_names(class_body);
    let (methods, bodies) = super::super::members::inner_bodies(node, Some(class_body));
    let anon_index = ctx.anonymous_classes.len() as u32;
    let anonymous_type_id = ctx.alloc_anonymous_class(
        base_type.clone(),
        Box::new([]),
        false,
        node,
        methods,
        bodies,
    );
    let ann_args =
        super::super::members::register_member_types(ctx, class_body, None, Some(anon_index));
    if !ann_args.is_empty() {
        let values = super::super::driver::run_annotation_args(ctx, ann_args);
        ctx.annotation_values.extend(values);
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
        if !super::bare_type_argument_call(&cur) {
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
