// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes paths and fields as values or types, including smart-cast reads.

use smol_str::SmolStr;
use vlie_hir_queries::ExprId;
use vlie_name_resolution::{ResolvedName, UseSite, resolve_matching_value_in_body};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{InferenceContext, resolve_type_ref_impl};

use vlie_inference_candidate_preparation::extension_property_lookup::ImplicitProperty;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_declaration_types::FieldScope;
use vlie_inference_candidate_preparation::value_member_lookup::member_type_from_index_via_receiver;
use vlie_inference_candidate_preparation::value_member_lookup::member_type_on_extension_receiver;
use vlie_inference_candidate_preparation::value_member_lookup::select_field;
use vlie_inference_candidate_preparation::value_member_lookup::unresolved_read;
use vlie_inference_flow_attribution::smart_cast_application::apply_local_smartcast;
use vlie_inference_flow_attribution::smart_cast_application::field_smartcast;
use vlie_inference_flow_attribution::smart_cast_application::member_smartcast;
use vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible;
use vlie_inference_member_attribution::member_access_and_type_resolution::classify_qualifier;
use vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner;
use vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_property;
use vlie_inference_member_attribution::member_access_and_type_resolution::inaccessible_type_visibility;
use vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_classify_qualifier;
use vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_property_hidden;
use vlie_inference_member_attribution::member_access_and_type_resolution::name_resolves_as_type;
use vlie_inference_member_attribution::member_access_and_type_resolution::path_candidates;
use vlie_inference_member_attribution::member_access_and_type_resolution::path_candidates_for_use;
use vlie_inference_member_attribution::member_access_and_type_resolution::record_context_name;
use vlie_inference_member_attribution::member_access_and_type_resolution::report_bare_name_inaccessible;
use vlie_inference_member_attribution::member_access_and_type_resolution::report_inaccessible_type;
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_read_name_as_type_id;
use vlie_inference_type_attribution::member_type_projection::ClassifierValue;
use vlie_inference_type_attribution::member_type_projection::KtQualifier;
use vlie_inference_type_attribution::member_type_projection::PackageProperty;
use vlie_inference_type_attribution::member_type_projection::QualifierOutcome;
use vlie_inference_type_attribution::member_type_projection::SelectedField;
use vlie_inference_type_attribution::member_type_projection::context_classifier;
use vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id;
use vlie_inference_type_attribution::member_type_projection::enclosing_supertypes_fully_resolved;
use vlie_inference_type_attribution::member_type_projection::enum_constant_member;
use vlie_inference_type_attribution::member_type_projection::erroneous_class;
use vlie_inference_type_attribution::member_type_projection::file_declares_enum_constant_named;
use vlie_inference_type_attribution::member_type_projection::file_declares_top_level_value_named;
use vlie_inference_type_attribution::member_type_projection::file_declares_type_named;
use vlie_inference_type_attribution::member_type_projection::is_instance_member;
use vlie_inference_type_attribution::member_type_projection::kotlin_classifier_in_value_position;
use vlie_inference_type_attribution::member_type_projection::package_property;
use vlie_inference_type_attribution::member_type_projection::path_scope;
use vlie_inference_type_attribution::member_type_projection::qualifier_prefix_package;
use vlie_inference_type_attribution::member_type_projection::qualifier_walk_reads_past;
use vlie_inference_type_attribution::member_type_projection::sealed_object_leaves;
use vlie_inference_type_lookup::body_scope_type_lookup::classify_classifier_value;
use vlie_inference_type_lookup::body_scope_type_lookup::denotes_several_classifiers;
use vlie_inference_type_lookup::body_scope_type_lookup::is_local_read;
use vlie_inference_type_lookup::body_scope_type_lookup::is_read_candidate;
use vlie_inference_type_lookup::body_scope_type_lookup::kotlin_classifier_value;
use vlie_inference_type_lookup::body_scope_type_lookup::member_scope_is_static_context;
use vlie_inference_type_lookup::body_scope_type_lookup::report_instance_field_through_type;
use vlie_inference_type_lookup::body_scope_type_lookup::type_var_qualifier_bound;
use vlie_inference_type_lookup::body_scope_type_lookup::value_candidate;

