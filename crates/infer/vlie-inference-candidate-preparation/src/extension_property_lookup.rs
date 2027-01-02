// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves implicit and explicit extension property members.

use vlie_hir_queries::ExprId;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_declaration_index::KotlinApiUseSite;
use vlie_inference_context::state::Candidate;
use vlie_inference_context::state::JavaProperty;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;
use vlie_inference_type_attribution::member_type_projection::SelectedField;

/// A selected extension property and its type through both receivers.
use vlie_inference_member_attribution::extension_property_visibility::in_scope;
use vlie_inference_overload_applicability::source_extension_property::Property;

/// A property a bare name reads through an implicit receiver.
pub enum ImplicitProperty<'db> {
    /// One a class or an extension declares, with its type.
    Declared(SelectedField<'db>),
    /// An extension property reached through both receivers.
    Extension(Property<'db>),
    /// One a Java getter gives the receiver.
    Java(Box<JavaProperty<'db>>),
}

/// The property a bare `name` at `expr` reads through an implicit receiver
/// it asks before `found`, the declarations a lookup by name alone gives it.
/// Each receiver, innermost first, is asked for a member, where it is a
/// function literal's, for the property of a Java getter, and then for an
/// extension. A member the body can't access comes last. One around the
/// class the body belongs to is asked for a member when nothing else has the
/// name.
pub fn before<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    found: &[ResolvedName<'db>],
) -> Option<ImplicitProperty<'db>> {
    let use_site = if ctx.is_assignment_target(expr) {
        KotlinApiUseSite::Write
    } else {
        KotlinApiUseSite::Read
    };
    before_for_use::<Walk>(ctx, expr, name, found, use_site)
}

/// Like [`before`], with an explicit read or write site. A read-side probe
/// at a write expression can identify an unavailable setter without
/// recording that property as the result of the write.
pub fn before_for_use<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    found: &[ResolvedName<'db>],
    use_site: KotlinApiUseSite,
) -> Option<ImplicitProperty<'db>> {
    // A recovery candidate that is a function cannot stop a property read
    // at its implicit receiver. Only a declared value sets that boundary.
    let found = found
        .iter()
        .position(|candidate| {
            vlie_inference_type_lookup::body_scope_type_lookup::is_read_candidate(ctx, candidate)
        })
        .map_or(&[][..], |index| &found[index..]);
    let receivers =
        vlie_inference_receiver_lookup::lexical_receiver_tower::scoped_value_receivers_before(
            ctx, expr, found,
        );
    let mut extends_cache: Option<bool> = None;
    let mut has_extension = || {
        *extends_cache
            .get_or_insert_with(|| in_scope(ctx, expr, name, use_site, &|_, _| true).is_some())
    };
    let member = |receiver: Type<'db>| {
        crate::value_member_lookup::select_field_on_receiver_for_use(
            ctx,
            receiver,
            name,
            vlie_declaration_types::FieldScope::InstanceOnly,
            use_site,
        )
        .map(ImplicitProperty::Declared)
    };
    let hidden_getter = |receiver: Type<'db>| {
        crate::java_property_lookup::find(ctx, expr, receiver, name, Getters::Any)
            .map(|property| ImplicitProperty::Java(Box::new(property)))
    };
    let hidden = |receiver: Type<'db>| {
        vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_property_hidden_for_use(
            ctx,
            receiver,
            name,
            vlie_declaration_types::FieldScope::InstanceOnly,
            use_site,
        )
    };
    // Walk the interleaved lexical receiver tower up to the receiver
    // whose value supplied `found`. When the first resolved declaration
    // is a method or a static field, the owning receiver is included too:
    // its accessible instance property comes before the Java getter.
    // A nullable receiver gives a member only when nothing else does.
    // An inaccessible member or getter is a fallback after accessible
    // properties, getters, and extensions on the remaining receivers.
    // A readable accessor also prevents hidden-member recovery, even
    // though its method declaration still needs property projection.
    let found_has_accessible_value = found.iter().any(|candidate| match candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            vlie_inference_type_lookup::body_scope_type_lookup::is_read_candidate(ctx, candidate)
                && !vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_denied(ctx, *owner, *member_index)
        }
        ResolvedName::ScriptProperty { .. } => true,
        _ => false,
    });
    for receiver in &receivers {
        if receiver.resolves_members
            && !found.is_empty()
            && receiver.ty.nullability(ctx.db) == Nullability::Nullable
        {
            continue;
        }
        // Each included receiver precedes the lexical value boundary and
        // selects its accessible declared property before a Java getter.
        if !hidden(receiver.ty)
            && let Some(read) = member(receiver.ty)
        {
            return Some(read);
        }
        if let Some(property) =
            crate::java_property_lookup::find(ctx, expr, receiver.ty, name, Getters::Accessible)
        {
            return Some(ImplicitProperty::Java(Box::new(property)));
        }
        if (vlie_inference_dataframe_kotlin::is_configured(ctx) || has_extension())
            && let Some(property) =
                on_receiver_for_use::<Walk>(ctx, expr, name, receiver.ty, use_site)
        {
            return Some(ImplicitProperty::Extension(property));
        }
    }
    if let Some(
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        },
    ) = found.first()
        && vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_denied(
            ctx,
            *owner,
            *member_index,
        )
        && has_extension()
        && let Some(property) = on_implicit_receiver_for_use::<Walk>(ctx, expr, name, use_site)
    {
        return Some(ImplicitProperty::Extension(property));
    }
    // Defer reading the type of the nearest inaccessible member until
    // recovery. Its type can itself depend on the body being inferred.
    if !found_has_accessible_value {
        let mut hidden_fallback: Option<ImplicitProperty<'db>> = None;
        for receiver in receivers {
            if receiver.resolves_members
                && !found.is_empty()
                && receiver.ty.nullability(ctx.db) == Nullability::Nullable
            {
                continue;
            }
            let is_hidden = hidden(receiver.ty);
            hidden_fallback = if is_hidden {
                member(receiver.ty).or_else(|| hidden_getter(receiver.ty))
            } else {
                hidden_getter(receiver.ty)
            };
            if hidden_fallback.is_some() {
                break;
            }
        }
        return hidden_fallback;
    }
    None
}

