// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Candidate collection for Kotlin callable references (`::f`, `x::f`, `T::f`,
//! properties, extensions, and constructors).

use vlie_binary_declarations::KotlinValueParam;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::ExprId;
use vlie_inference_candidate_mapping_kotlin::java_property_lookup::JavaPropertyOps as _;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::{Item, MemberItem, Modifiers, TypeRef};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, CandidateResult, OwnTypeParams, Site};

use crate::callable_ref_declarations::{
    ConstructorFailure, collect_class_constructors_with_outer, local_function_candidate,
};

/// The kind of declaration a Kotlin callable-reference candidate denotes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CallableKind {
    Function,
    Property { mutable: bool },
    Constructor,
}

/// How a qualified Kotlin callable reference searches its receiver.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ReceiverMode {
    /// An expression supplies the instance (`x::f`).
    Value,
    /// A classifier supplies an unbound receiver (`T::f`, `T?::ext`).
    Type,
    /// An object binds its instance and also exposes its classifier scope.
    Singleton,
}

/// Input site description for collecting Kotlin callable-reference candidates.
pub struct RefSite<'a, 'db> {
    pub expr_id: ExprId<'db>,
    pub receiver: Option<ExprId<'db>>,
    pub resolved_receiver: Option<Type<'db>>,
    pub type_ref: Option<&'a TypeRef>,
    pub method_name: &'a str,
    pub expected_first_param: Option<Type<'db>>,
}

/// One candidate declaration that a Kotlin callable reference may denote.
#[derive(Clone)]
pub struct RefCandidate<'db> {
    /// Class and member index to record in `method_ref_resolutions`, if any.
    pub member: Option<(TypeId<'db>, u32)>,
    /// Constructed class for an implicit default constructor
    /// (`ResolvedName::Type(class)`), recorded in `path_resolutions` when
    /// selected.
    pub ctor_class: Option<TypeId<'db>>,
    /// Unbound receiver parameter type (prepended before `value_params`).
    pub receiver_param: Option<Type<'db>>,
    /// Value parameter types (with class type arguments substituted, or naming
    /// `type_params.owner` when generic).
    pub value_params: Vec<Type<'db>>,
    /// Kotlin parameter metadata (defaults and `vararg` flags), when known.
    pub param_meta: Option<Vec<KotlinValueParam>>,
    /// Whether a `vararg` entry in `value_params` holds the element type
    /// (`true` for Kotlin source non-local functions) rather than the array type.
    pub vararg_is_element: bool,
    /// Fallback `vararg` flag when `param_meta` is unavailable.
    pub varargs: bool,
    /// Return type carrying any implicit-return dependency; read only when
    /// this candidate is selected as the reference's resolution.
    pub ret: CandidateResult<'db>,
    /// Own generic type parameters for generic functions or generic constructors.
    pub type_params: Option<OwnTypeParams<'db>>,
    /// Declared extension receiver type for applicability and specificity.
    pub extension_receiver: Option<Type<'db>>,
    /// Bound receiver expression type for bound extension references.
    pub bound_receiver: Option<Type<'db>>,
    /// Whether the callable is declared `suspend`.
    pub suspend: bool,
    /// Function, property, or constructor.
    pub kind: CallableKind,
    /// Whether this candidate was found as an extension (members win ties).
    pub is_extension: bool,
    /// Whether every parameter, receiver, bound, and return type resolved
    /// without `Error`.
    pub signature_known: bool,
}

/// The candidates collected for one Kotlin callable reference.
pub struct CallableCandidates<'db> {
    pub candidates: Vec<RefCandidate<'db>>,
    /// A known constructor that was rejected during collection.
    pub constructor_failure: Option<ConstructorFailure<'db>>,
    /// Whether the qualifier, its supertypes, and every discovered candidate
    /// declaration resolved cleanly so that a lack of matching candidates can
    /// be diagnosed soundly.
    pub candidates_complete: bool,
}