/// Record a selected field or property on `expr_id`, run visibility and
/// static-access checks, and apply smart-cast narrowing.
pub fn finish_selected_field<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    field_name: &str,
    field: SelectedField<'db>,
) -> InferTy<'db> {
    ctx.in_progress
        .field_resolutions
        .insert(expr_id, Some((field.owner, field.member_index)));
    if !vlie_inference_context::utils::is_java(ctx)
        && !ctx.in_progress.is_type_name(receiver_expr)
        && let InferTy::Resolved(rt) = ctx.expr_ty(receiver_expr)
    {
        ctx.in_progress.dispatch_receiver_types.insert(expr_id, rt);
    }
    check_member_visible(ctx, field.owner, field.member_index, expr_id);
    report_instance_field_through_type(
        ctx,
        expr_id,
        receiver_expr,
        field.owner,
        field.member_index,
        field_name,
    );
    InferTy::Resolved(field_smartcast::<Walk>(
        ctx,
        expr_id,
        receiver_expr,
        field_name,
        field.owner,
        field.member_index,
        field.ty,
    ))
}

/// A failed write is an API-unavailable setter when the read tower would
/// select a readable property whose setter is unavailable. Use the same
/// receiver and lexical precedence as ordinary attribution, and do not
/// publish the selected read as a write resolution.
fn api_unavailable_bare_setter<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
) -> bool {
    use vlie_declaration_index::KotlinApiUseSite::{Read, Write};

    ctx.reads_if(|| {
        let found = path_candidates_for_use(ctx, path_scope(ctx, expr), name, false);
        let selected =
            match vlie_inference_candidate_preparation::extension_property_lookup::before_for_use::<
                Walk,
            >(ctx, expr, name, &found, Read)
            {
                Some(ImplicitProperty::Declared(property)) => property.resolved_name(),
                Some(ImplicitProperty::Extension(property)) => property.name,
                Some(ImplicitProperty::Java(_)) => return false,
                None => value_candidate(ctx, &found),
            };
        match selected {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => {
                vlie_name_resolution::is_kotlin_member_available(
                    ctx.db,
                    owner,
                    member_index,
                    ctx.file,
                    Read,
                ) && !vlie_name_resolution::is_kotlin_member_available(
                    ctx.db,
                    owner,
                    member_index,
                    ctx.file,
                    Write,
                )
            }
            ResolvedName::ScriptProperty { file, item_index } => {
                let api = vlie_salsa::kotlin_api_version(ctx.db, ctx.file);
                let availability = vlie_declaration_index::script_property_api_availability(
                    ctx.db, file, item_index,
                );
                availability.available_at(api, Read) && !availability.available_at(api, Write)
            }
            _ => false,
        }
    })
}

