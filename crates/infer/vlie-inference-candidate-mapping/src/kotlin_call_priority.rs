// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Low priority in overload resolution: a declaration that a call means only
//! where no other one applies, on any level of the scope tower.

use std::cell::Cell;

use vlie_name_resolution::ResolvedName;
use vlie_salsa::DeclOrigin;

use vlie_inference_candidate_preparation::bare_call_receiver_selection::Names;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_overload_applicability::receiver_reachability::Reached;

type Accepts<'a, 'db> = &'a dyn Fn(&Reached<'db>) -> bool;

/// The declarations of the nearest scope level with one that `accepts`
/// takes, where `search` walks the levels for a given condition. A level
/// whose only such declarations have low priority is passed over for a
/// farther one, unless there is none.
pub fn by_priority<'db>(
    ctx: &InferenceContext<'db>,
    accepts: Accepts<'_, 'db>,
    search: &dyn Fn(Accepts<'_, 'db>) -> Names<'db>,
) -> Names<'db> {
    let passed_over = Cell::new(false);
    let names = search(&|name| {
        accepts(name) && {
            let low = has_low_priority(ctx, name);
            passed_over.set(passed_over.get() || low);
            !low
        }
    });
    if names.is_empty() && passed_over.get() {
        search(accepts)
    } else {
        names
    }
}

/// Whether the declaration `name` is annotated
/// `kotlin.internal.LowPriorityInOverloadResolution`: one that a call means
/// only where no other declaration applies, in its scope level or in a
/// farther one.
pub fn has_low_priority<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    has_annotation(
        ctx,
        name,
        vlie_declaration_index::has_low_priority_in_overload_resolution,
    )
}

/// Has lambda return resolution.
pub fn has_lambda_return_resolution<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    has_annotation(
        ctx,
        name,
        vlie_declaration_index::has_overload_resolution_by_lambda_return_type,
    )
}

fn has_annotation<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    matches: fn(
        &dyn vlie_salsa::Db,
        Option<vlie_core::FileId>,
        &[vlie_item_tree::Annotation],
    ) -> bool,
) -> bool {
    let db = ctx.db;
    let Some((owner, index)) = vlie_inference_context::utils::called_member(ctx, name) else {
        return false;
    };
    if let Some((file, function)) = vlie_inference_context::utils::source_function(ctx, name) {
        return matches(db, Some(file), &function.annotations);
    }
    if let DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } = owner.origin(db) {
        let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) else {
            return false;
        };
        let annotations = match members.get(index as usize) {
            Some(vlie_item_tree::MemberItem::Method(method)) => &method.annotations,
            Some(vlie_item_tree::MemberItem::Constructor(constructor)) => &constructor.annotations,
            _ => return false,
        };
        return matches(db, Some(file), annotations);
    }
    let Some(member) = ctx.type_decl(owner).member(db, index) else {
        return false;
    };
    let source = match owner.origin(db) {
        DeclOrigin::Source(file) => Some(file),
        _ => None,
    };
    matches(db, source, &member.annotations)
}
