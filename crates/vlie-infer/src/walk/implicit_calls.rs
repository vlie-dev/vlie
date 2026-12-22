// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin calls of a body whose chosen callee has an omitted return type.
//!
//! The implicit-return graph decides which of those types depend on a
//! cycle; K10001 reports at each call that reads such a type, as kotlinc's
//! `RECURSION_IN_IMPLICIT_TYPES` does. This pass runs once the call
//! resolutions are complete, so the recorded calls are a function of the
//! body alone and not of the order the walk met them in.

use rustc_hash::FxHashMap;
use vlie_common::Language;
use vlie_def::{Item, MemberItem};
use vlie_hir::{BindingId, Expr, ExprId, FunctionLoc, Pat, Stmt};
use vlie_resolve::{Namespace, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};

use crate::context::InferenceContext;

/// Record, for each call of a Kotlin body, the callee whose return type the
/// source omits.
pub(crate) fn record_implicit_return_calls(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language == Language::Java {
        return;
    }
    let calls: Vec<(ExprId<'_>, (TypeId<'_>, u32))> = ctx
        .in_progress
        .call_resolutions
        .iter()
        .filter_map(|(call, resolved)| Some((call, (*resolved)?)))
        .collect();
    // The call a `?.` guards is lowered without a source node of its own,
    // so the whole safe call stands for it.
    let safe_calls: FxHashMap<ExprId<'_>, ExprId<'_>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::SafeCall { call, .. } => Some((*call, id)),
            _ => None,
        })
        .collect();
    for (call, (owner, member_index)) in calls {
        if let Some(callee) = implicit_return_callee(ctx, owner, member_index) {
            let site = safe_calls.get(&call).copied().unwrap_or(call);
            ctx.implicit_return_calls.insert(site, callee);
        }
    }
    record_local_fun_calls(ctx, &safe_calls);
}

/// Record each call of a local `fun` whose omitted return type is the result
/// of a recorded call, with that call's callee. A local function is no
/// declaration of the implicit-return graph, so its type depends on a cycle
/// exactly when the call that gives it does.
fn record_local_fun_calls<'db>(
    ctx: &mut InferenceContext<'db>,
    safe_calls: &FxHashMap<ExprId<'db>, ExprId<'db>>,
) {
    let body = &ctx.bwsm.body;
    // The binding of each such function, with the expression that is its body.
    let funs: FxHashMap<BindingId<'db>, ExprId<'db>> = body
        .stmts
        .iter()
        .filter_map(|(_, stmt)| {
            let Stmt::Let {
                pat,
                initializer: Some(initializer),
                ..
            } = stmt
            else {
                return None;
            };
            if !ctx
                .bwsm
                .source_map
                .implicit_return_funs
                .contains(initializer)
            {
                return None;
            }
            match (&body.pats[*pat], &body.exprs[*initializer]) {
                (Pat::Bind { binding, .. }, Expr::Lambda { body, .. }) => Some((*binding, *body)),
                _ => None,
            }
        })
        .collect();
    if funs.is_empty() {
        return;
    }
    // The calls of those functions, each with the site of its function's body.
    let calls: Vec<(ExprId<'db>, ExprId<'db>)> = body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            let Expr::Call {
                receiver: None,
                method_name,
                ..
            } = expr
            else {
                return None;
            };
            let scope = ctx.bwsm.scopes.expr_scopes.get(&id).copied()?;
            let found = vlie_resolve::resolve_name_in_body(
                ctx.db,
                ctx.fim(),
                ctx.func,
                &ctx.bwsm,
                scope,
                method_name,
                Namespace::Value,
                &crate::InferredSupertypes,
            );
            let Some(ResolvedName::Local(binding)) = found.first() else {
                return None;
            };
            let value = *funs.get(binding)?;
            let value = safe_calls.get(&value).copied().unwrap_or(value);
            Some((id, value))
        })
        .collect();
    // A local function can give another its type, so repeat until none is new.
    let mut changed = true;
    while changed {
        changed = false;
        for &(call, value) in &calls {
            if ctx.implicit_return_calls.contains_key(&call) {
                continue;
            }
            if let Some(&callee) = ctx.implicit_return_calls.get(&value) {
                ctx.implicit_return_calls.insert(call, callee);
                changed = true;
            }
        }
    }
}

/// The Kotlin function the member at `member_index` of `owner` is, when it is
/// declared in source with an expression body and no return type.
fn implicit_return_callee<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<FunctionLoc<'db>> {
    let DeclOrigin::Source(file_id) = owner.origin(ctx.db) else {
        return None;
    };
    let sf = ctx.db.lookup_file(file_id)?;
    if sf.language(ctx.db) == Language::Java {
        return None;
    }
    let tree = ctx.declarations(sf);
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        return match tree.items.get(member_index as usize)? {
            Item::Function(f) if f.return_type.is_none() && f.has_expression_body => {
                Some(FunctionLoc::of_member(
                    ctx.db,
                    file_id,
                    vlie_def::ItemLoc::top_level(member_index),
                    0,
                ))
            }
            _ => None,
        };
    }
    let loc = vlie_def::locate_class_path(tree, &owner.fqn(ctx.db).class_path)?;
    let cls = vlie_def::navigate_class_item(tree, &loc)?;
    match cls.members.get(member_index as usize)? {
        MemberItem::Method(m) if m.return_type.is_none() && m.has_expression_body => {
            Some(ctx.declared_member_function(sf, &loc, member_index))
        }
        _ => None,
    }
}