/// Whether a callable reference whose collected candidates are empty matched at
/// least one declaration that Kotlin API-version availability hid.
pub fn has_api_hidden_target<'db>(ctx: &InferenceContext<'db>, site: &RefSite<'_, 'db>) -> bool {
    let use_site = vlie_declaration_index::KotlinApiUseSite::Reference;
    if site.receiver.is_none() && site.type_ref.is_none() {
        let pos = ctx.expr_position(site.expr_id);
        let any_type =
            vlie_inference_functional::body_scope_type_lookup::resolve_qualifier_as_type_id(
                ctx,
                site.method_name,
                pos,
            );
        let avail_type =
            vlie_inference_functional::body_scope_type_lookup::resolve_callable_name_as_type_id(
                ctx,
                site.method_name,
                pos,
            );
        if any_type.is_some() && avail_type.is_none() {
            return true;
        }
        if let Some(class) = avail_type
            && vlie_inference_invocation_java::receiver_and_constructor_selection::class_has_only_api_unavailable_constructors(ctx, class)
        {
            return true;
        }
        return vlie_name_resolution::has_api_hidden_unqualified_reference(
            ctx.db,
            ctx.fim(),
            ctx.func,
            site.method_name,
        );
    }
    let Some((raw_self_ty, is_bound)) =
        vlie_inference_invocation_java::functional_argument_checks::method_ref_qualifier(
            ctx,
            site.expr_id,
            site.resolved_receiver,
        )
    else {
        return false;
    };
    let self_ty = raw_self_ty;
    if self_ty.has_error(ctx.db) {
        return false;
    }
    let lookup_ty = if is_bound && self_ty.nullability(ctx.db) == Nullability::Nullable {
        Type::new(ctx.db, self_ty.kind(ctx.db).clone(), Nullability::NotNull)
    } else {
        self_ty
    };
    let lookup_receiver = array_as_applied(ctx, lookup_ty);
    let field_scope = if is_bound {
        vlie_declaration_types::FieldScope::InstanceOnly
    } else {
        vlie_declaration_types::FieldScope::Any
    };
    let check_owner = |owner: TypeId<'db>| {
        if vlie_inference_candidate_mapping_kotlin::candidate_preparation::declared_methods_named(
            ctx,
            owner,
            site.method_name,
        )
        .into_iter()
        .any(|idx| {
            !vlie_name_resolution::is_kotlin_member_available(
                ctx.db, owner, idx, ctx.file, use_site,
            )
        }) {
            return true;
        }
        if let Some((_, idx)) =
            vlie_inference_candidate_mapping_kotlin::value_member_lookup::lookup_field_in_type(
                ctx,
                owner,
                site.method_name,
                field_scope,
            )
            && !vlie_name_resolution::is_kotlin_member_available(
                ctx.db, owner, idx, ctx.file, use_site,
            )
        {
            return true;
        }
        false
    };
    if let TypeKind::Applied { base, .. } = lookup_receiver.kind(ctx.db) {
        if check_owner(*base) {
            return true;
        }
        for &sup in vlie_type_hierarchy::supertypes::parameterized_supertypes(
            ctx.db,
            ctx.view,
            lookup_receiver,
        )
        .iter()
        {
            if let TypeKind::Applied { base: sup_base, .. } = sup.kind(ctx.db)
                && check_owner(*sup_base)
            {
                return true;
            }
        }
        if let Some(nested) =
            vlie_type_hierarchy::supertypes::nested_type_in(ctx.db, ctx.view, *base, site.method_name)
            && vlie_inference_invocation_java::receiver_and_constructor_selection::class_has_only_api_unavailable_constructors(ctx, nested)
        {
            return true;
        }
    }
    vlie_name_resolution::has_api_hidden_unqualified_reference(
        ctx.db,
        ctx.fim(),
        ctx.func,
        site.method_name,
    )
}

/// Collect all candidate declarations for a Kotlin callable reference at `site`.
pub fn collect_candidates<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    site: &RefSite<'_, 'db>,
) -> CallableCandidates<'db> {
    let mut found = declared_candidates::<Walk>(ctx, site);
    if ctx.changed_signatures.is_some() {
        crate::callable_ref_changed::add_new_overloads::<Walk>(ctx, site, &mut found.candidates);
    }
    found
}