/// Infer path.
pub fn infer_path<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    segments: &[SmolStr],
) -> InferTy<'db> {
    if segments.is_empty() {
        return ctx.error_ty();
    }
    let scope = path_scope(ctx, expr_id);
    let name = &segments[0];
    let write = !vlie_inference_context::utils::is_java(ctx) && ctx.is_assignment_target(expr_id);
    let mut candidates = vlie_runtime::alloc_stats::measure_allocs(
        vlie_runtime::alloc_stats::Phase::ResolveNameInBody,
        || path_candidates_for_use(ctx, scope, name, write),
    );

    // `it` comes before what the name means around its lambda.
    let implicit_it = (!vlie_inference_context::utils::is_java(ctx) && segments.len() == 1)
        .then(|| vlie_inference_type_lookup::implicit_parameter_context::implicit_it(ctx, expr_id))
        .flatten();
    if let Some(it) = implicit_it
        && let Some(narrowed) =
            vlie_inference_receiver_lookup::implicit_parameter_types::implicit_it_type(ctx, it)
    {
        vlie_inference_type_attribution::implicit_parameter_inference::note_smart_cast(
            ctx, expr_id, it, narrowed,
        );
        return InferTy::Resolved(narrowed);
    }

    if !vlie_inference_context::utils::is_java(ctx)
        && segments.len() == 1
        && !candidates
            .first()
            .is_some_and(|candidate| is_local_read(ctx, candidate))
    {
        match vlie_inference_candidate_preparation::extension_property_lookup::before::<Walk>(
            ctx,
            expr_id,
            name,
            &candidates,
        ) {
            Some(ImplicitProperty::Declared(property)) => {
                let resolved = property.resolved_name();
                ctx.in_progress
                    .path_resolutions
                    .insert(expr_id, resolved.clone());
                vlie_inference_receiver_constraints::receiver_call_constraints::record_dispatch_receiver(
                    ctx, expr_id, &resolved, None,
                );
                check_member_visible(ctx, property.owner, property.member_index, expr_id);
                let receiver = implicit_receiver_for_owner(ctx, property.owner);
                return member_smartcast::<Walk>(
                    ctx,
                    expr_id,
                    name,
                    (property.owner, receiver),
                    property.member_index,
                    InferTy::Resolved(property.ty),
                );
            }
            Some(ImplicitProperty::Extension(property)) => {
                property.check_dispatch(ctx, expr_id);
                if let Some(dispatch) = property.dispatch {
                    ctx.in_progress
                        .dispatch_receiver_types
                        .insert(expr_id, dispatch);
                }
                ctx.in_progress
                    .path_resolutions
                    .insert(expr_id, property.name);
                return InferTy::Resolved(property.ty);
            }
            Some(ImplicitProperty::Java(property)) => {
                return vlie_inference_candidate_preparation::java_property_lookup::read(
                    ctx, expr_id, *property,
                );
            }
            None => {}
        }
    }

    if !vlie_inference_context::utils::is_java(ctx) && segments.len() == 1 && candidates.is_empty()
    {
        // The implicit receiver tower has exhausted its accessible and
        // recovery candidates. A hidden lexical property, such as a private
        // top-level property from another file, still supplies its type.
        candidates = vlie_name_resolution::resolve_kotlin_variable_in_body_any_for_use(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            write,
            &ctx.resolution_facts(),
        );
        candidates.retain(|candidate| {
            matches!(
                candidate,
                ResolvedName::Member { .. } | ResolvedName::Extension { .. }
            )
        });
    }

    // J06003: a simple name inherited from two unrelated supertypes (two
    // interfaces each declaring `x`) resolves to two *field/constant*
    // members with distinct owners — an ambiguous reference. Java-only.
    //
    // Restricted to field/property/enum-constant candidates: a bare
    // identifier read (not a call) always resolves to a field when one is
    // visible (JLS §6.5.6.1 — a field shadows a same-named method for
    // simple-name value resolution), so a method reached alongside a field
    // of the same name is never a real ambiguity. Before this filter, any
    // inherited method whose *shape* (arity + param types) happened to
    // differ from every other same-name candidate the shadowing walk had
    // already claimed (e.g. `Traversable.map(Function)`, reached past a
    // field also named `map`) counted as "a distinct owner" here just like
    // a genuine diamond field would, misreporting an ordinary
    // `this.map.someFieldMethod()`-style field access as ambiguous.
    if matches!(ctx.fim().language, vlie_core::Language::Java) {
        let mut owners = candidates.iter().filter_map(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            } => {
                let decl = ctx.type_decl(*owner);
                let is_field_like = decl
                    .members(ctx.db)
                    .get(*member_index as usize)
                    .is_some_and(|m| {
                        matches!(
                            m.kind,
                            vlie_declaration_types::MemberDeclKind::Field { .. }
                                | vlie_declaration_types::MemberDeclKind::Property { .. }
                                | vlie_declaration_types::MemberDeclKind::EnumConstant
                        )
                    });
                is_field_like.then_some(*owner)
            }
            _ => None,
        });
        if let Some(first) = owners.next()
            && owners.any(|o| o != first)
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::new(
                    vlie_diagnostics::DiagnosticKind::AmbiguousReference,
                    ctx.expr_diagnostic_range(expr_id),
                ));
        }
    }

    // An unresolved single-segment base splits two ways: if it heads a dotted
    // field-access chain it is a *qualifier* (J06001); otherwise it is a value
    // name (J06004). Classifying the qualifier first keeps J06004 from
    // mis-reporting a package/type qualifier segment (`com` in
    // `com.nosuch.Pkg.field`) as an unknown value.
    if candidates.is_empty()
        && segments.len() == 1
        && matches!(ctx.fim().language, vlie_core::Language::Java)
    {
        match classify_qualifier(ctx, expr_id) {
            QualifierOutcome::UnresolvedSegment(seg, range) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::UnresolvedQualifierSegment,
                        range,
                        [seg],
                    ));
            }
            QualifierOutcome::UnresolvedValueQualifier(seg, range) => {
                if !report_bare_name_inaccessible(ctx, scope, name, expr_id) {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::UnresolvedQualifierSegment,
                            range,
                            [seg],
                        ));
                }
            }
            QualifierOutcome::Ambiguous(range) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::AmbiguousReference,
                        range,
                    ));
            }
            // The qualifier resolves (a prefix names a type or every segment is a
            // real package) — nothing to report for the base here.
            QualifierOutcome::Resolved => {}
            // Not a qualifier → J06004, guarded like J06006 (only sound when the
            // enclosing type's supertype chain is fully resolved, so the name is
            // not an inherited member of a type we could not load).
            QualifierOutcome::NotQualifier => {
                if !name_resolves_as_type(ctx, name, ctx.expr_position(expr_id))
                    && !file_declares_type_named(ctx, name.as_str())
                    && !(file_declares_enum_constant_named(ctx, name.as_str())
                        && ctx.is_case_constant(expr_id))
                    && !vlie_inference_context::utils::in_scope_type_param_names(ctx).contains(name.as_str())
                    && enclosing_supertypes_fully_resolved(ctx)
                    // Resolve-then-flag: `resolve_name_in_body` returned empty above,
                    // but that also happens when a name exists and was filtered for
                    // visibility. Check the unfiltered tower before concluding
                    // "unresolved" — a name that exists but is inaccessible gets
                    // J04001/J04006, never the misleading "cannot find symbol".
                    && !report_bare_name_inaccessible(ctx, scope, name, expr_id)
                {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::UnresolvedName,
                            ctx.expr_diagnostic_range(expr_id),
                            [name.clone()],
                        ));
                }
            }
        }
    }

    // K06004 (bare-name category): a Kotlin bare reference that resolves to no
    // value anywhere in the tower. The resolver already covers locals, implicit
    // receivers, class members, extensions, top-level functions, and the import
    // map; the guards below add the categories it does not surface as candidates
    // (a same-file top-level property, an in-scope type or type parameter, a
    // same-file/enum classifier) and, for a dotted receiver, defer to the
    // qualifier walk so a package/type prefix is never mis-flagged.
    if candidates.is_empty()
        && segments.len() == 1
        && matches!(
            ctx.fim().language,
            vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
        )
        // An `it` whose lambda's target is unknown may be its implicit parameter,
        // whether used bare or as a dotted receiver.
        && implicit_it.is_none()
        // An assignment target is resolved for navigation only: a name that
        // fails to resolve there is not reported, unless the bare property is
        // readable at this API version while its `@set:SinceKotlin` setter is
        // unavailable.
        && !ctx.is_assignment_target(expr_id)
    {
        match kotlin_classify_qualifier(ctx, expr_id) {
            KtQualifier::UnresolvedSegment(seg, range) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                        range,
                        [seg],
                    ));
            }
            KtQualifier::Resolved => {}
            KtQualifier::NotQualifier => {
                if !name_resolves_as_type(ctx, name, ctx.expr_position(expr_id))
                    && !file_declares_type_named(ctx, name.as_str())
                    && !file_declares_top_level_value_named(ctx, name.as_str())
                    && !vlie_inference_context::utils::in_scope_type_param_names(ctx).contains(name.as_str())
                    && enclosing_supertypes_fully_resolved(ctx)
                    // Resolve-then-flag: see the matching Java guard above.
                    && !report_bare_name_inaccessible(ctx, scope, name, expr_id)
                {
                    let range = ctx.expr_diagnostic_range(expr_id);
                    let report =
                        if denotes_several_classifiers(ctx, name, ctx.expr_position(expr_id)) {
                            ctx.fim().ambiguous_classifier(name, range)
                        } else {
                            unresolved_read(ctx, expr_id, scope, name).map(|kind| {
                                vlie_diagnostics::Diagnostic::with_args(kind, range, [name.clone()])
                            })
                        };
                    ctx.in_progress.diagnostics.extend(report);
                }
            }
        }
    }

    if candidates.is_empty()
        && segments.len() == 1
        && write
        && api_unavailable_bare_setter::<Walk>(ctx, expr_id, name)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                ctx.expr_diagnostic_range(expr_id),
                [name.clone()],
            ));
        // The read alternative is diagnostic evidence only. In particular,
        // neither a property nor a same-named classifier becomes the write
        // target, which remains unresolved for RHS expected-type lookup.
        ctx.in_progress
            .path_resolutions
            .insert(expr_id, ResolvedName::Error);
        return ctx.error_ty();
    }

    let mut resolved = value_candidate(ctx, &candidates);
    // A bare, single-segment name that is not a value but names a *type* is a
    // static-access receiver (`Outer.Inner`, `System.out`). Resolve it as a type
    // so member and nested-type access on it reach a real owner — which is what
    // lets static-member typing, J06006, and J04004 see through the receiver
    // instead of poisoning it to `error`. The J06001/J06004 classification above
    // has already run against the empty *value* candidate set, so this does not
    // perturb "cannot find symbol".
    if matches!(resolved, ResolvedName::Error)
        && segments.len() == 1
        && let Some(tid) = resolve_read_name_as_type_id(ctx, name, ctx.expr_position(expr_id))
    {
        // J04006 / K04004: `resolve_type_ref_to_id` (unlike `resolve_name_in_body`)
        // never filters by visibility — it is the general TypeRef resolver, shared
        // with declaration positions where "found but inaccessible" is exactly what
        // must be reported, not silently dropped. So a bare type reference here
        // needs its own resolve-then-flag check; nothing downstream re-derives it.
        let range = ctx.expr_diagnostic_range(expr_id);
        report_inaccessible_type(ctx, tid, range);
        resolved = ResolvedName::Type(tid);
    }
    if matches!(resolved, ResolvedName::Error)
        && segments.len() == 1
        && let Some(tid) = type_var_qualifier_bound(ctx, expr_id, name)
    {
        resolved = ResolvedName::Type(tid);
    }
    ctx.in_progress
        .path_resolutions
        .insert(expr_id, resolved.clone());
    vlie_inference_receiver_constraints::receiver_call_constraints::record_dispatch_receiver(
        ctx, expr_id, &resolved, None,
    );

    match resolved {
        ResolvedName::ScriptProperty { file, item_index } => {
            let Some(sf) = ctx.db.lookup_file(file) else {
                return ctx.error_ty();
            };
            let Some(vlie_item_tree::Item::Property(property)) =
                ctx.declarations(sf).items.get(item_index as usize)
            else {
                return ctx.error_ty();
            };
            let ty = match vlie_inference_member_attribution::property_cycles::read_type_ref(
                ctx, None, file, property,
            ) {
                Some(ty) => Some(resolve_type_ref_impl(ctx.db, ctx.fim(), ty)),
                None => {
                    vlie_inference_type_lookup::property_type_inference::inferred_property_type(
                        ctx,
                        sf,
                        &vlie_hir_queries::ItemLoc::top_level(item_index),
                        0,
                        property,
                    )
                }
            };
            ty.map(InferTy::Resolved).unwrap_or_else(|| ctx.error_ty())
        }
        ResolvedName::Captured { owner, binding } => {
            let Some(declared) =
                vlie_inference_type_attribution::class_facts::captured_declared_type(
                    ctx, owner, binding,
                )
            else {
                return ctx.error_ty();
            };
            if ctx.is_assignment_target(expr_id) {
                return InferTy::Resolved(declared);
            }
            let target = vlie_inference_flow_facts::NarrowTarget::Captured { owner, binding };
            let narrowed = ctx
                .refinements
                .narrowed_type_target(&target, declared, ctx.db);
            InferTy::Resolved(apply_local_smartcast::<Walk>(
                ctx, expr_id, owner, binding, declared, narrowed,
            ))
        }
        ResolvedName::Local(b) => {
            let base = ctx
                .binding_types
                .get(&b)
                .cloned()
                .unwrap_or_else(|| ctx.error_ty());
            // Apply active smart-cast narrowings — local references reach here
            // as paths, so this is where narrowing takes effect on reads.
            if let InferTy::Resolved(ty) = &base
                && !ctx.is_assignment_target(expr_id)
            {
                return InferTy::Resolved(local_smartcast::<Walk>(ctx, expr_id, b, *ty));
            }
            base
        }
        ResolvedName::Type(tid) => {
            // A Kotlin classifier standing in bare value position (not the
            // receiver of a dot access, the callee of a call, or the left side of
            // a callable reference) is used as a value. Value-namespace
            // resolution already failed above, so an `object` never reaches here
            // as a plain classifier; a classifier is a value only through its
            // companion object (K06009 when it has none).
            let value_use = segments.len() == 1
                && matches!(
                    ctx.fim().language,
                    vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
                )
                && kotlin_classifier_in_value_position(ctx, expr_id);
            if value_use && let Some(value) = kotlin_classifier_value(ctx, expr_id, tid, name) {
                return value;
            }
            // A bare name resolving to a type is a static type reference — record
            // it so a following `.Nested` access is seen as static, not instance
            // (K06006). A companion value is a value, not a type reference.
            ctx.in_progress.record_type_name(expr_id, tid);
            if erroneous_class(ctx, tid) {
                return ctx.error_ty();
            }
            InferTy::Resolved(Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: if vlie_inference_context::utils::is_java(ctx) {
                        vlie_inference_context::context::enclosing_type_of(
                            ctx.db,
                            ctx.view,
                            tid,
                            None,
                            enclosing_owner_type_id(ctx),
                        )
                    } else {
                        None
                    },
                },
                Nullability::NotNull,
            ))
        }
        ResolvedName::Extension {
            receiver,
            member_index,
        } => {
            let around: Vec<_> =
                vlie_inference_receiver_lookup::receiver_scope::receivers_around_class(ctx)
                    .into_iter()
                    .map(|around| around.ty)
                    .collect();
            let extended: Vec<Type<'db>> =
                vlie_inference_receiver_lookup::receiver_scope::extension_type(ctx, None)
                    .into_iter()
                    .chain(around)
                    .collect();
            let Some(ty) = extended
                .iter()
                .find_map(|ty| {
                    vlie_inference_receiver_lookup::receiver_scope::class_with_members_of(
                        ctx, *ty, receiver,
                    )
                })
                .or_else(|| extended.first().copied())
            else {
                return ctx.error_ty();
            };
            check_member_visible(ctx, receiver, member_index, expr_id);
            let base = member_type_on_extension_receiver(ctx, receiver, member_index, ty);
            member_smartcast::<Walk>(ctx, expr_id, name, (receiver, ty), member_index, base)
        }
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            // Keep the selected field for recovery even if its implicit
            // receiver lies across a static boundary.
            if segments.len() == 1
                && vlie_inference_context::utils::is_java(ctx)
                && is_instance_member(ctx, owner, member_index)
                && member_scope_is_static_context(ctx, owner)
            {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::NonStaticReferenceFromStaticContext,
                        ctx.expr_diagnostic_range(expr_id),
                        [name.clone()],
                    ));
            }
            // An unqualified reference to a field/property declared on a
            // *superclass* of the enclosing type must substitute that
            // superclass's own type parameters with the enclosing type's
            // actual arguments (`class Grand<N> { N wrapped; }` inherited by
            // `Leaf extends Grand<Concrete>` — inside `Leaf`, bare `wrapped`
            // is `Concrete`, not the unsubstituted `N`). Without this, the
            // field kept its raw type-parameter type, which later fell
            // through to a same-named sibling method on the enclosing class
            // during overload resolution instead of the real member on
            // `Concrete`.
            if !vlie_inference_context::utils::is_java(ctx) {
                check_member_visible(ctx, owner, member_index, expr_id);
            }
            let base = member_type_from_index_via_receiver(
                ctx,
                owner,
                member_index,
                implicit_receiver_for_property(ctx, owner, member_index),
            );
            // K17001 / member-property smart cast: an unqualified member property
            // read under an active narrowing guard is narrowed when the property
            // is stable, or reported as impossible when it is not.
            if segments.len() == 1 {
                let receiver = implicit_receiver_for_owner(ctx, owner);
                member_smartcast::<Walk>(ctx, expr_id, name, (owner, receiver), member_index, base)
            } else {
                base
            }
        }
        _ => ctx.error_ty(),
    }
}

