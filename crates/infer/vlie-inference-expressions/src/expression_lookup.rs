// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes class, field, index and member-access expressions.

use smol_str::SmolStr;
use vlie_hir_queries::ExprId;
use vlie_salsa::DeclOrigin;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_declaration_types::FieldScope;
use vlie_inference_candidate_preparation::value_member_lookup::select_field_for_use;
use vlie_inference_candidate_preparation::value_member_lookup::select_field_on_receiver_for_use;
use vlie_inference_expression_disambiguation::path_and_field_attribution::finish_selected_field;
use vlie_inference_expression_disambiguation::path_and_field_attribution::names_a_value_or_type;
use vlie_inference_expression_disambiguation::path_and_field_attribution::package_qualified_property;
use vlie_inference_expression_disambiguation::path_and_field_attribution::record_selected_field;
use vlie_inference_expression_disambiguation::path_and_field_attribution::report_missing_package_member;
use vlie_inference_expression_disambiguation::path_and_field_attribution::resolve_field_on_narrowed;
use vlie_inference_flow_attribution::smart_cast_application::field_smartcast;
use vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible;
use vlie_inference_member_attribution::member_access_and_type_resolution::inaccessible_type_visibility;
use vlie_inference_member_attribution::member_access_and_type_resolution::known_callback_top;
use vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_property_hidden_for_use;
use vlie_inference_member_attribution::member_access_and_type_resolution::nested_type_access;
use vlie_inference_member_attribution::member_access_and_type_resolution::report_inaccessible_type;
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_new_class_type;
use vlie_inference_overload_applicability::member_type_lookup::member_type_from_index;
use vlie_inference_type_attribution::member_type_projection::PackageProperty;
use vlie_inference_type_attribution::member_type_projection::enum_constant_member;
use vlie_inference_type_attribution::member_type_projection::every_class_is_declared;
use vlie_inference_type_attribution::member_type_projection::qualified_package_type_id;
use vlie_inference_type_attribution::member_type_projection::qualifier_prefix_package;
use vlie_inference_type_attribution::member_type_projection::resolved_package;
use vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved;
use vlie_inference_type_lookup::body_scope_type_lookup::bounds_fully_resolved;
use vlie_inference_type_lookup::body_scope_type_lookup::check_top_level_visible;
use vlie_inference_type_lookup::body_scope_type_lookup::class_name_type;
use vlie_inference_type_lookup::body_scope_type_lookup::innermost_class;
use vlie_inference_type_lookup::body_scope_type_lookup::report_inaccessible_enclosing_type;
use vlie_inference_type_lookup::body_scope_type_lookup::report_instance_field_through_type;

/// The type of `A.field_name` where `A` is a class's name, which reads no
/// instance member: a static field or property of the class, a type nested in
/// it, one of its enum entries, or else what its companion object gives as a
/// receiver (REQ-9948).
pub fn infer_class_name_access<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver_t: Type<'db>,
    field_name: &str,
) -> InferTy<'db> {
    let TypeKind::Applied { base: class, .. } = *receiver_t.kind(ctx.db) else {
        return ctx.error_ty();
    };
    let use_site = if ctx.is_assignment_target(expr_id) {
        vlie_declaration_index::KotlinApiUseSite::Write
    } else {
        vlie_declaration_index::KotlinApiUseSite::Read
    };
    if let Some(field) = select_field_for_use(
        ctx,
        receiver_t,
        field_name,
        FieldScope::StaticOnly,
        use_site,
    ) {
        if field.member_index == vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX
            && let Some(ty) =
                nested_type_access(ctx, expr_id, receiver_expr, receiver_t, class, field_name)
        {
            return ty;
        }
        ctx.in_progress
            .field_resolutions
            .insert(expr_id, Some((field.owner, field.member_index)));
        check_member_visible(ctx, field.owner, field.member_index, expr_id);
        return InferTy::Resolved(field_smartcast::<Walk>(
            ctx,
            expr_id,
            receiver_expr,
            field_name,
            field.owner,
            field.member_index,
            field.ty,
        ));
    }
    if let Some(ty) = nested_type_access(ctx, expr_id, receiver_expr, receiver_t, class, field_name)
    {
        return ty;
    }
    if let Some(index) = enum_constant_member(ctx, class, field_name) {
        ctx.in_progress
            .field_resolutions
            .insert(expr_id, Some((class, index)));
        return InferTy::Resolved(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: class,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        ));
    }
    if let Some(value) = vlie_inference_receiver_lookup::receiver_scope::companion_value(ctx, class)
    {
        // K04004: the class's name stands for a companion that is hidden.
        if let TypeKind::Applied {
            base: companion, ..
        } = *value.kind(ctx.db)
            && inaccessible_type_visibility(ctx, companion).is_some()
        {
            let range = ctx.selected_name_range(receiver_expr);
            report_inaccessible_type(ctx, companion, range);
        }
        return infer_field_access::<Walk>(
            ctx,
            expr_id,
            receiver_expr,
            &InferTy::Resolved(value),
            field_name,
        );
    }
    // No value stands behind the name, so no extension takes it. A companion
    // the declaration can't rule out could hold the member.
    if ctx.type_decl(class).companion_fact(ctx.db) != vlie_declaration_types::CompanionFact::Unknown
        && vlie_inference_type_attribution::invocation_types::members_are_known(ctx, receiver_t)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(field_name)],
            ));
    }
    ctx.error_ty()
}