/// The declarations that the source has for a Kotlin callable reference at
/// `site`.
pub fn declared_candidates<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    site: &RefSite<'_, 'db>,
) -> CallableCandidates<'db> {
    if site.receiver.is_none() && site.type_ref.is_none() {
        return collect_unqualified(ctx, site.expr_id, site.method_name);
    }
    let Some((raw_self_ty, is_bound)) =
        vlie_inference_invocation_java::functional_argument_checks::method_ref_qualifier(
            ctx,
            site.expr_id,
            site.resolved_receiver,
        )
    else {
        return CallableCandidates {
            candidates: Vec::new(),
            constructor_failure: None,
            candidates_complete: false,
        };
    };
    let self_ty = raw_self_ty;
    if self_ty.has_error(ctx.db) {
        return CallableCandidates {
            candidates: Vec::new(),
            constructor_failure: None,
            candidates_complete: false,
        };
    }
    let mode = if is_bound {
        ReceiverMode::Value
    } else if self_ty.nullability(ctx.db) != Nullability::Nullable
        && vlie_inference_functional::body_scope_type_lookup::is_singleton_classifier(ctx, self_ty)
    {
        ReceiverMode::Singleton
    } else {
        ReceiverMode::Type
    };
    let effective_receiver = match mode {
        ReceiverMode::Value | ReceiverMode::Singleton => self_ty,
        ReceiverMode::Type => effective_unbound_receiver(ctx, self_ty, site.expected_first_param),
    };
    let lookup_ty = if mode == ReceiverMode::Value
        && effective_receiver.nullability(ctx.db) == Nullability::Nullable
    {
        Type::new(
            ctx.db,
            effective_receiver.kind(ctx.db).clone(),
            Nullability::NotNull,
        )
    } else {
        effective_receiver
    };
    let mut candidates_complete = !self_ty.has_infer_var(ctx.db)
        && !effective_receiver.has_infer_var(ctx.db)
        && class_members_complete(ctx, array_as_applied(ctx, lookup_ty));
    let mut candidates = Vec::new();
    collect_qualified_members(ctx, lookup_ty, mode, site.method_name, &mut candidates);
    collect_qualified_properties(
        ctx,
        site.expr_id,
        lookup_ty,
        mode,
        site.method_name,
        &mut candidates,
    );
    collect_qualified_extensions::<Walk>(
        ctx,
        site.expr_id,
        effective_receiver,
        mode,
        site.method_name,
        &mut candidates,
        &mut candidates_complete,
    );
    let constructor_failure = collect_nested_constructors(
        ctx,
        effective_receiver,
        mode,
        site.method_name,
        &mut candidates,
    );
    CallableCandidates {
        candidates,
        constructor_failure,
        candidates_complete,
    }
}

