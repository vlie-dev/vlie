// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Low priority in overload resolution: a declaration that a call means only
//! where no other one applies, on any level of the scope tower.

use std::cell::Cell;

use vlie_resolve::ResolvedName;
use vlie_salsa::DeclOrigin;

use crate::context::InferenceContext;
use crate::walk::bare_call::Names;
use crate::walk::receivers::Reached;

type Accepts<'a, 'db> = &'a dyn Fn(&Reached<'db>) -> bool;

/// The declarations of the nearest scope level with one that `accepts`
/// takes, where `search` walks the levels for a given condition. A level
/// whose only such declarations have low priority is passed over for a
/// farther one, unless there is none.
pub(in crate::walk) fn by_priority<'db>(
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
pub(in crate::walk) fn has_low_priority<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    has_annotation(ctx, name, vlie_def::has_low_priority_in_overload_resolution)
}

pub(in crate::walk) fn has_lambda_return_resolution<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    has_annotation(
        ctx,
        name,
        vlie_def::has_overload_resolution_by_lambda_return_type,
    )
}

fn has_annotation<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    matches: fn(&dyn vlie_salsa::Db, Option<vlie_common::FileId>, &[vlie_def::Annotation]) -> bool,
) -> bool {
    let db = ctx.db;
    let Some((owner, index)) = crate::walk::call::called_member(ctx, name) else {
        return false;
    };
    if let Some((file, function)) = crate::walk::extension::source_function(ctx, name) {
        return matches(db, Some(file), &function.annotations);
    }
    if let DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } = owner.origin(db) {
        let Some(members) = vlie_hir::local_or_anon_members(db, owner) else {
            return false;
        };
        let annotations = match members.get(index as usize) {
            Some(vlie_def::MemberItem::Method(method)) => &method.annotations,
            Some(vlie_def::MemberItem::Constructor(constructor)) => &constructor.annotations,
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
