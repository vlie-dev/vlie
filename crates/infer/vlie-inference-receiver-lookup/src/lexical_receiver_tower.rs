// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The implicit receivers around an expression, innermost first, each with the
//! identity that keys the smart casts of its properties.

use vlie_hir_queries::{ExprId, PropertyReceiver};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_flow_facts::NarrowTarget;

use crate::receiver_scope::{
    class_with_members_of, companions_of, declared_extension, declared_kotlin_enclosing_receivers,
    enclosing_receivers, inner_extension_type, inner_extension_type_of,
};
use vlie_inference_context::utils::{inner_class_type, is_class_static_value, member_is_value};

/// One implicit receiver in the Kotlin lexical tower around an expression,
/// carrying its receiver identity and type.
#[derive(Copy, Clone)]
pub struct ScopedReceiver<'db> {
    pub id: PropertyReceiver<'db>,
    pub ty: Type<'db>,
    /// True for receivers whose own members `vlie-name-resolution` does not include in
    /// `path_candidates` (function literals, inner-class extension members,
    /// receivers around an enclosing local/anonymous class, and receivers
    /// narrowed by a smart cast).
    pub resolves_members: bool,
    /// True for receivers introduced by a body scope (function literals,
    /// inner-class extension members, and receivers around an enclosing
    /// local/anonymous class) rather than a declared enclosing class or
    /// companion object. Kept separate from smart casts so a smart-cast
    /// enclosing class still stops [`scoped_receivers_before`].
    pub from_body_scope: bool,
    /// Whether a smart cast gives the receiver a type other than the declared
    /// one.
    pub smart_cast: bool,
}

/// The implicit receivers at `expr` that the body under inference gives and
/// `vlie-name-resolution` doesn't search, innermost first: those of its function
/// literals, and of the extension it is when a class declared in a body has it
/// for a member.
fn own_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> impl Iterator<Item = ScopedReceiver<'db>> {
    let owner = ctx.func;
    let literals = enclosing_receivers(ctx, expr)
        .into_iter()
        .map(move |(scope, literal)| (PropertyReceiver::Lambda { owner, scope }, literal.ty));
    let extension =
        inner_extension_type(ctx, None).map(|ty| (PropertyReceiver::Extension(owner), ty));
    literals.chain(extension).map(|(id, ty)| ScopedReceiver {
        id,
        ty,
        resolves_members: true,
        from_body_scope: true,
        smart_cast: false,
    })
}

/// The implicit receivers at `expr`, interleaved in exact lexical
/// innermost-first order (`REQ-8373`): current body lambdas, current body
/// extension, then each local/anonymous class followed by the lambdas and
/// extension around its declaration, and finally the enclosing item-tree
/// declared extension and classes (with their companions).
pub fn lexical_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<ScopedReceiver<'db>> {
    let mut out: Vec<_> = own_receivers(ctx, expr).collect();
    let in_inner = ctx.func.inner_class(ctx.db).is_some();
    if !in_inner {
        out.extend(declared_extension(ctx));
    }
    let push_dispatch = |out: &mut Vec<ScopedReceiver<'db>>, class: Type<'db>| {
        if let TypeKind::Applied { base, .. } = class.kind(ctx.db) {
            let id = PropertyReceiver::Dispatch(*base);
            if !out.iter().any(|existing| existing.id == id) {
                out.push(ScopedReceiver {
                    id,
                    ty: class,
                    resolves_members: false,
                    from_body_scope: false,
                    smart_cast: false,
                });
            }
        }
    };
    let push_class = |out: &mut Vec<ScopedReceiver<'db>>, class: Type<'db>| {
        push_dispatch(out, class);
        for companion in companions_of(ctx, class) {
            push_dispatch(out, companion);
        }
    };
    let mut inner = ctx.func;
    while let Some(site) = vlie_name_resolution::capture_site(ctx.db, inner) {
        if let Some(class) = inner_class_type(ctx, inner) {
            push_class(&mut out, class);
        }
        out.extend(literals_around_class(ctx, &site));
        if site.owner.inner_class(ctx.db).is_some()
            && let Some(ty) = inner_extension_type_of(ctx, site.owner, None)
        {
            out.push(ScopedReceiver {
                id: PropertyReceiver::Extension(site.owner),
                ty,
                resolves_members: true,
                from_body_scope: true,
                smart_cast: false,
            });
        }
        inner = site.owner;
    }
    if in_inner {
        out.extend(declared_extension(ctx));
    }
    for class in declared_kotlin_enclosing_receivers(ctx, true) {
        push_dispatch(&mut out, class);
    }
    if let Some(initializing) = crate::receiver_scope::initializing_receiver(ctx, expr) {
        out.retain(|receiver| receiver.id != PropertyReceiver::Dispatch(initializing));
    }
    // `vlie-name-resolution` searched a receiver's declared type only, so a receiver a
    // smart cast narrows is asked for its members here while keeping
    // `from_body_scope` intact for boundary checks.
    for receiver in &mut out {
        let narrowed = smart_cast_receiver(ctx, receiver.id, receiver.ty);
        if narrowed != receiver.ty {
            receiver.ty = narrowed;
            receiver.resolves_members = true;
            receiver.smart_cast = true;
        }
    }
    out
}