/// Collect candidates for an unqualified Kotlin reference `::name`.
fn collect_unqualified<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> CallableCandidates<'db> {
    let names = crate::callable_ref_mod::referenced_names(ctx, expr_id, name);
    let mut candidates = Vec::new();
    if let Some(first @ (ResolvedName::Local(_) | ResolvedName::Captured { .. })) = names.first() {
        if !vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, first) {
            // References to local variables (`val f = ...; ::f`) are unsupported
            // in Kotlin and must not be treated as function declarations.
            return CallableCandidates {
                candidates: Vec::new(),
                constructor_failure: None,
                candidates_complete: false,
            };
        }
        let mut all_readable = true;
        for resolved in &names {
            if matches!(
                resolved,
                ResolvedName::Local(_) | ResolvedName::Captured { .. }
            ) && vlie_inference_receiver_lookup::call_site::is_local_function_declaration(
                ctx, resolved,
            ) {
                if let Some(cand) = local_function_candidate(ctx, resolved) {
                    candidates.push(cand);
                } else {
                    all_readable = false;
                }
            }
        }
        // The name denotes a local function even when its signature cannot
        // be represented as a callable-reference candidate.
        let candidates_complete = all_readable && !candidates.is_empty();
        return CallableCandidates {
            candidates,
            constructor_failure: None,
            candidates_complete,
        };
    }

    let mut candidates_complete =
        vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id)
            .into_iter()
            .all(|ty| class_members_complete(ctx, ty));

    // The scope resolver cannot read the attributed receiver of a function
    // literal. Search these receivers in the same lexical tower used by
    // ordinary implicit member calls. Their substituted parameter types
    // retain the enclosing body's open variables.
    for receiver in vlie_inference_receiver_lookup::lexical_receiver_tower::scoped_receivers_before(
        ctx, expr_id, &names,
    ) {
        if !receiver.resolves_members {
            continue;
        }
        let ty = ctx.pcla.substitute_fixed(ctx.db, receiver.ty);
        collect_qualified_members(ctx, ty, ReceiverMode::Value, name, &mut candidates);
        collect_qualified_properties(ctx, expr_id, ty, ReceiverMode::Value, name, &mut candidates);
        if !candidates.is_empty() {
            return CallableCandidates {
                candidates,
                constructor_failure: None,
                candidates_complete: class_members_complete(ctx, ty),
            };
        }
    }

    for resolved in &names {
        if crate::callable_ref_mod::is_extension(ctx, resolved) {
            continue;
        }
        if let Some(cand) = Candidate::of(ctx, resolved, Site::ImplicitSelf) {
            candidates.push(from_function_candidate(
                ctx,
                cand,
                None,
                None,
                CallableKind::Function,
                false,
            ));
            continue;
        }
        if let Some(prop) = unqualified_property_candidate(ctx, resolved) {
            candidates.push(prop);
            continue;
        }
        if is_unreadable_callable(ctx, resolved) {
            candidates_complete = false;
        }
    }

    let constructor_failure =
        vlie_inference_functional::body_scope_type_lookup::resolve_callable_name_as_type_id(
            ctx,
            name,
            ctx.expr_position(expr_id),
        )
        .and_then(|class| {
            collect_class_constructors_with_outer(ctx, class, None, None, &mut candidates)
        });

    CallableCandidates {
        candidates,
        constructor_failure,
        candidates_complete,
    }
}

/// Whether class member lookup can exhaust the receiver's declaration and
/// supertypes. Other receiver shapes can still supply extension candidates,
/// but an empty collection cannot prove that the name is absent.
fn class_members_complete<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>) -> bool {
    matches!(receiver.kind(ctx.db), TypeKind::Applied { .. })
        && !receiver.has_error(ctx.db)
        && !receiver.has_infer_var(ctx.db)
        && vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved(
            ctx, receiver,
        )
}

fn is_unreadable_callable<'db>(ctx: &InferenceContext<'db>, resolved: &ResolvedName<'db>) -> bool {
    match *resolved {
        ResolvedName::TopLevelFn { .. } => true,
        ResolvedName::Member {
            owner,
            member_index,
        } => ctx.type_decl(owner).member(ctx.db, member_index).is_some(),
        _ => false,
    }
}

/// For an unparameterized generic qualifier (`Box::value`, `List::get`),
/// extract the concrete parameterization of that class from the expected
/// function type's first parameter when available.
fn effective_unbound_receiver<'db>(
    ctx: &InferenceContext<'db>,
    qualifier: Type<'db>,
    expected_first: Option<Type<'db>>,
) -> Type<'db> {
    let TypeKind::Applied { base, args, .. } = qualifier.kind(ctx.db) else {
        return qualifier;
    };
    if !args.is_empty() || vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).is_empty() {
        return qualifier;
    }
    let Some(first) = expected_first else {
        return qualifier;
    };
    if first.has_error(ctx.db) || first.has_infer_var(ctx.db) {
        return qualifier;
    }
    let nullability = qualifier.nullability(ctx.db);
    let matched = if matches!(first.kind(ctx.db), TypeKind::Applied { base: b, args: a, .. } if b == base && !a.is_empty())
    {
        Some(first)
    } else {
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, first)
            .iter()
            .copied()
            .find(|s| {
                matches!(s.kind(ctx.db), TypeKind::Applied { base: b, args: a, .. } if b == base && !a.is_empty())
            })
    };
    matched.map_or(qualifier, |ty| {
        Type::new(ctx.db, ty.kind(ctx.db).clone(), nullability)
    })
}