/// K17005: apply an active smart-cast narrowing to a local read, or defer
/// stability reporting until `fixup` once `in_place_closures` covers the full
/// body. Shared by every ordinary local-read site (`Path` and `LocalRef`
/// expressions); the implicit-invoke callee position has its own check
/// (K17006, `check_unsafe_implicit_invoke`). Returns `base` unchanged when
/// there is no active narrowing.
pub fn local_smartcast<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    base: Type<'db>,
) -> Type<'db> {
    if ctx.refinements.narrows(binding) && !vlie_inference_context::utils::is_java(ctx) {
        ctx.smart_cast_reads.insert(expr_id);
    }
    let narrowed = ctx.refinements.narrowed_type(binding, base, ctx.db);
    apply_local_smartcast::<Walk>(ctx, expr_id, ctx.func, binding, base, narrowed)
}

/// Whether the simple name `head`, read at `expr_id`, means a value or a
/// type, which hides a package of that name. Kotlin properties can also be
/// supplied by the implicit receiver tower.
pub fn names_a_value_or_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    head: &str,
) -> bool {
    let candidates = path_candidates(ctx, path_scope(ctx, expr_id), head);
    if candidates
        .iter()
        .any(|name| !crate::callable_ref_mod::is_extension(ctx, name))
        || resolve_read_name_as_type_id(ctx, head, ctx.expr_position(expr_id)).is_some()
    {
        return true;
    }
    !vlie_inference_context::utils::is_java(ctx)
        && ctx.reads_if(|| {
            vlie_inference_candidate_preparation::extension_property_lookup::before::<Walk>(ctx, expr_id, head, &candidates)
                .is_some()
                || vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id)
                    .into_iter()
                    .any(|receiver| {
                        !kotlin_property_hidden(ctx, receiver, head, FieldScope::InstanceOnly)
                            && vlie_inference_candidate_mapping::extension_member_lookup::member_property(
                                ctx,
                                receiver,
                                head,
                                FieldScope::InstanceOnly,
                            )
                            .is_some()
                    })
                || vlie_inference_candidate_preparation::extension_property_lookup::on_implicit_receiver::<Walk>(
                    ctx, expr_id, head,
                )
                .is_some()
        })
}