/// Infer field access.
pub fn infer_field_access<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver_ty: &InferTy<'db>,
    field_name: &str,
) -> InferTy<'db> {
    // A selection with no name, which the parser reported, names no member,
    // and its failed lookup reports nothing more.
    if field_name == vlie_hir_queries::MISSING_NAME {
        return ctx.error_ty();
    }
    let receiver_t = match receiver_ty {
        InferTy::Resolved(t) => *t,
        InferTy::Var(_) => return ctx.error_ty(),
        // A literal in receiver position has no expected type to follow.
        literal => vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, literal),
    };
    // A capture's fields are its upper bound's, read through that bound's own
    // capture (`Attr.visitSelect` selects in `capture(site.getUpperBound())`).
    let receiver_t = match receiver_t.kind(ctx.db) {
        TypeKind::Captured { .. } if vlie_inference_context::utils::is_java(ctx) => {
            vlie_inference_context::utils::capture_at_expression(
                ctx,
                receiver_expr,
                receiver_t.capture_upper_bound(ctx.db),
            )
        }
        _ => receiver_t,
    };
    let use_site = if ctx.is_assignment_target(expr_id) {
        vlie_declaration_index::KotlinApiUseSite::Write
    } else {
        vlie_declaration_index::KotlinApiUseSite::Read
    };
    // A type variable's fields are its bounds' (JLS 4.4, 4.9), so spring's
    // `entity.createdDate` with `entity` an `E extends Entity` is `Entity`'s
    // `Instant` field, as a method call on it is `Entity`'s method.
    // Kotlin reads the members of an intersection or a flexible receiver's
    // lower bound through the same receiver class projection as method calls.
    if matches!(receiver_t.kind(ctx.db), TypeKind::TypeParam { .. })
        || (!vlie_inference_context::utils::is_java(ctx)
            && matches!(
                receiver_t.kind(ctx.db),
                TypeKind::Intersection(_) | TypeKind::Flexible { .. }
            ))
    {
        if !vlie_inference_context::utils::is_java(ctx) {
            let base_scope = if ctx.in_progress.is_type_name(receiver_expr) {
                FieldScope::Any
            } else {
                FieldScope::InstanceOnly
            };
            if let Some(field) =
                select_field_on_receiver_for_use(ctx, receiver_t, field_name, base_scope, use_site)
                && !field.hidden
            {
                return finish_selected_field::<Walk>(
                    ctx,
                    expr_id,
                    receiver_expr,
                    field_name,
                    field,
                );
            }
            if !ctx.in_progress.is_type_name(receiver_expr)
                && let Some(property) =
                    vlie_inference_candidate_preparation::java_property_lookup::find(
                        ctx,
                        expr_id,
                        receiver_t,
                        field_name,
                        Getters::Accessible,
                    )
            {
                return vlie_inference_candidate_preparation::java_property_lookup::read(
                    ctx, expr_id, property,
                );
            }
            if let Some(ty) =
                vlie_inference_expression_disambiguation::extension_property_attribution::infer_access::<Walk>(
                    ctx,
                    expr_id,
                    receiver_expr,
                    receiver_t,
                    field_name,
                )
            {
                return ty;
            }
        }
        for bound in vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver_t)
        {
            let before = ctx.in_progress.diagnostics.len();
            let ty = infer_field_access::<Walk>(
                ctx,
                expr_id,
                receiver_expr,
                &InferTy::Resolved(bound),
                field_name,
            );
            let resolved = |found: Option<&Option<_>>| matches!(found, Some(Some(_)));
            if resolved(ctx.in_progress.field_resolutions.get(expr_id))
                || resolved(ctx.in_progress.call_resolutions.get(expr_id))
                || ctx.in_progress.is_type_name(expr_id)
            {
                return ty;
            }
            ctx.in_progress.diagnostics.truncate(before);
        }
        if vlie_inference_context::utils::is_java(ctx)
            && matches!(receiver_t.kind(ctx.db), TypeKind::TypeParam { .. })
        {
            if bounds_fully_resolved(ctx, receiver_t)
                && !receiver_t.has_error(ctx.db)
                && !receiver_t.has_infer_var(ctx.db)
            {
                let recv_label = ctx.type_printer().display_type(receiver_t);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::UnresolvedField,
                        ctx.expr_diagnostic_range(expr_id),
                        [SmolStr::new(field_name), SmolStr::new(&recv_label)],
                    ));
            }
            return ctx.error_ty();
        }
    }
    // J08003: a `.member` selection on a primitive value has no member table to
    // consult. Flag it and poison the access so sibling typing continues.
    if vlie_inference_context::utils::is_java(ctx)
        && let TypeKind::Primitive(_) = receiver_t.kind(ctx.db)
    {
        let label = ctx.type_printer().display_type(receiver_t);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::CannotDereference,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(&label)],
            ));
        return ctx.error_ty();
    }
    // A Java array's `.length` is a pseudo-field the language itself
    // synthesizes — never a real declared member, so it has no `Applied`
    // owner to look up a field on at all. Left unhandled, every array
    // `.length` access typed as the generic `Object` fallback below, which
    // then broke any subsequent use expecting `int` (an array-typed
    // parameter position, an arithmetic operand, …).
    if let TypeKind::Array(element) = receiver_t.kind(ctx.db)
        && field_name == "length"
    {
        // J04004: the array's class is a member of its element class, so an
        // element class inaccessible here makes `length` inaccessible too
        // (JLS 10.7, 6.6.1).
        let mut element = *element;
        while let TypeKind::Array(inner) = element.kind(ctx.db) {
            element = *inner;
        }
        if let TypeKind::Applied { base, .. } = element.kind(ctx.db)
            && matches!(base.origin(ctx.db), DeclOrigin::Source(_))
        {
            report_inaccessible_enclosing_type(ctx, *base, expr_id);
        }
        return InferTy::Resolved(ctx.value_type(vlie_type_model::PrimitiveType::Int));
    }
    let TypeKind::Applied {
        base: owner_tid, ..
    } = receiver_t.kind(ctx.db)
    else {
        // A package-qualified static access (`io.vavr.collection.List.of(...)`,
        // `a.Bag.CONST`) never resolves as an ordinary value: each leading
        // segment (`io`, `io.vavr`, `io.vavr.collection`, …) is a package, not
        // a value or a type, so `receiver_expr`'s own inferred type is `Error`
        // here — the package prefix has nothing to *be* — and this whole
        // access looked like a field selection on garbage. Reconstruct the
        // qualifier chain directly from the (already-lowered) receiver
        // expression's own structure — a `Path`/`FieldAccess` nest mirrors the
        // source's dotted segments exactly — and try it as
        // `<qualifier-so-far>.field_name`; a real package + top-level type
        // resolves it to that type, exactly as if `field_name` had been
        // written as a bare, imported reference. Every other consumer of this
        // return value (a following `.member`/`.method(...)`) already handles
        // an `Applied` receiver normally; unresolved anywhere means the
        // receiver truly is not a qualifier prefix, so the pre-existing
        // `Object` fallback stays exactly as it always has. Accessibility
        // is *not* re-checked/reported here: `infer_path`'s own
        // single-segment fallback (`classify_qualifier`, triggered for
        // this same chain's innermost leaf segment, evaluated first in
        // the bottom-up walk) already walks and flags an inaccessible
        // type once — reporting it again here would double the
        // diagnostic for the identical root cause.
        let package = if ctx.fim().language.is_kotlin() {
            resolved_package(ctx, receiver_expr)
        } else {
            qualifier_prefix_package(ctx, receiver_expr)
        };
        if let Some(pkg) = package.as_deref()
            && let Some(tid) =
                vlie_name_resolution::package_class(ctx.db, ctx.fim().file, pkg, field_name)
        {
            if vlie_inference_context::utils::is_java(ctx) {
                // Resolving the complete qualified type establishes the
                // namespace of every package prefix in its receiver chain.
                // They have no value type, including when completion of a
                // class reached through the selected type later fails.
                let mut segments: Vec<_> = pkg.split('.').map(vlie_item_tree::Name::new).collect();
                let mut prefix = receiver_expr;
                loop {
                    ctx.in_progress.path_resolutions.insert(
                        prefix,
                        vlie_name_resolution::ResolvedName::Package(vlie_item_tree::PackageName(
                            segments.clone().into_boxed_slice(),
                        )),
                    );
                    let vlie_hir_queries::Expr::FieldAccess { receiver, .. } =
                        &ctx.bwsm.body.exprs[prefix]
                    else {
                        break;
                    };
                    prefix = *receiver;
                    segments.pop();
                }
            }
            return class_name_type(ctx, expr_id, tid);
        }
        // A receiver that is itself `Error` — an unresolved name already
        // reported (J06001/J06004) — knows nothing about `field_name`, so
        // the access is unknown too. `Object` would be an invented fact,
        // and inventing it makes every use of the value contradict its
        // real context: byte-buddy's Android module reads `R.id.…` from an
        // aapt-generated class that is absent here, and each read drew a
        // second report ("requires 'int' but 'Object' was passed") beside
        // the unresolved-qualifier one it already had. A fully known
        // Kotlin intersection can report an absent member after extension
        // lookup.
        if matches!(receiver_t.kind(ctx.db), TypeKind::Error) {
            if ctx.fim().language.is_kotlin() {
                if let Some(property) =
                    package_qualified_property(ctx, receiver_expr, field_name, use_site)
                {
                    let PackageProperty {
                        owner,
                        index,
                        source,
                    } = property;
                    if let Some(file) = source {
                        check_top_level_visible(ctx, file, index, expr_id);
                    }
                    ctx.in_progress
                        .field_resolutions
                        .insert(expr_id, Some((owner, index)));
                    return member_type_from_index(ctx, owner, index);
                }
                if let Some(package) = package {
                    let joined = format!("{package}.{field_name}");
                    if vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &joined) {
                        ctx.in_progress.path_resolutions.insert(
                            expr_id,
                            vlie_name_resolution::ResolvedName::Package(
                                vlie_item_tree::PackageName(
                                    joined.split('.').map(vlie_item_tree::Name::new).collect(),
                                ),
                            ),
                        );
                        return ctx.error_ty();
                    }
                }
                report_missing_package_member(ctx, expr_id, receiver_expr, field_name);
            }
            return ctx.error_ty();
        }
        if let Some(ty) =
            vlie_inference_expression_disambiguation::extension_property_attribution::infer_access::<
                Walk,
            >(ctx, expr_id, receiver_expr, receiver_t, field_name)
        {
            return ty;
        }
        if ctx.fim().language.is_kotlin()
            && matches!(receiver_t.kind(ctx.db), TypeKind::Intersection(_))
            && vlie_inference_type_attribution::invocation_types::members_are_known(ctx, receiver_t)
            && report_missing_kotlin_field::<Walk>(ctx, expr_id, field_name, receiver_t, use_site)
        {
            return ctx.error_ty();
        }
        return ctx.error_ty();
    };

    if vlie_inference_receiver_lookup::receiver_scope::class_qualifier(ctx, receiver_expr)
        == Some(*owner_tid)
    {
        return infer_class_name_access::<Walk>(
            ctx,
            expr_id,
            receiver_expr,
            receiver_t,
            field_name,
        );
    }

    let field_scope = if !vlie_inference_context::utils::is_java(ctx)
        && !ctx.in_progress.is_type_name(receiver_expr)
    {
        FieldScope::InstanceOnly
    } else {
        FieldScope::Any
    };
    let field_scope = vlie_inference_receiver_lookup::receiver_scope::narrow_field_scope(
        ctx,
        receiver_t,
        field_scope,
    );

    // A field or property the code can't access yields to the property of a
    // Java getter it can, and then to an extension (REQ-9917).
    if !vlie_inference_context::utils::is_java(ctx)
        && kotlin_property_hidden_for_use(ctx, receiver_t, field_name, field_scope, use_site)
    {
        if let Some(property) = vlie_inference_candidate_preparation::java_property_lookup::find(
            ctx,
            expr_id,
            receiver_t,
            field_name,
            Getters::Accessible,
        ) {
            return vlie_inference_candidate_preparation::java_property_lookup::read(
                ctx, expr_id, property,
            );
        }
        if let Some(ty) =
            vlie_inference_expression_disambiguation::extension_property_attribution::infer_access::<
                Walk,
            >(ctx, expr_id, receiver_expr, receiver_t, field_name)
        {
            return ty;
        }
    }

    if let Some(field) = select_field_for_use(ctx, receiver_t, field_name, field_scope, use_site) {
        record_selected_field::<Walk>(ctx, expr_id, receiver_expr, receiver_t, &field);
        check_member_visible(ctx, field.owner, field.member_index, expr_id);
        report_instance_field_through_type(
            ctx,
            expr_id,
            receiver_expr,
            field.owner,
            field.member_index,
            field_name,
        );
        return InferTy::Resolved(field_smartcast::<Walk>(
            ctx,
            expr_id,
            receiver_expr,
            field_name,
            field.owner,
            field.member_index,
            field.ty,
        ));
    }

    // Past its static scope, a class's name reads the companion object, whose
    // own nested types the name doesn't reach.
    let companion_of_name = ctx
        .in_progress
        .type_name(receiver_expr)
        .is_some_and(|named| named != *owner_tid);
    if !companion_of_name
        && let Some(ty) = nested_type_access(
            ctx,
            expr_id,
            receiver_expr,
            receiver_t,
            *owner_tid,
            field_name,
        )
    {
        return ty;
    }

    // Kotlin reads a Java instance getter as a property: `file.name` is
    // `file.getName()` (REQ-9917). A type-qualified `J.name` reads none,
    // because kotlinc makes no property of a static method. A mapped type
    // shows the getters of its Java class: `error.localizedMessage`.
    if matches!(
        ctx.fim().language,
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
    ) && let Some(property) = vlie_inference_candidate_preparation::java_property_lookup::find(
        ctx,
        expr_id,
        receiver_t,
        field_name,
        Getters::Any,
    ) {
        return vlie_inference_candidate_preparation::java_property_lookup::read(
            ctx, expr_id, property,
        );
    }

    // Java can select an enum constant through a value receiver, while
    // Kotlin exposes constants only through the static or enclosing scope.
    if field_scope != FieldScope::InstanceOnly
        && let Some(index) = enum_constant_member(ctx, *owner_tid, field_name)
    {
        // The constant is a member like a field, so the checks that read a
        // field access's resolution, a static one reached through a value
        // (J07007) among them, see it.
        ctx.in_progress
            .field_resolutions
            .insert(expr_id, Some((*owner_tid, index)));
        return InferTy::Resolved(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: *owner_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        ));
    }

    // A fully-qualified type reference used in expression position
    // (`java.util.UUID.randomUUID()`) is lexically identical to a chain of
    // field accesses at parse time — `java`/`java.util` are not real types,
    // just package prefixes, so every level up to here resolved through the
    // ordinary (failing) field-access path above. Recognize it only as a
    // last resort, once no real member matched (must precede the J06006
    // report right below, which would otherwise mis-flag this exact shape as
    // an unresolved field): if the *whole* dotted chain ending at this
    // access is a real `package.Name`, this access denotes that type, not a
    // field.
    let qualified = if vlie_inference_context::utils::is_java(ctx) {
        qualified_package_type_id(ctx, expr_id)
    } else {
        // A value or a type named like the first segment hides the package.
        qualifier_prefix_package(ctx, receiver_expr).and_then(|pkg| {
            let tid = vlie_declaration_index::resolve_type_id_from(
                ctx.db,
                ctx.fim().file,
                &pkg,
                field_name,
            )?;
            let head = pkg.split('.').next()?;
            (!names_a_value_or_type::<Walk>(ctx, expr_id, head)).then_some(tid)
        })
    };
    if let Some(tid) = qualified {
        return class_name_type(ctx, expr_id, tid);
    }

    // J06006: the field is absent from the receiver and every *resolved*
    // supertype. Only report when the owner is a fully-known source or class
    // file type whose supertype chain is itself fully resolved — otherwise the
    // field might be inherited from a type we could not load, and flagging it
    // would be a false positive. Error, local and anonymous owners are
    // skipped.
    if matches!(ctx.fim().language, vlie_core::Language::Java)
        && matches!(
            owner_tid.origin(ctx.db),
            DeclOrigin::Source(_) | DeclOrigin::Bytecode
        )
        && supertypes_fully_resolved(ctx, receiver_t)
    {
        if !vlie_inference_context::utils::has_unprintable_type(ctx.db, receiver_t) {
            let recv_label = ctx.type_printer().display_type(receiver_t);
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::UnresolvedField,
                    ctx.expr_diagnostic_range(expr_id),
                    [SmolStr::new(field_name), SmolStr::new(&recv_label)],
                ));
        }
        return ctx.error_ty();
    }

    if let Some(ty) =
        vlie_inference_expression_disambiguation::extension_property_attribution::infer_access::<Walk>(
            ctx,
            expr_id,
            receiver_expr,
            receiver_t,
            field_name,
        )
    {
        return ty;
    }

    // Demand-driven smart-cast failure for an unstable non-null property:
    // `field_name` is absent on the declared receiver type, so if the narrowed
    // type from a type test provides it, report the stability diagnostic on
    // the receiver and type the access against the narrowed type.
    if !vlie_inference_context::utils::is_java(ctx)
        && let Some(test) = vlie_inference_call_selection::unstable_smartcast::take_receiver_test(
            ctx,
            receiver_expr,
            receiver_t,
        )
    {
        if let Some(ty) = resolve_field_on_narrowed::<Walk>(
            ctx,
            expr_id,
            receiver_expr,
            test.narrowed,
            field_name,
        ) {
            ctx.in_progress.require_type_test(test);
            return ty;
        }
        ctx.in_progress
            .unstable_type_tests
            .insert(receiver_expr, test);
    }

    // K06004 (property/field category): a Kotlin `recv.member` absent from the
    // receiver's class and every resolved supertype, whether a source or a
    // class file declares them. Guarded as the Java field report is, by a
    // fully-known supertype chain, and by an extension of that name in scope,
    // which resolves on the receiver without being a class member. A function
    // of the name is no property: Kotlin reads one only by calling it.
    // A receiver typed Any can still be missing a smart cast. Report the
    // absent member when its attributed callback descriptor supplies Any,
    // or when flow establishes an exclusion or refuses an unstable guard.
    let receiver_is_any = receiver_t.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny);
    let known_top = receiver_is_any && known_callback_top(ctx, receiver_expr);
    let flow_refuses_member =
        receiver_is_any
            && vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<
                Walk,
            >(ctx, receiver_expr)
            .is_some_and(|target| {
                !ctx.refinements.exclusions(&target).is_empty()
                    || vlie_inference_contract_attribution_kotlin::narrow_places::unstable_alias(
                        ctx,
                        receiver_expr,
                        &target,
                    )
                    || (ctx.safe_call_inner.contains_key(&expr_id)
                        && ctx.refinements.has_type_narrowing(&target))
            });
    if matches!(
        ctx.fim().language,
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
    ) && (known_top
        || ((flow_refuses_member
            || (!receiver_is_any && every_class_is_declared(ctx, receiver_t)))
            && supertypes_fully_resolved(ctx, receiver_t)))
        && report_missing_kotlin_field::<Walk>(ctx, expr_id, field_name, receiver_t, use_site)
    {
        return ctx.error_ty();
    }

    // The field was not found on the receiver, any resolved supertype, or any
    // of the paths above, and none of the reports fired — which means something
    // in the chain is unknown (a bytecode owner, or a supertype that did not
    // resolve and might well declare it). The *value* is therefore unknown too.
    //
    // Typing it `Object` instead invented a fact: `int pS = source.get().sourceStart;`
    // in lombok, whose receiver is an unbounded type parameter bound to an
    // off-classpath `org.eclipse.jdt` type, became "'Object' cannot be converted to 'int'"
    // — a type error naming a type nobody wrote, for a field nobody could find.
    // `Error` is absorbing, so the checks downstream skip it and the real
    // root cause (the unresolved supertype or classpath entry) is what gets
    // reported.
    ctx.error_ty()
}