fn collect_qualified_members<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    mode: ReceiverMode,
    method_name: &str,
    out: &mut Vec<RefCandidate<'db>>,
) {
    let lookup_receiver = array_as_applied(ctx, receiver);
    let TypeKind::Applied {
        base,
        args: receiver_args,
        ..
    } = lookup_receiver.kind(ctx.db)
    else {
        return;
    };
    let supers = vlie_type_hierarchy::supertypes::parameterized_supertypes(
        ctx.db,
        ctx.view,
        lookup_receiver,
    );
    let mut members =
        vlie_inference_candidate_mapping_kotlin::kotlin_receiver_members::receiver_members(
            ctx,
            *base,
            receiver_args,
            Some(lookup_receiver),
            &supers,
            method_name,
        );
    if members.is_empty()
        && let Some(java_recv) =
            vlie_inference_candidate_mapping_kotlin::mapped_members::java_receiver(
                ctx,
                lookup_receiver,
                method_name,
            )
        && let TypeKind::Applied {
            base: java_base,
            args: java_args,
            ..
        } = java_recv.kind(ctx.db)
    {
        let java_supers =
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, java_recv);
        members =
            vlie_inference_candidate_mapping_kotlin::kotlin_receiver_members::receiver_members(
                ctx,
                *java_base,
                java_args,
                Some(java_recv),
                &java_supers,
                method_name,
            );
    }
    for member in members {
        let is_static = crate::callable_ref_mod::member_of(ctx, &member.candidate.name)
            .is_some_and(|(owner, idx)| {
                vlie_inference_receiver_lookup::callback_signatures::member_is_static_ref(
                    ctx, owner, idx,
                )
            });
        if mode == ReceiverMode::Value && is_static {
            continue;
        }
        let receiver_param = (mode == ReceiverMode::Type && !is_static).then_some(receiver);
        let mut candidate = from_function_candidate(
            ctx,
            member.candidate,
            receiver_param,
            None,
            CallableKind::Function,
            false,
        );
        candidate.ret = candidate.ret.map(|ty| {
            vlie_inference_context::context::substitute_enclosing(ctx.db, member.outer, ty)
        });
        candidate.signature_known = compute_signature_known(
            ctx.db,
            candidate.ret.probe(),
            &candidate.value_params,
            candidate.receiver_param,
            candidate.extension_receiver,
            candidate.type_params.as_ref(),
        );
        out.push(candidate);
    }
}

fn collect_qualified_properties<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    mode: ReceiverMode,
    name: &str,
    out: &mut Vec<RefCandidate<'db>>,
) {
    let lookup_receiver = array_as_applied(ctx, receiver);
    let field_scope = match mode {
        ReceiverMode::Value => vlie_declaration_types::FieldScope::InstanceOnly,
        ReceiverMode::Type | ReceiverMode::Singleton => vlie_declaration_types::FieldScope::Any,
    };
    if let Some((resolved, ty)) =
        vlie_inference_candidate_mapping_kotlin::member_property_receiver::member_property_for_use(
            ctx,
            lookup_receiver,
            name,
            field_scope,
            vlie_declaration_index::KotlinApiUseSite::Reference,
        )
    {
        let member = crate::callable_ref_mod::member_of(ctx, &resolved);
        let is_static = member.is_some_and(|(owner, idx)| {
            vlie_inference_type_attribution::member_type_projection::is_class_static_value(
                ctx, owner, idx,
            )
        });
        let receiver_param = (mode == ReceiverMode::Type && !is_static).then_some(receiver);
        out.push(property_candidate(
            ctx,
            member,
            receiver_param,
            ty,
            property_is_mutable(ctx, &resolved),
            false,
        ));
        return;
    }
    let receiver_param = (mode == ReceiverMode::Type).then_some(receiver);
    if let Some(java_prop) = vlie_inference_candidate_mapping_kotlin::java_property_lookup::find(
        ctx,
        expr_id,
        lookup_receiver,
        name,
        vlie_inference_receiver_lookup::java_accessor_shapes::Getters::Any,
    ) {
        let ty = java_prop.ty(ctx);
        let mutable = java_prop.is_writable(ctx, expr_id).unwrap_or(false);
        out.push(property_candidate(
            ctx,
            Some(java_prop.getter_member()),
            receiver_param,
            ty,
            mutable,
            false,
        ));
    }
}