/// Resolves a package-qualified Kotlin property. A local value or
/// classifier with the first segment's name hides the package, as in a call.
pub fn package_qualified_property<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: ExprId<'db>,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> Option<PackageProperty<'db>> {
    let package = qualifier_prefix_package(ctx, receiver)?;
    let property = package_property(ctx, &package, name, use_site)?;
    let head = package
        .split_once('.')
        .map_or(package.as_str(), |(head, _)| head);
    (!names_a_value_or_type::<Walk>(ctx, expr, head)).then_some(property)
}

/// Record the selected field and apply the getter contract on a Kotlin read.
/// `receiver` is the value it is read from: where the receiver names a
/// classifier, that object or its companion object.
pub fn record_selected_field<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver: Type<'db>,
    field: &SelectedField<'db>,
) {
    ctx.in_progress
        .field_resolutions
        .insert(expr, Some((field.owner, field.member_index)));
    if !vlie_inference_context::utils::is_java(ctx) {
        ctx.in_progress
            .dispatch_receiver_types
            .insert(expr, receiver);
        vlie_inference_flow_attribution::contract_returns::apply_getter_contracts::<Walk>(
            ctx,
            expr,
            receiver_expr,
            vlie_inference_contract_attribution_kotlin::contracts::ContractSource::Getter {
                owner: field.owner,
                member_index: field.member_index,
                receiver,
                dispatch: None,
            },
        );
    }
}