/// The type of `base[index]`: an array's element, or in Kotlin the result of
/// the `get` operator the base's type or an extension declares, which the
/// expression calls.
pub fn infer_index<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    base: ExprId<'db>,
    index: ExprId<'db>,
) -> InferTy<'db> {
    let base_ty = ctx.expr_ty(base);
    let get = |ctx: &mut InferenceContext<'db>| {
        crate::operator_attribution::infer_operator_call::<Walk>(
            ctx,
            expr_id,
            base,
            vlie_name_resolution::ConventionName::Get,
            &[index],
        )
        .unwrap_or_else(|| ctx.error_ty())
    };
    let t = match base_ty {
        InferTy::Resolved(t) => t,
        InferTy::Var(_) => return ctx.error_ty(),
        literal if vlie_inference_context::utils::is_java(ctx) => {
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &literal)
        }
        // A number has only the `get` of an extension.
        _ => return get(ctx),
    };
    if let Some(element) = vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, t) {
        if !vlie_inference_context::utils::is_java(ctx) {
            let int_ty = ctx.value_type(vlie_type_model::PrimitiveType::Int);
            vlie_inference_call_completion::call_result_completion::finalize_nested_kotlin_args_against_params::<Walk>(
                ctx,
                &[int_ty],
                false,
                &[index],
            );
        }
        return InferTy::Resolved(element);
    }
    // An already-poisoned base absorbs the index silently.
    if matches!(t.kind(ctx.db), TypeKind::Error) {
        return ctx.error_ty();
    }
    if vlie_inference_context::utils::is_java(ctx) {
        if !vlie_inference_context::utils::has_unprintable_type(ctx.db, t) {
            let label = ctx.type_printer().display_type(t);
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::ArrayRequired,
                    ctx.expr_diagnostic_range(expr_id),
                    [SmolStr::new(&label)],
                ));
        }
        return ctx.error_ty();
    }
    get(ctx)
}

