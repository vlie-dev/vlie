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
use vlie_hir::{Expr, ExprId, FunctionLoc};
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
