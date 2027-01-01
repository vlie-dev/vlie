// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Kotlin callable reference can mean once a refactoring changes the
//! signatures of methods.

use vlie_hir::MemberId;
use vlie_types::Nullability;

use crate::context::InferenceContext;
use crate::walk::candidate::{Candidate, Receiver, Site};
use crate::walk::new_overload::ReferencedAfter;
use crate::walk::receivers::class_with_members_of;

use super::candidates::{
    CallableKind, RefCandidate, RefSite, declared_candidates, from_function_candidate,
};

/// Put the overloads that a change adds among `candidates`, the declarations
/// that the reference at `site` can mean, and leave out the methods they
/// replace.
pub(super) fn add_new_overloads<'db>(
    ctx: &InferenceContext<'db>,
    site: &RefSite<'_, 'db>,
    candidates: &mut Vec<RefCandidate<'db>>,
) {
    let is_member = |candidate: &&RefCandidate<'db>| !candidate.is_extension;
    let Some(first) = candidates.iter().find(is_member).cloned() else {
        return;
    };
    let members: Vec<_> = candidates
        .iter()
        .filter(is_member)
        .filter_map(|candidate| candidate.member)
        .map(|(owner, index)| MemberId::new(owner, index))
        .collect();
    let Some(&MemberId { owner, .. }) = members.first() else {
        return;
    };
    let class = if site.receiver.is_some() || site.type_ref.is_some() {
        crate::walk::func::method_ref_qualifier(ctx, site.expr_id, site.resolved_receiver)
            .map(|(ty, _)| super::peel_alias(ctx.db, ty))
    } else {
        crate::walk::receivers::implicit_receivers(ctx, site.expr_id)
            .into_iter()
            .find(|&ty| class_with_members_of(ctx, ty, owner).is_some())
    };
    let class = class.unwrap_or_else(|| {
        crate::supertypes::erased_class_type(ctx.db, ctx.view, owner, Nullability::NotNull)
    });
    let Some(after) = ReferencedAfter::of(ctx, site.method_name, class, &members) else {
        return;
    };
    if let Some(name) = after.renamed {
        let renamed = RefSite {
            method_name: name,
            ..*site
        };
        candidates.extend(declared_candidates(ctx, &renamed).candidates);
    }
    if let Some(changes) = &ctx.changed_signatures {
        candidates.retain(|candidate| {
            candidate.member.is_none_or(|(owner, index)| {
                !changes.followed.contains(&MemberId::new(owner, index))
            })
        });
    }
    for overload in after.overloads {
        let at = Site::Receiver(Receiver::written(class));
        let Some(new) = Candidate::new_overload(ctx, overload, at) else {
            continue;
        };
        let (value_params, varargs) = (new.params.clone(), new.varargs);
        let template = if first.kind == CallableKind::Constructor {
            first.clone()
        } else {
            let receiver = first.receiver_param;
            from_function_candidate(ctx, new, receiver, None, first.kind, false)
        };
        candidates.push(RefCandidate {
            member: Some((overload.member.owner, overload.member.index)),
            value_params,
            varargs,
            param_meta: None,
            vararg_is_element: false,
            ..template
        });
    }
}