/// The implicit receiver a bare name at `expr` that reads the extension
/// property `name` passes to it, the innermost one it takes. `None` when
/// `name` is no extension property.
pub fn implicit_receiver_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    let receivers = vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr);
    let dispatch = match *name {
        ResolvedName::Member { owner, .. }
        | ResolvedName::Extension {
            receiver: owner, ..
        } => receivers.iter().copied().find(|ty| {
            vlie_inference_receiver_lookup::receiver_scope::class_with_members_of(ctx, *ty, owner)
                .is_some()
        }),
        _ => None,
    };
    let property = Candidate::extension_property(ctx, name, dispatch)?;
    receivers.into_iter().find(|receiver| {
        crate::delegate_extension_probe::extension_probe(ctx, &property, *receiver).is_some()
    })
}

/// The extension property a bare `name` at `expr` reads, with its type: one
/// for the innermost implicit receiver that fits any.
pub fn on_implicit_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
) -> Option<Property<'db>> {
    let use_site = if ctx.is_assignment_target(expr) {
        KotlinApiUseSite::Write
    } else {
        KotlinApiUseSite::Read
    };
    on_implicit_receiver_for_use::<Walk>(ctx, expr, name, use_site)
}

fn on_implicit_receiver_for_use<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    use_site: KotlinApiUseSite,
) -> Option<Property<'db>> {
    if !vlie_inference_dataframe_kotlin::is_configured(ctx) {
        in_scope(ctx, expr, name, use_site, &|_, _| true)?;
    }
    vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
        .into_iter()
        .find_map(|receiver| on_receiver_for_use::<Walk>(ctx, expr, name, receiver, use_site))
}

/// The nearest applicable extension property on a receiver, observing Kotlin
/// API-version bounds for `use_site`.
pub fn on_receiver_for_use<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> Option<Property<'db>> {
    on_receiver_matching_for_use::<Walk>(ctx, expr, name, receiver, use_site, &|_| true)
}

/// On receiver matching for use.
pub fn on_receiver_matching_for_use<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    use_site: vlie_declaration_index::KotlinApiUseSite,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    if matches!(receiver.kind(ctx.db), TypeKind::Error) {
        return None;
    }
    taking_receiver_for_use::<Walk>(ctx, expr, name, receiver, use_site, accepts).or_else(|| {
        // Recovery for a nullable receiver no property takes: the access
        // itself reports it.
        (receiver.nullability(ctx.db) == Nullability::Nullable).then(|| {
            let not_null =
                vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, receiver);
            taking_receiver_for_use::<Walk>(ctx, expr, name, not_null, use_site, accepts)
        })?
    })
}

/// A generated extension property is supplied by the receiver's schema
/// and precedes source or binary extensions of the same name.
/// Like an ordinary non-null extension it answers a nullable access only
/// through the caller's recovery path.
pub fn schema_property<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    receiver: Type<'db>,
) -> Option<Property<'db>> {
    if !vlie_inference_dataframe_kotlin::is_configured(ctx) {
        return None;
    }
    let (member, _, ty) =
        vlie_inference_dataframe_kotlin::schema_properties(ctx.db, ctx.view, receiver)
            .into_iter()
            .find(|(_, column_name, _)| column_name == name)?;
    Some(Property {
        name: ResolvedName::Extension {
            receiver: member.owner,
            member_index: member.index,
        },
        ty,
        receiver,
        dispatch: None,
    })
}

/// Taking receiver for use.
pub fn taking_receiver_for_use<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    use_site: vlie_declaration_index::KotlinApiUseSite,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    if let Some(property) = schema_property(ctx, name, receiver).filter(accepts) {
        return Some(property);
    }
    let probe = |name: &ResolvedName<'db>, dispatch| {
        let property = Candidate::extension_property(ctx, name, dispatch)?;
        let result = crate::delegate_extension_probe::extension_probe(ctx, &property, receiver)?;
        let property = Property {
            name: name.clone(),
            ty: result.probe(),
            receiver,
            dispatch,
        };
        Some((property, result))
    };
    let level = in_scope(ctx, expr, name, use_site, &|candidate, dispatch| {
        ctx.reads_if(|| probe(candidate, dispatch).is_some_and(|(property, _)| accepts(&property)))
    })?;
    let selected =
        Walk::most_specific_extension_property(ctx, &level.names, level.dispatch, receiver)?;
    let (mut property, result) = probe(&selected, level.dispatch)?;
    property.ty = result.read(ctx);
    Some(property)
}