fn collect_qualified_extensions<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    mode: ReceiverMode,
    name: &str,
    out: &mut Vec<RefCandidate<'db>>,
    candidates_complete: &mut bool,
) {
    let receiver_param = (mode == ReceiverMode::Type).then_some(receiver);
    let bound_recv = (mode != ReceiverMode::Type).then_some(receiver);
    let ext_names =
        crate::qualified_call_candidates::extensions_in_scope(ctx, expr_id, name, receiver);
    for ext_name in &ext_names {
        let Some(cand) = vlie_inference_candidate_mapping_kotlin::extension_candidate::candidate(
            ctx, expr_id, ext_name,
        ) else {
            *candidates_complete = false;
            continue;
        };
        out.push(from_function_candidate(
            ctx,
            cand,
            receiver_param,
            bound_recv,
            CallableKind::Function,
            true,
        ));
    }
    if let Some(prop) =
        vlie_inference_candidate_mapping_kotlin::extension_property_lookup::on_receiver_for_use::<
            Walk,
        >(
            ctx,
            expr_id,
            name,
            receiver,
            vlie_declaration_index::KotlinApiUseSite::Reference,
        )
    {
        out.push(property_candidate(
            ctx,
            crate::callable_ref_mod::member_of(ctx, &prop.name),
            receiver_param,
            prop.ty,
            property_is_mutable(ctx, &prop.name),
            true,
        ));
    }
}

fn collect_nested_constructors<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    mode: ReceiverMode,
    name: &str,
    out: &mut Vec<RefCandidate<'db>>,
) -> Option<ConstructorFailure<'db>> {
    let TypeKind::Applied { base, .. } = receiver.kind(ctx.db) else {
        return None;
    };
    let nested = vlie_type_hierarchy::supertypes::nested_type_in(ctx.db, ctx.view, *base, name)?;
    let is_inner = vlie_inference_receiver_lookup::call_site::is_kotlin_inner_class(ctx, nested);
    if mode == ReceiverMode::Value && !is_inner {
        return None;
    }
    if is_inner && receiver.nullability(ctx.db) == Nullability::Nullable {
        return None;
    }
    let receiver_param = (mode == ReceiverMode::Type && is_inner).then_some(receiver);
    let outer_for_ctor = is_inner.then_some(receiver);
    collect_class_constructors_with_outer(ctx, nested, receiver_param, outer_for_ctor, out)
}

fn property_candidate<'db>(
    ctx: &InferenceContext<'db>,
    member: Option<(TypeId<'db>, u32)>,
    receiver_param: Option<Type<'db>>,
    ty: Type<'db>,
    mutable: bool,
    is_extension: bool,
) -> RefCandidate<'db> {
    let signature_known =
        !ty.has_error(ctx.db) && receiver_param.is_none_or(|r| !r.has_error(ctx.db));
    RefCandidate {
        member,
        ctor_class: None,
        receiver_param,
        value_params: Vec::new(),
        param_meta: None,
        vararg_is_element: false,
        varargs: false,
        ret: CandidateResult::declared(ty),
        type_params: None,
        extension_receiver: None,
        bound_receiver: None,
        suspend: false,
        kind: CallableKind::Property { mutable },
        is_extension,
        signature_known,
    }
}

