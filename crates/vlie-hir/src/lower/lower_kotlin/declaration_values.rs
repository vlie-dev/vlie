// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bodies of the expressions a Kotlin declaration writes beside its own
//! body: the default values its parameters give
//! ([`crate::BodyOwner::ParameterDefaults`]) and the accessors a property
//! writes ([`crate::BodyOwner::Accessors`]). Each lowers to one block whose
//! statements are those expressions, in source order, so inference reads
//! what each calls as it reads a function body's calls.

use std::sync::Arc;

use vlie_common::{Language, SyntaxKind};
use vlie_def::{FileAstId, Item, ItemLoc, ItemTree, MemberItem};
use vlie_parser::SyntaxNode;

use super::{expr, lower_function_body, lower_param, lower_params};
use crate::lower::LoweringCtx;
use crate::scopes::ScopeKind;
use crate::{Body, BodyWithSourceMap, Expr, ExprId, FunctionLoc, PatId, Stmt, StmtId};

/// What a body of [`lower`] holds of its declaration.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DeclarationValues {
    /// The default values of a function's or constructor's parameters.
    ParameterDefaults,
    /// The bodies of a property's accessors.
    Accessors,
}

/// Lower the `values` of member `index` of the Kotlin class `item_loc`
/// names, or of the top-level declaration it names when `index` is 0, into
/// `func`'s body. `None`, for the empty body, when the declaration is no
/// Kotlin function, constructor or property, or writes none of them.
pub(crate) fn lower<'db>(
    mut ctx: LoweringCtx<'db>,
    cst_root: &SyntaxNode,
    tree: &ItemTree,
    item_loc: &ItemLoc,
    index: u32,
    values: DeclarationValues,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    let ast_id = declaration_ast_id(tree, item_loc, index)?;
    let node = vlie_def::declaration_node(cst_root, ast_id, Language::Kotlin)?;
    let (params, body_expr) = match values {
        DeclarationValues::ParameterDefaults => parameter_defaults(&mut ctx, &node),
        DeclarationValues::Accessors => accessors(&mut ctx, &node),
    };
    let body_expr = body_expr?;
    let scopes = ctx.take_scopes();
    Some(Arc::new(BodyWithSourceMap {
        body: Body {
            exprs: ctx.exprs,
            pats: ctx.pats,
            stmts: ctx.stmts,
            bindings: ctx.bindings,
            labels: ctx.labels,
            params,
            body_expr: Some(body_expr),
            anonymous_classes: ctx.anonymous_classes.into_boxed_slice(),
            local_classes: ctx.local_classes.into_boxed_slice(),
            for_update_exprs: ctx.for_update_exprs.into_boxed_slice(),
            loop_condition_tests: ctx.loop_condition_tests.into_boxed_slice(),
            do_while_loops: ctx.do_while_loops.into_boxed_slice(),
            statement_exprs: ctx.statement_exprs.into_boxed_slice(),
        },
        source_map: ctx.source_map,
        scopes,
    }))
}

/// The declaration member `index` of the class `item_loc` names is, or the
/// top-level function or property `item_loc` names when `index` is 0.
fn declaration_ast_id(tree: &ItemTree, item_loc: &ItemLoc, index: u32) -> Option<FileAstId> {
    let members = if item_loc.nesting.is_empty() {
        match tree.items.get(item_loc.top_level as usize)? {
            Item::Class(class) => &class.members,
            Item::Function(function) if index == 0 => return Some(function.ast_id),
            Item::Property(property) if index == 0 => return Some(property.ast_id),
            _ => return None,
        }
    } else {
        &vlie_def::navigate_class_item(tree, item_loc)?.members
    };
    match members.get(index as usize)? {
        MemberItem::Method(function) => Some(function.ast_id),
        MemberItem::Constructor(constructor) => Some(constructor.ast_id),
        MemberItem::Property(property) => Some(property.ast_id),
        _ => None,
    }
}