/// Report an absent Kotlin member once lookup has exhausted the known receiver,
/// unless an extension of the name in scope takes it.
pub fn report_missing_kotlin_field<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    field_name: &str,
    receiver: Type<'db>,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    let taken =
        !vlie_inference_expression_disambiguation::qualified_call_candidates::extensions_in_scope_matching(
            ctx,
            expr_id,
            field_name,
            receiver,
            &|candidate| {
                vlie_inference_type_attribution::invocation_types::is_extension_function(
                    ctx, candidate,
                )
            },
        )
        .is_empty();
    if taken {
        return false;
    }
    let kind = vlie_inference_call_completion::call_result_completion::receiver_miss::<Walk>(
        ctx,
        expr_id,
        field_name,
        receiver,
        vlie_inference_receiver_lookup::call_site::ReceiverAccess::Property(use_site),
    )
    .diagnostic();
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            ctx.expr_diagnostic_range(expr_id),
            [SmolStr::new(field_name)],
        ));
    true
}

/// The type the `new` expression `expr_id` creates. `args` are the
/// constructor's already-inferred arguments, and `diamond` says the type
/// arguments are `<>`: a diamond's class type arguments are inferred from the
/// arguments and the target (JLS §15.9.3, see
/// `resolve_diamond_constructor_type_args`), while a creation that names none
/// without a diamond is raw.
pub fn resolve_new_expr_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    args: &[ExprId<'db>],
    outer_ty: Option<Type<'db>>,
    diamond: bool,
) -> Type<'db> {
    let ty = resolve_new_class_type(ctx, type_ref, outer_ty, ctx.expr_position(expr_id));
    if diamond
        && let TypeKind::Applied {
            base,
            args: targs,
            outer,
        } = ty.kind(ctx.db)
        && targs.is_empty()
        && let Some(solved) = crate::invocation_attribution::resolve_diamond_constructor_type_args::<
            Walk,
        >(ctx, expr_id, *base, args)
    {
        let outer = if outer_ty.is_some() {
            *outer
        } else {
            vlie_inference_context::context::enclosing_type_of(
                ctx.db,
                ctx.view,
                *base,
                None,
                innermost_class(ctx),
            )
        };
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: *base,
                args: solved,
                outer,
            },
            Nullability::NotNull,
        );
    }
    ty
}