/// K06004 for a Kotlin `a.b.name` read where the package `a.b` declares
/// nothing called `name`. A name another `.` segment follows is the
/// qualifier walk's to report (`kotlin_classify_qualifier`).
pub fn report_missing_package_member<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    name: &str,
) {
    let Some(package) = qualifier_prefix_package(ctx, receiver) else {
        return;
    };
    let from = ctx.fim().file;
    let head = package
        .split_once('.')
        .map_or(package.as_str(), |(head, _)| head);
    if qualifier_walk_reads_past(ctx, receiver, &package)
        || !vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &package)
        || vlie_declarations_kotlin::package_type_alias(ctx.db, from, &package, name).is_some()
        || vlie_declaration_index::package_exists(
            ctx.db,
            ctx.fim().language,
            &format!("{package}.{name}"),
        )
        || !vlie_declaration_index::source_package_members(ctx.db, from, &package, name).is_empty()
        || vlie_declaration_index::classpath_package_members(ctx.db, ctx.view, &package, name)
            .next()
            .is_some()
        || names_a_value_or_type::<Walk>(ctx, expr_id, head)
    {
        return;
    }
    let range = ctx.selected_name_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
            range,
            [SmolStr::new(name)],
        ));
}

/// Resolve `field_name` against the narrowed type of an unstable non-null
/// member property receiver when the declared receiver type lacked it.
pub fn resolve_field_on_narrowed<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    narrowed: Type<'db>,
    field_name: &str,
) -> Option<InferTy<'db>> {
    for site in vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, narrowed) {
        if !kotlin_property_hidden(ctx, site, field_name, FieldScope::InstanceOnly)
            && let Some(field) = select_field(ctx, site, field_name, FieldScope::InstanceOnly)
        {
            record_selected_field::<Walk>(ctx, expr_id, receiver_expr, site, &field);
            check_member_visible(ctx, field.owner, field.member_index, expr_id);
            return Some(InferTy::Resolved(field.ty));
        }
        if let Some(property) = vlie_inference_candidate_preparation::java_property_lookup::find(
            ctx,
            expr_id,
            site,
            field_name,
            Getters::Any,
        ) {
            return Some(
                vlie_inference_candidate_preparation::java_property_lookup::read(
                    ctx, expr_id, property,
                ),
            );
        }
    }
    crate::extension_property_attribution::infer_access::<Walk>(
        ctx,
        expr_id,
        receiver_expr,
        narrowed,
        field_name,
    )
}