/// The type of the implicit receiver `id`, declared as `declared`, under the
/// smart casts in force.
pub fn smart_cast_receiver<'db>(
    ctx: &InferenceContext<'db>,
    id: PropertyReceiver<'db>,
    declared: Type<'db>,
) -> Type<'db> {
    ctx.refinements
        .narrowed_type_target(&NarrowTarget::Receiver(id), declared, ctx.db)
}

/// The implicit receivers at `expr` that a bare name asks before reaching
/// `found`, innermost first: stops at the receiver whose own members
/// `vlie-name-resolution` resolved `found` from, while never stopping at a nearer
/// lambda or outer-class-enclosing receiver of the same type. A local
/// declaration comes before every receiver.
pub fn scoped_receivers_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
) -> Vec<ScopedReceiver<'db>> {
    scoped_receivers_before_impl(ctx, expr, found, false)
}

/// Like [`scoped_receivers_before`], for bare property/value lookups: when
/// `found` holds only a non-value member (such as `AbstractMap.values()`),
/// includes the owning receiver so inference can still select an accessible
/// mapped Kotlin property (`Map.values`) on it. Inaccessible members do
/// not stop a value lookup at that receiver.
pub fn scoped_value_receivers_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
) -> Vec<ScopedReceiver<'db>> {
    scoped_receivers_before_impl(ctx, expr, found, true)
}

fn scoped_receivers_before_impl<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
    include_non_value: bool,
) -> Vec<ScopedReceiver<'db>> {
    let (declaring, include_matching_owner) = match found.first() {
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. }) => return Vec::new(),
        Some(ResolvedName::Member {
            owner,
            member_index,
        }) => (
            Some((*owner, *member_index)),
            is_class_static_value(ctx, *owner, *member_index)
                || (include_non_value && !member_is_value(ctx, *owner, *member_index)),
        ),
        Some(ResolvedName::Extension {
            receiver: owner,
            member_index,
        }) => (
            Some((*owner, *member_index)),
            include_non_value
                && (is_class_static_value(ctx, *owner, *member_index)
                    || !member_is_value(ctx, *owner, *member_index)),
        ),
        _ => (None, false),
    };
    let mut out = Vec::new();
    for receiver in lexical_receivers(ctx, expr) {
        let matches_owner = !receiver.from_body_scope
            && declaring.is_some_and(|(owner, index)| {
                class_with_members_of(ctx, receiver.ty, owner).is_some_and(|class| {
                    matches!(class.kind(ctx.db), TypeKind::Applied { base, .. }
                        if !include_non_value || !vlie_inference_context::walk_query_hooks::kotlin_member_hidden(ctx, *base, owner, index))
                })
            });
        if matches_owner {
            if include_matching_owner || receiver.smart_cast {
                out.push(receiver);
            }
            break;
        }
        out.push(receiver);
    }
    out
}

/// The receivers a call of a bare name asks for a member before it looks the
/// name up in scope, innermost first: those of the function literals around
/// `expr` and of the extension around them when a class declared in a body has
/// it for a member. `vlie-name-resolution` can't see what a smart cast adds to a
/// receiver, so with one in force every receiver out to the outermost smart
/// cast one is asked here too, and a nearer one still answers first.
pub fn member_call_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<ScopedReceiver<'db>> {
    if !ctx.refinements.narrows_receivers() {
        return own_receivers(ctx, expr).collect();
    }
    let receivers = lexical_receivers(ctx, expr);
    let smart_cast_end = receivers
        .iter()
        .rposition(|receiver| receiver.smart_cast)
        .map_or(0, |outermost| outermost + 1);
    let in_inner = ctx.func.inner_class(ctx.db).is_some();
    receivers
        .into_iter()
        .enumerate()
        .filter(|(index, receiver)| {
            *index < smart_cast_end
                || match receiver.id {
                    PropertyReceiver::Lambda { owner, .. } => owner == ctx.func,
                    PropertyReceiver::Extension(owner) => owner == ctx.func && in_inner,
                    PropertyReceiver::Dispatch(_) | PropertyReceiver::Classifier(_) => false,
                }
        })
        .map(|(_, receiver)| receiver)
        .collect()
}

/// The receivers of the function literals around the declaration `site` of a
/// class, innermost first, typed by the declaring body's inference.
pub fn literals_around_class<'db>(
    ctx: &InferenceContext<'db>,
    site: &vlie_name_resolution::CaptureSite<'db>,
) -> Vec<ScopedReceiver<'db>> {
    let owner = site.owner;
    let live = ctx.live_pcla_ancestors.get(&owner);
    let inferred = live
        .is_none()
        .then(|| vlie_inference_interface::body_inference_hooks::inference_cyclic(ctx.db, owner));
    site.body
        .scopes
        .lambda_scopes(site.scope)
        .filter_map(|scope| {
            Some(ScopedReceiver {
                id: PropertyReceiver::Lambda { owner, scope },
                ty: live
                    .and_then(|frame| frame.receivers.get(&scope))
                    .map(|entry| entry.ty)
                    .or_else(|| inferred.as_ref()?.lambda_receiver(scope))?,
                resolves_members: true,
                from_body_scope: true,
                smart_cast: false,
            })
        })
        .collect()
}