/// The parameters of the function or constructor `node`, bound so a
/// default value can read an earlier one, and a block of the default value
/// each parameter writes; no block when none writes one.
fn parameter_defaults<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> (Box<[PatId<'db>]>, Option<ExprId<'db>>) {
    let nodes = vlie_def::decl_syntax::parameter_nodes(node, Language::Kotlin);
    let params = nodes.iter().map(|p| lower_param(ctx, p)).collect();
    let stmts: Vec<StmtId<'db>> = nodes
        .iter()
        .filter_map(|param| vlie_def::decl_syntax::default_value_node(param, Language::Kotlin))
        .map(|value| {
            let value_expr = expr::lower_expr(ctx, &value);
            ctx.alloc_stmt_with_ptr(Stmt::Expr(value_expr), &value)
        })
        .collect();
    (params, values_block(ctx, stmts))
}

/// The parameter of the setter of the property `node`, and a block of the
/// body each accessor writes, the getter's and the setter's in source
/// order, each lowered in a scope of its own; no block when neither writes
/// one.
fn accessors<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> (Box<[PatId<'db>]>, Option<ExprId<'db>>) {
    let mut params: Box<[PatId<'db>]> = Box::new([]);
    let mut stmts: Vec<StmtId<'db>> = Vec::new();
    for accessor in node
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
    {
        // The setter's parameter is in scope in the setter alone.
        ctx.push_scope(ScopeKind::Block);
        if accessor.kind() == SyntaxKind::KT_SETTER {
            params = lower_params(ctx, &accessor);
        }
        let has_expression_body = accessor
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::EQ);
        if let Some(body) = lower_function_body(ctx, &accessor, has_expression_body) {
            stmts.push(ctx.alloc_stmt_with_ptr(Stmt::Expr(body), &accessor));
        }
        ctx.pop_scope();
    }
    (params, values_block(ctx, stmts))
}

/// The block of `stmts`, which no source node spans; `None` when empty.
fn values_block<'db>(ctx: &mut LoweringCtx<'db>, stmts: Vec<StmtId<'db>>) -> Option<ExprId<'db>> {
    if stmts.is_empty() {
        return None;
    }
    Some(ctx.alloc_expr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        None,
    ))
}

/// The bodies of the default values and accessors a Kotlin file's
/// declarations write, which [`crate::file_kotlin_declaration_values`]
/// lists: one per function or constructor of which a parameter writes a
/// default value, and one per property that writes an accessor with a body.
pub(crate) fn declaration_value_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    fn class_members<'db>(
        db: &'db dyn vlie_salsa::Db,
        file_id: vlie_salsa::FileId,
        members: &[MemberItem],
        loc: &ItemLoc,
        out: &mut Vec<FunctionLoc<'db>>,
    ) {
        for (index, member) in members.iter().enumerate() {
            let index = index as u32;
            match member {
                MemberItem::Method(function) if writes_defaults(&function.params) => out.push(
                    FunctionLoc::parameter_defaults(db, file_id, loc.clone(), index),
                ),
                MemberItem::Constructor(constructor) if writes_defaults(&constructor.params) => {
                    out.push(FunctionLoc::parameter_defaults(
                        db,
                        file_id,
                        loc.clone(),
                        index,
                    ));
                }
                MemberItem::Property(property) if writes_accessor(property) => {
                    out.push(FunctionLoc::accessors(db, file_id, loc.clone(), index));
                }
                MemberItem::Nested(inner) => {
                    let inner_loc = loc.clone().nested(index);
                    class_members(db, file_id, &inner.members, &inner_loc, out);
                }
                _ => {}
            }
        }
    }
    let tree = vlie_def::queries::item_tree(db, file);
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    for (top, item) in tree.items.iter().enumerate() {
        let loc = ItemLoc::top_level(top as u32);
        match item {
            Item::Class(class) => class_members(db, file_id, &class.members, &loc, &mut out),
            Item::Function(function) if writes_defaults(&function.params) => {
                out.push(FunctionLoc::parameter_defaults(db, file_id, loc, 0));
            }
            Item::Property(property) if writes_accessor(property) => {
                out.push(FunctionLoc::accessors(db, file_id, loc, 0));
            }
            _ => {}
        }
    }
    out
}

/// Whether a parameter of `params` writes a default value, which an
/// inherited default doesn't.
fn writes_defaults(params: &[vlie_def::ParamItem]) -> bool {
    params.iter().any(|p| p.has_default)
}

/// Whether `property` writes an accessor with a body.
fn writes_accessor(property: &vlie_def::PropertyItem) -> bool {
    property.accessors.iter().any(|a| a.has_body)
}