/// Resolve a bare Kotlin `when` arm against its subject's sealed hierarchy,
/// checking K06016 when an ordinary value competes with the shorthand.
/// Enum constants use the same ambiguity check.
pub(crate) fn resolve_when_shorthand<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    scrutinee_ty: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    if !matches!(
        ctx.fim().language,
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
    ) {
        return None;
    }
    let vlie_hir_queries::Expr::Path(path) = &ctx.bwsm.body.exprs[expr_id] else {
        return None;
    };
    let [name] = path.segments.as_ref() else {
        return None;
    };
    let name = name.clone();
    let InferTy::Resolved(expected) = scrutinee_ty else {
        return None;
    };
    let scrutinee_tid = context_classifier(ctx, scrutinee_ty)?;
    let leaves = sealed_object_leaves(ctx, scrutinee_tid, name.as_str());
    let entry = enum_constant_member(ctx, scrutinee_tid, name.as_str());
    let is_enum = entry.is_some();
    if !is_enum && leaves.is_empty() {
        return None;
    }

    let site = UseSite {
        imports: ctx.fim(),
        func: ctx.func,
        body: &ctx.bwsm,
        scope: path_scope(ctx, expr_id),
    };
    let mut ordinary_candidates = resolve_matching_value_in_body(
        ctx.db,
        &site,
        name.as_str(),
        &ctx.resolution_facts(),
        &|candidate| is_read_candidate(ctx, candidate),
    );
    // The value tower leaves classifier names to infer_path's type fallback.
    // A visible Kotlin classifier that denotes a value can compete too.
    if !leaves.is_empty()
        && ordinary_candidates.is_empty()
        && let Some(tid) = resolve_read_name_as_type_id(ctx, &name, ctx.expr_position(expr_id))
            .map(|tid| vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, tid))
        && inaccessible_type_visibility(ctx, tid).is_none()
        && matches!(
            classify_classifier_value(ctx, tid),
            ClassifierValue::Object | ClassifierValue::Companion(_)
        )
    {
        ordinary_candidates.push(ResolvedName::Type(tid));
    }
    // Inside the enum the name reaches the constant itself; an ordinary
    // lookup reaching the same singleton likewise adds no competing value.
    let same = |candidate: &ResolvedName<'db>| match candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            is_enum
                && vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, *owner)
                    == vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, scrutinee_tid)
                && ctx
                    .type_decl(*owner)
                    .member(ctx.db, *member_index)
                    .is_some_and(|m| {
                        matches!(m.kind, vlie_declaration_types::MemberDeclKind::EnumConstant)
                    })
        }
        ResolvedName::Type(tid) => leaves.contains(&vlie_declaration_index::canonical_in_view(
            ctx.db, ctx.view, *tid,
        )),
        _ => false,
    };
    if leaves.len() <= 1 && ordinary_candidates.iter().all(same) {
        // An entry that ordinary lookup reaches too resolves that way.
        if is_enum && leaves.is_empty() && !ordinary_candidates.is_empty() {
            return None;
        }
        return Some(record_context_name(
            ctx,
            expr_id,
            scrutinee_tid,
            entry,
            &leaves,
        ));
    }

    // Ordinary resolution is sufficient when its value already satisfies the
    // expected type. The contextual candidate only competes with an ordinary
    // value whose resolved type cannot satisfy that expectation. Type the
    // selected ordinary path once, retaining its binding and recovery facts.
    let ordinary = if ordinary_candidates.is_empty() {
        None
    } else {
        let inferred = infer_path::<Walk>(ctx, expr_id, std::slice::from_ref(&name));
        match &inferred {
            InferTy::Resolved(value)
                if !value.has_error(ctx.db)
                    && !vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
                        .is_subtype(*value, *expected) => {}
            _ => return Some(inferred),
        }
        Some(inferred)
    };

    if ctx.kotlinc_has(vlie_core::KotlincChange::ContextSensitiveAmbiguity) {
        let scrutinee_name = scrutinee_tid
            .fqn(ctx.db)
            .class_path
            .last()
            .map(|s| SmolStr::new(s.as_str()))
            .unwrap_or_else(|| SmolStr::new("?"));
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KContextSensitiveResolutionAmbiguity,
                ctx.expr_diagnostic_range(expr_id),
                [scrutinee_name, name],
            ));
    }
    Some(ordinary.unwrap_or_else(|| ctx.error_ty()))
}
