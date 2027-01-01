// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines whether an added overload changes the declarations reached by existing calls.

use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::MemberId;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::NewOverload;
use vlie_inference_receiver_lookup::receiver_scope::class_with_members_of;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

/// Operations on [`vlie_inference_context::state::ReferencedAfter`].
pub trait ReferencedAfterOps<'a, 'db>: Sized {
    /// What the change makes of a reference that writes `name` for one of
    /// `candidates` in `class`; `None` where it leaves them.
    fn of(
        ctx: &'a InferenceContext<'db>,
        name: &str,
        class: Type<'db>,
        candidates: &[MemberId<'db>],
    ) -> Option<Self>;
}

impl<'a, 'db> ReferencedAfterOps<'a, 'db>
    for vlie_inference_context::state::ReferencedAfter<'a, 'db>
{
    /// What the change makes of a reference that writes `name` for one of
    /// `candidates` in `class`; `None` where it leaves them.
    fn of(
        ctx: &'a InferenceContext<'db>,
        name: &str,
        class: Type<'db>,
        candidates: &[MemberId<'db>],
    ) -> Option<Self> {
        let changes = ctx.changed_signatures.as_deref()?;
        let followed = candidates
            .iter()
            .any(|member| changes.followed.contains(member));
        let overloads: Vec<_> = changes
            .overloads
            .iter()
            .filter(|overload| match &overload.name {
                Some(new) => (new == name || followed) && reaches(ctx, class, overload),
                None => candidates.iter().any(|&member| {
                    member.owner == overload.member.owner && is_constructor(ctx, member)
                }),
            })
            .collect();
        let renamed = overloads
            .iter()
            .filter(|_| followed)
            .find_map(|overload| overload.name.as_deref())
            .filter(|&new| new != name);
        (!overloads.is_empty()).then_some(Self { overloads, renamed })
    }
}

/// Is constructor.
pub fn is_constructor<'db>(ctx: &InferenceContext<'db>, member: MemberId<'db>) -> bool {
    ctx.type_decl(member.owner)
        .member(ctx.db, member.index)
        .is_some_and(|member| matches!(member.kind, MemberDeclKind::Constructor { .. }))
}

/// Whether a value of type `ty` has `overload` for a member.
pub fn reaches<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    overload: &NewOverload<'db>,
) -> bool {
    let class = overload.member.owner;
    class_with_members_of(ctx, ty, class).is_some()
        && (overload.inherited || names_class(ctx, ty, class))
}

/// Names class.
pub fn names_class<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, class: TypeId<'db>) -> bool {
    matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == class)
}