/// From function candidate.
pub fn from_function_candidate<'db>(
    ctx: &InferenceContext<'db>,
    candidate: Candidate<'db>,
    receiver_param: Option<Type<'db>>,
    bound_receiver: Option<Type<'db>>,
    kind: CallableKind,
    is_extension: bool,
) -> RefCandidate<'db> {
    let member = crate::callable_ref_mod::member_of(ctx, &candidate.name);
    let ctor_class = match candidate.name {
        ResolvedName::Type(class) if kind == CallableKind::Constructor => Some(class),
        _ => None,
    };
    let (param_meta, vararg_is_element) =
        vlie_inference_candidate_mapping_kotlin::kotlin_call_mapping::effective_kotlin_parameters(
            ctx,
            &candidate.name,
        )
        .map_or((None, false), |(p, elem)| (Some(p), elem));
    let suspend = (kind == CallableKind::Function)
        && crate::callable_ref_mod::is_suspend(ctx, &candidate.name).unwrap_or(false);
    let extension_receiver = if is_extension {
        vlie_inference_candidate_mapping_kotlin::kotlin_call_candidate::extension_receiver(
            ctx, None, &candidate,
        )
    } else {
        None
    };
    let signature_known = compute_signature_known(
        ctx.db,
        candidate.result.probe(),
        &candidate.params,
        receiver_param,
        extension_receiver,
        candidate.type_params.as_ref(),
    );
    RefCandidate {
        member,
        ctor_class,
        receiver_param,
        value_params: candidate.params,
        param_meta,
        vararg_is_element,
        varargs: candidate.varargs,
        ret: candidate.result,
        type_params: candidate.type_params,
        extension_receiver,
        bound_receiver,
        suspend,
        kind,
        is_extension,
        signature_known,
    }
}

/// Compute signature known.
pub fn compute_signature_known<'db>(
    db: &'db dyn vlie_salsa::Db,
    ret: Type<'db>,
    params: &[Type<'db>],
    receiver_param: Option<Type<'db>>,
    extension_receiver: Option<Type<'db>>,
    type_params: Option<&OwnTypeParams<'db>>,
) -> bool {
    !ret.has_error(db)
        && !params.iter().any(|p| p.has_error(db))
        && receiver_param.is_none_or(|r| !r.has_error(db))
        && extension_receiver.is_none_or(|r| !r.has_error(db))
        && type_params.is_none_or(|own| own.bounds.iter().flatten().all(|b| !b.has_error(db)))
}

fn unqualified_property_candidate<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &ResolvedName<'db>,
) -> Option<RefCandidate<'db>> {
    let (owner, member_index) = crate::callable_ref_mod::member_of(ctx, resolved)?;
    let decl = ctx.type_decl(owner);
    let member = decl.member(ctx.db, member_index)?;
    if !matches!(
        member.kind,
        MemberDeclKind::Property { .. } | MemberDeclKind::Field { .. }
    ) {
        return None;
    }
    let InferTy::Resolved(ty) =
        vlie_inference_overload_applicability::member_type_lookup::member_type_from_index(
            ctx,
            owner,
            member_index,
        )
    else {
        return None;
    };
    Some(property_candidate(
        ctx,
        Some((owner, member_index)),
        None,
        ty,
        property_is_mutable(ctx, resolved),
        false,
    ))
}

fn property_is_mutable<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    let Some((owner, index)) = crate::callable_ref_mod::member_of(ctx, name) else {
        return false;
    };
    let decl = ctx.type_decl(owner);
    if let Some(member) = decl.member(ctx.db, index) {
        if let MemberDeclKind::Property { is_var, .. } = member.kind {
            return is_var;
        }
        if matches!(member.kind, MemberDeclKind::Field { .. }) {
            return !member.modifiers.contains(Modifiers::FINAL);
        }
    }
    if let DeclOrigin::Source(file) = owner.origin(ctx.db)
        && let Some(sf) = ctx.db.lookup_file(file)
    {
        let tree = ctx.declarations(sf);
        if decl.is_kotlin_file_facade(ctx.db) {
            if let Some(Item::Property(p)) = tree.items.get(index as usize) {
                return p.is_var;
            }
        } else if let Some(cls) =
            vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))
            && let Some(MemberItem::Property(p)) = cls.members.get(index as usize)
        {
            return p.is_var;
        }
    }
    false
}

fn array_as_applied<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    let TypeKind::Array(elem) = ty.kind(ctx.db) else {
        return ty;
    };
    vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, *elem)
}
