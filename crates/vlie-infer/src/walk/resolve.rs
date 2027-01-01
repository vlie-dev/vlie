// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_hir::{Expr, ExprId, FunctionLoc, ScopeIdx};
use vlie_resolve::{Namespace, ResolvedName, UseSite, resolve_matching_value_in_body};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_types::{CaptureBounds, CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::context::{InferenceContext, resolve_type_ref_impl};
use crate::supertypes::nested_type_in;

use super::entry::object_type;
use super::extension_property::ImplicitProperty;
use super::java_property::Getters;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
const MAX_DEPTH: usize = 64;

// ── Path resolution ──────────────────────────────────────────────────────

pub(super) fn path_scope<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> ScopeIdx<'db> {
    ctx.bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root)
}

/// What a Kotlin name read that no variable or classifier answers reports.
/// A name a function answers is wrong here but not unresolved, unless every
/// such function is an extension no implicit receiver fits.
fn unresolved_read<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
) -> Option<vlie_common::DiagnosticKind> {
    let functions = crate::resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        Namespace::Value,
        &ctx.resolution_facts(),
    );
    let mut kind = vlie_common::DiagnosticKind::KUnresolvedReference;
    for function in &functions {
        kind = super::call::unfit_extension(ctx, expr_id, function)?;
    }
    Some(kind)
}

/// What a name read with no call finds at `scope`. In Kotlin no function is
/// among them, except a Java method that is itself read as a property.
pub(super) fn path_candidates<'db>(
    ctx: &InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    path_candidates_for_use(ctx, scope, name, false)
}

fn path_candidates_for_use<'db>(
    ctx: &InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    write: bool,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    if !super::flow::is_java(ctx) {
        let candidates = vlie_resolve::resolve_kotlin_variable_in_body_for_use(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            write,
            &ctx.resolution_facts(),
        );
        // A lexical local wins over every member, but a member found by
        // variable-only lookup may have skipped a nearer Java accessor.
        if candidates
            .iter()
            .all(|candidate| kotlin_path_visible(ctx, candidate))
            && candidates
                .first()
                .is_some_and(|candidate| is_local_read(ctx, candidate))
        {
            return candidates;
        }
        return vlie_resolve::resolve_matching_kotlin_variable_in_body(
            ctx.db,
            &UseSite {
                imports: ctx.fim(),
                func: ctx.func,
                body: &ctx.bwsm,
                scope,
            },
            name,
            &ctx.resolution_facts(),
            &|candidate| is_read_candidate(ctx, candidate) && kotlin_path_visible(ctx, candidate),
        );
    }
    crate::resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        Namespace::Value,
        &ctx.resolution_facts(),
    )
}

/// The visibility of a lexical Kotlin name in the body that reads it.
fn kotlin_path_visible<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => !kotlin_member_denied(ctx, owner, member_index),
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            if kotlin_member_denied(ctx, owner, member_index) {
                return false;
            }
            // A private member of a superclass is not inherited even inside
            // the class that declares it.
            super::receivers::extension_type(ctx, None)
                .and_then(|ty| super::receivers::class_with_members_of(ctx, ty, owner))
                .is_none_or(|ty| match *ty.kind(ctx.db) {
                    TypeKind::Applied { base, .. } => {
                        !kotlin_member_hidden(ctx, base, owner, member_index)
                    }
                    _ => true,
                })
        }
        _ => true,
    }
}

// JLS §6.5.6.1: a bare, uncalled identifier (this is `infer_path`, never
// a call callee — a call's name lives directly on `Expr::Call::method_name`
// and never routes through here) resolves in the *field* namespace, never
// the method namespace, even when a same-named method is also a visible
// candidate. `members_over_type_closure_impl` seeds `owner`'s own
// declarations first, so an own-class method of the same name as an
// *inherited* field sorted ahead of it here — typing the read as the
// method (effectively `Object`/`Error`) instead of the field it
// shadows. Preferring the first field/property/enum-constant candidate,
// falling back to whatever else is present, fixes this without
// narrowing what `resolve_name_in_body` returns for other callers.
pub(super) fn value_candidate<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ResolvedName<'db>],
) -> ResolvedName<'db> {
    candidates
        .iter()
        .find(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => member_is_value(ctx, *owner, *member_index),
            _ => false,
        })
        .or_else(|| candidates.first())
        .cloned()
        .unwrap_or(ResolvedName::Error)
}

pub(super) fn resolve_value_path<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> ResolvedName<'db> {
    value_candidate(ctx, &path_candidates(ctx, path_scope(ctx, expr_id), name))
}

/// The class or interface bound a type variable `name` selects its member
/// from, when it is the qualifier of a Java selection `name.member` or call
/// `name.member(..)` (JLS 4.9, 15.11): javac reads the member through the
/// variable's bounds, so `T.valueOf(..)` with `T extends Enum` is a call of
/// `Enum.valueOf`, checked for static-ness, arguments, type and exceptions
/// as `Enum.valueOf(..)` is. The first bound that declares or inherits the
/// member, or none when no bound has it, which the type-variable selection
/// check reports (J09001).
fn type_var_qualifier_bound<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if !super::flow::is_java(ctx) {
        return None;
    }
    let sites = ctx.sites();
    let member = &sites.java().dotted_names_in_body(&expr_id)?.get(1)?.0;
    let Some(crate::context::BodyTypeName::TypeVariable { owner, index }) =
        body_scope_type_name(ctx, name, ctx.expr_position(expr_id))
    else {
        return None;
    };
    let bounds: Vec<TypeId<'db>> = super::call::type_param_member_bounds(ctx, owner, index)
        .into_iter()
        .filter_map(|bound| match bound.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
        .collect();
    let sole_bound = bounds.len() == 1;
    let member_use = if ctx.call_receivers.contains(&expr_id) {
        vlie_resolve::MemberUse::Invocation
    } else {
        vlie_resolve::MemberUse::Access
    };
    bounds.into_iter().find(|bound| {
        vlie_resolve::bound_offers_member(
            ctx.db,
            *bound,
            member,
            member_use,
            ctx.fim().file,
            sole_bound,
        )
    })
}

pub(super) fn infer_path<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    segments: &[SmolStr],
) -> InferTy<'db> {
    if segments.is_empty() {
        return ctx.error_ty();
    }
    let scope = path_scope(ctx, expr_id);
    let name = &segments[0];
    let write = !super::flow::is_java(ctx) && ctx.is_assignment_target(expr_id);
    let mut candidates = vlie_common::alloc_stats::measure_allocs(
        vlie_common::alloc_stats::Phase::ResolveNameInBody,
        || path_candidates_for_use(ctx, scope, name, write),
    );

    // `it` comes before what the name means around its lambda.
    let implicit_it = (!super::flow::is_java(ctx) && segments.len() == 1)
        .then(|| super::implicit_it::implicit_it(ctx, expr_id))
        .flatten();
    if let Some(it) = implicit_it
        && let Some(narrowed) = super::implicit_it::implicit_it_type(ctx, it)
    {
        super::implicit_it::note_smart_cast(ctx, expr_id, it, narrowed);
        return InferTy::Resolved(narrowed);
    }

    if !super::flow::is_java(ctx)
        && segments.len() == 1
        && !candidates
            .first()
            .is_some_and(|candidate| is_local_read(ctx, candidate))
    {
        match super::extension_property::before(ctx, expr_id, name, &candidates) {
            Some(ImplicitProperty::Declared(resolved, ty)) => {
                ctx.in_progress
                    .path_resolutions
                    .insert(expr_id, resolved.clone());
                super::call::record_dispatch_receiver(ctx, expr_id, &resolved, None);
                let base = InferTy::Resolved(ty);
                return match resolved {
                    ResolvedName::Extension {
                        receiver: owner,
                        member_index,
                    }
                    | ResolvedName::Member {
                        owner,
                        member_index,
                    } => {
                        check_member_visible(ctx, owner, member_index, expr_id);
                        let receiver = implicit_receiver_for_owner(ctx, owner);
                        member_smartcast(ctx, expr_id, name, (owner, receiver), member_index, base)
                    }
                    _ => base,
                };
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
                return super::java_property::read(ctx, expr_id, *property);
            }
            None => {}
        }
    }

    if !super::flow::is_java(ctx) && segments.len() == 1 && candidates.is_empty() {
        // The implicit receiver tower has exhausted its accessible and
        // recovery candidates. A hidden lexical property, such as a private
        // top-level property from another file, still supplies its type.
        candidates = vlie_resolve::resolve_kotlin_variable_in_body_any_for_use(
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
    if matches!(ctx.fim().language, vlie_common::Language::Java) {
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
                            vlie_def::MemberDeclKind::Field { .. }
                                | vlie_def::MemberDeclKind::Property { .. }
                                | vlie_def::MemberDeclKind::EnumConstant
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
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::AmbiguousReference,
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
        && matches!(ctx.fim().language, vlie_common::Language::Java)
    {
        match classify_qualifier(ctx, expr_id) {
            QualifierOutcome::UnresolvedSegment(seg, range) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::UnresolvedQualifierSegment,
                        range,
                        [seg],
                    ));
            }
            QualifierOutcome::UnresolvedValueQualifier(seg, range) => {
                if !report_bare_name_inaccessible(ctx, scope, name, expr_id) {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::UnresolvedQualifierSegment,
                            range,
                            [seg],
                        ));
                }
            }
            QualifierOutcome::Ambiguous(range) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::new(
                        vlie_common::DiagnosticKind::AmbiguousReference,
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
                    && !super::entry::in_scope_type_param_names(ctx).contains(name.as_str())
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
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::UnresolvedName,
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
            vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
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
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KUnresolvedReference,
                        range,
                        [seg],
                    ));
            }
            KtQualifier::Resolved => {}
            KtQualifier::NotQualifier => {
                if !name_resolves_as_type(ctx, name, ctx.expr_position(expr_id))
                    && !file_declares_type_named(ctx, name.as_str())
                    && !file_declares_top_level_value_named(ctx, name.as_str())
                    && !super::entry::in_scope_type_param_names(ctx).contains(name.as_str())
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
                                vlie_common::Diagnostic::with_args(kind, range, [name.clone()])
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
        && !vlie_resolve::resolve_kotlin_variable_in_body(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            &ctx.resolution_facts(),
        )
        .is_empty()
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KUnresolvedReference,
                ctx.expr_diagnostic_range(expr_id),
                [name.clone()],
            ));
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
    super::call::record_dispatch_receiver(ctx, expr_id, &resolved, None);

    match resolved {
        ResolvedName::ScriptProperty { file, item_index } => {
            let Some(sf) = ctx.db.lookup_file(file) else {
                return ctx.error_ty();
            };
            let Some(vlie_def::Item::Property(property)) =
                ctx.declarations(sf).items.get(item_index as usize)
            else {
                return ctx.error_ty();
            };
            let ty = match super::property::read_type_ref(ctx, None, file, property) {
                Some(ty) => Some(resolve_type_ref_impl(ctx.db, ctx.fim(), ty)),
                None => super::property::inferred_property_type(
                    ctx,
                    sf,
                    &vlie_hir::ItemLoc::top_level(item_index),
                    0,
                    property,
                ),
            };
            ty.map(InferTy::Resolved).unwrap_or_else(|| ctx.error_ty())
        }
        ResolvedName::Captured { owner, binding } => {
            let Some(declared) = super::class_facts::captured_declared_type(ctx, owner, binding)
            else {
                return ctx.error_ty();
            };
            if ctx.is_assignment_target(expr_id) {
                return InferTy::Resolved(declared);
            }
            let target = crate::refinements::NarrowTarget::Captured { owner, binding };
            let narrowed = ctx
                .refinements
                .narrowed_type_target(&target, declared, ctx.db);
            InferTy::Resolved(apply_local_smartcast(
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
                return InferTy::Resolved(local_smartcast(ctx, expr_id, b, *ty));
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
                    vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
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
                    outer: if super::flow::is_java(ctx) {
                        crate::context::enclosing_type_of(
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
            let around: Vec<_> = super::receivers::receivers_around_class(ctx)
                .into_iter()
                .map(|around| around.ty)
                .collect();
            let extended: Vec<Type<'db>> = super::receivers::extension_type(ctx, None)
                .into_iter()
                .chain(around)
                .collect();
            let Some(ty) = extended
                .iter()
                .find_map(|ty| super::receivers::class_with_members_of(ctx, *ty, receiver))
                .or_else(|| extended.first().copied())
            else {
                return ctx.error_ty();
            };
            check_member_visible(ctx, receiver, member_index, expr_id);
            let base = member_type_on_extension_receiver(ctx, receiver, member_index, ty);
            member_smartcast(ctx, expr_id, name, (receiver, ty), member_index, base)
        }
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            // Keep the selected field for recovery even if its implicit
            // receiver lies across a static boundary.
            if segments.len() == 1
                && super::flow::is_java(ctx)
                && is_instance_member(ctx, owner, member_index)
                && member_scope_is_static_context(ctx, owner)
            {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::NonStaticReferenceFromStaticContext,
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
            if !super::flow::is_java(ctx) {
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
                member_smartcast(ctx, expr_id, name, (owner, receiver), member_index, base)
            } else {
                base
            }
        }
        _ => ctx.error_ty(),
    }
}

/// Whether any enum in the file declares a constant named `name`. Enum-constant
/// **case labels** (`case A ->`) lower to bare value paths that do not resolve
/// through the ordinary scope chain (they resolve against the switch scrutinee's
/// enum type), so `UnresolvedName` (J06004) must not fire on them.
fn file_declares_enum_constant_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> bool {
    use vlie_def::{ClassItem, Item, MemberItem};

    fn class_has_constant(
        cls: &ClassItem,
        name: &str,
        available: &dyn Fn(&[vlie_def::Annotation]) -> bool,
    ) -> bool {
        let mut stack = vec![cls];
        while let Some(current) = stack.pop() {
            for m in &current.members {
                match m {
                    MemberItem::EnumConstant(c)
                        if c.name.as_str() == name && available(&c.annotations) =>
                    {
                        return true;
                    }
                    MemberItem::Nested(nested) => stack.push(nested),
                    _ => {}
                }
            }
        }
        false
    }

    let file = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let kotlin_api = ctx
        .fim()
        .language
        .is_kotlin()
        .then(|| vlie_salsa::kotlin_api_version(ctx.db, file));
    let available = |annotations: &[vlie_def::Annotation]| {
        kotlin_api.is_none_or(|api| {
            vlie_def::source_api_availability(ctx.db, file, annotations)
                .available_at(api, vlie_def::KotlinApiUseSite::Read)
        })
    };
    ctx.declarations(sf).items.iter().any(|it| match it {
        Item::Class(cls) => class_has_constant(cls, name, &available),
        _ => false,
    })
}

/// The `TypeId` a bare, unqualified `name` resolves to as a **type** (source or
/// classpath), if any, where a type is written. `at` is where the name is
/// written; see [`local_class_type_id`]. A name in an expression or before a
/// dot is [`resolve_qualifier_as_type_id`]'s.
pub(super) fn resolve_name_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    resolve_name_as_type_id_in(ctx, type_parameters(ctx), name, at)
}

/// [`resolve_name_as_type_id`] for a name in an expression or before a dot. A
/// bare type name in value position is a static-access receiver (`System.out`,
/// `Outer.Inner`), so resolving it lets member and nested-type access proceed
/// on a real owner. Also the use-site fallback a bare Kotlin constructor-call
/// callee (`Foo(...)`) needs: `resolve_name_in_body` never surfaces
/// `ResolvedName::Type` for `Namespace::Value` (a class name is not itself a
/// value), so `infer_call_combine` re-resolves the callee as a type once
/// ordinary value resolution comes up empty (see its call site). A Kotlin type
/// parameter is no candidate there and hides no class of its name
/// ([`vlie_def::TypeParameterScope::for_qualifier`]).
pub(super) fn resolve_qualifier_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    resolve_name_as_type_id_in(ctx, type_parameters(ctx).for_qualifier(), name, at)
}

/// The type parameters a simple name written as a type in the body sees.
fn type_parameters(ctx: &InferenceContext<'_>) -> vlie_def::TypeParameterScope {
    vlie_def::TypeParameterScope::for_file(ctx.db, ctx.fim().file)
}

fn resolve_name_as_type_id_in<'db>(
    ctx: &InferenceContext<'db>,
    parameters: vlie_def::TypeParameterScope,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    match body_scope_type_name_in(ctx, parameters, name, at, false) {
        Some(crate::context::BodyTypeName::Class(tid)) => Some(tid),
        Some(crate::context::BodyTypeName::TypeVariable { .. }) => None,
        None => {
            let type_ref = vlie_def::TypeRef::named([], vlie_def::Name::new(name));
            vlie_resolve::resolve_type_ref_to_id(ctx.db, ctx.fim(), &type_ref)
        }
    }
}

/// Like [`resolve_qualifier_as_type_id`], for Kotlin constructor-call and
/// constructor-reference position: skips any typealias whose `@SinceKotlin`
/// requirement exceeds the file's effective Kotlin API version.
pub(super) fn resolve_callable_name_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    if super::flow::is_java(ctx) {
        return resolve_name_as_type_id(ctx, name, at);
    }
    let parameters = type_parameters(ctx).for_qualifier();
    match body_scope_type_name_in(ctx, parameters, name, at, true) {
        Some(crate::context::BodyTypeName::Class(tid)) => Some(tid),
        Some(crate::context::BodyTypeName::TypeVariable { .. }) => None,
        None => vlie_resolve::resolve_callable_type_name(ctx.db, ctx.fim(), ctx.fim().file, name),
    }
}

/// A simple type name in the signature of `ctx.func`, a member of a local
/// or anonymous class, as the scopes around the class give it
/// (`supertypes::body_class_signature_name`). jetty's `new Rule() { Handler
/// matchAndApply(Handler input) }` names `Rule.Handler`, which the class
/// inherits, over an imported `Handler`. Another local class of a declaring
/// body is the one in scope where the class is declared, so of spring's
/// `ExtendedBeanInfoTests`, which declares a `class C` in each of several
/// blocks, each block's classes name its own `C`.
pub(super) fn inner_signature_type_name<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> Option<crate::context::BodyTypeName<'db>> {
    innermost_class(ctx).and_then(|class| body_class_signature_type_name(ctx, class, name))
}

/// What the simple type name `name`, written in the body, names when no local
/// class or type variable of the method does: javac's `Resolve.findType` walk
/// over the classes around the body, innermost first. In each class a member
/// type it declares comes first, then its own type variable, then a member
/// type it inherits, so `Item` inside
/// `class Box<Item>` is the type variable beside a class `Item` the package
/// or an import names (JLS 6.4.1). `at` is where the name is written; see
/// [`local_class_type_id`]. When no lexical classifier is found, the caller
/// resolves the complete written type through the file's imports and package.
fn body_scope_type_name<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<crate::context::BodyTypeName<'db>> {
    body_scope_type_name_in(ctx, type_parameters(ctx), name, at, false)
}

/// [`body_scope_type_name`] where `parameters` tells whether a type variable
/// answers, and `check_typealias_api` whether a typealias newer than the
/// file's Kotlin API version is passed.
fn body_scope_type_name_in<'db>(
    ctx: &InferenceContext<'db>,
    parameters: vlie_def::TypeParameterScope,
    name: &str,
    at: Option<rowan::TextSize>,
    check_typealias_api: bool,
) -> Option<crate::context::BodyTypeName<'db>> {
    use crate::context::BodyTypeName;
    // JLS §6.5.5/§6.4.1: a member type declared or inherited by the
    // enclosing class shadows a same-package top-level type (and a
    // single-type import) of the same simple name — one of the enclosing
    // class's own nested types (declared directly, or inherited from a
    // supertype) — `ClosedConnection` used unqualified inside
    // `ProxyConnection`, which declares it — must be checked *before*
    // ordinary import/package resolution, not only as a fallback once that
    // finds nothing. Checked first here (previously last), this is what
    // makes a bare `Item` inside `Queue`'s own body resolve to `Queue`'s own
    // nested `class Item` rather than an unrelated same-package top-level
    // `interface Item`, when both exist.
    // Every class enclosing the code adds its member types to the scope,
    // innermost first (JLS 6.4.1), so a member class's body sees a static
    // member type of the class around it. The scopes a body adds come first,
    // each local class and each class around the body in the order javac
    // meets them: `Local.ONE` names a local enum's constant.
    if let Some(found) = crate::supertypes::body_scope_name(
        ctx.db,
        ctx.view,
        ctx.func,
        &ctx.bwsm.body,
        parameters,
        name,
        at,
    ) {
        return Some(found);
    }
    let kotlin_api = (check_typealias_api && !super::flow::is_java(ctx))
        .then(|| vlie_salsa::kotlin_api_version(ctx.db, ctx.fim().file));
    for class in vlie_resolve::enclosing_type_ids(ctx.db, ctx.func) {
        if parameters.includes()
            && let Some(index) = vlie_hir::class_type_params(ctx.db, ctx.view, class)
                .iter()
                .position(|tp| tp.name.as_str() == name)
        {
            return match crate::supertypes::declared_nested_type_in(ctx.db, ctx.view, class, name) {
                Some(tid) => Some(BodyTypeName::Class(tid)),
                // A class file holds at most `u16::MAX` type parameters.
                None => Some(BodyTypeName::TypeVariable {
                    owner: class,
                    index: u16::try_from(index).ok()?,
                }),
            };
        }
        if let Some(tid) = member_alias_class(ctx, class, name, kotlin_api) {
            return Some(BodyTypeName::Class(tid));
        }
        if let Some(tid) = nested_type_in(ctx.db, ctx.view, class, name) {
            return Some(BodyTypeName::Class(tid));
        }
        // A Kotlin class's scope also has the classes its companion object
        // declares, and not those a superclass's does.
        if !super::flow::is_java(ctx)
            && let Some(companion) = vlie_def::companion_type_id_in(ctx.db, ctx.view, class)
            && let Some(tid) = nested_type_in(ctx.db, ctx.view, companion, name)
        {
            return Some(BodyTypeName::Class(tid));
        }
    }
    None
}

/// The class the Kotlin typealias `name` stands for, as the code of `class`
/// sees `class`'s own aliases.
fn member_alias_class<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    name: &str,
    kotlin_api: Option<vlie_common::KotlinVersion>,
) -> Option<TypeId<'db>> {
    if let Some(api) = kotlin_api
        && let Some(alias) = vlie_def::declared_type_alias(ctx.db, ctx.view, class, name)
        && !vlie_def::type_alias_api_availability(ctx.db, ctx.fim().file, alias)
            .available_at(api, vlie_def::KotlinApiUseSite::Read)
    {
        return None;
    }
    let written = vlie_def::TypeRef::named([], vlie_def::Name::new(name));
    let aliased =
        vlie_def::expand_enclosing_type_alias(ctx.db, ctx.fim().file, &[class], &written)?;
    vlie_resolve::resolve_type_ref_to_id(ctx.db, ctx.fim(), &aliased)
}

/// The nested class `Owner.name` names after a class name, one that `owner`
/// declares or, in Kotlin, one that a typealias it declares stands for.
pub(super) fn qualified_nested_class<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    crate::supertypes::declared_nested_type_in(ctx.db, ctx.view, owner, name).or_else(|| {
        if super::flow::is_java(ctx) {
            return None;
        }
        let alias = vlie_def::declared_type_alias(ctx.db, ctx.view, owner, name)?;
        let aliased = vlie_def::aliased_type(ctx.db, ctx.fim().file, alias)?;
        vlie_resolve::resolve_type_ref_to_id(ctx.db, ctx.fim(), &aliased)
    })
}

/// Whether `name` resolves to a **type** (source or classpath). A bare type name
/// in value position is a static-access receiver (`System.out`, `Math.max`) or a
/// misused type (`UnexpectedType`, J08006) — never `UnresolvedName`, so J06004
/// must not fire on it. `at` is where the name is written; see
/// [`local_class_type_id`].
fn name_resolves_as_type<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> bool {
    resolve_read_name_as_type_id(ctx, name, at).is_some()
}

/// [`resolve_qualifier_as_type_id`] for a name that is read. Where a Kotlin
/// name denotes several classifiers of one scope, it reads the only one that
/// has a value.
fn resolve_read_name_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    resolve_qualifier_as_type_id(ctx, name, at).or_else(|| {
        denotes_several_classifiers(ctx, name, at)
            .then(|| vlie_def::value_of_ambiguous_classifier(ctx.db, ctx.fim().file, name))
            .flatten()
    })
}

/// Whether the Kotlin name `name`, written at `at`, denotes several classes or
/// typealiases of one scope, none of which hides the others.
fn denotes_several_classifiers<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> bool {
    let parameters = type_parameters(ctx).for_qualifier();
    !super::flow::is_java(ctx)
        && body_scope_type_name_in(ctx, parameters, name, at, false).is_none()
        && vlie_def::classifier_in_declaration_scope(
            ctx.db,
            vlie_def::TypeScope::in_classes(ctx.db, ctx.fim().file, &[]),
            &vlie_def::TypeRef::named([], vlie_def::Name::new(name)),
        ) == Some(vlie_def::ClassifierLookup::Ambiguous)
}

/// Whether the enclosing type's whole supertype chain resolves. A bare value
/// name can be an inherited field, so [`UnresolvedName`] (J06004) is only sound
/// when no enclosing supertype is unresolved — the same conservatism as
/// [`UnresolvedField`] (J06006). A member class's body also sees what every
/// class enclosing it inherits, so each one's chain must resolve. Returns
/// `true` when there is no enclosing class (a top-level function has no
/// inherited members to miss).
fn enclosing_supertypes_fully_resolved<'db>(ctx: &InferenceContext<'db>) -> bool {
    use vlie_def::Item;
    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    // The file's own scope sits in no class: no inherited members.
    let Some(item_loc) = ctx.func.item_loc(ctx.db) else {
        return true;
    };
    if !matches!(
        tree.items.get(item_loc.top_level as usize),
        Some(Item::Class(_))
    ) {
        return true; // top-level function: no inherited members
    }
    (0..=item_loc.nesting.len()).rev().all(|depth| {
        let loc = vlie_def::ItemLoc {
            top_level: item_loc.top_level,
            nesting: item_loc.nesting[..depth].into(),
        };
        let fqn = vlie_def::compute_fqn(file_id, tree, &loc);
        if fqn.class_path.is_empty() {
            return false;
        }
        let tid = TypeId::new(ctx.db, DeclOrigin::Source(file_id), fqn);
        let self_ty = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        supertypes_fully_resolved(ctx, self_ty)
    })
}

/// A body class has its own receiver even when its creator is static. Read
/// the member of this body before consulting the root item tree (JLS 8.1.3).
fn body_is_static<'db>(ctx: &InferenceContext<'db>, func: vlie_hir::FunctionLoc<'db>) -> bool {
    use vlie_def::{MemberItem, Modifiers};
    if func.inner_step(ctx.db).is_some() {
        return vlie_hir::is_static_inner_member(ctx.db, func)
            || vlie_hir::anonymous_method_item(ctx.db, func)
                .is_some_and(|m| m.modifiers.contains(Modifiers::STATIC));
    }
    let Some(sf) = ctx.db.lookup_file(func.file(ctx.db)) else {
        return false;
    };
    match func.class_member(ctx.db, ctx.declarations(sf)) {
        Some(MemberItem::Method(m)) => m.modifiers.contains(Modifiers::STATIC),
        Some(MemberItem::Field(f)) => f.modifiers.contains(Modifiers::STATIC),
        Some(MemberItem::Initializer(i)) => i.is_static,
        _ => vlie_hir::is_enum_constant(ctx.db, func),
    }
}

/// Lexical owners, innermost first, paired with whether a static boundary
/// separates the use from that instance. A static class cuts off its outer
/// instance only after its own members have been considered.
pub(super) fn lexical_enclosing_classes<'db>(
    ctx: &InferenceContext<'db>,
) -> Vec<(TypeId<'db>, bool)> {
    use vlie_hir::InnerClass;
    let db = ctx.db;
    let mut classes = Vec::new();
    let mut crossed = false;
    let mut func = ctx.func;
    while let Some(class) = func.inner_class(db) {
        crossed |= body_is_static(ctx, func);
        func = func.parent(db);
        let creator = vlie_hir::function_body(db, func);
        for layer in vlie_resolve::resolve::class_layers(&creator.body, class) {
            let tid = match layer {
                InnerClass::Local(index) => {
                    let Some(tid) = vlie_hir::local_class_type_id(db, &creator.body, func, index)
                    else {
                        continue;
                    };
                    tid
                }
                InnerClass::Anonymous(index) => vlie_hir::anonymous_class_type_id(db, func, index),
            };
            classes.push((tid, crossed));
            crossed |= !vlie_hir::is_inner_body_class(db, tid);
        }
    }
    crossed |= body_is_static(ctx, func);
    for tid in vlie_resolve::enclosing_type_ids(db, func) {
        classes.push((tid, crossed));
        crossed |= !ctx.type_decl(tid).is_inner_class(db);
    }
    classes
}

pub(super) fn immediate_body_is_static<'db>(ctx: &InferenceContext<'db>) -> bool {
    body_is_static(ctx, ctx.func)
}

/// A simple member name can use an instance that inherits the member.
pub(super) fn member_scope_is_static_context<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> bool {
    super::flow::is_java(ctx)
        && lexical_enclosing_classes(ctx)
            .into_iter()
            .find(|&(class, _)| declares_or_inherits(ctx, class, owner))
            .is_some_and(|(_, crossed)| crossed)
}

/// J07001 for `Type.field` naming an instance field (JLS 15.11.1): a type
/// name supplies no instance, so the access is a static context whatever
/// code it sits in. Java only, where a type receiver is never a companion.
fn report_instance_field_through_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    field_name: &str,
) {
    if matches!(ctx.fim().language, vlie_common::Language::Java)
        && ctx.in_progress.is_type_name(receiver_expr)
        && is_instance_member(ctx, owner, member_index)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::NonStaticReferenceFromStaticContext,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(field_name)],
            ));
    }
}

/// Whether `class` is `owner` or has it among its supertypes.
fn declares_or_inherits<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
) -> bool {
    let db = ctx.db;
    let mut stack = vec![class];
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    while let Some(next) = stack.pop() {
        if next == owner {
            return true;
        }
        if !seen.insert(next) {
            continue;
        }
        stack.extend(crate::direct_supertypes(db, ctx.view, next));
    }
    false
}

/// Whether the function currently under inference carries the `inline` modifier —
/// covering both a top-level `inline fun` and an `inline` method of a top-level
/// class. Not applicable to anonymous-class members.
pub(super) fn enclosing_is_inline<'db>(ctx: &InferenceContext<'db>) -> bool {
    if ctx.func.inner_class(ctx.db).is_some() {
        return false;
    }
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    ctx.func
        .function_item(ctx.db, tree)
        .is_some_and(|f| f.modifiers.is_inline())
}

/// The `context(...)` parameters (Kotlin 2.4+) declared directly on the
/// function currently under inference — the nearest enclosing context-
/// parameter scope for a call — covering both a top-level `fun` and a method
/// of a top-level class. Conservatively empty for an anonymous-class member
/// (no resolvable item-tree entry, matching `enclosing_is_inline`'s
/// treatment) and for any declaration that carries no `context(...)` clause.
///
/// A lambda body shares its enclosing function's `Body`/`FunctionLoc` (Kotlin
/// lambdas are not their own `FunctionLoc`), so a call inside a lambda already
/// resolves against this same enclosing scope with no extra walking needed.
pub(super) fn enclosing_context_params<'db>(
    ctx: &InferenceContext<'db>,
) -> Box<[vlie_def::ParamItem]> {
    if ctx.func.inner_class(ctx.db).is_some() {
        return Box::new([]);
    }
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return Box::new([]);
    };
    let tree = ctx.declarations(sf);
    ctx.func
        .function_item(ctx.db, tree)
        .map(|f| f.context_params.clone())
        .unwrap_or_default()
}

/// Whether the member at `member_index` of `owner` is a **value** member — a
/// property or field whose own type is the type of a bare reference to it — as
/// opposed to a method (whose reference is a call). Used to decide whether a
/// callee that resolved to a member is a value being invoked.
pub(super) fn member_is_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_def::{MemberDeclKind, MemberItem};
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Property(_) | MemberItem::Field(_))
        );
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|member| {
            matches!(
                member.kind,
                MemberDeclKind::Property { .. } | MemberDeclKind::Field { .. }
            )
        })
}

/// Whether the member needs an instance. A class file represents an enum
/// constant by its own member kind (JLS 8.9.3), which needs none.
pub(super) fn is_instance_member<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_def::{MemberDeclKind, MemberItem, Modifiers};
    if vlie_hir::is_local_or_anonymous(ctx.db, owner) {
        let members = vlie_hir::local_or_anon_members(ctx.db, owner);
        let modifiers = match members
            .as_deref()
            .and_then(|items| items.get(member_index as usize))
        {
            Some(MemberItem::Field(f)) => f.modifiers,
            Some(MemberItem::Property(p)) => p.modifiers,
            Some(MemberItem::Method(m)) => m.modifiers,
            _ => return false,
        };
        return !modifiers.contains(Modifiers::STATIC);
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|m| {
            matches!(
                m.kind,
                MemberDeclKind::Field { .. }
                    | MemberDeclKind::Property { .. }
                    | MemberDeclKind::Method { .. }
            ) && !m.modifiers.contains(Modifiers::STATIC)
        })
}

/// Whether a Java private declaration of `owner`'s is out of reach of the
/// body under inference (JLS 6.6.1): it is accessible only inside the
/// top-level class that encloses it, not anywhere in its file, which is
/// Kotlin's rule for a private top-level declaration and the file-wide
/// `visible_by_origin` check's.
fn java_private_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
) -> bool {
    matches!(ctx.fim().language, vlie_common::Language::Java)
        && visibility == vlie_def::Visibility::Private
        // Body-local owners are in the enclosing nest. Their synthetic
        // names omit both the package and the top-level class (JLS 6.6.1).
        && !vlie_hir::is_local_or_anonymous(ctx.db, owner)
        && enclosing_owner_type_id(ctx).is_some_and(|from| {
            let (from, owner) = (from.fqn(ctx.db), owner.fqn(ctx.db));
            from.package != owner.package || from.class_path.first() != owner.class_path.first()
        })
}

/// J04001 (Java) / K04002 (Kotlin) — flag an access to member `member_index`
/// of `owner` whose visibility forbids it from the current file/package (JLS
/// §6.6). The member is already resolved, so we report the access violation
/// without poisoning the binding.
///
/// Reads the declaration's visibility at the resolved member index, including
/// the HIR members of a local or anonymous class. The use-site access check
/// decides private, protected and package access for the current language.
fn member_visibility_and_name<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<(vlie_def::Visibility, SmolStr)> {
    use vlie_def::{MemberItem, class_item_for_fqn};

    let visibility_and_name = |member: &MemberItem| match member {
        MemberItem::Field(f) => Some((f.visibility, SmolStr::new(f.name.as_str()))),
        MemberItem::Method(m) => Some((m.visibility, SmolStr::new(m.name.as_str()))),
        MemberItem::Property(p) => Some((p.visibility, SmolStr::new(p.name.as_str()))),
        _ => None,
    };
    match owner.origin(ctx.db) {
        DeclOrigin::Source(decl_file_id) => {
            let decl_sf = ctx.db.lookup_file(decl_file_id)?;
            let tree = ctx.declarations(decl_sf);
            let class = class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
            class
                .members
                .get(member_index as usize)
                .and_then(visibility_and_name)
        }
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            let members = vlie_hir::local_or_anon_members(ctx.db, owner)?;
            members
                .get(member_index as usize)
                .and_then(visibility_and_name)
        }
        // A classpath member's access comes from its class file (REQ-9771).
        // Kotlin reads a compiled class through its metadata view, which
        // waits with Kotlin conformance, so only Java code is checked here.
        DeclOrigin::Bytecode if matches!(ctx.fim().language, vlie_common::Language::Java) => ctx
            .type_decl(owner)
            .member(ctx.db, member_index)
            .map(|m| (m.visibility, SmolStr::new(m.name.as_str()))),
        _ => None,
    }
}

pub(super) fn check_member_visible<'db>(
    ctx: &mut InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    expr_id: ExprId<'db>,
) {
    let range = ctx.access_range(expr_id);
    check_member_visible_at(ctx, owner, member_index, range);
}

/// K04002 at `range` for a Kotlin operator that calls `function`, a member
/// or a top-level function its visibility hides from the code under
/// inference.
pub(super) fn check_function_visible<'db>(
    ctx: &mut InferenceContext<'db>,
    function: &ResolvedName<'db>,
    range: rowan::TextRange,
) {
    if let Some((owner, member_index)) = super::call::called_member(ctx, function) {
        check_member_visible_at(ctx, owner, member_index, range);
    }
}

/// [`check_member_visible`] for a use reported at `range`.
fn check_member_visible_at<'db>(
    ctx: &mut InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    range: rowan::TextRange,
) {
    // A member of a Kotlin file's facade is a top-level declaration.
    if let DeclOrigin::Source(decl_file_id) = owner.origin(ctx.db)
        && ctx.type_decl(owner).is_kotlin_file_facade(ctx.db)
    {
        check_top_level_visible_at(ctx, decl_file_id, member_index, range);
        return;
    }
    let Some((visibility, member_name)) = member_visibility_and_name(ctx, owner, member_index)
    else {
        return;
    };
    let constructor = member_name == vlie_def::CONSTRUCTOR_NAME;
    if !access_denied(ctx, owner, visibility, constructor) {
        return;
    }
    report_inaccessible_member_at(ctx, range, owner, visibility, member_name);
}

/// K04002 (Java: J04001) for a use of the Kotlin top-level function or
/// property at `item_index` of `file` that its visibility hides from the
/// code under inference. A private one is visible only in its own file
/// (REQ-2527), so Java, which reaches it as a private static member of the
/// file's facade, never sees it. Kotlin code sees an internal one from its
/// own module and that module's friends, and Java from anywhere, as the
/// class file has it public. Kotlin names the file the declaration is in,
/// and Java the facade class.
pub(super) fn check_top_level_visible<'db>(
    ctx: &mut InferenceContext<'db>,
    file: vlie_common::FileId,
    item_index: u32,
    expr_id: ExprId<'db>,
) {
    let range = ctx.access_range(expr_id);
    check_top_level_visible_at(ctx, file, item_index, range);
}

/// [`check_top_level_visible`] for a use reported at `range`.
fn check_top_level_visible_at(
    ctx: &mut InferenceContext<'_>,
    file: vlie_common::FileId,
    item_index: u32,
    range: rowan::TextRange,
) {
    let Some(source) = ctx.db.lookup_file(file) else {
        return;
    };
    let (visibility, name) = match ctx.declarations(source).items.get(item_index as usize) {
        Some(vlie_def::Item::Function(f)) => (f.visibility, SmolStr::new(f.name.as_str())),
        Some(vlie_def::Item::Property(p)) => (p.visibility, SmolStr::new(p.name.as_str())),
        _ => return,
    };
    let from = ctx.func.file(ctx.db);
    let word = match visibility {
        vlie_def::Visibility::Private if !vlie_salsa::same_declaring_file(ctx.db, file, from) => {
            "private"
        }
        vlie_def::Visibility::Internal
            if !super::flow::is_java(ctx) && !vlie_salsa::can_read_internal(ctx.db, from, file) =>
        {
            "internal"
        }
        _ => return,
    };
    let (kind, owner) = if super::flow::is_java(ctx) {
        (
            vlie_common::DiagnosticKind::InaccessibleMember,
            vlie_def::source_facade_name(ctx.db, source).unwrap_or_default(),
        )
    } else {
        (
            vlie_common::DiagnosticKind::KInvisibleReference,
            vlie_resolve::declaring_file_name(ctx.db, file),
        )
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            range,
            [name, SmolStr::new_static(word), owner],
        ));
}

/// Whether the Kotlin body under inference can't access the source member
/// `member_index` of `owner`. A private one is accessible in the class that
/// declares it and in the classes nested there, and a companion object's in
/// the class around it too, wherever in the file the access is.
pub(super) fn kotlin_member_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    let Some((visibility, _)) = member_visibility_and_name(ctx, owner, member_index) else {
        return java_class_file_member_denied(ctx, owner, member_index);
    };
    if visibility != vlie_def::Visibility::Private
        || ctx.type_decl(owner).is_kotlin_file_facade(ctx.db)
    {
        return access_denied(ctx, owner, visibility, false);
    }
    !lexical_enclosing_classes(ctx)
        .into_iter()
        .any(|(class, _)| {
            class == owner || vlie_def::companion_type_id_in(ctx.db, ctx.view, class) == Some(owner)
        })
}

/// Whether the Kotlin body under inference can't access member
/// `member_index` of `owner`, a class file javac compiled, whose access flags
/// are those Kotlin reads. A Kotlin class file's are not: they leave out what
/// only its metadata says.
fn java_class_file_member_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_def::Visibility;
    if !matches!(owner.origin(ctx.db), DeclOrigin::Bytecode)
        || !super::call::owner_is_java(ctx, owner)
    {
        return false;
    }
    let Some(member) = ctx.type_decl(owner).member(ctx.db, member_index) else {
        return false;
    };
    match member.visibility {
        Visibility::Private => true,
        Visibility::PackagePrivate => !in_package_of(ctx, owner),
        Visibility::Protected => {
            !in_package_of(ctx, owner)
                && kotlin_class_access_denied(ctx, owner, Visibility::Protected)
        }
        Visibility::Internal | Visibility::Public => false,
    }
}

/// Whether the file under inference is in the package of `owner`.
fn in_package_of<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> bool {
    owner.fqn(ctx.db).package.as_str() == super::call::from_package(ctx)
}

/// Whether the Kotlin body under inference can't reach the source member
/// `member_index` of `owner` through a receiver of the class `site`, so that
/// an extension of the name comes before it. A subclass has no private member
/// of its superclass, even where the body can access that.
pub(super) fn kotlin_member_hidden<'db>(
    ctx: &InferenceContext<'db>,
    site: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if site != owner && jvm_only_object_member(ctx, owner, member_index) {
        return true;
    }
    kotlin_member_denied(ctx, owner, member_index)
        || site != owner
            && member_visibility_and_name(ctx, owner, member_index)
                .is_some_and(|(visibility, _)| visibility == vlie_def::Visibility::Private)
}

/// A member declared by java.lang.Object that Kotlin's Any does not expose.
/// Such declarations are available on an explicitly used java.lang.Object.
pub(super) fn jvm_only_object_member<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    owner.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
        && ctx
            .type_decl(owner)
            .member(ctx.db, member_index)
            .is_some_and(|member| {
                matches!(
                    member.name.as_str(),
                    "getClass" | "notify" | "notifyAll" | "wait" | "finalize"
                )
            })
}

/// Whether the Kotlin body under inference can call `candidate`, a member
/// function, through a receiver of the class `site`.
pub(super) fn reaches_candidate<'db>(
    ctx: &InferenceContext<'db>,
    site: TypeId<'db>,
    candidate: &super::candidate::Candidate<'db>,
) -> bool {
    candidate.accessible
        && !matches!(
            candidate.name,
            ResolvedName::Member { owner, member_index }
                if kotlin_member_hidden(ctx, site, owner, member_index)
        )
}

pub(super) use vlie_def::FieldScope;

/// Whether the value member belongs only to the owner's static scope.
pub(super) fn is_class_static_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_def::{DeclKind, MemberItem};
    if vlie_hir::is_local_or_anonymous(ctx.db, owner) {
        let members = vlie_hir::local_or_anon_members(ctx.db, owner);
        return match members
            .as_deref()
            .and_then(|items| items.get(member_index as usize))
        {
            Some(MemberItem::Field(f)) => FieldScope::StaticOnly.allows_field(f.modifiers),
            Some(MemberItem::Property(p)) => {
                FieldScope::StaticOnly.allows_property(DeclKind::Class, p.modifiers)
            }
            Some(MemberItem::EnumConstant(_)) => true,
            _ => false,
        };
    }
    let decl = ctx.type_decl(owner);
    decl.member(ctx.db, member_index)
        .is_some_and(|m| !FieldScope::InstanceOnly.allows_member(decl.kind(ctx.db), &m))
}

/// Select the declared value member, preferring the Kotlin property over its
/// JVM backing field when both have the same name. The property carries the
/// source visibility, type and annotations; Java reads the JVM field.
///
/// Uses [`vlie_def::TypeDecl::members_named_in`], which omits JVM `Field`
/// entries on compiled Kotlin classes with decoded `@Metadata` for Kotlin
/// readers so class-name accesses reach the companion object's metadata-typed
/// property instead of the erased backing field.
fn declared_value_member<'a>(
    ctx: &InferenceContext<'_>,
    decl: &'a vlie_def::TypeDecl,
    name: &str,
    scope: FieldScope,
) -> Option<&'a vlie_def::MemberDecl> {
    use vlie_def::MemberDeclKind as Kind;
    let kotlin = ctx.fim().language.is_kotlin();
    decl.members_named_in(ctx.db, ctx.fim().language, &vlie_def::Name::new(name))
        .iter()
        .filter(|m| {
            !matches!(
                m.kind,
                Kind::Method { .. }
                    | Kind::Constructor { .. }
                    | Kind::Property {
                        receiver_type_index: Some(_),
                        ..
                    }
            ) && scope.allows_member(decl.kind(ctx.db), m)
        })
        .min_by_key(|m| kotlin && !matches!(m.kind, Kind::Property { .. }))
}

/// Select the body-class value declaration without reading its type.
fn body_value_member<'a>(
    members: &'a [vlie_def::MemberItem],
    name: &str,
    scope: FieldScope,
) -> Option<(u32, &'a vlie_def::MemberItem)> {
    use vlie_def::{DeclKind, MemberItem};
    let fields = members.iter().enumerate().find(|(_, member)| {
        matches!(member, MemberItem::Field(f) if f.name.as_str() == name
            && scope.allows_field(f.modifiers))
    });
    fields
        .or_else(|| {
            members.iter().enumerate().find(|(_, member)| {
                matches!(member, MemberItem::Property(p) if p.receiver_type.is_none()
                    && p.name.as_str() == name
                    && scope.allows_property(DeclKind::Class, p.modifiers))
            })
        })
        .map(|(index, member)| (index as u32, member))
}

/// Whether `member_index` of `owner` is a Kotlin property (as opposed to a
/// Java field or enum constant).
fn is_kotlin_property<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    kotlin_property_mutability(ctx, owner, member_index).is_some()
}

/// Whether a Kotlin property is a `var`, if the member is a property.
fn kotlin_property_mutability<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<bool> {
    use vlie_def::{MemberDeclKind, MemberItem};
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize) {
            Some(MemberItem::Property(property)) => Some(property.is_var),
            _ => None,
        };
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .and_then(|member| match member.kind {
            MemberDeclKind::Property { is_var, .. } => Some(is_var),
            _ => None,
        })
}

/// Whether every field or property `name` that a receiver of type `receiver`
/// declares or inherits is hidden from the Kotlin body under inference
/// ([`kotlin_member_hidden`]). Returns `false` when no matching member exists
/// or when any matching member in the hierarchy is accessible. A declared
/// Java instance field hides inherited Java fields of the same name while
/// inherited Kotlin properties survive (matching kotlinc's
/// `JavaClassUseSiteMemberScope.collectProperties`). The property's type isn't
/// read, as it can depend on the body.
pub(super) fn kotlin_property_hidden<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> bool {
    kotlin_property_hidden_for_use(ctx, receiver, name, scope, vlie_def::KotlinApiUseSite::Read)
}

pub(super) fn kotlin_property_hidden_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_def::KotlinApiUseSite,
) -> bool {
    let declared = |ty: Type<'db>, site_scope: FieldScope| {
        let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
            return None;
        };
        if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, *base) {
            return body_value_member(&members, name, site_scope).map(|(index, member)| {
                (
                    *base,
                    index,
                    matches!(member, vlie_def::MemberItem::Property(_)),
                )
            });
        }
        let decl = ctx.type_decl(*base);
        let member = declared_value_member(ctx, &decl, name, site_scope)?;
        if matches!(member.kind, vlie_def::MemberDeclKind::EnumConstant) {
            return None;
        }
        Some((
            *base,
            member.member_index,
            matches!(member.kind, vlie_def::MemberDeclKind::Property { .. }),
        ))
    };
    let mut saw_hidden = false;
    for site in super::receivers::member_classes(ctx, receiver) {
        let TypeKind::Applied { base, .. } = site.kind(ctx.db) else {
            continue;
        };
        let site_scope = super::receivers::narrow_field_scope(ctx, site, scope);
        let mut saw_field = false;
        if let Some((owner, index, is_property)) = declared(site, site_scope) {
            if !kotlin_member_hidden(ctx, *base, owner, index) {
                return false;
            }
            if vlie_resolve::is_kotlin_member_available(ctx.db, owner, index, ctx.file, use_site) {
                saw_hidden = true;
            }
            if !is_property {
                saw_field = true;
            }
        }
        for &super_ty in crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, site).iter()
        {
            let Some((owner, index, is_property)) = declared(super_ty, site_scope) else {
                continue;
            };
            if saw_field && !is_property {
                continue;
            }
            if !kotlin_member_hidden(ctx, *base, owner, index) {
                return false;
            }
            if vlie_resolve::is_kotlin_member_available(ctx.db, owner, index, ctx.file, use_site) {
                saw_hidden = true;
            }
            if !is_property {
                saw_field = true;
            }
        }
    }
    saw_hidden
}

/// Whether code in the function under inference may not use a member of
/// `owner` declared with `visibility`, a constructor excepted, which
/// [`constructor_access_denied`] decides.
pub(super) fn member_access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
) -> bool {
    access_denied(ctx, owner, visibility, false)
}

/// Whether code in the function under inference may not call a constructor
/// of `owner` declared with `visibility`. A protected constructor of another
/// package is reached through `super(..)` or an anonymous class (JLS
/// 6.6.2.2), which the caller decides from the creation's form, so the
/// subclass rule of a protected member doesn't apply.
pub(super) fn constructor_access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
) -> bool {
    access_denied(ctx, owner, visibility, true)
}

fn access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
    constructor: bool,
) -> bool {
    if !super::flow::is_java(ctx)
        && !matches!(owner.origin(ctx.db), DeclOrigin::Bytecode)
        && (visibility == vlie_def::Visibility::Private
            || visibility == vlie_def::Visibility::Protected && !constructor)
    {
        // Java's `protected` includes the package (JLS 6.6.2), and Kotlin
        // reads it so.
        if visibility == vlie_def::Visibility::Protected
            && super::call::owner_is_java(ctx, owner)
            && in_package_of(ctx, owner)
        {
            return false;
        }
        return kotlin_class_access_denied(ctx, owner, visibility);
    }
    let from_file = ctx.func.file(ctx.db);
    let from_package = super::call::from_package(ctx);
    // Java private access is decided by the top-level class alone (JLS
    // 6.6.1), never by file: a project with two source trees declaring the
    // same class resolves a name to either copy.
    if matches!(ctx.fim().language, vlie_common::Language::Java)
        && visibility == vlie_def::Visibility::Private
    {
        return java_private_denied(ctx, owner, visibility);
    }
    // A protected member of another package is accessible only in a class
    // that is a subclass of its owner (JLS 6.6.2), which the visibility of
    // its origin can't tell, so AssertJ's protected `extracting(Function,
    // AssertFactory)` is no candidate in a junit test.
    if matches!(ctx.fim().language, vlie_common::Language::Java)
        && !constructor
        && visibility == vlie_def::Visibility::Protected
        && owner.fqn(ctx.db).package.as_str() != from_package.as_str()
    {
        let owner_raw = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let mut checker = crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view);
        return !implicit_receiver_candidates(ctx).into_iter().any(|class| {
            matches!(class.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner)
                || crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class)
                    .iter()
                    .any(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner))
                || checker.is_subtype(class, owner_raw)
        });
    }
    !vlie_resolve::visible_by_origin(ctx.db, owner, visibility, from_file, &from_package)
}

/// Whether a member of the Kotlin class `owner` that is `private` or
/// `protected` is hidden from the function under inference: a private one is
/// visible inside the class that declares it, its nested classes included,
/// and a protected one also inside a subclass. A companion object's members
/// are visible where its class's own are.
fn kotlin_class_access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
) -> bool {
    let is_companion = ctx.type_decl(owner).kind(ctx.db) == vlie_def::DeclKind::CompanionObject;
    let declares = |class: TypeId<'db>| {
        class == owner
            || is_companion
                && vlie_def::companion_type_id_in(ctx.db, ctx.view, class) == Some(owner)
    };
    let is_declaring = |ty: &Type<'db>| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if declares(*base));
    let enclosing = implicit_receiver_candidates(ctx);
    if enclosing.iter().any(is_declaring) {
        return false;
    }
    if visibility == vlie_def::Visibility::Private {
        return true;
    }
    // A supertype that doesn't resolve may be the declaring class.
    !enclosing.iter().any(|class| {
        crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, *class)
            .iter()
            .any(is_declaring)
            || matches!(class.kind(ctx.db), TypeKind::Applied { .. })
                && !supertypes_fully_resolved(ctx, *class)
    })
}

/// The word that names `visibility` in a message.
pub(super) fn visibility_word(visibility: vlie_def::Visibility) -> &'static str {
    use vlie_def::Visibility;
    match visibility {
        Visibility::Private => "private",
        Visibility::PackagePrivate => "package-private",
        Visibility::Protected => "protected",
        Visibility::Internal => "internal",
        Visibility::Public => "public",
    }
}

/// J04001 (Kotlin: its invisible-reference code) for `member_name` of
/// `owner`, declared with `visibility`, used at `expr_id`.
pub(super) fn report_inaccessible_member<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
    member_name: SmolStr,
) {
    let range = ctx.access_range(expr_id);
    report_inaccessible_member_at(ctx, range, owner, visibility, member_name);
}

/// [`report_inaccessible_member`] for a use reported at `range`.
fn report_inaccessible_member_at<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    owner: TypeId<'db>,
    visibility: vlie_def::Visibility,
    member_name: SmolStr,
) {
    let owner_fqn = owner.fqn(ctx.db);
    let visibility_word = visibility_word(visibility);
    let owner_name = if matches!(owner.origin(ctx.db), DeclOrigin::Anonymous { .. }) {
        "<anonymous>"
    } else {
        owner_fqn
            .class_path
            .last()
            .map(|s| s.as_str())
            .unwrap_or_default()
    };
    // Java and Kotlin carry fully separate diagnostic sets even for the same
    // condition — this walk is shared, so the emitted code must still match
    // the source file's language (previously always emitted the Java code).
    let kind = if matches!(ctx.fim().language, vlie_common::Language::Java) {
        vlie_common::DiagnosticKind::InaccessibleMember
    } else {
        vlie_common::DiagnosticKind::KInvisibleReference
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            range,
            [
                member_name,
                SmolStr::new(visibility_word),
                SmolStr::new(owner_name),
            ],
        ));
}

/// J04004: a static reference reaches a member *through* a nested type that is
/// itself inaccessible from here (`Outer.Hidden.VALUE`, `Hidden` private to
/// `Outer`). The member resolves, but the enclosing nested type's own visibility
/// fails. Source-only and Java-only; `Protected`/`Internal` are over-approximated
/// visible by `is_visible`, so this never yields a false positive.
fn report_inaccessible_enclosing_type<'db>(
    ctx: &mut InferenceContext<'db>,
    nested_tid: TypeId<'db>,
    expr_id: ExprId<'db>,
) {
    if !matches!(ctx.fim().language, vlie_common::Language::Java) {
        return;
    }
    let vis = ctx.type_decl(nested_tid).visibility(ctx.db);
    let from_file = ctx.func.file(ctx.db);
    let from_package = super::call::from_package(ctx);

    if !java_private_denied(ctx, nested_tid, vis)
        && vlie_resolve::visible_by_origin(ctx.db, nested_tid, vis, from_file, &from_package)
    {
        return;
    }

    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::new(
            vlie_common::DiagnosticKind::InaccessibleEnclosingType,
            ctx.expr_diagnostic_range(expr_id),
        ));
}

/// The access the type `type_id` declares when it forbids the body being
/// typed to use the type, `None` when the body may use it. Both languages
/// use the declaration's visibility in the current compilation view.
pub(super) fn inaccessible_type_visibility<'db>(
    ctx: &InferenceContext<'db>,
    type_id: TypeId<'db>,
) -> Option<vlie_def::Visibility> {
    match type_id.origin(ctx.db) {
        DeclOrigin::Source(_) | DeclOrigin::Bytecode => {}
        _ => return None,
    }
    let visibility = ctx.type_decl(type_id).visibility(ctx.db);
    if !super::flow::is_java(ctx)
        && matches!(
            visibility,
            vlie_def::Visibility::Private | vlie_def::Visibility::Protected
        )
        && type_id.fqn_ref(ctx.db).class_path.len() > 1
        && let Some(enclosing) = vlie_def::enclosing_class_type_id_in(ctx.db, ctx.view, type_id)
        && !(visibility == vlie_def::Visibility::Protected
            && super::call::owner_is_java(ctx, enclosing)
            && in_package_of(ctx, enclosing))
        && kotlin_class_access_denied(ctx, enclosing, visibility)
    {
        return Some(visibility);
    }
    let from_file = ctx.func.file(ctx.db);
    let from_package = super::call::from_package(ctx);
    let visible = !java_private_denied(ctx, type_id, visibility)
        && vlie_resolve::visible_by_origin(ctx.db, type_id, visibility, from_file, &from_package);
    (!visible).then_some(visibility)
}

/// J04006 / K04004 — a bare or imported type reference resolves, but the
/// type's own access modifier (not a member's) forbids use from here.
/// Distinct from `InaccessibleEnclosingType` (J04004), which is about
/// reaching a *member* through an inaccessible nested owner — this is the
/// type itself, referenced directly, resolved but not accessible.
///
/// Called from [`infer_path`]'s bare-name-as-type fallback (`resolve_name_as_type_id`):
/// that resolver goes through `resolve_type_ref_to_id`, which — unlike
/// `resolve_name_in_body` — never filters by visibility (declaration positions
/// need it unfiltered), so nothing upstream already knows whether `type_id` is
/// actually accessible here. See the resolve-then-flag contract in the
/// name resolution specification (`project/specs/SPC-0600-name-resolution.md`).
pub(super) fn report_inaccessible_type<'db>(
    ctx: &mut InferenceContext<'db>,
    type_id: TypeId<'db>,
    range: rowan::TextRange,
) {
    let Some(visibility) = inaccessible_type_visibility(ctx, type_id) else {
        return;
    };
    let fqn = type_id.fqn(ctx.db);
    let visibility_word = visibility_word(visibility);
    let type_name = fqn
        .class_path
        .last()
        .map(|s| s.as_str())
        .unwrap_or_default();
    let kind = if matches!(ctx.fim().language, vlie_common::Language::Java) {
        vlie_common::DiagnosticKind::InaccessibleType
    } else {
        vlie_common::DiagnosticKind::KInaccessibleType
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(type_name), SmolStr::new(visibility_word)],
        ));
}

/// Smart-cast stability of a member property: `Ok(())` when it can be narrowed,
/// `Err(kind)` when it cannot (the specific `EK17xx` diagnostic to raise), or
/// `None` when `(owner, member_index)` is not a property. `receiver` is the
/// type of the value the property is read through.
///
/// The reasons are judged in the order kotlinc judges them
/// (`DfaVariables.getStability`): class delegation, the declaration's own
/// instability, an overridable property on a receiver of a type that can be
/// subclassed, and last a declaration the reading module can't be sure to be
/// recompiled with.
pub(super) fn member_property_stability<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    receiver: Type<'db>,
) -> Option<Result<(), vlie_common::DiagnosticKind>> {
    use vlie_def::{MemberDeclKind, MemberItem};
    if inherited_by_class_delegation(ctx, receiver, owner)
        && vlie_salsa::resolve_target_versions(ctx.db, ctx.file)
            .kotlin_feature_enabled("UnstableSmartcastOnDelegatedProperties")
    {
        return Some(Err(
            vlie_common::DiagnosticKind::KDelegatedPropertySmartcastImpossible,
        ));
    }
    let in_source = matches!(
        owner.origin(ctx.db),
        DeclOrigin::Source(_) | DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    );
    // A class file's `val` may be recompiled with a different getter.
    let cross_module = vlie_common::DiagnosticKind::KCrossModulePropertySmartcastImpossible;
    let (is_var, has_custom_getter, has_delegate, modifiers) =
        if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
            let member = members.get(member_index as usize)?;
            if matches!(member, MemberItem::EnumConstant(_)) {
                return Some(Ok(()));
            }
            let MemberItem::Property(property) = member else {
                return None;
            };
            (
                property.is_var,
                property.accessors.iter().any(|a| !a.setter && a.has_body),
                property.has_delegate,
                property.modifiers,
            )
        } else {
            let decl = ctx.type_decl(owner);
            let member = decl.member(ctx.db, member_index)?;
            if matches!(member.kind, MemberDeclKind::EnumConstant) {
                return Some(Ok(()));
            }
            if !in_source && !decl.member_is_kotlin_property(ctx.db, member_index) {
                return None;
            }
            let MemberDeclKind::Property {
                is_var,
                has_custom_getter,
                has_delegate,
                ..
            } = member.kind
            else {
                // A backing field read by name states no property facts.
                return (!in_source).then_some(Err(cross_module));
            };
            (is_var, has_custom_getter, has_delegate, member.modifiers)
        };
    let same_module = match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => vlie_salsa::can_read_internal(ctx.db, ctx.file, file),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => true,
        _ => false,
    };
    // A default getter, even an explicitly written one, still reads the field.
    let kind = if is_var {
        Some(vlie_common::DiagnosticKind::KMutablePropertySmartcastImpossible)
    } else if has_custom_getter {
        Some(vlie_common::DiagnosticKind::KCustomGetterSmartcastImpossible)
    } else if has_delegate && in_source {
        Some(vlie_common::DiagnosticKind::KDelegatedPropertySmartcastImpossible)
    } else if has_delegate {
        // A class file says only that the getter isn't the default one.
        Some(vlie_common::DiagnosticKind::KCustomGetterSmartcastImpossible)
    } else if member_is_open(ctx, owner, modifiers) && !has_final_type(ctx, receiver) {
        Some(vlie_common::DiagnosticKind::KOpenPropertySmartcastImpossible)
    } else if !same_module {
        Some(cross_module)
    } else {
        None
    };
    Some(match kind {
        Some(k) => Err(k),
        None => Ok(()),
    })
}

/// Whether a subclass can override a source member of `owner` with
/// `modifiers` (Kotlin specification, "Inheritance"): an `open` or
/// `abstract` member, every member of an interface, and an `override` not
/// marked `final` in a class that can itself be subclassed. An `override`
/// in a final class, an object or an enum stays final
/// (`OpenPropertySmartcastImpossible_override_property.kt`).
fn member_is_open<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    modifiers: vlie_def::Modifiers,
) -> bool {
    use vlie_def::{DeclKind, Modifiers};
    if modifiers.contains(Modifiers::FINAL) {
        return false;
    }
    if modifiers.contains(Modifiers::OPEN) || modifiers.contains(Modifiers::ABSTRACT) {
        return true;
    }
    let (kind, class) = stability_class_shape(ctx, owner);
    if kind.is_interface_like() {
        return true;
    }
    modifiers.contains(Modifiers::OVERRIDE)
        && matches!(kind, DeclKind::Class)
        && (class.contains(Modifiers::OPEN)
            || class.contains(Modifiers::ABSTRACT)
            || class.contains(Modifiers::SEALED))
}

/// Whether no subclass can override a property read through `ty`, so that an
/// `open` or interface property read through it keeps a smart cast.
fn has_final_type<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    super::receivers::member_classes(ctx, ty)
        .into_iter()
        .any(|class| {
            matches!(class.kind(ctx.db), &TypeKind::Applied { base, .. } if is_final_class(ctx, base))
        })
}

/// Whether no class can extend `class`.
pub(super) fn is_final_class<'db>(ctx: &InferenceContext<'db>, class: TypeId<'db>) -> bool {
    use vlie_def::{DeclKind, Modifiers};
    let (kind, modifiers) = stability_class_shape(ctx, class);
    match kind {
        DeclKind::Object | DeclKind::CompanionObject => true,
        DeclKind::Class | DeclKind::Enum | DeclKind::ValueClass => {
            // A Java class is open unless it says `final`.
            modifiers.contains(Modifiers::FINAL)
                || is_kotlin_source(ctx, class)
                    && ![Modifiers::OPEN, Modifiers::ABSTRACT, Modifiers::SEALED]
                        .into_iter()
                        .any(|modifier| modifiers.contains(modifier))
        }
        _ => false,
    }
}

/// Local and anonymous class declarations reside in HIR, outside the
/// ordinary source and class-file declaration provider.
fn stability_class_shape<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> (vlie_def::DeclKind, vlie_def::Modifiers) {
    if let Some(item) = vlie_hir::local_class_item(ctx.db, owner) {
        return (item.kind.into(), item.modifiers);
    }
    if matches!(owner.origin(ctx.db), DeclOrigin::Anonymous { .. }) {
        return (vlie_def::DeclKind::Object, vlie_def::Modifiers::FINAL);
    }
    let decl = ctx.type_decl(owner);
    (decl.kind(ctx.db), decl.modifiers(ctx.db))
}

/// Whether Kotlin source declares the class `tid`, which is final unless it
/// says otherwise. A class file marks its own final classes.
fn is_kotlin_source<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> bool {
    match tid.origin(ctx.db) {
        DeclOrigin::Source(file) => ctx
            .db
            .lookup_file(file)
            .is_some_and(|source| source.language(ctx.db).is_kotlin()),
        // A local or anonymous class is written in the body's own file.
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => true,
        _ => false,
    }
}

/// Whether the class of `receiver`, or a superclass of it, gets the members of
/// the interface `owner` by delegating (`class C(i: I) : I by i`).
fn inherited_by_class_delegation<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    owner: TypeId<'db>,
) -> bool {
    super::receivers::member_classes(ctx, receiver)
        .into_iter()
        .any(|class| {
            let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
            supers
                .iter()
                .copied()
                .chain(std::iter::once(class))
                .any(|class| {
                    let &TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
                        return false;
                    };
                    base != owner
                        && crate::super_members::delegated_interfaces(ctx.db, ctx.view, base)
                            .into_iter()
                            .any(|interface| {
                                interface == owner
                                    || crate::supertypes::parameterized_supertypes(
                                        ctx.db,
                                        ctx.view,
                                        Type::new(
                                            ctx.db,
                                            TypeKind::Applied {
                                                base: interface,
                                                args: Box::new([]),
                                                outer: None,
                                            },
                                            Nullability::NotNull,
                                        ),
                                    )
                                    .iter()
                                    .any(|s| {
                                        matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner)
                                    })
                            })
                })
        })
}

/// Resolve `field_name` against the narrowed type of an unstable non-null
/// member property receiver when the declared receiver type lacked it.
fn resolve_field_on_narrowed<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    narrowed: Type<'db>,
    field_name: &str,
) -> Option<InferTy<'db>> {
    for site in super::receivers::member_classes(ctx, narrowed) {
        if !kotlin_property_hidden(ctx, site, field_name, FieldScope::InstanceOnly)
            && let Some(field) = select_field(ctx, site, field_name, FieldScope::InstanceOnly)
        {
            record_selected_field(ctx, expr_id, receiver_expr, site, &field);
            check_member_visible(ctx, field.owner, field.member_index, expr_id);
            return Some(InferTy::Resolved(field.ty));
        }
        if let Some(property) =
            super::java_property::find(ctx, expr_id, site, field_name, Getters::Any)
        {
            return Some(super::java_property::read(ctx, expr_id, property));
        }
    }
    super::extension_property::infer_access(ctx, expr_id, receiver_expr, narrowed, field_name)
}

/// K17001–K17004: apply a smart cast to an unqualified member-property read, or
/// report that it is impossible. Called for a `ResolvedName::Member`
/// single-segment path, and narrows one with an active narrowing guard. When the property is stable the narrowed type is returned
/// (the smart cast); when it is unstable the reason-specific `EK17xx` code is
/// emitted and the narrowed type is still returned best-effort so downstream
/// typing continues.
fn member_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &SmolStr,
    (owner, receiver): (TypeId<'db>, Type<'db>),
    member_index: u32,
    base: InferTy<'db>,
) -> InferTy<'db> {
    apply_member_smartcast(ctx, expr_id, base, |ctx| {
        match member_property_stability(ctx, owner, member_index, receiver) {
            Some(Ok(())) => super::narrow_places::ChainStability::Stable {
                is_kotlin_property: true,
            },
            Some(Err(kind)) => super::narrow_places::ChainStability::Unstable {
                kind,
                property_name: name.clone(),
            },
            None => super::narrow_places::ChainStability::Stable {
                is_kotlin_property: false,
            },
        }
    })
}

/// Apply smart-cast narrowing and stability reporting for a member or
/// qualified property read, computing `stability` only after confirming the
/// read is a Kotlin non-assignment with an active narrowing that changes `base`.
fn apply_member_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    base: InferTy<'db>,
    stability: impl FnOnce(&InferenceContext<'db>) -> super::narrow_places::ChainStability,
) -> InferTy<'db> {
    use super::narrow_places::ChainStability;
    // The target of an assignment is written, not read, so no narrowing
    // applies to it.
    if super::flow::is_java(ctx) || ctx.is_assignment_target(expr_id) {
        return base;
    }
    let InferTy::Resolved(t) = base else {
        return base;
    };
    ctx.smart_casts.remove(&expr_id);
    ctx.property_receivers.remove(&expr_id);
    let Some(target) = super::resolve_narrow_target(ctx, expr_id) else {
        return base;
    };
    if ctx.refinements.narrows_receivers()
        && let crate::refinements::NarrowTarget::Property { receiver, .. } = &target
    {
        ctx.property_receivers.insert(expr_id, *receiver);
    }
    if !ctx.refinements.has_narrowing(&target) {
        return base;
    }
    let narrowed = ctx.refinements.narrowed_type_target(&target, t, ctx.db);
    if narrowed == t {
        return base;
    }
    let stability = stability(ctx);
    // A non-null property narrowed by a type test is smart-cast directly only
    // when stable. When unstable, keep its declared type so reads that only
    // need it stay silent (`MutablePropertySmartcastImpossible_declared_type_suffices.kt`), and record
    // the narrowed type + report for any consumer that needs it
    // (`OpenPropertySmartcastImpossible_interface_property.kt`, `OpenPropertySmartcastImpossible_override_property.kt`).
    if t.nullability(ctx.db) == Nullability::NotNull {
        return match stability {
            ChainStability::Stable {
                is_kotlin_property: true,
            } => {
                note_smart_cast(ctx, expr_id, t, narrowed);
                InferTy::Resolved(narrowed)
            }
            ChainStability::Unstable {
                kind,
                property_name,
            } => {
                if super::entry::has_unprintable_type(ctx.db, narrowed) {
                    return base;
                }
                let display = ctx.type_printer().display_type(narrowed);
                let report = vlie_common::Diagnostic::with_args(
                    kind,
                    ctx.expr_diagnostic_range(expr_id),
                    [smol_str::SmolStr::new(&display), property_name],
                );
                ctx.in_progress.unstable_type_tests.insert(
                    expr_id,
                    crate::context::UnstableTypeTest {
                        narrowed,
                        demands: smallvec::smallvec![crate::context::SmartcastDemand::Member(
                            crate::context::UnstableSmartcast {
                                declared: t,
                                report,
                            },
                        )],
                    },
                );
                base
            }
            ChainStability::Stable {
                is_kotlin_property: false,
            }
            | ChainStability::Untrackable => base,
        };
    }
    match stability {
        ChainStability::Stable { .. } => {
            note_smart_cast(ctx, expr_id, t, narrowed);
        }
        ChainStability::Unstable {
            kind,
            property_name,
        } => {
            if !super::entry::has_unprintable_type(ctx.db, narrowed) {
                let display = ctx.type_printer().display_type(narrowed);
                let report = vlie_common::Diagnostic::with_args(
                    kind,
                    ctx.expr_diagnostic_range(expr_id),
                    [smol_str::SmolStr::new(&display), property_name],
                );
                ctx.in_progress.unstable_smartcasts.insert(
                    expr_id,
                    crate::context::UnstableSmartcast {
                        declared: t,
                        report,
                    },
                );
            }
        }
        ChainStability::Untrackable => return base,
    }
    InferTy::Resolved(narrowed)
}

/// K17001–K17004: apply the same member-property smart cast as
/// [`member_smartcast`] to a field-access read: `this.x`, whose guard
/// [`super::resolve_narrow_target`] keys by the same receiver, including when
/// `this` has a label, and `a.x` or `a.b.x`, which it keys by a receiver
/// chain. Any untrackable receiver leaves the read at its declared type, as
/// does the target of an assignment, which is written.
pub(super) fn field_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    field_name: &str,
    owner: TypeId<'db>,
    member_index: u32,
    base: Type<'db>,
) -> Type<'db> {
    if super::flow::is_java(ctx) || ctx.is_assignment_target(expr_id) {
        return base;
    }
    match apply_member_smartcast(ctx, expr_id, InferTy::Resolved(base), |ctx| {
        let name = smol_str::SmolStr::new(field_name);
        super::narrow_places::receiver_chain_stability(
            ctx,
            receiver_expr,
            owner,
            member_index,
            &name,
        )
    }) {
        InferTy::Resolved(t) => t,
        _ => base,
    }
}

/// Outcome of checking smart-cast stability for a member property invoked as a
/// value (`f()`, `this.f()`, or `a.f()`). The report is held until the caller
/// confirms the property invocation actually applies on `ty` and not on
/// `declared`, avoiding speculative diagnostics when another overload or
/// extension wins.
pub(super) struct CalleeCast<'db> {
    pub(super) declared: Type<'db>,
    pub(super) ty: Type<'db>,
    pub(super) unstable_report: Option<vlie_common::Diagnostic>,
}

/// The type of a member property of `on`, declared as `declared`, under the
/// smart casts that hold where `call` calls its value.
pub(super) fn member_callee_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    on: super::narrow_places::CalledOn<'db>,
    declared: Type<'db>,
) -> Type<'db> {
    super::narrow_places::callee_narrow_target(ctx, call, on)
        .map_or(declared, |target| ctx.callee_type(call, &target, declared))
}

/// Compute the smart-cast type and any deferred stability diagnostic for the
/// member property `(owner, member_index)` of `on` invoked as a value at `call`
/// (`f()`, `this.f()`, or `a.f()`).
pub(super) fn member_callee_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    on: super::narrow_places::CalledOn<'db>,
    (owner, member_index): (TypeId<'db>, u32),
    declared: Type<'db>,
) -> CalleeCast<'db> {
    use super::narrow_places::ChainStability;
    let unchanged = CalleeCast {
        declared,
        ty: declared,
        unstable_report: None,
    };
    if super::flow::is_java(ctx) {
        return unchanged;
    }
    let narrowed = member_callee_type(ctx, call, on, declared);
    if narrowed == declared {
        return unchanged;
    }
    let callee_name = match &ctx.bwsm.body.exprs[call] {
        Expr::Call { method_name, .. } => method_name.clone(),
        _ => SmolStr::default(),
    };
    let stability = match (on, &ctx.bwsm.body.exprs[call]) {
        (
            super::narrow_places::CalledOn::Written,
            Expr::Call {
                receiver: Some(recv),
                ..
            },
        ) => super::narrow_places::receiver_chain_stability(
            ctx,
            *recv,
            owner,
            member_index,
            &callee_name,
        ),
        _ => match member_property_stability(
            ctx,
            owner,
            member_index,
            implicit_receiver_for_owner(ctx, owner),
        ) {
            Some(Ok(())) => ChainStability::Stable {
                is_kotlin_property: true,
            },
            Some(Err(kind)) => ChainStability::Unstable {
                kind,
                property_name: callee_name,
            },
            None => ChainStability::Untrackable,
        },
    };
    match stability {
        ChainStability::Stable {
            is_kotlin_property: true,
        } => {
            note_smart_cast(ctx, call, declared, narrowed);
            CalleeCast {
                declared,
                ty: narrowed,
                unstable_report: None,
            }
        }
        ChainStability::Unstable {
            kind,
            property_name,
        } => {
            let unstable_report =
                (!super::entry::has_unprintable_type(ctx.db, narrowed)).then(|| {
                    let display = ctx.type_printer().display_type(narrowed);
                    let range = ctx.expr_diagnostic_range(call);
                    vlie_common::Diagnostic::with_args(
                        kind,
                        range,
                        [SmolStr::new(&display), property_name],
                    )
                });
            CalleeCast {
                declared,
                ty: narrowed,
                unstable_report,
            }
        }
        _ => unchanged,
    }
}

/// Record whether the read of a name at `expr` has a type a smart cast
/// narrows from `declared`. A cast the declared type already satisfies tells
/// nothing new, and Java has no smart cast.
pub(super) fn note_smart_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    declared: Type<'db>,
    narrowed: Type<'db>,
) {
    if narrowed != declared
        && !super::flow::is_java(ctx)
        && !crate::SubtypeChecker::new(ctx.db, ctx.view).is_subtype(declared, narrowed)
    {
        ctx.smart_casts.insert(expr);
        if ctx.record_lowering_facts {
            ctx.smart_cast_declared_types
                .insert(expr, (declared, narrowed));
        }
    } else {
        ctx.smart_casts.remove(&expr);
        if ctx.record_lowering_facts {
            ctx.smart_cast_declared_types.remove(&expr);
        }
    }
}

/// Whether a closure that doesn't run in place reassigns the local
/// `binding`. Receiverless in-place calls are preclassified before the walk;
/// K17005/K17006 local reads are settled in `fixup` once every call's
/// `in_place_closures` entry is known.
pub(super) fn closure_reassigns<'db>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> bool {
    ctx.captured_mutable_locals
        .reassigns(binding, |lambda| ctx.in_place_closures.contains(&lambda))
}

/// K17005: apply an active smart-cast narrowing to a local read, or defer
/// stability reporting until `fixup` once `in_place_closures` covers the full
/// body. Shared by every ordinary local-read site (`Path` and `LocalRef`
/// expressions); the implicit-invoke callee position has its own check
/// (K17006, `check_unsafe_implicit_invoke`). Returns `base` unchanged when
/// there is no active narrowing.
pub(super) fn local_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    binding: vlie_hir::BindingId<'db>,
    base: Type<'db>,
) -> Type<'db> {
    if ctx.refinements.narrows(binding) && !super::flow::is_java(ctx) {
        ctx.smart_cast_reads.insert(expr_id);
    }
    let narrowed = ctx.refinements.narrowed_type(binding, base, ctx.db);
    apply_local_smartcast(ctx, expr_id, ctx.func, binding, base, narrowed)
}

/// Property stability of a binding presented as a local by lowering.
/// The class initialization body binds constructor properties alongside
/// ordinary parameters. In a class member initializer or `init` block a
/// mutable property is read, while the constructor header sees a parameter.
pub(super) fn local_property_instability<'db>(
    ctx: &InferenceContext<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir::BindingId<'db>,
    expr: ExprId<'db>,
) -> Option<vlie_common::DiagnosticKind> {
    if super::narrow_places::delegated_local(ctx, owner, binding) {
        return Some(vlie_common::DiagnosticKind::KDelegatedPropertySmartcastImpossible);
    }
    let body = &ctx.bwsm.body;
    if owner != ctx.func
        || !body.constructor_properties.contains(&binding)
        || !body.bindings[binding].is_mutable
    {
        return None;
    }
    let Expr::Block { stmts, .. } = &body.exprs[body.body_expr?] else {
        return None;
    };
    let member_start = stmts.iter().find_map(|&stmt| {
        let ptr = ctx.bwsm.source_map.stmt_source(stmt)?.as_ref()?;
        matches!(
            ptr.kind(),
            vlie_common::SyntaxKind::KT_INIT_BLOCK | vlie_common::SyntaxKind::KT_PROPERTY_DECL
        )
        .then(|| ptr.range_in_body().start())
    })?;
    (ctx.expr_diagnostic_range(expr).start() >= member_start)
        .then_some(vlie_common::DiagnosticKind::KMutablePropertySmartcastImpossible)
}

/// The demand on a local read is the same when the local is captured by a
/// class member. A binding representing a property gets property stability.
fn apply_local_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir::BindingId<'db>,
    base: Type<'db>,
    narrowed: Type<'db>,
) -> Type<'db> {
    if narrowed != base
        && !super::flow::is_java(ctx)
        && let Some(kind) = local_property_instability(ctx, owner, binding, expr_id)
    {
        let name = if owner == ctx.func {
            ctx.bwsm.body.bindings[binding].name.clone()
        } else {
            vlie_hir::function_body(ctx.db, owner).body.bindings[binding]
                .name
                .clone()
        };
        let stability = super::narrow_places::ChainStability::Unstable {
            kind,
            property_name: name,
        };
        return match apply_member_smartcast(ctx, expr_id, InferTy::Resolved(base), |_| stability) {
            InferTy::Resolved(ty) => ty,
            _ => base,
        };
    }
    record_local_smartcast(ctx, expr_id, owner, binding, base, narrowed);
    narrowed
}

/// Record the same stability demand for reads of locals in this body and
/// locals captured from a lexical ancestor by a class member.
fn record_local_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir::BindingId<'db>,
    base: Type<'db>,
    narrowed: Type<'db>,
) {
    note_smart_cast(ctx, expr_id, base, narrowed);
    if narrowed == base {
        return;
    }
    if !super::flow::is_java(ctx) && ctx.has_capture_candidates(owner, binding) {
        let read = crate::refinements::LocalRead {
            body: ctx.func,
            expr: expr_id,
            scope: ctx.bwsm.scopes.scope_of(expr_id),
            at: ctx.expr_diagnostic_range(expr_id).start(),
            narrowed: Some(narrowed),
        };
        let recorded_smart_cast = ctx.smart_casts.contains(&expr_id);
        ctx.in_progress.pending_local_smartcasts.insert(
            expr_id,
            crate::context::PendingLocalSmartcast {
                read_expr: expr_id,
                owner,
                binding,
                read,
                kind: vlie_common::DiagnosticKind::KCapturedVariableSmartcastImpossible,
                declared: base,
                narrowed,
                recorded_smart_cast,
                suppress_diagnostic: false,
            },
        );
    }
}

pub(super) fn member_type_from_index<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> InferTy<'db> {
    use vlie_def::MemberItem;
    // Method returns go through the owner-aware candidate reader so generic
    // method type parameters shadow the declaring class's across source,
    // bytecode, and local/anonymous owners (JLS 6.4.1).
    if let Some(ret) = super::candidate::declared_method_return(ctx, owner, member_index) {
        return InferTy::Resolved(ret);
    }
    let owner_fqn = owner.fqn(ctx.db);
    let file_id = match owner.origin(ctx.db) {
        DeclOrigin::Source(f) => f,
        // A local or anonymous class has no declaration a `DeclProvider`
        // serves; its member at the index name resolution gave is read off
        // its own declaration, in the file that declares it, which is the
        // calling body's (JLS 6.3).
        _ if vlie_hir::is_local_or_anonymous(ctx.db, owner) => {
            return local_or_anon_member_type(ctx, owner, member_index);
        }
        _ => {
            // A class file's non-method member (field or property) typed by
            // one of its class's type variables names that variable, as a
            // source member's does.
            let decl = ctx.type_decl(owner);
            let kotlin = ctx.view.source_view() == vlie_def::SourceView::Declared;
            let ty = kotlin
                .then(|| decl.kotlin_return_type(member_index))
                .flatten()
                .or_else(|| decl.member_type_ref(ctx.db, member_index));
            return match ty {
                Some(type_ref) => {
                    let resolved = crate::context::resolve_type_ref_with_owner(
                        ctx.db,
                        ctx.fim(),
                        &type_ref,
                        Some(owner),
                    );
                    let canonical =
                        crate::context::canonicalize_type_in_view(ctx.db, ctx.view, resolved);
                    InferTy::Resolved(crate::java_nullability::enhance_java_field_type(
                        ctx,
                        owner,
                        member_index,
                        canonical,
                    ))
                }
                None => ctx.error_ty(),
            };
        }
    };
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return ctx.error_ty();
    };
    let tree = ctx.declarations(sf);
    // The member's own declared type must resolve against *its* file's
    // imports, not the calling site's — a type imported (or, for a nested
    // type, only reachable) in the declaring file alone would otherwise
    // resolve to `Type::Error` from the caller's side, as a candidate's
    // parameter types are read in their declaring file.
    let owner_fim = vlie_resolve::file_import_map(ctx.db, sf);
    // A member of a Kotlin source file's facade is a top-level declaration
    // (ADR-0453).
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        return match tree.items.get(member_index as usize) {
            Some(vlie_def::Item::Property(p)) => InferTy::Resolved(
                match super::property::read_type_ref(ctx, None, file_id, p) {
                    Some(tr) => Some(resolve_member_type_ref(ctx, owner, &owner_fim, tr)),
                    None => super::property::inferred_property_type(
                        ctx,
                        sf,
                        &vlie_hir::ItemLoc::top_level(member_index),
                        0,
                        p,
                    ),
                }
                .unwrap_or_else(|| Type::new_error(ctx.db)),
            ),
            Some(vlie_def::Item::Function(_)) => {
                top_level_fn_return_type(ctx, file_id, member_index)
            }
            _ => ctx.error_ty(),
        };
    }
    let Some(loc) = vlie_def::locate_class_path(tree, &owner_fqn.class_path) else {
        return ctx.error_ty();
    };
    let Some(cls) = vlie_def::navigate_class_item(tree, &loc) else {
        return ctx.error_ty();
    };
    if member_index == vlie_def::SYNTHETIC_ENUM_ENTRIES_INDEX {
        let decl = ctx.type_decl(owner);
        return match decl.member_type_ref(ctx.db, member_index) {
            Some(type_ref) => {
                let resolved = crate::context::resolve_type_ref_with_owner(
                    ctx.db,
                    ctx.fim(),
                    &type_ref,
                    Some(owner),
                );
                InferTy::Resolved(crate::context::canonicalize_type_in_view(
                    ctx.db, ctx.view, resolved,
                ))
            }
            None => ctx.error_ty(),
        };
    }
    if cls.members.len() <= member_index as usize {
        return ctx.error_ty();
    }
    let member = &cls.members[member_index as usize];
    match member {
        MemberItem::Field(f) => {
            let resolved =
                super::property::omitted_member_type(ctx, owner, member_index, &f.type_ref)
                    .unwrap_or_else(|| {
                        resolve_member_type_ref(ctx, owner, &owner_fim, &f.type_ref)
                    });
            InferTy::Resolved(crate::java_nullability::enhance_java_field_type(
                ctx,
                owner,
                member_index,
                resolved,
            ))
        }
        MemberItem::Property(p) => {
            let ty = match super::property::read_type_ref(ctx, Some(owner), file_id, p) {
                Some(tr) => Some(resolve_member_type_ref(ctx, owner, &owner_fim, tr)),
                None => super::property::inferred_property_type(ctx, sf, &loc, member_index, p),
            };
            InferTy::Resolved(ty.unwrap_or_else(|| Type::new_error(ctx.db)))
        }
        // An enum constant is a `public static final` field of its enum's own
        // type (JLS 8.9.3), with a class body or without one.
        MemberItem::EnumConstant(_) => InferTy::Resolved(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )),
        _ => ctx.error_ty(),
    }
}

/// The type of the non-method member at `member_index` of `owner`, a local or
/// anonymous class: a local class's field or property type. Method returns are
/// handled by [`super::candidate::declared_method_return`].
fn local_or_anon_member_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> InferTy<'db> {
    match vlie_hir::local_or_anon_member_field(ctx.db, owner, member_index) {
        Some(f) => InferTy::Resolved(resolve_body_class_signature_type(ctx, owner, &f.type_ref)),
        None => match vlie_hir::local_or_anon_members(ctx.db, owner)
            .as_ref()
            .and_then(|members| members.get(member_index as usize))
        {
            Some(vlie_def::MemberItem::Property(p)) => {
                super::property::body_class_property_type(ctx, owner, p)
                    .map_or_else(|| ctx.error_ty(), InferTy::Resolved)
            }
            _ => ctx.error_ty(),
        },
    }
}

/// [`member_type_from_index`], substituting `owner`'s own class type
/// parameters using `receiver_ty`'s actual applied arguments when `owner` is
/// an ancestor of `receiver_ty` rather than `receiver_ty` itself.
///
/// `member_type_from_index` alone always returns the member's type with
/// `owner`'s bare type parameters as unbound `TypeParam` placeholders — fine
/// when calling/accessing a member declared directly on the receiver's own
/// class, but wrong for an *inherited* generic member: `class Base<G> { G
/// getGen() {...} }` called through `this` inside `class Mid extends
/// Base<Holder<String>>` needs `G` resolved to `Holder<String>` via `Mid`'s
/// own `extends` clause, not left as `Base`'s bare `G`. Without this, every
/// call chained off an inherited generic accessor (`getSubjectGenerator().
/// create(...)`, guava-testlib's own shape) reports the chained member as
/// unresolved.
pub(super) fn member_type_from_index_via_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    receiver_ty: Type<'db>,
) -> InferTy<'db> {
    let raw = member_type_from_index(ctx, owner, member_index);
    let InferTy::Resolved(raw_ty) = raw else {
        return raw;
    };
    // A member typed by an enclosing class's parameter takes its argument
    // from the receiver's enclosing type (`Outer<String>.Inner`'s `T`).
    let raw_ty = match receiver_ty.kind(ctx.db) {
        TypeKind::Applied { outer, .. } => {
            crate::context::substitute_enclosing(ctx.db, *outer, raw_ty)
        }
        _ => raw_ty,
    };
    // Projected against the receiver's arguments as written: the capture below
    // replaces a `?` before the supertype walk, and a bare placeholder kept
    // for later substitution never sees the wildcard again.
    let raw_ty = match receiver_args_for(ctx, owner, receiver_ty) {
        Some(args) => project_wildcard_args(ctx, owner, raw_ty, &args),
        None => raw_ty,
    };
    if let TypeKind::Applied { base, args, .. } = receiver_ty.kind(ctx.db)
        && *base == owner
    {
        // A member declared directly on the receiver's own class keeps its
        // bare `TypeParam` placeholders, which later substitution resolves
        // against the receiver — except when the receiver's argument is a
        // wildcard, where that fallback yields `Object` and throws the
        // parameter's declared bound away. Capture-convert here so a
        // `Builder<?, ?>`-typed receiver's `B`-returning method still answers
        // with a `Builder`, keeping a self-typed builder chain resolvable.
        if args.iter().any(|a| matches!(a, TypeArg::Star)) {
            return InferTy::Resolved(substitute_receiver_args(ctx, owner, raw_ty, args));
        }
        return InferTy::Resolved(raw_ty);
    }
    // Capture at the receiver, before walking to the declaring supertype — see
    // `capture_receiver`.
    let supers = crate::supertypes::parameterized_supertypes(
        ctx.db,
        ctx.view,
        capture_receiver(ctx, receiver_ty),
    );
    let Some((solved_args, super_outer)) = supers.iter().find_map(|s| match s.kind(ctx.db) {
        TypeKind::Applied { base, args, outer } if *base == owner => Some((args, *outer)),
        _ => None,
    }) else {
        return InferTy::Resolved(raw_ty);
    };
    // An inner supertype carries its own enclosing type, the one the clause
    // naming it gives (`extends Out<Long>.A`), which the receiver's needn't.
    let raw_ty = crate::context::substitute_enclosing(ctx.db, super_outer, raw_ty);
    let solved = type_args_as_solved(ctx, owner, solved_args);
    InferTy::Resolved(substitute_class_type_params(ctx, owner, raw_ty, &solved))
}

/// [`member_type_from_index_via_receiver`] for a member that an extension's
/// body reads without a receiver: `receiver_ty`'s own arguments replace the
/// type parameters of its class too, since no written receiver is left to
/// give them.
pub(super) fn member_type_on_extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    receiver_ty: Type<'db>,
) -> InferTy<'db> {
    let declared = member_type_from_index_via_receiver(ctx, owner, member_index, receiver_ty);
    match (declared, receiver_ty.kind(ctx.db)) {
        (InferTy::Resolved(declared), TypeKind::Applied { base, args, .. })
            if *base == owner && !args.is_empty() =>
        {
            InferTy::Resolved(substitute_receiver_args(ctx, owner, declared, args))
        }
        (declared, _) => declared,
    }
}

/// The enclosing types a member of `owner` read through `receiver` takes the
/// arguments of the classes enclosing `owner` from: the receiver's own, so
/// `setFirst(1)` on an `Outer<String>.Inner` meets `String`, and, for a
/// member it inherits from an inner supertype, the one that supertype has.
#[derive(Clone, Copy, Default)]
pub(super) struct EnclosingTypes<'db>([Option<Type<'db>>; 2]);

impl<'db> EnclosingTypes<'db> {
    pub(super) fn of(ctx: &InferenceContext<'db>, owner: TypeId<'db>, receiver: Type<'db>) -> Self {
        let own = match receiver.kind(ctx.db) {
            TypeKind::Applied { outer, .. } => *outer,
            _ => None,
        };
        Self([own, inherited_enclosing_type(ctx, owner, receiver)])
    }

    /// `ty`, a type the member declares, with each type parameter of an
    /// enclosing class replaced by its argument.
    pub(super) fn substitute(self, db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Type<'db> {
        self.0.into_iter().fold(ty, |ty, outer| {
            crate::context::substitute_enclosing(db, outer, ty)
        })
    }
}

/// The enclosing type of `owner` as the supertype of `receiver` it is, when
/// `owner` isn't `receiver`'s own class: the one the clause naming the inner
/// supertype gives (`extends Out<Long>.A`), which a member typed by an
/// enclosing class's parameter reads.
fn inherited_enclosing_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Type<'db>> {
    match receiver.kind(ctx.db) {
        TypeKind::Applied { base, .. } if *base != owner => {}
        _ => return None,
    }
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
        .iter()
        .find_map(|s| match s.kind(ctx.db) {
            TypeKind::Applied { base, outer, .. } if *base == owner => Some(*outer),
            _ => None,
        })
        .flatten()
}

/// `owner`'s type arguments as `receiver` gives them, wildcards kept: its own
/// when it is an `owner`, else those of its supertype that is.
fn receiver_args_for<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Box<[TypeArg<'db>]>> {
    match receiver.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => Some(args.clone()),
        TypeKind::Applied { .. } => {
            crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
                .iter()
                .find_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, args, .. } if *base == owner => Some(args.clone()),
                    _ => None,
                })
        }
        _ => None,
    }
}

/// The upward projection (JLS 4.10.5) of `ty`, a member's type read through a
/// receiver whose `owner` arguments `receiver_args` include wildcards, in its
/// type-argument positions. Capture makes each such type parameter of
/// `owner` a fresh variable, and a type argument that is the variable
/// projects to a wildcard: `? super L` for a `? super L` receiver argument,
/// else `? extends U` with `U` its upper bound, `?` for `Object`. A type
/// argument that mentions the variable deeper projects to `? extends` its own
/// projection, and a `? super` of the variable with no lower bound to `?`.
/// So `BoundedLocalCache<?, ?>.removalListener()` is a
/// `RemovalListener<?, ?>` and `Class<?>.getSuperclass()` a `Class<?>`,
/// where substituting each variable's bound gave `RemovalListener<Object,
/// Object>` and `Class<? super Object>`, types the member's value never has.
/// A variable outside every type argument is left for the substitution that
/// follows, which gives it its upper bound, its projection there.
///
/// It is Kotlin's approximation of a star-projected receiver. A Java
/// receiver is captured before its members are read (ADR-0610), so its
/// arguments are all its captures and this leaves its member's type alone;
/// Java reaches the projection only where a diamond's selection reads a
/// constructor with its class's type parameters as wildcards (ADR-0541).
pub(super) fn project_wildcard_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    receiver_args: &[TypeArg<'db>],
) -> Type<'db> {
    if receiver_args
        .iter()
        .all(|a| matches!(a, TypeArg::Invariant(_)))
    {
        return ty;
    }
    let solved = type_args_as_solved(ctx, owner, receiver_args);
    let mut projector = WildcardProjector {
        db: ctx.db,
        owner,
        receiver_args,
        solved: &solved,
        mentions_memo: rustc_hash::FxHashMap::default(),
        project_memo: rustc_hash::FxHashMap::default(),
    };
    projector.project_type(ty, 0)
}

/// Memoized, depth-bounded wildcard projection for [`project_wildcard_args`].
struct WildcardProjector<'a, 'db> {
    db: &'db dyn vlie_salsa::Db,
    owner: TypeId<'db>,
    receiver_args: &'a [TypeArg<'db>],
    solved: &'a [Type<'db>],
    mentions_memo: rustc_hash::FxHashMap<Type<'db>, bool>,
    project_memo: rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
}

impl<'db> WildcardProjector<'_, 'db> {
    fn project_type(&mut self, ty: Type<'db>, depth: usize) -> Type<'db> {
        if depth >= MAX_DEPTH {
            return ty;
        }
        if let Some(&cached) = self.project_memo.get(&ty) {
            return cached;
        }
        if !self.mentions_wildcard_param(ty) {
            self.project_memo.insert(ty, ty);
            return ty;
        }
        let db = self.db;
        let result = match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => {
                let args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .map(|a| self.project_arg(a, depth + 1))
                    .collect();
                let outer = outer.map(|o| self.project_type(o, depth + 1));
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args,
                        outer,
                    },
                    ty.nullability(db),
                )
            }
            TypeKind::Array(elem) => Type::new(
                db,
                TypeKind::Array(self.project_type(*elem, depth + 1)),
                ty.nullability(db),
            ),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver.map(|r| self.project_type(r, depth + 1)),
                    params: params
                        .iter()
                        .map(|p| self.project_type(*p, depth + 1))
                        .collect(),
                    ret: self.project_type(*ret, depth + 1),
                    suspend: *suspend,
                },
                ty.nullability(db),
            ),
            TypeKind::Intersection(parts) => Type::new(
                db,
                TypeKind::Intersection(
                    parts
                        .iter()
                        .map(|p| self.project_type(*p, depth + 1))
                        .collect(),
                ),
                ty.nullability(db),
            ),
            TypeKind::Flexible { lower, upper } => Type::new(
                db,
                TypeKind::Flexible {
                    lower: self.project_type(*lower, depth + 1),
                    upper: self.project_type(*upper, depth + 1),
                },
                ty.nullability(db),
            ),
            TypeKind::Alias {
                alias_id,
                expansion,
            } => Type::new(
                db,
                TypeKind::Alias {
                    alias_id: *alias_id,
                    expansion: self.project_type(*expansion, depth + 1),
                },
                ty.nullability(db),
            ),
            _ => ty,
        };
        self.project_memo.insert(ty, result);
        result
    }

    fn project_arg(&mut self, arg: &TypeArg<'db>, depth: usize) -> TypeArg<'db> {
        let db = self.db;
        let owner = self.owner;
        let receiver_args = self.receiver_args;
        let solved = self.solved;
        // The wildcard receiver argument a type parameter of `owner` stands for,
        // with the upper bound its capture has.
        let wildcard = |t: &Type<'db>| match t.kind(db) {
            TypeKind::TypeParam { owner: o, index } if *o == owner => {
                let i = usize::from(*index);
                match receiver_args.get(i) {
                    Some(TypeArg::Invariant(_)) | None => None,
                    Some(a) => Some((a.clone(), solved.get(i).copied())),
                }
            }
            _ => None,
        };
        // `? extends U`, `?` when `U` is `Object` or unknown.
        let extends = |upper: Option<Type<'db>>| match upper {
            Some(u) if !u.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject) => {
                TypeArg::Covariant(u)
            }
            _ => TypeArg::Star,
        };
        match arg {
            TypeArg::Invariant(t) => match wildcard(t) {
                Some((TypeArg::Contravariant(lower), _)) => TypeArg::Contravariant(lower),
                Some((_, upper)) => extends(upper),
                None if self.mentions_wildcard_param(*t) => {
                    TypeArg::Covariant(self.project_type(*t, depth))
                }
                None => arg.clone(),
            },
            TypeArg::Covariant(t) => match wildcard(t) {
                // A `? super L` capture's upper bound is its declared bound,
                // which `solved` doesn't hold (it holds `L`), so `?` stands for it.
                Some((TypeArg::Contravariant(_), _)) => TypeArg::Star,
                Some((_, upper)) => extends(upper),
                None => TypeArg::Covariant(self.project_type(*t, depth)),
            },
            TypeArg::Contravariant(t) => match wildcard(t) {
                Some((TypeArg::Contravariant(lower), _)) => TypeArg::Contravariant(lower),
                Some(_) => TypeArg::Star,
                None if self.mentions_wildcard_param(*t) => TypeArg::Star,
                None => arg.clone(),
            },
            TypeArg::Star => TypeArg::Star,
        }
    }

    /// Whether `ty` names a type parameter of `owner` that `receiver_args` gives
    /// as a wildcard.
    fn mentions_wildcard_param(&mut self, ty: Type<'db>) -> bool {
        if let Some(&cached) = self.mentions_memo.get(&ty) {
            return cached;
        }
        let db = self.db;
        if !ty.has_type_param(db) {
            self.mentions_memo.insert(ty, false);
            return false;
        }
        let mut stack: Vec<(Type<'db>, bool)> = vec![(ty, false)];
        let mut active = rustc_hash::FxHashSet::default();
        while let Some((cur, expanded)) = stack.pop() {
            if self.mentions_memo.contains_key(&cur) {
                continue;
            }
            if !cur.has_type_param(db) {
                self.mentions_memo.insert(cur, false);
                continue;
            }
            if !expanded {
                if !active.insert(cur) {
                    continue;
                }
                let direct = matches!(
                    cur.kind(db),
                    TypeKind::TypeParam { owner: o, index }
                        if *o == self.owner
                            && !matches!(
                                self.receiver_args.get(usize::from(*index)),
                                Some(TypeArg::Invariant(_)) | None
                            )
                );
                if direct {
                    active.remove(&cur);
                    self.mentions_memo.insert(cur, true);
                    continue;
                }
                stack.push((cur, true));
                push_type_children(db, cur, false, &mut stack);
            } else {
                active.remove(&cur);
                let found = any_type_child(db, cur, false, |child| {
                    self.mentions_memo.get(&child).copied().unwrap_or(false)
                });
                self.mentions_memo.insert(cur, found);
            }
        }
        self.mentions_memo.get(&ty).copied().unwrap_or(false)
    }
}

/// Push child [`Type`]s of `ty` onto an iterative post-order traversal stack.
fn push_type_children<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    include_capture_bounds: bool,
    stack: &mut Vec<(Type<'db>, bool)>,
) {
    match ty.kind(db) {
        TypeKind::Applied { args, outer, .. } => {
            if let Some(outer) = outer {
                stack.push((*outer, false));
            }
            for arg in args {
                if let Some(inner) = arg.inner() {
                    stack.push((inner, false));
                }
            }
        }
        TypeKind::Array(elem) => stack.push((*elem, false)),
        TypeKind::Intersection(parts) => {
            for part in parts {
                stack.push((*part, false));
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            if let Some(r) = receiver {
                stack.push((*r, false));
            }
            for param in params {
                stack.push((*param, false));
            }
            stack.push((*ret, false));
        }
        TypeKind::Flexible { lower, upper } => {
            stack.push((*lower, false));
            stack.push((*upper, false));
        }
        TypeKind::Alias { expansion, .. } => stack.push((*expansion, false)),
        captured @ TypeKind::Captured { .. } if include_capture_bounds => {
            for bound in captured.capture_bounds() {
                stack.push((bound, false));
            }
        }
        _ => {}
    }
}

/// Whether `pred` holds for any child [`Type`] visited by [`push_type_children`].
fn any_type_child<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    include_capture_bounds: bool,
    mut pred: impl FnMut(Type<'db>) -> bool,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { args, outer, .. } => {
            outer.is_some_and(&mut pred) || args.iter().filter_map(TypeArg::inner).any(&mut pred)
        }
        TypeKind::Array(elem) => pred(*elem),
        TypeKind::Intersection(parts) => parts.iter().copied().any(pred),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => receiver.is_some_and(&mut pred) || params.iter().copied().any(&mut pred) || pred(*ret),
        TypeKind::Flexible { lower, upper } => pred(*lower) || pred(*upper),
        TypeKind::Alias { expansion, .. } => pred(*expansion),
        captured @ TypeKind::Captured { .. } if include_capture_bounds => {
            captured.capture_bounds().any(pred)
        }
        _ => false,
    }
}

/// Resolve the return type of a Kotlin top-level function (`Item::Function` at
/// `item_index` in `file`'s item tree).
///
/// A declared return type is resolved directly. The omitted return type of an
/// expression body is inferred from its body tail via
/// [`fn_inferred_return_type`](crate::fn_inferred_return_type), which the body
/// records as read; a function whose implicit type depends on itself has none
/// (reported as K10001), and this returns `error` for the call. Any other
/// function that writes no return type returns `Unit`.
pub(super) fn top_level_fn_return_type<'db>(
    ctx: &InferenceContext<'db>,
    file: vlie_common::FileId,
    item_index: u32,
) -> InferTy<'db> {
    use vlie_def::Item;
    let Some(sf) = ctx.db.lookup_file(file) else {
        return ctx.error_ty();
    };
    let tree = ctx.declarations(sf);
    let Some(Item::Function(f)) = tree.items.get(item_index as usize) else {
        return ctx.error_ty();
    };
    // The declared type resolves against the declaring file's imports, as a
    // member's does (`member_type_from_index`), not the caller's.
    let declaring = vlie_resolve::file_import_map(ctx.db, sf);
    match &f.return_type {
        Some(tr) => InferTy::Resolved(crate::as_viewed(
            ctx.db,
            ctx.view,
            sf,
            resolve_type_ref_impl(ctx.db, &declaring, tr),
        )),
        None if f.has_expression_body => {
            let callee = vlie_hir::FunctionLoc::of_member(
                ctx.db,
                file,
                vlie_def::ItemLoc::top_level(item_index),
                0,
            );
            match ctx.implicit_return_type(callee) {
                Some(ty) => InferTy::Resolved(crate::as_viewed(ctx.db, ctx.view, sf, ty)),
                None => ctx.error_ty(),
            }
        }
        None => InferTy::Resolved(ctx.unit_type()),
    }
}

// ── This / enclosing class ────────────────────────────────────────────────

/// The innermost class around the body: the local or anonymous class whose
/// method it is, or else the class declaring the function.
pub(super) fn innermost_class<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    match enclosing_class_type(ctx).kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Return the type of the enclosing class (for `this` expressions).
pub(super) fn enclosing_class_type<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    if let Some(ty) = inner_class_type(ctx, ctx.func) {
        return ty;
    }
    match enclosing_owner_type_id(ctx) {
        Some(tid) => Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        ),
        None => object_type(ctx.db, ctx.view),
    }
}

/// The type `this` has in `func` when `func` is a method of a local or an
/// anonymous class, minted from the declaring method's body the way its `new`
/// is. `None` for a method of a class the item tree declares.
pub(super) fn inner_class_type<'db>(
    ctx: &InferenceContext<'db>,
    func: vlie_hir::FunctionLoc<'db>,
) -> Option<Type<'db>> {
    let class = vlie_hir::inner_class_type_id(ctx.db, func)?;
    Some(identity_class_type(ctx, class))
}

/// Like [`enclosing_class_type`], but supplies the enclosing class's own
/// declared type parameters as identity placeholders
/// (`TypeParam { owner, index }`) instead of leaving them empty.
///
/// [`enclosing_class_type`]'s always-empty args are fine for `this`
/// expression typing (a raw/erased "this" is an existing, accepted
/// simplification), but wrong as input to `parameterized_supertypes`'s
/// substitution walk: for a *generic* enclosing class, an empty arg list
/// desyncs that walk's positional zip between the class's own type
/// parameters and its arguments at the very first hop, degrading every
/// substituted type downstream — even a supertype that itself declares no
/// type parameters at all, breaking a bare reference to *any* inherited
/// member from within a generic class regardless of whether that member's
/// own type involves generics.
pub(super) fn enclosing_class_type_with_identity_args<'db>(
    ctx: &InferenceContext<'db>,
) -> Type<'db> {
    // Anonymous classes can't declare their own type parameters, so the plain
    // (empty-args) enclosing type is already correct for them.
    if ctx.func.inner_class(ctx.db).is_some() {
        return enclosing_class_type(ctx);
    }
    let Some(tid) = enclosing_owner_type_id(ctx) else {
        return enclosing_class_type(ctx);
    };
    identity_class_type(ctx, tid)
}

/// `tid` applied to its own type parameters, the type `this` has inside it.
/// An inner class's enclosing type is the one its unqualified name has in its
/// own body, so `this` in `Outer<T>.Inner` is that type and never the raw
/// `Outer.Inner` (JLS 8.1.3).
pub(super) fn identity_class_type<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Type<'db> {
    let type_param_count =
        u16::try_from(vlie_hir::class_type_params(ctx.db, ctx.view, tid).len()).unwrap_or(u16::MAX);
    // A Kotlin identity argument names the bare type parameter. A
    // platform occurrence here would introduce Java flexibility when an
    // explicitly written Kotlin type argument replaces it.
    let nullability = if !super::flow::is_java(ctx)
        && vlie_def::declaring_language(ctx.db, ctx.view, tid)
            == Some(vlie_common::Language::Kotlin)
    {
        vlie_types::Nullability::NotNull
    } else {
        vlie_types::Nullability::Unknown
    };
    let args: Box<[TypeArg<'db>]> = (0..type_param_count)
        .map(|index| {
            TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam { owner: tid, index },
                nullability,
            ))
        })
        .collect();
    let outer = crate::context::enclosing_type_of(ctx.db, ctx.view, tid, None, Some(tid));
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args,
            outer,
        },
        vlie_types::Nullability::NotNull,
    )
}

/// JLS §15.12.1: an unqualified method invocation is invoked on `this`, so a
/// member `owner` declares reaches the enclosing type's own class type
/// parameters only after being reparameterized along the path from the
/// enclosing type down to `owner` — never as `owner`'s bare, declared
/// placeholders. `owner`'s own type arguments *as seen from* the enclosing
/// type (found by walking [`parameterized_supertypes`] from the enclosing
/// type's identity instantiation), or `None` when `owner` declares no type
/// parameters of its own (nothing to substitute) or the enclosing type's own
/// identity args aren't available (a static context, or no enclosing type at
/// all).
///
/// This is vavr's `HashMap<K, V>` calling its own inherited
/// `Value<T>.toJavaMap(...)`: `owner` is `Value`, and `T` is `Value`'s own
/// placeholder — but reached from `HashMap<K, V>`, `T` is actually
/// `Tuple2<K, V>`, several interfaces up the chain
/// (`HashMap<K,V> -> ... -> Traversable<Tuple2<K,V>> -> Value<T>`). Every
/// caller that resolves an implicit-self member call's own parameter or
/// return types needs this same substitution, or `owner`'s class type
/// parameters stay unbound placeholders through overload applicability,
/// disambiguation, and invocation typing alike.
pub(super) fn implicit_self_type_args_for_owner<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Option<Vec<Type<'db>>> {
    if vlie_hir::class_type_params(ctx.db, ctx.view, owner).is_empty() {
        return None;
    }
    // The innermost enclosing class of which the method is a member is the
    // one searched (JLS 15.12.1), so an anonymous or inner class calling a
    // method its enclosing class inherits reads that class's arguments.
    super::receivers::body_receivers(ctx)
        .into_iter()
        .find_map(|self_ty| owner_args_seen_from(ctx, self_ty, owner))
}

/// The type an unqualified access to a member of `owner` is made on (JLS
/// 15.12.1, 15.11): the receiver of the extension around the access or the
/// innermost enclosing class, applied to its own type parameters, that is
/// `owner` or has it among its supertypes, or the class enclosing `ctx.func`
/// when none is.
pub(super) fn implicit_receiver_for_owner<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Type<'db> {
    super::receivers::body_receivers(ctx)
        .into_iter()
        .find(|self_ty| {
            let TypeKind::Applied { base, .. } = self_ty.kind(ctx.db) else {
                return false;
            };
            *base == owner
                || crate::supertypes::parameterized_supertypes(ctx.db, ctx.view,*self_ty)
                    .iter()
                    .any(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner))
        })
        .unwrap_or_else(|| enclosing_class_type_with_identity_args(ctx))
}

/// The receiver supplying a lexically selected property. Private Kotlin
/// properties are visible only through their declaring class, never through
/// an inheriting receiver, even inside that declaration's lexical scope.
pub(super) fn implicit_receiver_for_property<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Type<'db> {
    if !super::flow::is_java(ctx)
        && member_visibility_and_name(ctx, owner, member_index)
            .is_some_and(|(visibility, _)| visibility == vlie_def::Visibility::Private)
    {
        return identity_class_type(ctx, owner);
    }
    implicit_receiver_for_owner(ctx, owner)
}

/// `owner`'s type arguments as `self_ty`, or one of its supertypes, gives
/// them.
pub(super) fn owner_args_seen_from<'db>(
    ctx: &InferenceContext<'db>,
    self_ty: Type<'db>,
    owner: TypeId<'db>,
) -> Option<Vec<Type<'db>>> {
    let TypeKind::Applied {
        base: self_tid,
        args,
        ..
    } = self_ty.kind(ctx.db)
    else {
        return None;
    };
    if *self_tid == owner {
        return Some(type_args_as_solved(ctx, owner, args));
    }
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, capture_receiver(ctx, self_ty))
        .iter()
        .find_map(|super_ty| match super_ty.kind(ctx.db) {
            TypeKind::Applied { base, args, .. } if *base == owner => {
                Some(type_args_as_solved(ctx, owner, args))
            }
            _ => None,
        })
}

/// The item-tree declared classes enclosing `ctx.func`, innermost first, each
/// with its identity type arguments. Empty at file scope.
pub(super) fn declared_enclosing_classes<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let Some(declared) = enclosing_owner_type_id(ctx) else {
        return Vec::new();
    };
    let fqn = declared.fqn(ctx.db);
    let DeclOrigin::Source(file) = declared.origin(ctx.db) else {
        return Vec::new();
    };
    (1..=fqn.class_path.len())
        .rev()
        .map(|len| {
            let prefix = FqName::new(
                fqn.package.clone(),
                fqn.class_path[..len].to_vec().into_boxed_slice(),
            );
            let tid = TypeId::new(ctx.db, DeclOrigin::Source(file), prefix);
            identity_class_type(ctx, tid)
        })
        .collect()
}

/// The types an unqualified call may be invoked on, innermost first: the
/// class enclosing `ctx.func`, then each local or anonymous class whose
/// method declares the one before, then each lexically enclosing class
/// applied to its own type parameters. guava's `successors(..)` in an
/// anonymous `AbstractSet` inside an anonymous `AbstractGraph<N>` is invoked
/// on that `AbstractGraph<N>`.
pub(super) fn implicit_receiver_candidates<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let mut candidates = vec![enclosing_class_type_with_identity_args(ctx)];
    let mut func = ctx.func;
    while func.inner_class(ctx.db).is_some() {
        func = vlie_hir::declaring_function(ctx.db, func);
        if let Some(ty) = inner_class_type(ctx, func) {
            candidates.push(ty);
        }
    }
    // Outside an inner method, `declared` is already the first candidate.
    let skip = usize::from(ctx.func.inner_class(ctx.db).is_none());
    candidates.extend(declared_enclosing_classes(ctx).into_iter().skip(skip));
    candidates
}

/// The [`TypeId`] of the class directly enclosing `ctx.func` — respecting
/// its *full* nesting path, not just its top-level ancestor (a `this`
/// expression, or a bare reference to an enclosing class's own nested type,
/// inside a method of a nested class must resolve to that nested class
/// itself, not the file's outermost one).
pub(super) fn enclosing_owner_type_id<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    let file_id = ctx.func.file(ctx.db);
    let sf = ctx.db.lookup_file(file_id)?;
    let tree = ctx.declarations(sf);
    let fqn = vlie_def::compute_fqn(file_id, tree, ctx.func.item_loc(ctx.db)?);
    if fqn.class_path.is_empty() {
        return None;
    }
    Some(TypeId::new(ctx.db, DeclOrigin::Source(file_id), fqn))
}

/// The [`TypeId`] of a named local class (`class Foo { ... }` declared
/// inside `ctx.func`'s own body) matching `name`, if any. Local classes are
/// items, not expressions (see `vlie_hir::LocalClassInfo`); they carry no
/// `TypeId` of their own until minted here, on first reference — a bare
/// `new Foo()` inside the same method that just declared it otherwise reads
/// as an unresolvable type.
///
/// `at` is where the body writes the name: a local class is in scope from
/// its declaration to the end of the block or switch group declaring it
/// (JLS 6.3), so a use before the declaration or past its block names no
/// local class. `None` only for a name no source position holds, a
/// synthetic expression's, which takes the body's first class of the name.
///
/// A member of an anonymous or local class sees the local classes of the
/// body that declares its class too (JLS 6.3), and of each body around that
/// one, after its own, which shadow them.
pub(super) fn local_class_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    match crate::supertypes::body_scope_name(
        ctx.db,
        ctx.view,
        ctx.func,
        &ctx.bwsm.body,
        type_parameters(ctx),
        name,
        at,
    )? {
        crate::context::BodyTypeName::Class(tid) => Some(tid),
        crate::context::BodyTypeName::TypeVariable { .. } => None,
    }
}

/// The type the `new` expression `expr_id` creates. `args` are the
/// constructor's already-inferred arguments, and `diamond` says the type
/// arguments are `<>`: a diamond's class type arguments are inferred from the
/// arguments and the target (JLS §15.9.3, see
/// `resolve_diamond_constructor_type_args`), while a creation that names none
/// without a diamond is raw.
pub(super) fn resolve_new_expr_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &vlie_def::TypeRef,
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
        && let Some(solved) =
            super::call::resolve_diamond_constructor_type_args(ctx, expr_id, *base, args)
    {
        let outer = if outer_ty.is_some() {
            *outer
        } else {
            crate::context::enclosing_type_of(ctx.db, ctx.view, *base, None, innermost_class(ctx))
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

/// `tid`, named by its simple name without arguments in the body, as a type:
/// an inner class takes its enclosing type from the class around the body
/// that has it as a member (see [`crate::context::enclosing_type_of`]), the
/// local or anonymous class whose method the body is first.
fn bare_class_type_in_body<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    nullability: Nullability,
) -> Type<'db> {
    // JLS 4.8: a generic inner class named raw (without type arguments) has an
    // erased enclosing type (`Outer.Inner`), whereas a non-generic inner class
    // of a generic outer keeps its parameterized enclosing type (`Outer<E>.Inner`).
    let is_raw_generic = !vlie_hir::class_type_params(ctx.db, ctx.view, tid).is_empty();
    let outer = if is_raw_generic {
        crate::supertypes::erased_enclosing(ctx.db, ctx.view, tid)
    } else {
        crate::context::enclosing_type_of(ctx.db, ctx.view, tid, None, innermost_class(ctx))
    };
    crate::context::class_type(ctx.db, tid, Box::new([]), outer, nullability)
}

/// Resolve a `new` expression's own type reference, preferring a named local
/// class of the enclosing method (see `local_class_type_id`) before falling
/// back to ordinary import-based resolution. `at` is where the creation
/// stands; see [`local_class_type_id`].
fn resolve_new_class_type<'db>(
    ctx: &mut InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    outer_ty: Option<Type<'db>>,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    // JLS §15.9.1: a *qualified* creation (`outer.new Inner()`) names a member
    // type of the outer expression's compile-time type — the only scope the
    // name is looked up in. Nothing else can find it: `Inner` is typically
    // declared in another file and never imported, so ordinary resolution
    // below reports it unresolved and types the whole creation as `Error`.
    if let Some(outer_ty) = outer_ty
        && let vlie_def::TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = type_ref.unannotated()
        && qualifier.is_empty()
        && let TypeKind::Applied { base, .. } = outer_ty.kind(ctx.db)
        && let Some(tid) = nested_type_in(ctx.db, ctx.view, *base, name.as_str())
    {
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: type_args
                    .iter()
                    .map(|arg| resolve_type_arg_in_body_scope(ctx, arg, at, 0))
                    .collect(),
                outer: crate::context::enclosing_type_of(
                    ctx.db,
                    ctx.view,
                    tid,
                    Some(outer_ty),
                    None,
                ),
            },
            Nullability::NotNull,
        );
    }
    // A local class of the current method (JLS §14.3) shadows an enclosing
    // class's own nested type of the same name, so it takes priority; a bare
    // `new Counts()` for an enclosing class's own nested type (declared
    // directly, or *inherited* from a superclass) must fall back to the same
    // resolution `report_unresolved_type_ref` already trusts to suppress this
    // exact shape's own diagnostic (see `resolve_name_as_type_id`) — without
    // it, the type stayed `Type::Error` underneath that suppression, and the
    // constructed value's own type — not just a following member call on it
    // — was simply wrong. Restricted to bare (no type-argument) references:
    // `resolve_name_as_type_id` has no notion of the caller's own explicit
    // type arguments, so taking it for `new Container<String>()` would
    // silently discard them and report the raw type instead.
    //
    // Note this fallback is not restricted to genuinely "special" cases —
    // `resolve_name_as_type_id` tries ordinary import-based resolution
    // first, so it fires for any bare simple name, including an ordinary
    // top-level imported class (`new TreeSet<>(...)`). That is fine as long
    // as its result feeds into the *same* diamond-constructor solving step
    // in `resolve_new_expr_type` as the ordinary `resolve_type_ref_impl`
    // path.
    if let vlie_def::TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = type_ref.unannotated()
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(tid) = local_class_type_id(ctx, name.as_str(), at)
            .or_else(|| resolve_name_as_type_id(ctx, name.as_str(), at))
    {
        bare_class_type_in_body(ctx, tid, Nullability::NotNull)
    } else {
        // The enclosing method's type parameters and local classes shadow
        // enclosing/imported types (JLS 6.4.1): `new Builder<E>()` and
        // `new ArrayList<LocalRecord>()` resolve through method+local scope.
        let in_method = resolve_in_method_scope(ctx, type_ref, true, at);
        if matches!(in_method.kind(ctx.db), TypeKind::Error) {
            crate::context::resolve_type_ref_with_owner(
                ctx.db,
                ctx.fim(),
                type_ref,
                enclosing_owner_type_id(ctx),
            )
        } else {
            in_method
        }
    }
}

/// Resolve a `TypeRef` against the enclosing method's own type parameters
/// (plus the enclosing class's, for a nested reference inside a type
/// argument), recursing into nested type arguments — not just a bare
/// top-level name. Returns `Type::Error` if the method has no type
/// parameters or the ref doesn't resolve through this scope at all.
///
/// A local variable's declared type is frequently *itself* generic over the
/// method's own type parameters nested inside another type's arguments
/// (`Tuple2<Iterator<T1>, Iterator<T2>>` where `T1`/`T2` are the enclosing
/// method's own `<T1, T2>`, vavr's `HashSet.unzip` shape) — the previous
/// bare-name-only check bailed to `Error` the moment `type_args` was
/// non-empty, so every such nested reference resolved to `Error` and the
/// local's declared type became e.g. `Tuple2<Iterator<Error>,
/// Iterator<Error>>`, permanently mismatching its (correctly inferred)
/// initializer.
fn resolve_via_method_type_param_scope<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Type<'db> {
    resolve_in_method_scope(ctx, type_ref, false, None)
}

/// [`resolve_via_method_type_param_scope`], with the body's local classes in
/// scope at `at` too when `with_locals` (JLS 6.3) at any depth of
/// `type_ref`, so `TypeToken<TwoTypeArgs<?, ?>>` names the local
/// `TwoTypeArgs`. With them, a method without type parameters still
/// resolves here.
fn resolve_in_method_scope<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    with_locals: bool,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    use vlie_def::{Item, MemberItem};

    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return Type::new_error(ctx.db);
    };
    let tree = ctx.declarations(sf);
    let owner = enclosing_owner_type_id(ctx);

    let method: Option<(&[vlie_def::TypeParam], &str)> = if let Some(item_loc) =
        ctx.func.item_loc(ctx.db)
        && item_loc.nesting.is_empty()
        && let Some(item) = tree.items.get(item_loc.top_level as usize)
        && matches!(item, Item::Function(_) | Item::Property(_))
    {
        match item {
            Item::Function(f) => Some((&f.type_params, f.name.as_str())),
            Item::Property(p) => Some((&p.type_params, p.name.as_str())),
            _ => None,
        }
    } else {
        ctx.func
            .class_member(ctx.db, tree)
            .and_then(|member| match member {
                MemberItem::Method(m) => Some((m.type_params.as_ref(), m.name.as_str())),
                MemberItem::Constructor(c) => {
                    Some((c.type_params.as_ref(), vlie_def::CONSTRUCTOR_NAME))
                }
                MemberItem::Property(p) => Some((p.type_params.as_ref(), p.name.as_str())),
                _ => None,
            })
    };
    let Some((type_params, _)) = method else {
        return Type::new_error(ctx.db);
    };
    if type_params.is_empty() && !with_locals {
        return Type::new_error(ctx.db);
    }

    let method_tp_names: Vec<(&str, u16)> = type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
        .collect();
    // `item_loc` and `member` name the declaring method even when the
    // body walked is an anonymous or local class's method, so these are the
    // declaring method's type parameters, with the owner a captured parameter
    // of that method carries.
    let method_owner = (!method_tp_names.is_empty())
        .then(|| declaring_method_type_param_owner(ctx))
        .flatten();
    if !method_tp_names.is_empty() && method_owner.is_none() && !with_locals {
        return Type::new_error(ctx.db);
    }
    let cls_tp_arc = owner
        .map(|o| vlie_hir::class_type_params(ctx.db, ctx.view, o))
        .unwrap_or_default();
    let cls_tp_names_owned: Vec<(String, u16)> = cls_tp_arc
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.to_string(), idx)))
        .collect();
    let cls_tp_names: Vec<(&str, u16)> = cls_tp_names_owned
        .iter()
        .map(|(s, i)| (s.as_str(), *i))
        .collect();
    let enclosing: crate::context::EnclosingTypeParams<'_, 'db> =
        owner.map(|o| (cls_tp_names.as_slice(), o));

    let local_lookup =
        |name: &str| local_class_type_id(ctx, name, at).map(crate::context::BodyTypeName::Class);
    let scoped = with_locals
        .then_some(&local_lookup as &dyn Fn(&str) -> Option<crate::context::BodyTypeName<'db>>);
    crate::context::resolve_type_ref_with_optional_type_params_scoped(
        ctx.db,
        ctx.fim(),
        type_ref,
        method_owner.map(|m_owner| (method_tp_names.as_slice(), m_owner)),
        enclosing,
        scoped,
    )
}

/// Whether `type_ref` names, as a simple name at any depth, a name `is_name`
/// accepts.
fn type_ref_mentions_name(type_ref: &vlie_def::TypeRef, is_name: &dyn Fn(&str) -> bool) -> bool {
    use vlie_def::TypeRef;
    let mut work = vec![type_ref];
    while let Some(current) = work.pop() {
        match current.unannotated() {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if qualifier.is_empty() && is_name(name.as_str()) {
                    return true;
                }
                work.extend(type_args.iter());
                work.extend(qualifier_args.iter().flat_map(|args| args.iter()));
            }
            TypeRef::Array { element, .. } => work.push(element),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                work.extend(context.iter());
                if let Some(receiver) = receiver {
                    work.push(receiver);
                }
                work.extend(params.iter());
                work.push(ret);
            }
            TypeRef::Wildcard {
                bound: Some((_, bound)),
            } => work.push(bound),
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
                work.push(inner);
            }
            TypeRef::Intersection(parts) => work.extend(parts.iter()),
            _ => {}
        }
    }
    false
}

/// Whether `type_ref`, written at `at`, names one of the body's local
/// classes in scope there at any depth.
fn mentions_local_class<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
) -> bool {
    type_ref_mentions_name(type_ref, &|name| {
        local_class_type_id(ctx, name, at).is_some()
    })
}

/// Resolve a `TypeRef` *written in the body* — a local variable's declared
/// type (`Stmt::Let`), a call's explicit type argument
/// (`Collections.<Marker>emptyList()`), a cast's target, a class literal's
/// type or an `instanceof` test — through the scope the author wrote it
/// in: a named local class of the enclosing method, one of the enclosing
/// class's own nested types (declared directly, or *inherited* from a
/// superclass — see `resolve_name_as_type_id`), the enclosing method's own type
/// parameters, the enclosing class's, and only then the file's imports.
///
/// Without this, `final Counts c = new Counts();` where `Counts` is a nested
/// type of the enclosing class resolved `c` to `Type::Error`, even though no
/// diagnostic fired for the type reference itself — every member access on `c`
/// then read as unresolved.
///
/// `at` is where the body writes the type, the start of the expression,
/// statement or pattern holding it: a local class names a type only from
/// its declaration to the end of its block (JLS 6.3); see
/// [`local_class_type_id`].
pub(super) fn resolve_type_ref_in_body_scope<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    resolve_type_ref_in_body_scope_depth(ctx, type_ref, at, 0)
}

fn resolve_type_ref_in_body_scope_depth<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
    depth: usize,
) -> Type<'db> {
    if depth >= MAX_DEPTH {
        return Type::new_error(ctx.db);
    }
    // Generic methods, constructors, or properties of anonymous or local
    // classes—and every enclosing inner declaration around a nested class—
    // declare type parameters that shadow outer ones of the same name (JLS
    // 6.4.1). Collect all enclosing inner frames (innermost-first) so a type
    // reference like `Pair<T, U>` sees both outer and inner type parameters.
    let mut inner_frames: Vec<(Box<[vlie_def::TypeParam]>, TypeId<'db>)> = Vec::new();
    for body_func in std::iter::successors(Some(ctx.func), |f| {
        f.inner_step(ctx.db).map(|_| f.parent(ctx.db))
    })
    .take_while(|f| f.inner_step(ctx.db).is_some())
    {
        if let Some(frame) = crate::declared_bounds::function_type_params(ctx.db, body_func) {
            inner_frames.push(frame);
        }
    }
    if !inner_frames.is_empty()
        && type_ref_mentions_name(type_ref, &|name| {
            inner_frames
                .iter()
                .any(|(params, _)| params.iter().any(|tp| tp.name.as_str() == name))
        })
    {
        return resolve_with_inner_frames(ctx, type_ref, at, &inner_frames);
    }
    let type_ref = type_ref.unannotated();
    if let Some(aliased) = member_alias_in_body(ctx, type_ref, at) {
        return resolve_type_ref_in_body_scope_depth(ctx, &aliased, at, depth + 1);
    }
    if let vlie_def::TypeRef::Named {
        qualifier,
        name,
        type_args,
        nullable,
        ..
    } = type_ref
        && qualifier.is_empty()
        && type_args.is_empty()
    {
        // A local class is declared in a block inside the method, so it
        // shadows the method's type parameters; they in turn shadow every
        // class the enclosing classes, the imports and the package name
        // (JLS 6.4.1), so `<Item> Item first()` reads `Item` as its type
        // variable beside a class `Item`.
        if let Some(tid) = local_class_type_id(ctx, name.as_str(), at) {
            return bare_class_type_in_body(ctx, tid, *nullable);
        }
        let method_type_param = resolve_via_method_type_param_scope(ctx, type_ref);
        if let TypeKind::TypeParam { owner, .. } = method_type_param.kind(ctx.db)
            && Some(*owner) != enclosing_owner_type_id(ctx)
        {
            return method_type_param;
        }
        // A file-scope Kotlin typealias can stand for a parameterized class
        // or function type. Its complete expansion belongs to type-ref
        // resolution below; a classifier ID alone loses the type arguments.
        match body_scope_type_name(ctx, name.as_str(), at) {
            Some(crate::context::BodyTypeName::Class(tid)) => {
                return bare_class_type_in_body(ctx, tid, *nullable);
            }
            Some(crate::context::BodyTypeName::TypeVariable { owner, index }) => {
                return Type::new(ctx.db, TypeKind::TypeParam { owner, index }, *nullable);
            }
            None => {}
        }
    }
    // A qualified name's head is a simple type name, read in the body's
    // scope (JLS 6.5.5.2): a local class (`Outer.Sub` with `Outer` declared
    // in the method), or a member type a class around the body declares or
    // inherits, an anonymous class's from its supertype among them
    // (byte-buddy's `new Cancelable.ForFuture(...)` in an anonymous
    // `ResubmissionScheduler`, which inherits `Cancelable`).
    if let vlie_def::TypeRef::Named {
        qualifier,
        name,
        type_args,
        nullable,
        ..
    } = type_ref
        && let [first, rest @ ..] = &qualifier[..]
        && let Some(head) = local_class_type_id(ctx, first.as_str(), at)
            .or_else(|| resolve_qualifier_as_type_id(ctx, first.as_str(), at))
        && let Some(tid) = rest
            .iter()
            .map(|s| s.as_str())
            .chain(std::iter::once(name.as_str()))
            .try_fold(head, |owner, segment| {
                nested_type_in(ctx.db, ctx.view, owner, segment)
            })
    {
        // The qualifier gives an inner member class its enclosing type, as a
        // local class that inherits it from a generic superclass does.
        let outer = crate::context::enclosing_type_of_ref(
            ctx.db,
            ctx.view,
            tid,
            type_ref,
            innermost_class(ctx),
            &|qualifier| resolve_type_ref_in_body_scope_depth(ctx, qualifier, at, depth + 1),
        );
        let args = type_args
            .iter()
            .map(|arg| resolve_type_arg_in_body_scope(ctx, arg, at, depth + 1))
            .collect();
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args,
                outer,
            },
            *nullable,
        );
    }
    // A local class named inside type arguments is in scope as much as a bare
    // one (JLS 6.3).
    let resolved = if mentions_local_class(ctx, type_ref, at) {
        resolve_in_method_scope(ctx, type_ref, true, at)
    } else {
        // Try method-level type parameters first, then fall back to class-level.
        resolve_via_method_type_param_scope(ctx, type_ref)
    };
    if !matches!(resolved.kind(ctx.db), TypeKind::Error) {
        return resolved;
    }
    crate::context::resolve_type_ref_with_owner(
        ctx.db,
        ctx.fim(),
        type_ref,
        enclosing_owner_type_id(ctx),
    )
}

/// Resolve `type_ref` with all enclosing inner-method type-parameter frames
/// (`inner_frames`, innermost-first), local classes in scope at `at`, the
/// enclosing local/anonymous class scopes, and the outermost declaring
/// function or class scope.
fn resolve_with_inner_frames<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
    inner_frames: &[(Box<[vlie_def::TypeParam]>, TypeId<'db>)],
) -> Type<'db> {
    let outermost = std::iter::successors(Some(ctx.func), |f| {
        f.inner_step(ctx.db).map(|_| f.parent(ctx.db))
    })
    .last()
    .unwrap_or(ctx.func);
    let declaring_tp = crate::declared_bounds::function_type_params(ctx.db, outermost);
    let declaring_names: Vec<(&str, u16)> = declaring_tp
        .as_ref()
        .map(|(params, _)| {
            params
                .iter()
                .enumerate()
                .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
                .collect()
        })
        .unwrap_or_default();
    let static_context = body_is_static(ctx, outermost);
    let owner = enclosing_owner_type_id(ctx);
    let cls_tp = owner
        .filter(|_| !static_context)
        .map(|o| vlie_hir::class_type_params(ctx.db, ctx.view, o))
        .unwrap_or_default();
    let cls_names: Vec<(&str, u16)> = cls_tp
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
        .collect();
    let enclosing = declaring_tp
        .as_ref()
        .map(|(_, decl_owner)| (declaring_names.as_slice(), *decl_owner))
        .or_else(|| owner.map(|o| (cls_names.as_slice(), o)));
    let scoped = |name: &str| {
        if let Some(tid) = local_class_type_id(ctx, name, at) {
            return Some(crate::context::BodyTypeName::Class(tid));
        }
        for (params, frame_owner) in inner_frames {
            if let Some(index) = params.iter().position(|tp| tp.name.as_str() == name)
                && let Ok(index) = u16::try_from(index)
            {
                return Some(crate::context::BodyTypeName::TypeVariable {
                    owner: *frame_owner,
                    index,
                });
            }
        }
        inner_signature_type_name(ctx, name)
    };
    crate::context::resolve_type_ref_with_optional_type_params_scoped(
        ctx.db,
        ctx.fim(),
        type_ref,
        None,
        enclosing,
        Some(&scoped),
    )
}

/// A type written in the signature of a member of `class`, a local or
/// anonymous class, read at a use of that member in `ctx`'s body, in the
/// scopes the class's signatures see (`supertypes::body_class_signature_name`):
/// the class's own scope and those of the classes and the body around it
/// first, so a type variable of the method that declares the class comes
/// before a class of the same name (JLS 6.4.1). The file's imports alone
/// would read `T get()` of a local class in `<T> T local()` as a class `T`
/// of the package.
pub(super) fn resolve_body_class_signature_type<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Type<'db> {
    crate::supertypes::resolve_body_class_member_type(ctx.db, ctx.view, ctx.fim(), class, type_ref)
}

/// The simple type name `name` in the signature of a member of `class`, a
/// local or anonymous class, as [`resolve_body_class_signature_type`] reads
/// it; `None` when nothing names it.
pub(super) fn body_class_signature_type_name<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<crate::context::BodyTypeName<'db>> {
    crate::supertypes::body_class_signature_name(
        ctx.db,
        ctx.view,
        ctx.fim(),
        class,
        crate::supertypes::SignatureScope::Members,
        name,
    )
    .map(crate::supertypes::SignatureTypeName::body_type_name)
}

/// The type `type_ref`, written in the body at `at`, stands for when it names
/// a typealias of a class around the body. A local class shadows it, and so
/// does a type parameter of the function, which qualifies no name.
fn member_alias_in_body<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
) -> Option<vlie_def::TypeRef> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let vlie_def::TypeRef::Named {
        qualifier, name, ..
    } = type_ref
    else {
        return None;
    };
    let enclosing = vlie_resolve::enclosing_type_ids(ctx.db, ctx.func);
    let aliased =
        vlie_def::expand_enclosing_type_alias(ctx.db, ctx.fim().file, &enclosing, type_ref)?;
    let head = qualifier.first().unwrap_or(name);
    if local_class_type_id(ctx, head.as_str(), at).is_some() {
        return None;
    }
    let head = vlie_def::TypeRef::named([], head.clone());
    let shadowed = qualifier.is_empty()
        && matches!(
            resolve_via_method_type_param_scope(ctx, &head).kind(ctx.db),
            TypeKind::TypeParam { .. }
        );
    (!shadowed).then_some(aliased)
}

/// A type argument written in the body, resolved through the scope
/// [`resolve_type_ref_in_body_scope`] reads at `at`, its wildcard kept.
fn resolve_type_arg_in_body_scope<'db>(
    ctx: &InferenceContext<'db>,
    arg: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
    depth: usize,
) -> TypeArg<'db> {
    use vlie_def::{TypeRef, WildcardBound};
    match arg.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve_type_ref_in_body_scope_depth(ctx, t, at, depth)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve_type_ref_in_body_scope_depth(ctx, t, at, depth)),
        other => TypeArg::Invariant(resolve_type_ref_in_body_scope_depth(ctx, other, at, depth)),
    }
}

/// Resolve a `catch` clause's declared exception type, preferring one of the
/// enclosing class's own nested types (declared directly, or *inherited*
/// from a superclass in another file — see `resolve_name_as_type_id`) before
/// falling back to ordinary import-based resolution. Without this, a bare
/// reference to an inherited nested exception type (`catch
/// (ConnectionSetupException e)`, where the exception is declared in a
/// superclass) type-checked its own diagnostic-suppression fallback
/// correctly (no false `UnresolvedTypeRef`) but never fed that same
/// resolution into the catch binding's actual type — `e` itself stayed
/// `Type::Error`, so every member access on it read as unresolved. `at` is
/// where the clause stands; see [`local_class_type_id`].
pub(super) fn resolve_catch_type_ref<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    if let vlie_def::TypeRef::Named {
        qualifier,
        name,
        nullable,
        ..
    } = type_ref.unannotated()
        && qualifier.is_empty()
        && let Some(tid) = resolve_name_as_type_id(ctx, name.as_str(), at)
    {
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            // A Kotlin `catch (e: T?)` writes its nullability.
            if *nullable == Nullability::Nullable {
                Nullability::Nullable
            } else {
                Nullability::NotNull
            },
        );
    }
    crate::context::resolve_type_ref_with_owner(
        ctx.db,
        ctx.fim(),
        type_ref,
        enclosing_owner_type_id(ctx),
    )
}

/// Return the declared superclass type for `super` expressions.
///
/// Reads `ClassItem.superclass` TypeRef from the item tree and resolves it.
/// Falls back to `Object` when the superclass is absent or cannot be resolved.
pub(super) fn enclosing_superclass_type<'db>(
    ctx: &InferenceContext<'db>,
    qualifier: Option<&str>,
) -> Type<'db> {
    // `I.super` names the direct superinterface `I` of the enclosing class,
    // and `Outer.super` the superclass of the enclosing class `Outer`
    // (JLS 15.11.2, 15.12.1).
    if let Some(name) = qualifier.map(|q| q.rsplit('.').next().unwrap_or(q)) {
        let this_ty = enclosing_class_type_with_identity_args(ctx);
        let named = |t: &Type<'db>| match t.kind(ctx.db) {
            TypeKind::Applied { base, .. } => base
                .fqn(ctx.db)
                .class_path
                .last()
                .is_some_and(|s| s.as_str() == name),
            _ => false,
        };
        if let Some(interface) =
            crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, this_ty)
                .iter()
                .find(|s| named(s))
        {
            return *interface;
        }
        let outer = lexical_enclosing_classes(ctx)
            .into_iter()
            .map(|(class, _)| identity_class_type(ctx, class))
            .find(named);
        if let Some(outer) = outer {
            return first_superclass(ctx, outer);
        }
    }
    // A method of an anonymous or local class: `super` is that class's own
    // superclass, `Object` for an anonymous class of an interface.
    if ctx.func.inner_class(ctx.db).is_some() {
        return first_superclass(ctx, enclosing_class_type(ctx));
    }
    enclosing_named_superclass_type(ctx)
}

/// J07006 for `I.super` in a named class or interface where another direct
/// supertype `J` is a subtype of the interface `I` (JLS 15.12.3): `J` may
/// override what `I.super` would reach, so javac rejects the qualifier
/// whatever member follows it. Java only; a method of an anonymous or local
/// class is skipped, because its own supertypes aren't the named class's.
pub(super) fn report_redundant_super_interface<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    super_ty: Type<'db>,
) {
    if ctx.fim().language != vlie_common::Language::Java || ctx.func.inner_class(ctx.db).is_some() {
        return;
    }
    let TypeKind::Applied { base: iface, .. } = super_ty.kind(ctx.db) else {
        return;
    };
    let iface = *iface;
    if !ctx.type_decl(iface).kind(ctx.db).is_interface_like() {
        return;
    }
    let Some(owner) = enclosing_owner_type_id(ctx) else {
        return;
    };
    let direct: Vec<TypeId<'db>> = ctx.supertypes_of(owner).iter().collect();
    if !direct.contains(&iface) {
        return;
    }
    let Some(redundant_with) = direct
        .iter()
        .copied()
        .find(|s| *s != iface && type_id_extends(ctx, *s, iface))
    else {
        return;
    };
    let simple = |t: TypeId<'db>| t.fqn(ctx.db).class_path.last().cloned().unwrap_or_default();
    let args = [simple(iface), simple(redundant_with)];
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::RedundantSuperInterfaceQualifier,
            ctx.expr_diagnostic_range(expr_id),
            args,
        ));
}

/// The first type of `start`'s supertype closure, `start` itself first, that
/// declares an instance method `name` of `arity` parameters, with that
/// method's parameter types.
fn declaring_type_of<'db>(
    ctx: &InferenceContext<'db>,
    start: TypeId<'db>,
    name: &str,
    arity: usize,
) -> Option<(TypeId<'db>, Box<[vlie_def::TypeRef]>)> {
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut queue = std::collections::VecDeque::from([start]);
    while let Some(t) = queue.pop_front() {
        if !seen.insert(t) {
            continue;
        }
        if let Some(params) = declared_instance_method(ctx, t, name, arity) {
            return Some((t, params));
        }
        queue.extend(ctx.supertypes_of(t).iter());
    }
    None
}

/// The parameter types of the instance method `name` of `arity` parameters
/// that `t` itself declares, if it declares one.
fn declared_instance_method<'db>(
    ctx: &InferenceContext<'db>,
    t: TypeId<'db>,
    name: &str,
    arity: usize,
) -> Option<Box<[vlie_def::TypeRef]>> {
    let decl = ctx.type_decl(t);
    decl.members_by_name(ctx.db, &vlie_def::Name::new(name))
        .iter()
        .find_map(|m| {
            if !matches!(m.kind, vlie_def::MemberDeclKind::Method { .. })
                || m.modifiers.contains(vlie_def::Modifiers::STATIC)
            {
                return None;
            }
            let params = decl.member_param_type_refs(ctx.db, m.member_index);
            (params.len() == arity).then_some(params)
        })
}

/// J07019 for `K.super.m()` in a class or interface where another direct
/// supertype `J` inherits the method `K.super` reaches and overrides it
/// (JLS 15.12.3): the call would skip the override `J` gives, so javac
/// rejects it. Java only, and a method of an anonymous or local class is
/// skipped, as J07006 skips it. The override is matched by name and
/// parameter types as written.
pub(super) fn report_overridden_default_super_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    super_ty: Type<'db>,
    method_name: &str,
    arity: usize,
) {
    if ctx.fim().language != vlie_common::Language::Java || ctx.func.inner_class(ctx.db).is_some() {
        return;
    }
    let TypeKind::Applied { base: iface, .. } = super_ty.kind(ctx.db) else {
        return;
    };
    let iface = *iface;
    if !ctx.type_decl(iface).kind(ctx.db).is_interface_like() {
        return;
    }
    let Some(owner) = enclosing_owner_type_id(ctx) else {
        return;
    };
    let direct: Vec<TypeId<'db>> = ctx.supertypes_of(owner).iter().collect();
    // An interface another direct supertype extends is J07006's.
    if !direct.contains(&iface)
        || direct
            .iter()
            .any(|s| *s != iface && type_id_extends(ctx, *s, iface))
    {
        return;
    }
    let Some((declaring, params)) = declaring_type_of(ctx, iface, method_name, arity) else {
        return;
    };
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut extends_cache: rustc_hash::FxHashMap<TypeId<'db>, bool> =
        rustc_hash::FxHashMap::default();
    for other in direct.iter().copied().filter(|s| *s != iface) {
        let mut queue = vec![other];
        while let Some(t) = queue.pop() {
            if !seen.insert(t) || t == declaring {
                continue;
            }
            if declared_instance_method(ctx, t, method_name, arity).is_some_and(|p| *p == *params)
                && type_id_extends_cached(ctx, t, declaring, &mut extends_cache)
            {
                let simple =
                    |t: TypeId<'db>| t.fqn(ctx.db).class_path.last().cloned().unwrap_or_default();
                let args = [
                    simple(iface),
                    smol_str::SmolStr::new(method_name),
                    simple(t),
                ];
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::OverriddenDefaultSuperCall,
                        ctx.expr_diagnostic_range(expr_id),
                        args,
                    ));
                return;
            }
            queue.extend(ctx.supertypes_of(t).iter());
        }
    }
}

/// Cached variant of [`type_id_extends`] sharing negative/positive reachability
/// to `sup` across repeated queries.
fn type_id_extends_cached<'db>(
    ctx: &InferenceContext<'db>,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
    cache: &mut rustc_hash::FxHashMap<TypeId<'db>, bool>,
) -> bool {
    if let Some(&known) = cache.get(&sub) {
        return known;
    }
    let mut visited: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut queue = vec![sub];
    while let Some(t) = queue.pop() {
        for s in ctx.supertypes_of(t).iter() {
            if s == sup || cache.get(&s) == Some(&true) {
                cache.insert(sub, true);
                return true;
            }
            if cache.get(&s) == Some(&false) {
                continue;
            }
            if visited.insert(s) {
                queue.push(s);
            }
        }
    }
    cache.insert(sub, false);
    for node in visited {
        cache.insert(node, false);
    }
    false
}

/// Whether `sub` has `sup` among its proper supertypes, walking the declared
/// superclass and interface chain.
fn type_id_extends<'db>(ctx: &InferenceContext<'db>, sub: TypeId<'db>, sup: TypeId<'db>) -> bool {
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut queue = vec![sub];
    while let Some(t) = queue.pop() {
        for s in ctx.supertypes_of(t).iter() {
            if s == sup {
                return true;
            }
            if seen.insert(s) {
                queue.push(s);
            }
        }
    }
    false
}

/// The superclass among `ty`'s supertypes, `Object` when it names none.
fn first_superclass<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    if let TypeKind::Applied { base, args, .. } = ty.kind(ctx.db)
        && let Some(superclass) = crate::supertypes::body_class_superclass(ctx.db, *base, args)
    {
        return superclass;
    }
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, ty)
        .iter()
        .find(|s| match s.kind(ctx.db) {
            TypeKind::Applied { base, .. } => matches!(
                ctx.type_decl(*base).kind(ctx.db),
                vlie_def::DeclKind::Class
                    | vlie_def::DeclKind::ValueClass
                    | vlie_def::DeclKind::Enum
                    | vlie_def::DeclKind::Record
            ),
            _ => false,
        })
        .copied()
        .unwrap_or_else(|| object_type(ctx.db, ctx.view))
}

/// The superclass a named class's own `extends` clause gives it, as the
/// class's own type sees it: `super` in `SwitchImpl<T, S> extends
/// ExprImpl<T>` is an `ExprImpl<T>` whose `T` is `SwitchImpl`'s, which the
/// clause names but the file's imports alone can't resolve. The class is
/// the one the class's declaration resolves its clause to, in the scope the
/// clause is written in, where a member type of an enclosing class shadows
/// the package's type of the name (JLS 6.4.1): `Impl extends Base<String>`
/// nested in `Defs` beside a `Base` of the package extends `Defs.Base`. A
/// clause whose class the supertypes don't reach keeps the type the clause
/// resolves to.
fn enclosing_named_superclass_type<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return object_type(ctx.db, ctx.view);
    };
    let tree = ctx.declarations(sf);
    let owner = enclosing_owner_type_id(ctx);
    let Some(written) = ctx
        .func
        .item_loc(ctx.db)
        .and_then(|loc| vlie_def::navigate_class_item(tree, loc))
        .and_then(|cls| cls.superclass.as_ref())
        .map(|tr| crate::context::resolve_type_ref_with_owner(ctx.db, ctx.fim(), tr, owner))
    else {
        // The declaration also supplies implicit superclasses, including
        // Enum<E> for an enum E without an extends clause (JLS 8.9).
        return first_superclass(ctx, enclosing_class_type_with_identity_args(ctx));
    };
    let base = owner
        .and_then(|owner| ctx.supertypes_of(owner).superclass)
        .or_else(|| match written.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        });
    let Some(base) = base else {
        return written;
    };
    crate::supertypes::parameterized_supertypes(
        ctx.db,
        ctx.view,
        enclosing_class_type_with_identity_args(ctx),
    )
    .iter()
    .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base: b, .. } if *b == base))
    // `super` is never null, as the clause's own type says.
    .map(|s| Type::new(ctx.db, s.kind(ctx.db).clone(), written.nullability(ctx.db)))
    .unwrap_or(written)
}

// ── Field access ──────────────────────────────────────────────────────────

/// Resolve a member's own declared `TypeRef` (a field/property's type, or a
/// method's return type), preferring a nested type of its declaring class
/// `owner` (JLS §6.5.5: every nested type of an enclosing class is in scope,
/// unqualified, throughout that class's whole body — a member's own declared
/// type is exactly such a use) — including one used as a *type argument*
/// (`List<Worker> field`'s `Worker`) — before falling back to ordinary
/// import-based resolution. Without this, `Delegate field;` inside the same
/// class that declares `interface Delegate { ... }` (a common
/// private-nested-interface-as-field-type pattern) resolved to nothing:
/// `Delegate` is neither same-package nor imported anywhere, since nothing
/// needs to import a type it can already see.
///
/// The type reads as this compilation reads it, with the platform classes it
/// reads in place of another compilation's workspace names.
fn resolve_member_type_ref<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    owner_fim: &vlie_resolve::FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Type<'db> {
    let declared =
        crate::context::resolve_type_ref_with_owner(ctx.db, owner_fim, type_ref, Some(owner));
    let read = consumer_visible_type(ctx, owner_fim.file, declared);
    if owner_fim.language.is_kotlin() {
        crate::platform_reading::canonicalize_identities_in_view(ctx.db, ctx.view, read)
    } else {
        crate::context::canonicalize_type_in_view(ctx.db, ctx.view, read)
    }
}

/// `ty`, a type a Java member declared in `declaring_file` names in its
/// signature, as the file under inference sees it. The declaration's imports
/// determine the binary name, but a consuming compilation can supply its own
/// definition of that class (a versioned source overlay), and reading the
/// member's descriptor there selects that definition. So when several
/// compilations define the named top-level class, the one visible to the
/// consuming file takes its place, with the same type arguments and
/// nullness, before any member is looked up on it.
pub(super) fn consumer_visible_type<'db>(
    ctx: &InferenceContext<'db>,
    declaring_file: vlie_salsa::FileId,
    ty: Type<'db>,
) -> Type<'db> {
    let db = ctx.db;
    let TypeKind::Applied {
        base,
        args,
        outer: None,
    } = ty.kind(db)
    else {
        return ty;
    };
    if !super::flow::is_java(ctx)
        || declaring_file == ctx.file
        || !matches!(base.origin(db), DeclOrigin::Source(_))
    {
        return ty;
    }
    let fqn = base.fqn(db);
    if let [name] = &fqn.class_path[..]
        && vlie_def::workspace_type_index(db)
            .lookup(&fqn.package, name)
            .len()
            > 1
        && let Some(visible) = vlie_def::resolve_type_id_from(db, ctx.file, &fqn.package, name)
        && visible != *base
    {
        return Type::new(
            db,
            TypeKind::Applied {
                base: visible,
                args: args.clone(),
                outer: None,
            },
            ty.nullability(db),
        );
    }
    ty
}

/// Look up a field/property by name directly in a `TypeId`'s class tree
/// (one level only — does not walk supertypes).
///
/// Returns the resolved field type if found among the class's direct
/// members. Kotlin extension properties require a separate extension
/// receiver and are selected through the extension-property scope tower.
pub(super) fn lookup_field_in_type<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    field_name: &str,
    scope: FieldScope,
) -> Option<(Type<'db>, u32)> {
    use vlie_def::{MemberItem, class_item_for_fqn};

    let file_id = match tid.origin(ctx.db) {
        DeclOrigin::Source(f) => f,
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            // `type_decl` has no members for a local or an anonymous class,
            // so its field is read from its declaration, at the member index
            // name resolution reports it by. Its type is resolved in the
            // class's own naming scope, not just the file's imports: it may
            // name a member type of that same class (`class Outer { Inner f;
            // class Inner {} }`) or a type variable of the method that
            // declares it.
            let members = vlie_hir::local_or_anon_members(ctx.db, tid)?;
            let (index, member) = body_value_member(&members, field_name, scope)?;
            let ty = match member {
                MemberItem::Field(f) => resolve_body_class_signature_type(ctx, tid, &f.type_ref),
                MemberItem::Property(p) => super::property::body_class_property_type(ctx, tid, p)
                    .unwrap_or_else(|| Type::new_error(ctx.db)),
                _ => return None,
            };
            return Some((ty, index));
        }
        _ => {
            // A method is no field: a Kotlin read `al.isEmpty` of a classpath
            // `isEmpty()` is a getter read, which `java_property::find`
            // decides by kotlinc's rules (REQ-9917).
            let decl = ctx.type_decl(tid);
            return declared_value_member(ctx, &decl, field_name, scope).and_then(|m| {
                // A class file's field typed by one of its class's type
                // variables (AssertJ's `protected final ACTUAL actual`)
                // names that variable, which the receiver's arguments
                // then substitute, as a source field's does.
                //
                // A Kotlin read of a property takes the type its
                // `@Metadata` declares, as `member_type_from_index`
                // does. A `@Metadata`-only property has no JVM field or
                // getter to give a type reference; its type is then
                // unknown (`Error`), not "no member". A Java read finds
                // no such property at all: javac sees only the class
                // file's own fields.
                let kotlin = ctx.view.source_view() == vlie_def::SourceView::Declared;
                let type_ref = kotlin
                    .then(|| decl.kotlin_return_type(m.member_index))
                    .flatten()
                    .or_else(|| decl.member_type_ref(ctx.db, m.member_index));
                let ty = match type_ref {
                    Some(type_ref) => {
                        let resolved = crate::context::resolve_type_ref_with_owner(
                            ctx.db,
                            ctx.fim(),
                            &type_ref,
                            Some(tid),
                        );
                        let canonical =
                            crate::context::canonicalize_type_in_view(ctx.db, ctx.view, resolved);
                        crate::java_nullability::enhance_java_field_type(
                            ctx,
                            tid,
                            m.member_index,
                            canonical,
                        )
                    }
                    None if kotlin => Type::new_error(ctx.db),
                    None => return None,
                };
                Some((ty, m.member_index))
            });
        }
    };
    let sf = ctx.db.lookup_file(file_id)?;
    let tree = ctx.declarations(sf);
    let owner_fqn = tid.fqn(ctx.db);
    // A field's own declared type must resolve against *its* file's imports,
    // not the accessing site's (see `member_type_from_index`, hit by the same
    // bug for call-target member types).
    let owner_fim = vlie_resolve::file_import_map(ctx.db, sf);
    let cls = class_item_for_fqn(tree, &owner_fqn)?;

    for (idx, member) in cls.members.iter().enumerate() {
        let (name, ty) = match member {
            MemberItem::Field(f) if scope.allows_field(f.modifiers) => (&f.name, Some(&f.type_ref)),
            MemberItem::Property(p)
                if p.receiver_type.is_none()
                    && scope.allows_property(cls.kind.into(), p.modifiers) =>
            {
                (
                    &p.name,
                    super::property::read_type_ref(ctx, Some(tid), file_id, p),
                )
            }
            MemberItem::EnumConstant(ec) if scope != FieldScope::InstanceOnly => {
                if ec.name.as_str() == field_name
                    && vlie_resolve::is_kotlin_member_available(
                        ctx.db,
                        tid,
                        idx as u32,
                        ctx.file,
                        vlie_def::KotlinApiUseSite::Read,
                    )
                {
                    let enum_ty = Type::new(
                        ctx.db,
                        TypeKind::Applied {
                            base: tid,
                            args: Box::new([]),
                            outer: None,
                        },
                        Nullability::NotNull,
                    );
                    return Some((enum_ty, idx as u32));
                }
                continue;
            }
            _ => continue,
        };
        if name.as_str() == field_name {
            let resolved_ty = match ty {
                Some(tr) => {
                    let resolved = super::property::omitted_member_type(ctx, tid, idx as u32, tr)
                        .unwrap_or_else(|| resolve_member_type_ref(ctx, tid, &owner_fim, tr));
                    if matches!(member, MemberItem::Field(_)) {
                        crate::java_nullability::enhance_java_field_type(
                            ctx, tid, idx as u32, resolved,
                        )
                    } else {
                        resolved
                    }
                }
                // A property no body gives a type is still a member, whose
                // type is a missing fact.
                None => vlie_def::locate_class_path(tree, &owner_fqn.class_path)
                    .zip(match member {
                        MemberItem::Property(p) => Some(p),
                        _ => None,
                    })
                    .and_then(|(loc, p)| {
                        super::property::inferred_property_type(ctx, sf, &loc, idx as u32, p)
                    })
                    .unwrap_or_else(|| Type::new_error(ctx.db)),
            };
            return Some((resolved_ty, idx as u32));
        }
    }
    if !super::flow::is_java(ctx)
        && field_name == "entries"
        && scope != FieldScope::InstanceOnly
        && ctx
            .type_decl(tid)
            .member(ctx.db, vlie_def::SYNTHETIC_ENUM_ENTRIES_INDEX)
            .is_some()
        && let InferTy::Resolved(ty) =
            member_type_from_index(ctx, tid, vlie_def::SYNTHETIC_ENUM_ENTRIES_INDEX)
    {
        return Some((ty, vlie_def::SYNTHETIC_ENUM_ENTRIES_INDEX));
    }
    // Found the class but not the field at this level.
    None
}

/// The field or property a member access selects.
#[derive(Copy, Clone)]
pub(super) struct SelectedField<'db> {
    /// The class that declares it.
    pub(super) owner: TypeId<'db>,
    /// Its index among the declaring class's members.
    pub(super) member_index: u32,
    /// Its type, as the receiver sees it: a field declared with the class's
    /// own type parameter (`A first;` in `Pair<A, B>`) has the receiver's
    /// type argument for it.
    pub(super) ty: Type<'db>,
    /// Whether the selected member is hidden from the Kotlin body under
    /// inference (`true` only when no accessible member existed).
    hidden: bool,
}

/// Record the selected field and apply the getter contract on a Kotlin read.
/// `receiver` is the value it is read from: where the receiver names a
/// classifier, that object or its companion object.
fn record_selected_field<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver: Type<'db>,
    field: &SelectedField<'db>,
) {
    ctx.in_progress
        .field_resolutions
        .insert(expr, Some((field.owner, field.member_index)));
    if !super::flow::is_java(ctx) {
        ctx.in_progress
            .dispatch_receiver_types
            .insert(expr, receiver);
        super::contract_returns::apply_getter_contracts(
            ctx,
            expr,
            receiver_expr,
            super::contracts::ContractSource::Getter {
                owner: field.owner,
                member_index: field.member_index,
                receiver,
                dispatch: None,
            },
        );
    }
}

/// Whether the class `tid` declares a field or property named `name` itself.
fn declares_value_named(ctx: &InferenceContext<'_>, tid: TypeId<'_>, name: &str) -> bool {
    use vlie_def::{MemberDeclKind, MemberItem};
    if vlie_hir::is_local_or_anonymous(ctx.db, tid) {
        return vlie_hir::local_or_anon_members(ctx.db, tid).is_some_and(|members| {
            members.iter().any(|member| match member {
                MemberItem::Field(f) => f.name.as_str() == name,
                MemberItem::Property(p) => p.name.as_str() == name,
                _ => false,
            })
        });
    }
    ctx.type_decl(tid)
        .members_by_name(ctx.db, &vlie_def::Name::new(name))
        .iter()
        .any(|m| {
            matches!(
                m.kind,
                MemberDeclKind::Property { .. } | MemberDeclKind::Field { .. }
            )
        })
}

/// The field or property `name` that the class of `receiver_t` or a supertype
/// declares.
///
/// In Java (JLS §8.3), a subclass field hides any supertype field of the same
/// name regardless of accessibility. In Kotlin (matching kotlinc's
/// `JavaClassUseSiteMemberScope.collectProperties`), a declared instance Java
/// field still hides inherited Java fields of the same name, while an
/// accessible inherited Kotlin property survives beside it; Kotlin falls back
/// to an inaccessible match only when no accessible match exists (preserving
/// `K04002` reporting).
pub(super) fn select_field<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> Option<SelectedField<'db>> {
    select_field_for_use(
        ctx,
        receiver_t,
        name,
        scope,
        vlie_def::KotlinApiUseSite::Read,
    )
}

/// Like [`select_field`], resolving overrides over all declared properties
/// first and then checking Kotlin API availability for `use_site` so a hidden
/// overriding property shadows the inherited declaration rather than falling
/// back to it.
fn select_field_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_def::KotlinApiUseSite,
) -> Option<SelectedField<'db>> {
    let TypeKind::Applied { base, .. } = receiver_t.kind(ctx.db) else {
        return None;
    };
    let selected = |owner, owner_ty, ty, member_index, hidden| SelectedField {
        owner,
        member_index,
        ty: field_type_through_receiver(ctx, owner, member_index, ty, receiver_t, owner_ty),
        hidden,
    };
    let is_java = super::flow::is_java(ctx);
    let mut hidden_fallback = None;
    let mut saw_field = false;
    // Java reads a field of a Kotlin multi-file facade on whichever part
    // declares it.
    for part in vlie_def::source_facade_parts(ctx.db, *base) {
        if let Some((ty, index)) = lookup_field_in_type(ctx, part, name, scope) {
            if is_java || !kotlin_member_hidden(ctx, *base, part, index) {
                if !is_java
                    && !vlie_resolve::is_kotlin_member_available(
                        ctx.db, part, index, ctx.file, use_site,
                    )
                {
                    return None;
                }
                return Some(selected(part, receiver_t, ty, index, false));
            }
            if !is_kotlin_property(ctx, part, index) {
                saw_field = true;
            }
            if vlie_resolve::is_kotlin_member_available(ctx.db, part, index, ctx.file, use_site) {
                hidden_fallback.get_or_insert_with(|| selected(part, receiver_t, ty, index, true));
            }
        }
    }
    // Not found among accessible direct members — walk the supertypes. A Java
    // access selects the field `java_inherited_field_owner` names; Kotlin
    // selects the first accessible supertype match, a property before those
    // it overrides (skipping inherited Java
    // fields once a closer Java field was seen), falling back to an
    // inaccessible match only if no accessible one exists.
    let java_owner = if is_java {
        java_inherited_field_owner(ctx, *base, name)
    } else {
        None
    };
    let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver_t);
    let ordered = if is_java {
        supers.to_vec()
    } else {
        super::call::overriders_first(ctx, &supers, &|class| {
            declares_value_named(ctx, class, name)
        })
    };
    for &super_ty in &ordered {
        let TypeKind::Applied { base: owner, .. } = super_ty.kind(ctx.db) else {
            continue;
        };
        if is_java && java_owner != Some(*owner) {
            continue;
        }
        let Some((ty, index)) = lookup_field_in_type(ctx, *owner, name, scope) else {
            continue;
        };
        if super::call::replaced_by_delegation(ctx, *base, &ordered, (*owner, index)) {
            continue;
        }
        let is_property = !is_java && is_kotlin_property(ctx, *owner, index);
        if !is_java && saw_field && !is_property {
            continue;
        }
        if is_java || !kotlin_member_hidden(ctx, *base, *owner, index) {
            if !is_java
                && !vlie_resolve::is_kotlin_member_available(
                    ctx.db, *owner, index, ctx.file, use_site,
                )
            {
                return None;
            }
            return Some(selected(*owner, super_ty, ty, index, false));
        }
        if !is_property {
            saw_field = true;
        }
        if vlie_resolve::is_kotlin_member_available(ctx.db, *owner, index, ctx.file, use_site) {
            hidden_fallback.get_or_insert_with(|| selected(*owner, super_ty, ty, index, true));
        }
    }
    hidden_fallback
}

/// Select a field or property across all member classes of `receiver_t` (a
/// single class, a multi-bound type parameter, a Kotlin intersection, or a
/// flexible Kotlin receiver's lower bound):
/// prefers accessible mutable properties, then the most specific read type
/// across the bounds, falling back to an inaccessible match when necessary.
pub(super) fn select_field_on_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> Option<SelectedField<'db>> {
    select_field_on_receiver_for_use(
        ctx,
        receiver_t,
        name,
        scope,
        vlie_def::KotlinApiUseSite::Read,
    )
}

/// Like [`select_field_on_receiver`], observing Kotlin API-version bounds for
/// `use_site`.
pub(super) fn select_field_on_receiver_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_def::KotlinApiUseSite,
) -> Option<SelectedField<'db>> {
    let mut hidden_fallback = None;
    let mut selected: Option<SelectedField<'db>> = None;
    for site in super::receivers::member_classes(ctx, receiver_t) {
        let site_scope = super::receivers::narrow_field_scope(ctx, site, scope);
        let Some(field) = select_field_for_use(ctx, site, name, site_scope, use_site) else {
            continue;
        };
        if field.hidden {
            hidden_fallback.get_or_insert(field);
            continue;
        }
        if super::flow::is_java(ctx) {
            return Some(field);
        }
        // A var supplies both accessors even when a competing val has a
        // more specific read type. Otherwise prefer the covariant read type.
        if selected.as_ref().is_none_or(|prior| {
            let mutable = |field: &SelectedField<'db>| {
                kotlin_property_mutability(ctx, field.owner, field.member_index)
            };
            if let (Some(a), Some(b)) = (mutable(&field), mutable(prior))
                && a != b
            {
                return a;
            }
            let mut checker = crate::SubtypeChecker::new(ctx.db, ctx.view);
            field.ty != prior.ty
                && checker.is_subtype(field.ty, prior.ty)
                && !checker.is_subtype(prior.ty, field.ty)
        }) {
            selected = Some(field);
        }
    }
    selected.or(hidden_fallback)
}

/// Record a selected field or property on `expr_id`, run visibility and
/// static-access checks, and apply smart-cast narrowing.
fn finish_selected_field<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    field_name: &str,
    field: SelectedField<'db>,
) -> InferTy<'db> {
    ctx.in_progress
        .field_resolutions
        .insert(expr_id, Some((field.owner, field.member_index)));
    if !super::flow::is_java(ctx)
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
    InferTy::Resolved(field_smartcast(
        ctx,
        expr_id,
        receiver_expr,
        field_name,
        field.owner,
        field.member_index,
        field.ty,
    ))
}

/// Reconstruct a dotted package/qualifier prefix (`"io.vavr.collection"`)
/// from an already-lowered receiver expression, when it is nothing but a
/// chain of bare-name segments — a `Path` (single identifier) or nested
/// `FieldAccess` nodes wrapping one, exactly the shape a source-level
/// `io.vavr.collection` qualifier (with no method calls, indexing, or any
/// other real expression in the chain) lowers to. Returns `None` the moment
/// any link isn't a bare segment (a real receiver value, e.g. `foo().bar`),
/// since that can never be a package/type qualifier.
pub(super) fn qualifier_prefix_package<'db>(
    ctx: &InferenceContext<'db>,
    mut expr: ExprId<'db>,
) -> Option<String> {
    let mut segments = Vec::new();
    loop {
        match &ctx.bwsm.body.exprs[expr] {
            Expr::Path(path) => {
                let [head] = path.segments.as_ref() else {
                    return None;
                };
                segments.push(head.as_str());
                segments.reverse();
                return Some(segments.join("."));
            }
            Expr::FieldAccess { receiver, name } => {
                segments.push(name.as_str());
                expr = *receiver;
            }
            _ => return None,
        }
    }
}

/// A top-level property a qualified name selects in a package.
struct PackageProperty<'db> {
    /// The facade class that holds the property.
    owner: TypeId<'db>,
    index: u32,
    /// The file that declares it, `None` for a library's.
    source: Option<vlie_common::FileId>,
}

/// Resolves a package-qualified Kotlin property. A local value or
/// classifier with the first segment's name hides the package, as in a call.
fn package_qualified_property<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: ExprId<'db>,
    name: &str,
    use_site: vlie_def::KotlinApiUseSite,
) -> Option<PackageProperty<'db>> {
    let package = qualifier_prefix_package(ctx, receiver)?;
    let property = package_property(ctx, &package, name, use_site)?;
    let head = package.split('.').next()?;
    (!names_a_value_or_type(ctx, expr, head)).then_some(property)
}

/// The top-level property `name` of `package`, declared in source or by a
/// library, that the file can use.
fn package_property<'db>(
    ctx: &InferenceContext<'db>,
    package: &str,
    name: &str,
    use_site: vlie_def::KotlinApiUseSite,
) -> Option<PackageProperty<'db>> {
    let from = ctx.fim().file;
    let available = |owner, index| {
        vlie_resolve::is_kotlin_member_available(ctx.db, owner, index, from, use_site)
    };
    let source = vlie_def::source_package_members(ctx.db, from, package, name)
        .into_iter()
        .find(|member| {
            !member.is_function
                && !member.is_extension
                && (member.visibility != vlie_def::Visibility::Private
                    || vlie_salsa::same_declaring_file(ctx.db, member.file, from))
                && available(member.facade, member.item_index)
        })
        .map(|member| PackageProperty {
            owner: member.facade,
            index: member.item_index,
            source: Some(member.file),
        });
    source.or_else(|| {
        vlie_def::classpath_package_members(ctx.db, ctx.view, package, name)
            .find(|&(owner, index)| {
                ctx.type_decl(owner)
                    .kotlin_member(index)
                    .and_then(|member| member.property())
                    .is_some_and(|property| property.receiver.is_none())
                    && available(owner, index)
            })
            .map(|(owner, index)| PackageProperty {
                owner,
                index,
                source: None,
            })
    })
}

/// K06004 for a Kotlin `a.b.name` read where the package `a.b` declares
/// nothing called `name`. A name another `.` segment follows is the
/// qualifier walk's to report (`kotlin_classify_qualifier`).
fn report_missing_package_member<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    name: &str,
) {
    let Some(package) = qualifier_prefix_package(ctx, receiver) else {
        return;
    };
    let from = ctx.fim().file;
    let Some(head) = package.split('.').next() else {
        return;
    };
    if qualifier_walk_reads_past(ctx, receiver, &package)
        || !vlie_def::package_exists(ctx.db, ctx.fim().language, &package)
        || vlie_def::package_type_alias(ctx.db, from, &package, name).is_some()
        || vlie_def::package_exists(ctx.db, ctx.fim().language, &format!("{package}.{name}"))
        || !vlie_def::source_package_members(ctx.db, from, &package, name).is_empty()
        || vlie_def::classpath_package_members(ctx.db, ctx.view, &package, name)
            .next()
            .is_some()
        || names_a_value_or_type(ctx, expr_id, head)
    {
        return;
    }
    let range = ctx.selected_name_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KUnresolvedReference,
            range,
            [SmolStr::new(name)],
        ));
}

/// Whether the dotted chain that `receiver`, spelling `package`, starts has a
/// segment after the one selected from it, which makes the qualifier walk
/// resolve that selection.
fn qualifier_walk_reads_past<'db>(
    ctx: &InferenceContext<'db>,
    mut receiver: ExprId<'db>,
    package: &str,
) -> bool {
    while let Expr::FieldAccess {
        receiver: inner, ..
    } = &ctx.bwsm.body.exprs[receiver]
    {
        receiver = *inner;
    }
    let selected = package.split('.').count() + 1;
    ctx.kotlin_sites()
        .dotted_names_in_body(&receiver)
        .is_some_and(|names| names.len() > selected)
}

/// A field a Java lookup met in a supertype, and whether the access may use
/// it.
#[derive(Clone, Copy)]
struct InheritedField<'db> {
    owner: TypeId<'db>,
    accessible: bool,
}

/// The supertype of `class` whose field `field_name` a Java access through a
/// `class` receiver selects, when `class` declares none itself.
///
/// The lookup follows JLS 8.3 as javac reads it: each direct supertype,
/// superclass first, is searched for the name, and a search stops at the
/// first supertype that declares it, so a field hidden by a nearer one is
/// never reached, even when the nearer one is inaccessible. An inaccessible
/// hit, a `private` field or a package-private one of another package
/// (JLS 8.2) or one access control denies, yields only to an accessible hit
/// found through another direct supertype, such as an interface constant.
/// It is still the selection when nothing beats it, so the access reports
/// J04001 rather than an unresolved name.
fn java_inherited_field_owner<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    field_name: &str,
) -> Option<TypeId<'db>> {
    let access_pkg = class.fqn(ctx.db).package;
    let mut visited = rustc_hash::FxHashSet::default();
    visited.insert(class);
    java_field_in_supertypes(ctx, class, field_name, &access_pkg, &mut visited).map(|hit| hit.owner)
}

/// The best field named `field_name` over `class`'s direct supertypes: the
/// first accessible hit, else the first inaccessible one.
fn java_field_in_supertypes<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    field_name: &str,
    access_pkg: &SmolStr,
    visited: &mut rustc_hash::FxHashSet<TypeId<'db>>,
) -> Option<InheritedField<'db>> {
    let mut best: Option<InheritedField<'db>> = None;
    let mut stack = crate::supertypes::direct_supertypes(ctx.db, ctx.view, class);
    stack.reverse();
    while let Some(super_tid) = stack.pop() {
        if !visited.insert(super_tid) {
            continue;
        }
        if let Some((_, member_idx)) =
            lookup_field_in_type(ctx, super_tid, field_name, FieldScope::Any)
        {
            let hit = InheritedField {
                owner: super_tid,
                accessible: inherited_field_accessible(ctx, super_tid, member_idx, access_pkg),
            };
            if hit.accessible {
                return Some(hit);
            }
            if best.is_none() {
                best = Some(hit);
            }
        } else {
            let direct = crate::supertypes::direct_supertypes(ctx.db, ctx.view, super_tid);
            stack.extend(direct.into_iter().rev());
        }
    }
    best
}

/// Whether a subtype in `access_pkg` inherits field `member_idx` of `owner`
/// (JLS 8.2) and the function under inference may access it.
fn inherited_field_accessible<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_idx: u32,
    access_pkg: &SmolStr,
) -> bool {
    let Some((vis, _)) = member_visibility_and_name(ctx, owner, member_idx) else {
        return true;
    };
    let not_inherited = vis == vlie_def::Visibility::Private
        || (vis == vlie_def::Visibility::PackagePrivate
            && owner.fqn(ctx.db).package != *access_pkg);
    !not_inherited && !member_access_denied(ctx, owner, vis)
}

/// The type of `receiver.field_name` where the name is a type nested in
/// `owner`: a static type reference (`Outer.Inner`), not a field. Its own
/// accessibility is checked (J04004).
fn nested_type_access<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver_t: Type<'db>,
    owner: TypeId<'db>,
    field_name: &str,
) -> Option<InferTy<'db>> {
    if let Some(nested_tid) =
        vlie_resolve::resolve_nested_type_in(ctx.db, ctx.view, owner, field_name)
            .type_id()
            .or_else(|| {
                ctx.in_progress
                    .is_type_name(receiver_expr)
                    .then(|| qualified_nested_class(ctx, owner, field_name))
                    .flatten()
            })
    {
        report_inaccessible_enclosing_type(ctx, nested_tid, expr_id);
        // K06006: a nested class reached through an *instance* receiver
        // (`o.Nested`) rather than the enclosing class name (`Outer.Nested`). The
        // receiver is a static qualifier exactly when it is itself a type
        // reference (a bare classifier name, or a nested-type access such as the
        // inner `Outer.Inner` in `Outer.Inner.Nested`); every other receiver — a
        // local, parameter, `this`, property, or call result — is an instance
        // value. So the access is instance-based iff the receiver is not a
        // recorded static type reference.
        if matches!(
            ctx.fim().language,
            vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
        ) && !ctx.in_progress.is_type_name(receiver_expr)
        {
            let owner_ty = if super::entry::has_unprintable_type(ctx.db, receiver_t) {
                crate::supertypes::erased_class_type(ctx.db, ctx.view, owner, Nullability::NotNull)
            } else {
                receiver_t
            };
            if !super::entry::has_unprintable_type(ctx.db, owner_ty) {
                let owner_label = ctx.type_printer().display_type(owner_ty);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KNestedClassViaInstance,
                        ctx.expr_diagnostic_range(expr_id),
                        [
                            SmolStr::new(field_name),
                            smol_str::format_smolstr!("{owner_label}.{field_name}"),
                        ],
                    ));
            }
        }
        // K04004: a Java access through an inaccessible nested type is J04004,
        // which the member it selects reports.
        if !super::flow::is_java(ctx) && ctx.in_progress.is_type_name(receiver_expr) {
            let range = ctx.selected_name_range(expr_id);
            report_inaccessible_type(ctx, nested_tid, range);
            if kotlin_classifier_in_value_position(ctx, expr_id)
                && let Some(value) =
                    kotlin_classifier_value(ctx, expr_id, nested_tid, &SmolStr::new(field_name))
            {
                return Some(value);
            }
        }
        // This access is itself a static type reference (`Outer.Inner`), so record
        // it for an outer `.Nested` in a longer chain.
        return Some(class_name_type(ctx, expr_id, nested_tid));
    }
    None
}

/// The type of `A.field_name` where `A` is a class's name, which reads no
/// instance member: a static field or property of the class, a type nested in
/// it, one of its enum entries, or else what its companion object gives as a
/// receiver (REQ-9948).
fn infer_class_name_access<'db>(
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
        vlie_def::KotlinApiUseSite::Write
    } else {
        vlie_def::KotlinApiUseSite::Read
    };
    if let Some(field) = select_field_for_use(
        ctx,
        receiver_t,
        field_name,
        FieldScope::StaticOnly,
        use_site,
    ) {
        if field.member_index == vlie_def::SYNTHETIC_ENUM_ENTRIES_INDEX
            && let Some(ty) =
                nested_type_access(ctx, expr_id, receiver_expr, receiver_t, class, field_name)
        {
            return ty;
        }
        ctx.in_progress
            .field_resolutions
            .insert(expr_id, Some((field.owner, field.member_index)));
        check_member_visible(ctx, field.owner, field.member_index, expr_id);
        return InferTy::Resolved(field_smartcast(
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
    if let Some(value) = super::receivers::companion_value(ctx, class) {
        // K04004: the class's name stands for a companion that is hidden.
        if let TypeKind::Applied {
            base: companion, ..
        } = *value.kind(ctx.db)
            && inaccessible_type_visibility(ctx, companion).is_some()
        {
            let range = ctx.selected_name_range(receiver_expr);
            report_inaccessible_type(ctx, companion, range);
        }
        return infer_field_access(
            ctx,
            expr_id,
            receiver_expr,
            &InferTy::Resolved(value),
            field_name,
        );
    }
    // No value stands behind the name, so no extension takes it. A companion
    // the declaration can't rule out could hold the member.
    if ctx.type_decl(class).companion_fact(ctx.db) != vlie_def::CompanionFact::Unknown
        && super::call::members_are_known(ctx, receiver_t)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KUnresolvedReference,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(field_name)],
            ));
    }
    ctx.error_ty()
}

pub(super) fn infer_field_access<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver_ty: &InferTy<'db>,
    field_name: &str,
) -> InferTy<'db> {
    // A selection with no name, which the parser reported, names no member,
    // and its failed lookup reports nothing more.
    if field_name == vlie_hir::MISSING_NAME {
        return ctx.error_ty();
    }
    let receiver_t = match receiver_ty {
        InferTy::Resolved(t) => *t,
        InferTy::Var(_) => return ctx.error_ty(),
        // A literal in receiver position has no expected type to follow.
        literal => super::overload::arg_type(ctx, literal),
    };
    // A capture's fields are its upper bound's, read through that bound's own
    // capture (`Attr.visitSelect` selects in `capture(site.getUpperBound())`).
    let receiver_t = match receiver_t.kind(ctx.db) {
        TypeKind::Captured { .. } if super::flow::is_java(ctx) => {
            super::capture_at_expression(ctx, receiver_expr, receiver_t.capture_upper_bound(ctx.db))
        }
        _ => receiver_t,
    };
    let use_site = if ctx.is_assignment_target(expr_id) {
        vlie_def::KotlinApiUseSite::Write
    } else {
        vlie_def::KotlinApiUseSite::Read
    };
    // A type variable's fields are its bounds' (JLS 4.4, 4.9), so spring's
    // `entity.createdDate` with `entity` an `E extends Entity` is `Entity`'s
    // `Instant` field, as a method call on it is `Entity`'s method.
    // Kotlin reads the members of an intersection or a flexible receiver's
    // lower bound through the same receiver class projection as method calls.
    if matches!(receiver_t.kind(ctx.db), TypeKind::TypeParam { .. })
        || (!super::flow::is_java(ctx)
            && matches!(
                receiver_t.kind(ctx.db),
                TypeKind::Intersection(_) | TypeKind::Flexible { .. }
            ))
    {
        if !super::flow::is_java(ctx) {
            let base_scope = if ctx.in_progress.is_type_name(receiver_expr) {
                FieldScope::Any
            } else {
                FieldScope::InstanceOnly
            };
            if let Some(field) =
                select_field_on_receiver_for_use(ctx, receiver_t, field_name, base_scope, use_site)
                && !field.hidden
            {
                return finish_selected_field(ctx, expr_id, receiver_expr, field_name, field);
            }
            if !ctx.in_progress.is_type_name(receiver_expr)
                && let Some(property) = super::java_property::find(
                    ctx,
                    expr_id,
                    receiver_t,
                    field_name,
                    Getters::Accessible,
                )
            {
                return super::java_property::read(ctx, expr_id, property);
            }
            if let Some(ty) = super::extension_property::infer_access(
                ctx,
                expr_id,
                receiver_expr,
                receiver_t,
                field_name,
            ) {
                return ty;
            }
        }
        for bound in super::receivers::member_classes(ctx, receiver_t) {
            let before = ctx.in_progress.diagnostics.len();
            let ty = infer_field_access(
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
        if super::flow::is_java(ctx)
            && matches!(receiver_t.kind(ctx.db), TypeKind::TypeParam { .. })
        {
            if bounds_fully_resolved(ctx, receiver_t)
                && !receiver_t.has_error(ctx.db)
                && !receiver_t.has_infer_var(ctx.db)
            {
                let recv_label = ctx.type_printer().display_type(receiver_t);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::UnresolvedField,
                        ctx.expr_diagnostic_range(expr_id),
                        [SmolStr::new(field_name), SmolStr::new(&recv_label)],
                    ));
            }
            return ctx.error_ty();
        }
    }
    // J08003: a `.member` selection on a primitive value has no member table to
    // consult. Flag it and poison the access so sibling typing continues.
    if super::flow::is_java(ctx)
        && let TypeKind::Primitive(_) = receiver_t.kind(ctx.db)
    {
        let label = ctx.type_printer().display_type(receiver_t);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::CannotDereference,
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
        return InferTy::Resolved(ctx.value_type(vlie_types::PrimitiveType::Int));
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
        if let Some(pkg) = qualifier_prefix_package(ctx, receiver_expr)
            && let Some(tid) = vlie_resolve::package_class(ctx.db, ctx.fim().file, &pkg, field_name)
        {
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
                    package_qualified_property(ctx, expr_id, receiver_expr, field_name, use_site)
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
                report_missing_package_member(ctx, expr_id, receiver_expr, field_name);
            }
            return ctx.error_ty();
        }
        if let Some(ty) = super::extension_property::infer_access(
            ctx,
            expr_id,
            receiver_expr,
            receiver_t,
            field_name,
        ) {
            return ty;
        }
        if ctx.fim().language.is_kotlin()
            && matches!(receiver_t.kind(ctx.db), TypeKind::Intersection(_))
            && super::call::members_are_known(ctx, receiver_t)
            && report_missing_kotlin_field(ctx, expr_id, field_name, receiver_t, use_site)
        {
            return ctx.error_ty();
        }
        return ctx.error_ty();
    };

    if super::receivers::class_qualifier(ctx, receiver_expr) == Some(*owner_tid) {
        return infer_class_name_access(ctx, expr_id, receiver_expr, receiver_t, field_name);
    }

    let field_scope = if !super::flow::is_java(ctx) && !ctx.in_progress.is_type_name(receiver_expr)
    {
        FieldScope::InstanceOnly
    } else {
        FieldScope::Any
    };
    let field_scope = super::receivers::narrow_field_scope(ctx, receiver_t, field_scope);

    // A field or property the code can't access yields to the property of a
    // Java getter it can, and then to an extension (REQ-9917).
    if !super::flow::is_java(ctx)
        && kotlin_property_hidden_for_use(ctx, receiver_t, field_name, field_scope, use_site)
    {
        if let Some(property) =
            super::java_property::find(ctx, expr_id, receiver_t, field_name, Getters::Accessible)
        {
            return super::java_property::read(ctx, expr_id, property);
        }
        if let Some(ty) = super::extension_property::infer_access(
            ctx,
            expr_id,
            receiver_expr,
            receiver_t,
            field_name,
        ) {
            return ty;
        }
    }

    if let Some(field) = select_field_for_use(ctx, receiver_t, field_name, field_scope, use_site) {
        record_selected_field(ctx, expr_id, receiver_expr, receiver_t, &field);
        check_member_visible(ctx, field.owner, field.member_index, expr_id);
        report_instance_field_through_type(
            ctx,
            expr_id,
            receiver_expr,
            field.owner,
            field.member_index,
            field_name,
        );
        return InferTy::Resolved(field_smartcast(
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
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) && let Some(property) =
        super::java_property::find(ctx, expr_id, receiver_t, field_name, Getters::Any)
    {
        return super::java_property::read(ctx, expr_id, property);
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
    let qualified = if super::flow::is_java(ctx) {
        qualified_package_type_id(ctx, expr_id)
    } else {
        // A value or a type named like the first segment hides the package.
        qualifier_prefix_package(ctx, receiver_expr).and_then(|pkg| {
            let tid = vlie_def::resolve_type_id_from(ctx.db, ctx.fim().file, &pkg, field_name)?;
            let head = pkg.split('.').next()?;
            (!names_a_value_or_type(ctx, expr_id, head)).then_some(tid)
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
    if matches!(ctx.fim().language, vlie_common::Language::Java)
        && matches!(
            owner_tid.origin(ctx.db),
            DeclOrigin::Source(_) | DeclOrigin::Bytecode
        )
        && supertypes_fully_resolved(ctx, receiver_t)
    {
        if !super::entry::has_unprintable_type(ctx.db, receiver_t) {
            let recv_label = ctx.type_printer().display_type(receiver_t);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::UnresolvedField,
                    ctx.expr_diagnostic_range(expr_id),
                    [SmolStr::new(field_name), SmolStr::new(&recv_label)],
                ));
        }
        return ctx.error_ty();
    }

    if let Some(ty) =
        super::extension_property::infer_access(ctx, expr_id, receiver_expr, receiver_t, field_name)
    {
        return ty;
    }

    // Demand-driven smart-cast failure for an unstable non-null property:
    // `field_name` is absent on the declared receiver type, so if the narrowed
    // type from a type test provides it, report the stability diagnostic on
    // the receiver and type the access against the narrowed type.
    if !super::flow::is_java(ctx)
        && let Some(test) =
            super::unstable_smartcast::take_receiver_test(ctx, receiver_expr, receiver_t)
    {
        if let Some(ty) =
            resolve_field_on_narrowed(ctx, expr_id, receiver_expr, test.narrowed, field_name)
        {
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
    let flow_refuses_member = receiver_is_any
        && super::resolve_narrow_target(ctx, receiver_expr).is_some_and(|target| {
            !ctx.refinements.exclusions(&target).is_empty()
                || super::narrow_places::unstable_alias(ctx, receiver_expr, &target)
                || (ctx.safe_call_inner.contains_key(&expr_id)
                    && ctx.refinements.has_type_narrowing(&target))
        });
    if matches!(
        ctx.fim().language,
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) && (known_top
        || ((flow_refuses_member
            || (!receiver_is_any && every_class_is_declared(ctx, receiver_t)))
            && supertypes_fully_resolved(ctx, receiver_t)))
        && report_missing_kotlin_field(ctx, expr_id, field_name, receiver_t, use_site)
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

/// Whether the simple name `head`, read at `expr_id`, means a value or a
/// type, which hides a package of that name. Kotlin properties can also be
/// supplied by the implicit receiver tower.
pub(super) fn names_a_value_or_type<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    head: &str,
) -> bool {
    let candidates = path_candidates(ctx, path_scope(ctx, expr_id), head);
    if candidates
        .iter()
        .any(|name| !super::callable_ref::is_extension(ctx, name))
        || resolve_read_name_as_type_id(ctx, head, ctx.expr_position(expr_id)).is_some()
    {
        return true;
    }
    !super::flow::is_java(ctx)
        && ctx.reads_if(|| {
            super::extension_property::before(ctx, expr_id, head, &candidates).is_some()
                || super::receivers::implicit_receivers(ctx, expr_id)
                    .into_iter()
                    .any(|receiver| {
                        !kotlin_property_hidden(ctx, receiver, head, FieldScope::InstanceOnly)
                            && super::receivers::member_property(
                                ctx,
                                receiver,
                                head,
                                FieldScope::InstanceOnly,
                            )
                            .is_some()
                    })
                || super::extension_property::on_implicit_receiver(ctx, expr_id, head).is_some()
        })
}

/// Whether javac can't complete the class `tid` from its class file, one it
/// rejects (J06009) or, for a Java reader, can't load (J04005). It completes
/// as an erroneous symbol, so nothing selected from it reports again; its use
/// is reported where its name is written (`report_unreadable`,
/// `report_unloadable`).
fn erroneous_class<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> bool {
    let from = ctx.func.file(ctx.db);
    vlie_def::class_file_unreadable(ctx.db, tid, from).is_some()
        || (super::flow::is_java(ctx)
            && matches!(tid.origin(ctx.db), DeclOrigin::Bytecode)
            && vlie_def::classpath_class_unloadable(ctx.db, from, tid))
}

/// Records that the expression names the class `tid`, and types it.
fn class_name_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
) -> InferTy<'db> {
    ctx.in_progress.record_type_name(expr_id, tid);
    if erroneous_class(ctx, tid) {
        return ctx.error_ty();
    }
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// The `TypeId` of the fully-qualified `package.Name` a `FIELD_ACCESS_EXPR`
/// chain (or a bare `NAME_EXPR`) spells out, if every segment's `IDENT`
/// token collected in document order forms a real package followed by a
/// real type declared in it. `None` for anything else — including a chain
/// that is a genuine field access, since a real field/package/class name
/// collision is vanishingly rare and this must never misfire on one.
fn qualified_package_type_id<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<TypeId<'db>> {
    let idents = ctx.java_sites().qualified_name(&ctx.bwsm.body, expr_id)?;
    let (name, pkg_segs) = idents.split_last()?;
    if pkg_segs.is_empty() {
        return None;
    }
    let pkg = pkg_segs
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".");
    if !vlie_def::package_exists(ctx.db, ctx.fim().language, &pkg) {
        return None;
    }
    vlie_resolve::package_class(ctx.db, ctx.fim().file, &pkg, name.as_str())
}

/// J06007: report a `Named` type reference (in a cast, `new`, or `instanceof`
/// position) that resolves to no source **or classpath** type and is not an
/// in-scope type parameter. Sound now that the JDK is on the classpath — stdlib
/// types resolve, so a name that still resolves nowhere is genuinely unknown
/// rather than an unloaded standard-library type. Java-only. Emitted at a
/// creation's class type, where javac reports it, and at the enclosing
/// expression of any other type, whose HIR reference carries no finer span.
pub(super) fn report_unresolved_type_ref<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &vlie_def::TypeRef,
) {
    if !matches!(ctx.fim().language, vlie_common::Language::Java) {
        return;
    }
    // Each component of a cast's intersection is a type of its own.
    if let vlie_def::TypeRef::Intersection(parts) = type_ref.unannotated() {
        let sites = ctx
            .java_sites()
            .intersection_cast(&expr_id)
            .map(|site| site.components().to_vec());
        for (part, site) in parts.iter().zip(sites.iter().flatten()) {
            report_unresolved_type_name(ctx, expr_id, part, Some(*site));
        }
        return;
    }
    // A creation's class type is where javac reports the type it names; a
    // cast's or a pattern's type has no site of its own, so it is reported
    // at its expression.
    let site = ctx
        .java_sites()
        .creation(&expr_id)
        .and_then(|creation| creation.class_type);
    report_unresolved_type_name(ctx, expr_id, type_ref, site);
}

/// Reports the type `type_ref` names, written at `site` in the expression
/// `expr_id`, when nothing declares it.
fn report_unresolved_type_name<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &vlie_def::TypeRef,
    site: Option<vlie_hir::JavacSite>,
) {
    use vlie_def::TypeRef;
    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref.unannotated()
    else {
        return;
    };
    let name_str = name.as_str();
    if name_str.is_empty() {
        return;
    }
    // A bare in-scope type parameter (`new T[]`, `(T) x`) is not an unknown type.
    if qualifier.is_empty() && super::entry::in_scope_type_param_names(ctx).contains(name_str) {
        return;
    }
    // Resolves in workspace source or on the classpath → not unresolved.
    if vlie_resolve::resolve_type_ref_to_id(ctx.db, ctx.fim(), type_ref).is_some() {
        return;
    }
    // A simple name that matches a type declared **anywhere in this file**
    // (including a nested type) is not unknown — it is merely not resolvable by
    // the current resolver, which does not yet bind nested-type segments. Firing
    // there (`new Inner()`, `this.new S()`) would be a false positive.
    if qualifier.is_empty() && file_declares_type_named(ctx, name_str) {
        return;
    }
    // A bare reference to one of the enclosing class's own nested types —
    // declared directly, or *inherited* from a superclass in another file
    // entirely (`new ConnectionSetupException(...)` inside `HikariPool`,
    // where that nested class is declared in `PoolBase`) — is likewise not
    // unknown; `resolve_type_ref_to_id` carries no enclosing-class context
    // to find it (see `resolve_name_as_type_id`'s matching fallback, this
    // check's counterpart for a bare name in *value* position).
    let at = ctx.expr_position(expr_id);
    if qualifier.is_empty() && resolve_name_as_type_id(ctx, name_str, at).is_some() {
        return;
    }
    // A named local class declared earlier in this same method (`class Foo
    // { ... } new Foo();`) — see `local_class_type_id`.
    if qualifier.is_empty() && local_class_type_id(ctx, name_str, at).is_some() {
        return;
    }
    // A *qualified* name whose qualifier is itself only reachable through the
    // enclosing-class chain (`(Builder.StateImpl) x` inside `JsonMapper`,
    // where `Builder` is a member type of the enclosing class) or through a
    // local class (`Outer.Sub.class`, `Outer` declared in the method). The
    // body scope inference types the expression in resolves both; asking the
    // same question here keeps the diagnostic from contradicting the type the
    // expression was actually given.
    // A simple name the body scope resolves, a type variable of a local or
    // anonymous class around the body or of a generic method one of them
    // declares among them (`(This) this` in a field of a local `class
    // B<This extends B<This>>`), is no unknown type either.
    if !matches!(
        resolve_type_ref_in_body_scope(ctx, type_ref, at).kind(ctx.db),
        TypeKind::Error
    ) {
        return;
    }
    let range = site.map_or_else(|| ctx.expr_diagnostic_range(expr_id), |s| s.range_in_body());
    // A simple name nothing in the body's scope names gets the code a
    // signature's would (JLS 7.5.2, ADR-0570).
    if qualifier.is_empty() {
        let names = [name_str];
        let segments = [range];
        let written = vlie_resolve::WrittenTypeName {
            names: &names,
            segments: &segments,
            dots: &[],
        };
        let diagnostic = vlie_resolve::unresolved_type_name(ctx.db, ctx.fim(), written, false);
        ctx.in_progress.diagnostics.extend(diagnostic);
        return;
    }
    let full_name = qualifier
        .iter()
        .map(|n| n.as_str())
        .chain(std::iter::once(name_str))
        .collect::<Vec<_>>()
        .join(".");
    // ADR-0570: javac reads the name's class from a source path file that
    // doesn't declare it.
    let diagnostic =
        match vlie_resolve::source_path::file_without_class(ctx.db, ctx.fim().file, &full_name) {
            Some(source) => vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::SourceFileWithoutClass,
                range,
                [SmolStr::new(&full_name), source],
            ),
            None => vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::UnresolvedTypeRef,
                range,
                [SmolStr::new(full_name)],
            ),
        };
    // javac's tree for a qualified name stands at the `.` before its last
    // name.
    ctx.in_progress.diagnostics.push(match site {
        Some(site) if site.offset_in_body() != range.start() => {
            diagnostic.with_reported_at(site.offset_in_body())
        }
        _ => diagnostic,
    });
}

/// Resolve-then-flag bridge for [`infer_path`]'s bare-name fallback, for the
/// `Namespace::Value` case — a bare name resolving to a *type* is handled
/// separately at the `resolve_name_as_type_id` call site above, since that
/// path does not go through `resolve_name_in_body`/`Namespace::Value` at all.
///
/// `resolve_name_in_body` already returned no `Namespace::Value` candidate for
/// `name` at `scope` (the caller's precondition) — but that also happens when a
/// declaration exists and was filtered out for visibility, which
/// `resolve_name_in_body` cannot distinguish from a true miss (an invisible
/// candidate at one step falls through to later steps exactly like nothing was
/// found there). [`resolve_name_in_body_any`] runs the same tower without the
/// visibility filter: a hit there over an empty filtered result means "found,
/// but access is denied", not "does not exist" — flag the specific access
/// violation and tell the caller to skip its own "unresolved" diagnostic, so
/// each condition produces exactly one diagnostic, never both.
fn report_bare_name_inaccessible<'db>(
    ctx: &mut InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    expr_id: ExprId<'db>,
) -> bool {
    let unfiltered = if super::flow::is_java(ctx) {
        crate::resolve_name_in_body_any(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            Namespace::Value,
            &ctx.resolution_facts(),
        )
    } else {
        vlie_resolve::resolve_kotlin_variable_in_body_any(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            &ctx.resolution_facts(),
        )
    };
    let Some(candidate) = unfiltered.first() else {
        return false;
    };
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => check_member_visible(ctx, owner, member_index, expr_id),
        ResolvedName::TopLevelFn { file, item_index } => {
            check_top_level_visible(ctx, file, item_index, expr_id);
        }
        // `Namespace::Value` never yields `Type`/`Package` — see the doc comment.
        _ => {}
    }
    true
}

/// Outcome of classifying an unresolved base name that heads a `field-access`
/// chain (a possible qualified reference like `com.nosuch.Pkg.field`).
enum QualifierOutcome {
    /// The base is not the receiver of a field-access chain — an ordinary value
    /// name; the caller should apply the [`UnresolvedName`] (J06004) path.
    NotQualifier,
    /// The qualifier resolves (a prefix names a type, or every qualifier segment
    /// is a real package): not an error here — suppress J06004/J06001.
    Resolved,
    /// A qualifier segment resolves to neither a type nor a package. Its name and
    /// source range are carried for [`UnresolvedQualifierSegment`] (J06001).
    UnresolvedSegment(SmolStr, rowan::TextRange),
    /// The base is the whole qualifier of a value or method selection
    /// (`LOG.debug()`), and names neither a type nor a package. javac's
    /// `Attr.visitSelect` reads such a qualifier as a variable or a type,
    /// never a package, so `Resolve.findIdentInternal` keeps the access
    /// error a field of the name the code can't access yields: the caller
    /// reports that field as inaccessible (J04001), and J06001 with the
    /// carried name and range only when no field of the name exists.
    UnresolvedValueQualifier(SmolStr, rowan::TextRange),
    /// The leading segment names two types that on-demand imports make
    /// visible: [`AmbiguousReference`] (J06003) at its range.
    Ambiguous(rowan::TextRange),
}

/// J10001: a diamond `<>` used on a **non-generic** type — `new Foo<>()` where
/// `Foo` declares no type parameters, so there is nothing for the diamond to
/// infer. `ty` is the creation's type and `diamond` the creation's own flag;
/// non-genericity is read from the resolved type's declared type parameters.
/// A diamond on a *generic* type is the ordinary, valid case and is never
/// flagged. Java-only.
pub(super) fn report_diamond_on_non_generic<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    ty: Type<'db>,
    diamond: bool,
) {
    if !diamond || !matches!(ctx.fim().language, vlie_common::Language::Java) {
        return;
    }
    // The type must resolve to a real (non-error) class that declares no type
    // parameters. A generic type's diamond is valid; an unresolved type is a
    // different diagnostic.
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return;
    };
    if matches!(base.origin(ctx.db), vlie_salsa::DeclOrigin::Error) {
        return;
    }
    if !vlie_hir::class_type_params(ctx.db, ctx.view, *base).is_empty() {
        return; // generic type — diamond is valid
    }
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::new(
            vlie_common::DiagnosticKind::DiamondInferenceFailure,
            ctx.expr_diagnostic_range(expr_id),
        ));
}

/// What a Kotlin classifier `tid` is when it stands in value position.
enum ClassifierValue<'db> {
    /// An `object`, `companion object`, or `kotlin.Unit`: the name is itself a
    /// value.
    Object,
    /// A class, interface, or enum class whose companion object is the value;
    /// carries the companion's type, or the classifier itself when the
    /// companion's own type cannot be named (a builtin's).
    Companion(TypeId<'db>),
    /// A class, interface, or enum class proven to declare no companion object.
    NoCompanion,
    /// The declaration cannot show the absence of a companion (no Kotlin
    /// metadata, an unresolved or synthetic type), so nothing is reported.
    Unknown,
}

/// Classify the classifier `tid` used as a value, read through the
/// compilation view `ctx.view`.
///
/// - `kotlin.Unit` is the one builtin declared `object`; the builtin table
///   models it as a `Class`, so it is identified by name.
/// - An object or companion object is a value by itself.
/// - A class, interface, enum class, or annotation class is a value only through
///   its companion object, which the declaration reports uniformly for source
///   (item tree), bytecode (Kotlin metadata), and builtin types. Absence is
///   concluded only when the declaration is fully known.
fn classify_classifier_value<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
) -> ClassifierValue<'db> {
    use vlie_def::{CompanionFact, DeclKind};
    if tid.is(ctx.db, vlie_salsa::WellKnownType::KotlinUnit) {
        return ClassifierValue::Object;
    }
    let decl = ctx.type_decl(tid);
    match decl.kind(ctx.db) {
        DeclKind::Object | DeclKind::CompanionObject => ClassifierValue::Object,
        DeclKind::Class
        | DeclKind::Interface
        | DeclKind::FunInterface
        | DeclKind::Enum
        | DeclKind::AnnotationDecl
        | DeclKind::ValueClass
        | DeclKind::Record => match decl.companion_fact(ctx.db) {
            CompanionFact::Declared(name) => ClassifierValue::Companion(
                vlie_def::declared_nested_type_id_in(ctx.db, ctx.view, tid, name.as_str())
                    .unwrap_or(tid),
            ),
            CompanionFact::Absent => ClassifierValue::NoCompanion,
            CompanionFact::Unknown => ClassifierValue::Unknown,
        },
        DeclKind::Error => ClassifierValue::Unknown,
    }
}

/// A classifier used as a value has the same companion semantics whether it
/// was named directly or selected from an enclosing classifier.
fn kotlin_classifier_value<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    tid: TypeId<'db>,
    name: &SmolStr,
) -> Option<InferTy<'db>> {
    match classify_classifier_value(ctx, tid) {
        ClassifierValue::Object | ClassifierValue::Unknown => None,
        ClassifierValue::Companion(companion) => {
            if vlie_def::class_file_unreadable(ctx.db, tid, ctx.func.file(ctx.db)).is_some() {
                return Some(ctx.error_ty());
            }
            ctx.in_progress
                .path_resolutions
                .insert(expr, ResolvedName::Type(tid));
            Some(InferTy::Resolved(Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: companion,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )))
        }
        ClassifierValue::NoCompanion => {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KNoCompanionObject,
                    ctx.selected_name_range(expr),
                    [name.clone()],
                ));
            ctx.in_progress.record_type_name(expr, tid);
            Some(ctx.error_ty())
        }
    }
}

/// Whether a Kotlin classifier itself denotes a singleton value.
pub(super) fn is_singleton_classifier<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            matches!(
                classify_classifier_value(ctx, *base),
                ClassifierValue::Object
            )
        }
        _ => false,
    }
}

/// True when the Kotlin classifier path `expr` stands in **bare value
/// position** — not the receiver of a dot access, the callee of a call, or the
/// left side of a callable reference. Those three are the only qualifier uses
/// of a classifier name (`Foo.bar`, `Foo()`, `Foo::bar`); anywhere else a
/// classifier name is a value use, which for a plain class is illegal. A path
/// with no syntax of its own stands nowhere.
fn kotlin_classifier_in_value_position<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    let written = ctx
        .bwsm
        .source_map
        .expr_source(expr)
        .is_some_and(Option::is_some);
    written && !ctx.kotlin_sites().is_qualifier_name(&expr)
}

/// Classify an unresolved base name that may head a dotted qualifier
/// (`com.nosuch.Pkg.field`). Walks the enclosing `FIELD_ACCESS_EXPR` chain from
/// the base's CST node, reconstructing the qualifier segments, then resolves them
/// left-to-right: a prefix that names a **type** ends the qualifier (the rest are
/// members); a segment that names a real **package** (`vlie_def::package_exists`)
/// extends the prefix; the first segment that is neither is the unresolved
/// qualifier segment (J06001). Sound against valid fully-qualified references
/// (`com.sun.Foo.bar`) — those find a type before any segment fails.
fn classify_qualifier<'db>(
    ctx: &mut InferenceContext<'db>,
    base_expr: ExprId<'db>,
) -> QualifierOutcome {
    // The base must be the receiver of a field access to be a qualifier.
    // Segment 0 is the base name; each enclosing field access adds its
    // member name. The outermost member is the accessed value, not a qualifier.
    let sites = std::sync::Arc::clone(ctx.sites());
    let Some(segments) = sites.java().dotted_names_in_body(&base_expr) else {
        return QualifierOutcome::NotQualifier;
    };
    // Walk the qualifier (all but the final member segment).
    if segments.len() < 2 {
        return QualifierOutcome::NotQualifier;
    }
    let type_params = super::entry::in_scope_type_param_names(ctx);
    let mut pkg = String::new();
    let mut previous_end = None;
    for (seg, range) in &segments[..segments.len() - 1] {
        // The selection of `seg`, from the `.` after the previous segment
        // through `seg`; the diagnostic layer trims the trivia before the `.`.
        let selection = previous_end
            .filter(|&end| end <= range.end())
            .map_or(*range, |end| rowan::TextRange::new(end, range.end()));
        previous_end = Some(range.end());
        if pkg.is_empty() {
            // The leading segment is resolved through the file's imports (so a
            // `java.lang` type like `System`/`Math` used as a static receiver, or
            // an imported/same-package type, counts), and an in-scope type
            // parameter used as a receiver (`T.value`) is likewise not an unknown
            // qualifier. It is exactly the single-segment name `infer_path` is
            // classifying, so visibility is left to that caller's own
            // `resolve_name_as_type_id`/`report_inaccessible_type` fallback rather
            // than reported here too — reporting it here as well would double the
            // diagnostic for the same root cause.
            if type_params.contains(seg.as_str())
                || name_resolves_as_type(ctx, seg, Some(range.start()))
            {
                return QualifierOutcome::Resolved;
            }
            // Two on-demand imports making two types visible under the name
            // leave it ambiguous, not missing (JLS 7.5.2): `List.of()` with
            // `java.util.*` and `java.awt.*`.
            if vlie_resolve::on_demand_types(ctx.db, ctx.fim(), seg.as_str()).len() > 1 {
                return QualifierOutcome::Ambiguous(*range);
            }
        } else if let Some(tid) =
            vlie_def::resolve_type_id_from(ctx.db, ctx.fim().file, &pkg, seg.as_str())
        {
            // J04006: unlike the leading segment above, a *non-leading* qualifier
            // segment is never independently classified by `infer_path` — this is
            // the only place it is ever resolved, so an inaccessible type here
            // needs its own resolve-then-flag check or it resolves silently with
            // no diagnostic at all. javac reports it at the selecting `.`.
            report_inaccessible_type(ctx, tid, selection);
            return QualifierOutcome::Resolved; // a type — the rest are members
        }
        let joined = if pkg.is_empty() {
            seg.to_string()
        } else {
            format!("{pkg}.{seg}")
        };
        if vlie_def::package_exists(ctx.db, ctx.fim().language, &joined) {
            pkg = joined;
            continue;
        }
        // javac reads every qualifier segment but the last as a package and
        // reports at the `.` selecting the last, so the range runs from the
        // unresolved segment through it (ADR-0531).
        let last = segments[segments.len() - 2].1;
        let range = range.cover(last);
        if segments.len() == 2 {
            // In `x.m()`, javac looks for a variable once `x` fails type
            // lookup (JLS 15.12.1). Reuse the simple-name checks, including
            // visibility and the enclosing hierarchy's completeness.
            if ctx.call_receivers.contains(&base_expr) {
                return QualifierOutcome::NotQualifier;
            }
            return QualifierOutcome::UnresolvedValueQualifier(seg.clone(), range);
        }
        return QualifierOutcome::UnresolvedSegment(seg.clone(), range);
    }
    QualifierOutcome::Resolved
}

/// Whether any type — top-level or nested at any depth — declared in the file
/// under inference has the simple name `name`. Used to keep
/// [`report_unresolved_type_ref`] sound against the not-yet-implemented
/// nested-type resolver: a name that names a real (if unresolvable) nested type
/// must not be reported unknown.
fn file_declares_type_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> bool {
    use vlie_def::{ClassItem, Item, MemberItem};

    fn class_matches(cls: &ClassItem, name: &str) -> bool {
        let mut stack = vec![cls];
        while let Some(current) = stack.pop() {
            if current.name.as_ref().is_some_and(|n| n.as_str() == name) {
                return true;
            }
            for m in &current.members {
                if let MemberItem::Nested(nested) = m {
                    stack.push(nested);
                }
            }
        }
        false
    }

    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return false;
    };
    ctx.declarations(sf).items.iter().any(|it| match it {
        Item::Class(cls) => class_matches(cls, name),
        _ => false,
    })
}

/// Whether the type `tid` declares an enum constant named `name` (so `Type.name`
/// is a valid enum-entry access, not an unresolved member).
pub(super) fn type_declares_enum_constant<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    name: &str,
) -> bool {
    enum_constant_member(ctx, tid, name).is_some()
}

/// The member index of the enum constant `name` that the type `tid`
/// declares, if it declares one.
fn enum_constant_member<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    name: &str,
) -> Option<u32> {
    // A local enum has no entry in the declaration index; its constants are
    // in its own item.
    if matches!(tid.origin(ctx.db), DeclOrigin::Local { .. }) {
        return vlie_hir::local_class_item(ctx.db, tid).and_then(|item| {
            item.members
                .iter()
                .enumerate()
                .find(|(index, m)| {
                    matches!(m, vlie_def::MemberItem::EnumConstant(c) if c.name.as_str() == name)
                        && vlie_resolve::is_kotlin_member_available(
                            ctx.db,
                            tid,
                            *index as u32,
                            ctx.file,
                            vlie_def::KotlinApiUseSite::Read,
                        )
                })
                .map(|(i, _)| i as u32)
        });
    }
    ctx.type_decl(tid)
        .members_by_name(ctx.db, &vlie_def::Name::new(name))
        .iter()
        .find(|m| {
            matches!(m.kind, vlie_def::MemberDeclKind::EnumConstant)
                && vlie_resolve::is_kotlin_member_available(
                    ctx.db,
                    tid,
                    m.member_index,
                    ctx.file,
                    vlie_def::KotlinApiUseSite::Read,
                )
        })
        .map(|m| m.member_index)
}

/// The classifier whose static scope Kotlin context-sensitive resolution
/// searches for a bare name expected to be `ty`: the class behind aliases, a
/// type parameter's bound and a smart cast's intersection. None without the
/// language feature, which leaves such a name to ordinary resolution.
fn context_classifier<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> Option<TypeId<'db>> {
    if !vlie_salsa::resolve_target_versions(ctx.db, ctx.file)
        .kotlin_feature_enabled("ContextSensitiveResolutionUsingExpectedType")
    {
        return None;
    }
    let InferTy::Resolved(ty) = ty else {
        return None;
    };
    let mut pending = vec![*ty];
    let mut seen = rustc_hash::FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. }
                if !base.fqn(ctx.db).is(vlie_salsa::WellKnownType::KotlinAny) =>
            {
                return Some(*base);
            }
            TypeKind::Alias { expansion, .. } => pending.push(*expansion),
            TypeKind::Flexible { lower, .. } => pending.push(*lower),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::TypeParam { owner, index } => pending.extend(
                crate::type_parameter_upper_bounds(ctx.db, ctx.view, *owner, *index),
            ),
            _ => {}
        }
    }
    None
}

/// The type an `is` check or `is` condition names. A bare name that ordinary
/// resolution doesn't find is a classifier nested in the expected type
/// (context-sensitive resolution). Reports a name that neither finds when
/// `report` names the expression to report it at.
pub(super) fn resolve_tested_type<'db>(
    ctx: &mut InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    at: Option<rowan::TextSize>,
    expected: &InferTy<'db>,
    report: Option<ExprId<'db>>,
) -> Type<'db> {
    let written = resolve_type_ref_in_body_scope(ctx, type_ref, at);
    if written.has_error(ctx.db)
        && !super::flow::is_java(ctx)
        && let vlie_def::TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = type_ref.unannotated()
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(base) = context_classifier(ctx, expected)
        && let Some(nested) =
            crate::supertypes::nested_type_in(ctx.db, ctx.view, base, name.as_str())
    {
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: nested,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
    }
    if let Some(expr) = report {
        report_unresolved_type_ref(ctx, expr, type_ref);
    }
    written
}

/// The right operand of a Kotlin equality that context-sensitive resolution
/// takes from the left operand's type: a bare name of an enum entry or
/// singleton there that ordinary resolution doesn't find. Records the
/// resolution and returns its type.
pub(super) fn resolve_context_operand<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    expected: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    let vlie_hir::Expr::Path(path) = &ctx.bwsm.body.exprs[expr_id] else {
        return None;
    };
    let [name] = path.segments.as_ref() else {
        return None;
    };
    let base = context_classifier(ctx, expected)?;
    let entry = enum_constant_member(ctx, base, name.as_str());
    let leaves = sealed_object_leaves(ctx, base, name.as_str());
    if entry.is_none() && leaves.len() != 1 {
        return None;
    }
    let site = UseSite {
        imports: ctx.fim(),
        func: ctx.func,
        body: &ctx.bwsm,
        scope: path_scope(ctx, expr_id),
    };
    let ordinary = resolve_matching_value_in_body(
        ctx.db,
        &site,
        name.as_str(),
        &ctx.resolution_facts(),
        &|candidate| is_read_candidate(ctx, candidate),
    );
    if !ordinary.is_empty()
        || resolve_read_name_as_type_id(ctx, name, ctx.expr_position(expr_id)).is_some()
    {
        return None;
    }
    Some(record_context_name(ctx, expr_id, base, entry, &leaves))
}

/// Records `expr_id` as the enum entry `entry` of `base`, or as the one
/// object of `leaves`, and returns its type.
fn record_context_name<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    base: TypeId<'db>,
    entry: Option<u32>,
    leaves: &[TypeId<'db>],
) -> InferTy<'db> {
    let (class, resolved) = match (entry, leaves) {
        (Some(member_index), _) => (
            base,
            ResolvedName::Member {
                owner: base,
                member_index,
            },
        ),
        (None, [leaf, ..]) => {
            let range = ctx.expr_diagnostic_range(expr_id);
            report_inaccessible_type(ctx, *leaf, range);
            (*leaf, ResolvedName::Type(*leaf))
        }
        (None, []) => return ctx.error_ty(),
    };
    ctx.in_progress.path_resolutions.insert(expr_id, resolved);
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: class,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// The singleton objects of a sealed hierarchy whose simple name matches the
/// arm's bare name. Kotlin context-sensitive resolution uses the expected type
/// (KEEP-379); only sealed intermediates expose their own subtypes this way.
fn sealed_object_leaves<'db>(
    ctx: &InferenceContext<'db>,
    root: TypeId<'db>,
    name: &str,
) -> Vec<TypeId<'db>> {
    let root = vlie_def::canonical_in_view(ctx.db, ctx.view, root);
    let mut pending = vec![root];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut leaves = Vec::new();
    while let Some(tid) = pending.pop() {
        let tid = vlie_def::canonical_in_view(ctx.db, ctx.view, tid);
        if !seen.insert(tid) {
            continue;
        }
        let decl = ctx.type_decl(tid);
        if tid != root && decl.kind(ctx.db) == vlie_def::DeclKind::Object {
            if tid
                .fqn(ctx.db)
                .class_path
                .last()
                .is_some_and(|leaf| leaf == name)
            {
                leaves.push(tid);
            }
        } else if let Some(permitted) =
            crate::kotlin_sealed_subtypes(ctx.db, ctx.func.file(ctx.db), tid)
        {
            pending.extend(permitted.types);
        }
    }
    leaves
}

/// Whether a Kotlin local or captured binding supplies a value read.
pub(super) fn is_local_read<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    matches!(
        candidate,
        ResolvedName::Local(_) | ResolvedName::Captured { .. }
    ) && !super::call::is_local_function_declaration(ctx, candidate)
}

/// Whether a declaration can supply a Kotlin value read, including Java
/// methods that Kotlin exposes as properties.
pub(super) fn is_read_candidate<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    use vlie_def::{MemberDeclKind, MemberItem};
    match candidate {
        ResolvedName::Local(_) | ResolvedName::Captured { .. } => is_local_read(ctx, candidate),
        ResolvedName::ScriptProperty { .. } | ResolvedName::Type(_) => true,
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, *owner) {
                return matches!(
                    members.get(*member_index as usize),
                    Some(
                        MemberItem::Property(_)
                            | MemberItem::Field(_)
                            | MemberItem::EnumConstant(_)
                    )
                );
            }
            ctx.type_decl(*owner)
                .member(ctx.db, *member_index)
                .is_some_and(|member| {
                    matches!(
                        member.kind,
                        MemberDeclKind::Field { .. }
                            | MemberDeclKind::Property { .. }
                            | MemberDeclKind::EnumConstant
                    ) || super::java_property::is_direct_read_accessor(ctx, *owner, &member)
                })
        }
        ResolvedName::TopLevelFn { .. } | ResolvedName::Package(_) | ResolvedName::Error => false,
    }
}

/// Resolve a bare Kotlin `when` arm against its subject's sealed hierarchy,
/// checking K06016 when an ordinary value competes with the shorthand.
/// Enum constants use the same ambiguity check.
pub(super) fn resolve_when_shorthand<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    scrutinee_ty: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    if !matches!(
        ctx.fim().language,
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) {
        return None;
    }
    let vlie_hir::Expr::Path(path) = &ctx.bwsm.body.exprs[expr_id] else {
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
            .map(|tid| vlie_def::canonical_in_view(ctx.db, ctx.view, tid))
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
                && vlie_def::canonical_in_view(ctx.db, ctx.view, *owner)
                    == vlie_def::canonical_in_view(ctx.db, ctx.view, scrutinee_tid)
                && ctx
                    .type_decl(*owner)
                    .member(ctx.db, *member_index)
                    .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::EnumConstant))
        }
        ResolvedName::Type(tid) => {
            leaves.contains(&vlie_def::canonical_in_view(ctx.db, ctx.view, *tid))
        }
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
        let inferred = infer_path(ctx, expr_id, std::slice::from_ref(&name));
        match &inferred {
            InferTy::Resolved(value)
                if !value.has_error(ctx.db)
                    && !crate::SubtypeChecker::new(ctx.db, ctx.view)
                        .is_subtype(*value, *expected) => {}
            _ => return Some(inferred),
        }
        Some(inferred)
    };

    if ctx.kotlinc_has(vlie_common::KotlincChange::ContextSensitiveAmbiguity) {
        let scrutinee_name = scrutinee_tid
            .fqn(ctx.db)
            .class_path
            .last()
            .map(|s| SmolStr::new(s.as_str()))
            .unwrap_or_else(|| SmolStr::new("?"));
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KContextSensitiveResolutionAmbiguity,
                ctx.expr_diagnostic_range(expr_id),
                [scrutinee_name, name],
            ));
    }
    Some(ordinary.unwrap_or_else(|| ctx.error_ty()))
}

/// Whether the top receiver type comes from an attributed callback input.
/// Unlike a recovery expression typed as the top class, these three lexical
/// receiver forms retain the parameter or receiver type given to the body.
fn known_callback_top<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let top = |ty: Type<'db>| {
        ctx.pcla
            .receiver_lookup_type(ctx.db, ty)
            .is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
    };
    // A read of a local initialized from the callback input retains the
    // same open variable and its attributed lookup view.
    if let InferTy::Resolved(raw) = ctx.expr_ty(expr)
        && ctx.pcla.receiver_lookup_type(ctx.db, raw) != raw
        && top(raw)
    {
        return true;
    }
    if let Some(it) = super::implicit_it::implicit_it(ctx, expr) {
        return it.ty.is_some_and(top);
    }
    if let Expr::This { qualifier } = &ctx.bwsm.body.exprs[expr] {
        return super::receivers::kotlin_this(ctx, expr, qualifier.as_deref()).is_some_and(
            |(receiver, ty)| {
                matches!(receiver, vlie_hir::PropertyReceiver::Lambda { .. }) && top(ty)
            },
        );
    }
    let binding = match &ctx.bwsm.body.exprs[expr] {
        Expr::LocalRef(binding) => *binding,
        _ => match ctx.in_progress.path_resolutions.get(expr) {
            Some(ResolvedName::Local(binding)) => *binding,
            _ => return false,
        },
    };
    if !matches!(ctx.binding_types.get(&binding), Some(InferTy::Resolved(ty)) if top(*ty)) {
        return false;
    }
    let supplies = |lambda| {
        matches!(&ctx.bwsm.body.exprs[lambda], Expr::Lambda { params, .. }
            if params.iter().any(|&pat| matches!(ctx.bwsm.body.pats[pat],
                vlie_hir::Pat::Bind { binding: parameter, .. } if parameter == binding)))
    };
    ctx.lambda_frames
        .iter()
        .any(|(lambda, _)| supplies(*lambda))
        || ctx.lambda_targets.keys().copied().any(supplies)
}

/// Report an absent Kotlin member once lookup has exhausted the known receiver,
/// unless an extension of the name in scope takes it.
fn report_missing_kotlin_field<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    field_name: &str,
    receiver: Type<'db>,
    use_site: vlie_def::KotlinApiUseSite,
) -> bool {
    let taken = !super::call::extensions_in_scope_matching(
        ctx,
        expr_id,
        field_name,
        receiver,
        &|candidate| super::call::is_extension_function(ctx, candidate),
    )
    .is_empty();
    if taken {
        return false;
    }
    let kind = super::call::receiver_miss(
        ctx,
        expr_id,
        field_name,
        receiver,
        super::call::ReceiverAccess::Property(use_site),
    )
    .diagnostic();
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            ctx.expr_diagnostic_range(expr_id),
            [SmolStr::new(field_name)],
        ));
    true
}

/// Whether the file under inference declares a top-level **value** — a `val`/`var`
/// property or a `fun` — named `name`. The body resolver surfaces a Kotlin
/// file's own top-level functions and properties, but not a top-level
/// extension property, which a bare name reaches through an implicit
/// receiver, nor a script's declarations, so the unresolved-reference report
/// treats those as resolved bindings and leaves them alone. An extension
/// function supplies no value, so [`unresolved_read`] decides it.
fn file_declares_top_level_value_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> bool {
    use vlie_def::Item;
    let file = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let kotlin_api = ctx
        .fim()
        .language
        .is_kotlin()
        .then(|| vlie_salsa::kotlin_api_version(ctx.db, file));
    ctx.declarations(sf).items.iter().any(|it| match it {
        Item::Property(p) => {
            p.name.as_str() == name
                && kotlin_api.is_none_or(|api| {
                    vlie_def::source_property_api_availability(
                        ctx.db,
                        file,
                        &p.annotations,
                        &p.accessors,
                    )
                    .available_at(api, vlie_def::KotlinApiUseSite::Read)
                })
        }
        Item::Function(f) => {
            f.receiver_type.is_none()
                && f.name.as_str() == name
                && kotlin_api.is_none_or(|api| {
                    vlie_def::source_api_availability(ctx.db, file, &f.annotations)
                        .available_at(api, vlie_def::KotlinApiUseSite::Read)
                })
        }
        _ => false,
    })
}

/// The outcome of classifying a bare Kotlin name that heads a dotted access.
enum KtQualifier {
    /// The name (or a longer prefix) is a valid package/type qualifier — not an
    /// unresolved reference.
    Resolved,
    /// The name stands alone (not a dotted-access receiver) or denotes several
    /// classifiers — apply the bare-name guards to decide what to report.
    NotQualifier,
    /// A leading qualifier segment resolves to neither a package nor a type — a
    /// genuinely unresolved reference at that segment.
    UnresolvedSegment(SmolStr, rowan::TextRange),
}

/// Classify a bare Kotlin name that resolved to nothing and heads a dotted access
/// (`com.example.Foo`, `nonexistent.member`). Reconstructs the dotted-qualifier
/// segments from the CST and resolves the prefix left-to-right: a leading segment
/// that names an in-scope type, or a prefix that names a real package or type,
/// makes the whole qualifier resolved; the first segment that is neither a package
/// nor a type is a genuinely unresolved reference. A leading type parameter is no
/// qualifier and is reported as one (K09016), so it leaves nothing to report here.
/// A name that is not a dotted-access receiver is `NotQualifier`.
fn kotlin_classify_qualifier<'db>(
    ctx: &mut InferenceContext<'db>,
    base_expr: ExprId<'db>,
) -> KtQualifier {
    // The base must be the receiver of a dot access to be a qualifier.
    let Some(segments) = ctx
        .kotlin_sites()
        .dotted_names_in_body(&base_expr)
        .map(<[_]>::to_vec)
    else {
        return KtQualifier::NotQualifier;
    };
    if segments.len() < 2 {
        return KtQualifier::NotQualifier;
    }
    let type_params = super::entry::in_scope_type_param_names(ctx);
    let mut pkg = String::new();
    for (seg, range) in &segments[..segments.len() - 1] {
        if pkg.is_empty() {
            // The leading segment is exactly the single-segment name `infer_path`
            // is classifying, so visibility is left to that caller's own
            // `resolve_name_as_type_id`/`report_inaccessible_type` fallback rather
            // than reported here too — reporting it here as well would double the
            // diagnostic for the same root cause.
            if name_resolves_as_type(ctx, seg, Some(range.start())) {
                return KtQualifier::Resolved;
            }
            if denotes_several_classifiers(ctx, seg, Some(range.start())) {
                return KtQualifier::NotQualifier;
            }
        } else if let Some(tid) =
            vlie_resolve::package_class(ctx.db, ctx.fim().file, &pkg, seg.as_str())
        {
            // K04004: unlike the leading segment above, a *non-leading* qualifier
            // segment is never independently classified by `infer_path` — this is
            // the only place it is ever resolved, so an inaccessible type here
            // needs its own resolve-then-flag check or it resolves silently with
            // no diagnostic at all.
            report_inaccessible_type(ctx, tid, *range);
            return KtQualifier::Resolved;
        } else if package_property(ctx, &pkg, seg, vlie_def::KotlinApiUseSite::Read).is_some() {
            // The rest of the chain selects members of its value.
            return KtQualifier::Resolved;
        }
        let joined = if pkg.is_empty() {
            seg.to_string()
        } else {
            format!("{pkg}.{seg}")
        };
        if vlie_def::package_exists(ctx.db, ctx.fim().language, &joined) {
            pkg = joined;
            continue;
        }
        if pkg.is_empty() && type_params.contains(seg.as_str()) {
            return KtQualifier::Resolved;
        }
        return KtQualifier::UnresolvedSegment(seg.clone(), *range);
    }
    KtQualifier::Resolved
}

/// Like [`supertypes_fully_resolved`], but a **Kotlin builtin** ancestor (`Int`,
/// `String`, `Any`, …) counts as fully known rather than an opaque gap — its stub
/// metadata is loaded from `.kotlin_builtins`, so its member table (and hence any
/// `invoke` operator) is completely readable. Used by callability analysis, where
/// the builtin value types are exactly the common non-source callees. Any other
/// classpath (bytecode) ancestor remains an unknown gap.
pub(super) fn member_closure_complete<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
) -> bool {
    // The class of a function type declares `invoke` alone, and its
    // supertypes nothing beyond `Any`.
    if let TypeKind::Applied { base, .. } = receiver_t.kind(ctx.db)
        && crate::subtype_checker::is_kotlin_function_class(ctx.db, *base)
    {
        return true;
    }
    let mut chain = vec![receiver_t];
    chain.extend(
        crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver_t)
            .iter()
            .copied(),
    );

    for ty in chain {
        match ty.kind(ctx.db) {
            TypeKind::Function { .. } if !super::flow::is_java(ctx) => continue,
            TypeKind::Applied { base, .. } => match base.origin(ctx.db) {
                DeclOrigin::Source(_) | DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
                    if !vlie_resolve::resolved_supertypes_complete(ctx.db, *base) {
                        return false;
                    }
                }
                _ => {
                    // A builtin's member table is complete; any other bytecode ancestor
                    // is an unknown gap.
                    if vlie_def::is_kotlin_builtin(&base.fqn(ctx.db)) {
                        continue;
                    }
                    return false;
                }
            },
            // A non-nominal ancestor (type parameter, intersection, …) cannot be
            // inspected for members here — treat as an unknown gap.
            _ => return false,
        }
    }
    true
}

/// Whether a source or a class file declares `receiver`'s class and each of
/// its supertypes, so that its members are all there to read: a Kotlin
/// builtin no library declares has a model without members. Every Kotlin class
/// implicitly extends `kotlin.Any`, whose language-defined root does not make
/// a declared class's own hierarchy unknown when the compilation has no
/// standard library.
pub(super) fn every_class_is_declared<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
) -> bool {
    let declared = |ty: Type<'db>, allow_root: bool| match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            !matches!(base.origin_ref(ctx.db), DeclOrigin::Error)
                || (allow_root && base.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny))
        }
        _ => false,
    };
    if !declared(receiver, false) {
        return false;
    }
    crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
        .iter()
        .copied()
        .all(|ty| declared(ty, true))
}

/// Whether everything a value of type `ty` may be is known: a primitive type,
/// a class whose supertypes resolve, or a type variable or an intersection
/// all of whose bounds are such.
pub(super) fn bounds_fully_resolved<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let mut pending = vec![ty];
    let mut seen: rustc_hash::FxHashSet<Type<'db>> = rustc_hash::FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Primitive(_) => {}
            TypeKind::Applied { .. } if supertypes_fully_resolved(ctx, ty) => {}
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::TypeParam { owner, index } => {
                let bounds = crate::declared_bounds::declared_bounds_as_written(
                    ctx.db, ctx.view, *owner, *index,
                );
                match bounds {
                    Some(bounds) => pending.extend(bounds),
                    None => return false,
                }
            }
            _ => return false,
        }
    }
    true
}

/// Whether every written supertype edge resolves throughout the class's
/// hierarchy, including bytecode declarations and modeled Kotlin builtins.
pub(super) fn supertypes_fully_resolved<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
) -> bool {
    let resolved = |ty: Type<'db>| match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            crate::supertypes::supertypes_resolved(ctx.db, ctx.view, *base)
        }
        _ => true,
    };
    if matches!(receiver_t.kind(ctx.db), TypeKind::Applied { .. }) {
        return resolved(receiver_t);
    }
    crate::declared_bounds::applied_bound_parts_in_view(ctx.db, ctx.view, receiver_t)
        .into_iter()
        .all(resolved)
}

// ── Index expression ──────────────────────────────────────────────────────

/// The type of `base[index]`: an array's element, or in Kotlin the result of
/// the `get` operator the base's type or an extension declares, which the
/// expression calls.
pub(super) fn infer_index<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    base: ExprId<'db>,
    index: ExprId<'db>,
) -> InferTy<'db> {
    let base_ty = ctx.expr_ty(base);
    let get = |ctx: &mut InferenceContext<'db>| {
        super::operator_call::infer_operator_call(
            ctx,
            expr_id,
            base,
            vlie_resolve::ConventionName::Get,
            &[index],
        )
        .unwrap_or_else(|| ctx.error_ty())
    };
    let t = match base_ty {
        InferTy::Resolved(t) => t,
        InferTy::Var(_) => return ctx.error_ty(),
        literal if super::flow::is_java(ctx) => super::overload::arg_type(ctx, &literal),
        // A number has only the `get` of an extension.
        _ => return get(ctx),
    };
    if let Some(element) = crate::kotlin_view::array_element(ctx.db, ctx.view, t) {
        if !super::flow::is_java(ctx) {
            let int_ty = ctx.value_type(vlie_types::PrimitiveType::Int);
            super::call::finalize_nested_kotlin_args_against_params(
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
    if super::flow::is_java(ctx) {
        if !super::entry::has_unprintable_type(ctx.db, t) {
            let label = ctx.type_printer().display_type(t);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::ArrayRequired,
                    ctx.expr_diagnostic_range(expr_id),
                    [SmolStr::new(&label)],
                ));
        }
        return ctx.error_ty();
    }
    get(ctx)
}

/// The owners of the type variables rigid inside the function under
/// inference, which no call or method reference in it can instantiate
/// (JLS 4.10.2, 15.12.2.1): its own method or constructor's type
/// parameters' owner, the owner of the method that declares its local or
/// anonymous class when it is a member of one, each local class it sits in,
/// and every named enclosing class, a class owning its own type parameters.
/// Computed once per context.
pub(super) fn rigid_type_param_owners<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
) -> &'a std::sync::Arc<rustc_hash::FxHashSet<TypeId<'db>>> {
    ctx.rigid_owners
        .get_or_init(|| std::sync::Arc::new(collect_rigid_type_param_owners(ctx)))
}

fn collect_rigid_type_param_owners<'db>(
    ctx: &InferenceContext<'db>,
) -> rustc_hash::FxHashSet<TypeId<'db>> {
    let mut out: rustc_hash::FxHashSet<TypeId<'db>> =
        vlie_resolve::enclosing_type_ids(ctx.db, ctx.func)
            .into_iter()
            .collect();
    // Walk the full chain from `ctx.func` out through every enclosing inner
    // body to the outermost item-tree declaration, registering each generic
    // method, constructor, or property owner and each enclosing local class.
    for body_func in std::iter::successors(Some(ctx.func), |f| {
        f.inner_step(ctx.db).map(|_| f.parent(ctx.db))
    }) {
        if let Some((_, owner)) = crate::declared_bounds::function_type_params(ctx.db, body_func) {
            out.insert(owner);
        }
        if let Some(vlie_hir::InnerClass::Local(idx)) = body_func.inner_class(ctx.db) {
            let decl = vlie_hir::declaring_function(ctx.db, body_func);
            let body = &vlie_hir::function_body(ctx.db, decl).body;
            out.extend(vlie_hir::local_class_type_id(ctx.db, body, decl, idx));
        }
    }
    out
}

/// The owner of the type parameters of the function, constructor, or property
/// `ctx.func` is: for a member of a local or anonymous class (including
/// Kotlin object expressions), the validated `InnerMethodTypeParams` owner
/// every caller of the member names too (`vlie_hir::method_type_param_owner`).
/// Returns `None` when the declaration or member cannot be located so callers
/// stay on unresolved recovery rather than minting a `DeclOrigin::Error`
/// owner.
pub(super) fn own_type_param_owner<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    if ctx.func.inner_class(ctx.db).is_none() {
        return declaring_method_type_param_owner(ctx);
    }
    let (class, member_index) = vlie_hir::inner_method_member(ctx.db, ctx.func)?;
    vlie_hir::method_type_param_owner(ctx.db, ctx.file, class, member_index)
}

/// The owner of the type parameters of the method, constructor, or property
/// `ctx.func`'s body sits in — the declaration that owns an inner class when
/// `ctx.func` is a member of one — validated against the file's item tree and
/// using the canonical declaration name. Returns `None` for a body with no
/// valid method, constructor, or property declaration instead of minting a
/// `DeclOrigin::Error` owner.
pub(super) fn declaring_method_type_param_owner<'db>(
    ctx: &InferenceContext<'db>,
) -> Option<TypeId<'db>> {
    let file = ctx.func.file(ctx.db);
    let sf = ctx.db.lookup_file(file)?;
    let tree = ctx.declarations(sf);
    let item_loc = ctx.func.item_loc(ctx.db)?;
    let member_index = ctx.func.member(ctx.db)?;
    let canonical_name = if item_loc.nesting.is_empty()
        && member_index == 0
        && let Some(item) = tree.items.get(item_loc.top_level as usize)
        && matches!(
            item,
            vlie_def::Item::Function(_) | vlie_def::Item::Property(_)
        ) {
        match item {
            vlie_def::Item::Function(f) => f.name.as_str(),
            vlie_def::Item::Property(p) => p.name.as_str(),
            _ => return None,
        }
    } else {
        match vlie_def::class_member(tree, item_loc, member_index)? {
            vlie_def::MemberItem::Method(m) => m.name.as_str(),
            vlie_def::MemberItem::Constructor(_) => vlie_def::CONSTRUCTOR_NAME,
            vlie_def::MemberItem::Property(p) => p.name.as_str(),
            _ => return None,
        }
    };
    Some(vlie_def::source_method_type_param_owner(
        ctx.db,
        file,
        item_loc,
        member_index,
        canonical_name,
    ))
}

/// Convert a class's actual type arguments (`Applied { args, .. }`) into the
/// `solved` slice `substitute_class_type_params` expects, capture-converting a
/// wildcard (`Star`) argument to the corresponding type parameter's own
/// declared bound (JLS §5.1.10).
///
/// A `?` used to become plain `Object`, which erases the one thing a bounded
/// parameter guarantees. Self-typed builders are where that hurts:
/// `MapperBuilder<M extends ObjectMapper, B extends MapperBuilder<M, B>>`
/// reached through a `MapperBuilder<?, ?>` returned `Object` from every
/// `B`-returning step, so the whole chain
/// (`newMapperBuilder().disable(f).build()`) lost its receiver type and each
/// following call reported J06005.
pub(super) fn type_args_as_solved<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Vec<Type<'db>> {
    let mut solved: Vec<Type<'db>> = args
        .iter()
        .enumerate()
        .map(|(i, a)| match a {
            TypeArg::Invariant(t) | TypeArg::Contravariant(t) => *t,
            // `? extends B` captures to a variable bounded by B met with the
            // parameter's declared bound (JLS 5.1.10): `G<? extends Runnable>`
            // of `G<T extends Number>` reaches `Number & Runnable`.
            TypeArg::Covariant(t) => match u16::try_from(i) {
                Ok(idx) => meet_with_declared_bound(
                    ctx,
                    owner,
                    *t,
                    star_capture_bound(ctx, owner, idx, args),
                    CaptureMode::Java,
                ),
                Err(_) => *t,
            },
            TypeArg::Star => u16::try_from(i)
                .map(|idx| star_capture_bound(ctx, owner, idx, args))
                .unwrap_or_else(|_| object_type(ctx.db, ctx.view)),
        })
        .collect();
    // Second pass for mutually dependent star-projected parameters
    // (`class Impl<S extends Base<P>, P extends Props>` on `Impl<*, *>`):
    // substitute sibling captured bounds while keeping slot `i` itself as `*`
    // so self-referential bounds stay finite (`Self<*>`).
    if args.iter().filter(|a| matches!(a, TypeArg::Star)).count() > 1 {
        let mut sibling_args: Vec<TypeArg<'db>> = args
            .iter()
            .zip(&solved)
            .map(|(a, &ty)| match a {
                TypeArg::Star => TypeArg::Invariant(ty),
                other => other.clone(),
            })
            .collect();
        for (i, a) in args.iter().enumerate() {
            if matches!(a, TypeArg::Star)
                && let Ok(idx) = u16::try_from(i)
            {
                let saved = std::mem::replace(&mut sibling_args[i], TypeArg::Star);
                solved[i] = star_capture_bound(ctx, owner, idx, &sibling_args);
                sibling_args[i] = saved;
            }
        }
    }
    solved
}

/// JLS §4.10.2 capture conversion at the receiver of a member access, followed
/// immediately by upward projection (`SPC-0580`, "Capture conversion").
///
/// Each top-level `?` argument of `receiver` becomes the corresponding type
/// parameter's declared bound. This has to happen *before* the supertype walk:
/// the wildcard belongs to the receiver's own class, so the bound that applies
/// is the receiver's (`EnumSet<E extends Enum<E>>`), not that of whichever
/// ancestor declares the member (`AbstractCollection<E>`, unbounded). Capturing
/// after the walk made `EnumSet<?>.iterator()` an `Iterator<Object>`.
///
/// An unbounded parameter captures to `Object`, which is exactly what the
/// substitution after the walk produced, so only bounded parameters change.
/// `? extends X` and `? super X` are left as written; that substitution already
/// takes their `X`.
pub(super) fn capture_receiver<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = receiver.kind(ctx.db) else {
        return receiver;
    };
    if !args.iter().any(|a| matches!(a, TypeArg::Star)) {
        return receiver;
    }
    let solved = type_args_as_solved(ctx, *base, args);
    let captured: Box<[TypeArg<'db>]> = args
        .iter()
        .zip(solved)
        .map(|(a, ty)| match a {
            TypeArg::Star => TypeArg::Invariant(ty),
            other => other.clone(),
        })
        .collect();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: captured,
            outer: *outer,
        },
        receiver.nullability(ctx.db),
    )
}

/// `owner`'s type arguments as a Java call through `receiver` sees them in its
/// candidates' parameter types: the receiver capture-converted (JLS 5.1.10),
/// then walked to `owner`. `None` when the receiver doesn't reach `owner` as a
/// parameterized type, a raw receiver among them, so the parameters stay as
/// declared.
///
/// The capture happens before the walk because a wildcard belongs to the
/// receiver's own class, whose declared bound is the one met with it.
pub(super) fn java_captured_type_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    if vlie_hir::class_type_params(ctx.db, ctx.view, owner).is_empty() {
        return None;
    }
    let captured = capture_java_type(ctx, receiver, CaptureSite::Receiver);
    let args = match captured.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => args.clone(),
        TypeKind::Applied { .. } | TypeKind::Intersection(_) => {
            crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, captured)
                .iter()
                .find_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, args, .. } if *base == owner => Some(args.clone()),
                    _ => None,
                })?
        }
        _ => return None,
    };
    if args.is_empty() {
        return None;
    }
    Some(type_args_as_solved(ctx, owner, &args))
}

/// Language rules for top-level projection/wildcard capture conversion.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CaptureMode {
    /// Java (JLS §5.1.10): platform nullability on the capture and its bounds,
    /// `java.lang.Object` as the default upper bound.
    Java,
    /// Kotlin (K2 `captureFromArguments`): preserves Kotlin nullability on
    /// bounds and uses `kotlin.Any?` as the default upper bound for Kotlin
    /// declarations.
    Kotlin,
}

/// JLS 5.1.10 capture conversion of a Java type's own top-level wildcard
/// arguments: `? extends B` becomes a captured variable bounded above by `B`
/// met with the parameter's declared bound, `? super B` one bounded below by
/// `B` and above by the declared bound, and `?` one bounded by the declared
/// bound alone. A receiver is captured before its members are looked up, and
/// an argument before it constrains a call's inference variables (JLS
/// 15.12.2.2, 18.5.1). Each capture is fresh, so `site` tells this one from
/// any other capture in the same invocation (ADR-0541).
pub(super) fn capture_java_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    capture_type(ctx, receiver, site, CaptureMode::Java)
}

/// K2 top-level projection capture conversion for a Kotlin argument or
/// extension receiver carrying `*`, `out`, or `in` projections: captures each
/// non-error, non-variable projection into a fresh [`TypeKind::Captured`] with
/// Kotlin nullability and `kotlin.Any?` default upper bounds so the constraint
/// solver can relate and approximate it accurately.
pub(super) fn capture_kotlin_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    capture_type(ctx, ty, site, CaptureMode::Kotlin)
}

fn capture_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    site: CaptureSite,
    mode: CaptureMode,
) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = receiver.kind(ctx.db) else {
        return receiver;
    };
    let should_capture = |i: usize, a: &TypeArg<'db>| {
        u16::try_from(i).is_ok()
            && match a {
                TypeArg::Invariant(_) => false,
                TypeArg::Star => true,
                TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                    mode == CaptureMode::Java
                        || (!crate::infer::contains_unresolved_type(ctx.db, *t)
                            && !t.has_infer_var(ctx.db))
                }
            }
    };
    if !args.iter().enumerate().any(|(i, a)| should_capture(i, a)) {
        return receiver;
    }
    // JLS 5.1.10 / K2 puts all fresh captures simultaneously into every
    // declared bound: `DatabaseProvider<?, ?, ?>` for `<G extends
    // GlobalState<O, ?, C>, O extends ..., C extends ...>` captures `G` below
    // `GlobalState<CAP_O, ?, CAP_C>` even though `O` and `C` are declared
    // after `G`. So each bound is read with a placeholder for every captured
    // projection, which `Type::capture_group` resolves to the captures,
    // however the parameters bound each other.
    let mut captured: Vec<TypeArg<'db>> = args
        .iter()
        .enumerate()
        .map(|(i, a)| {
            if should_capture(i, a)
                && let Ok(idx) = u16::try_from(i)
            {
                TypeArg::Invariant(Type::capture_self_placeholder(ctx.db, *base, idx))
            } else {
                a.clone()
            }
        })
        .collect();
    // A Java capture's bounds are types, and a nullness annotation is no
    // part of a Java type (JLS 4.11), so `? super @NonNull T` admits a
    // `T` however its declaration annotates it. Kotlin preserves nullability.
    let normalize_bound = |t: Type<'db>| match mode {
        CaptureMode::Java => t.with_nullability_stripped(ctx.db),
        CaptureMode::Kotlin => t,
    };
    let declared: Vec<CaptureBounds<'db>> = args
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            if !should_capture(i, a) {
                return None;
            }
            let idx = u16::try_from(i).ok()?;
            Some(CaptureBounds {
                index: idx,
                upper: normalize_bound(star_capture_bound_in_mode(
                    ctx, *base, idx, &captured, mode,
                )),
                lower: match a {
                    TypeArg::Contravariant(t) => Some(normalize_bound(*t)),
                    _ => None,
                },
            })
        })
        .collect();
    // A capture whose bounds are one type is that type, as javac's
    // `Types.capture` makes it: `List<? super Object>` captures to
    // `List<Object>`, which a `List<Object>` takes. javac decides it for one
    // parameter after another, so it reaches the bounds of the parameters
    // declared later, and one declared earlier is bounded by the capture.
    let mut bounds = meet_wildcard_bounds(ctx, *base, args, site, declared, mode);
    let mut exact: Vec<CaptureBounds<'db>> = Vec::new();
    for b in &mut bounds {
        let exact_at = |i: u16| exact.iter().find(|e| e.index == i).map(|e| e.upper);
        b.upper = b
            .upper
            .replace_capture_placeholders(ctx.db, *base, &exact_at);
        if b.lower == Some(b.upper) {
            exact.push(*b);
        }
    }
    let capture_null = match mode {
        CaptureMode::Java => Nullability::Unknown,
        CaptureMode::Kotlin => Nullability::NotNull,
    };
    let captures = Type::capture_group_with_nullability(ctx.db, *base, site, &bounds, capture_null);
    for (b, capture) in bounds.iter().zip(captures) {
        let is_exact = b.lower == Some(b.upper);
        captured[usize::from(b.index)] =
            TypeArg::Invariant(if is_exact { b.upper } else { capture });
    }
    let captured: Box<[TypeArg<'db>]> = captured.into_boxed_slice();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: captured,
            outer: *outer,
        },
        receiver.nullability(ctx.db),
    )
}

/// The declared bounds `declared` of the captures of `args`, with the bound
/// of each `? extends` / `out` projection met (JLS 5.1.10 / K2). Which of the
/// two bounds is the narrower is decided with the other captures in place of
/// their placeholders, bounded by both.
fn meet_wildcard_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    site: CaptureSite,
    declared: Vec<CaptureBounds<'db>>,
    mode: CaptureMode,
) -> Vec<CaptureBounds<'db>> {
    let written = |b: &CaptureBounds<'db>| match &args[usize::from(b.index)] {
        TypeArg::Covariant(t) => Some(match mode {
            CaptureMode::Java => t.with_nullability_stripped(ctx.db),
            CaptureMode::Kotlin => *t,
        }),
        _ => None,
    };
    if !declared.iter().any(|b| written(b).is_some()) {
        return declared;
    }
    let both = |bound: Type<'db>, declared: Type<'db>| {
        let nullability = match mode {
            CaptureMode::Java => Nullability::Unknown,
            CaptureMode::Kotlin
                if crate::kotlin_view::holds_null(ctx.db, ctx.view, bound)
                    && crate::kotlin_view::holds_null(ctx.db, ctx.view, declared) =>
            {
                Nullability::Nullable
            }
            CaptureMode::Kotlin => Nullability::NotNull,
        };
        Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([bound, declared])),
            nullability,
        )
    };
    let unmet: Vec<CaptureBounds<'db>> = declared
        .iter()
        .map(|b| CaptureBounds {
            upper: written(b).map_or(b.upper, |bound| both(bound, b.upper)),
            ..*b
        })
        .collect();
    let capture_null = match mode {
        CaptureMode::Java => Nullability::Unknown,
        CaptureMode::Kotlin => Nullability::NotNull,
    };
    let captures: Vec<Type<'db>> =
        Type::capture_group_with_nullability(ctx.db, owner, site, &unmet, capture_null);
    declared
        .iter()
        .map(|b| {
            let Some(bound) = written(b) else {
                return *b;
            };
            let others = |i: u16| {
                let at = unmet.iter().position(|b| b.index == i)?;
                (i != b.index).then(|| captures[at])
            };
            let known = b.upper.replace_capture_placeholders(ctx.db, owner, &others);
            let upper = match narrower_bound(ctx, owner, bound, known, mode) {
                Some(Narrower::Written) => bound,
                Some(Narrower::Declared) => b.upper,
                None => both(bound, b.upper),
            };
            CaptureBounds { upper, ..*b }
        })
        .collect()
}

/// The greatest lower bound of a wildcard's bound and the declared bound of
/// the parameter of `owner` it stands for (JLS 5.1.10): the narrower of the
/// two when one is a subtype of the other, and their intersection otherwise.
fn meet_with_declared_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    bound: Type<'db>,
    declared: Type<'db>,
    mode: CaptureMode,
) -> Type<'db> {
    match narrower_bound(ctx, owner, bound, declared, mode) {
        Some(Narrower::Written) => bound,
        Some(Narrower::Declared) => declared,
        None => {
            let nullability = match mode {
                CaptureMode::Kotlin
                    if crate::kotlin_view::holds_null(ctx.db, ctx.view, bound)
                        && crate::kotlin_view::holds_null(ctx.db, ctx.view, declared) =>
                {
                    Nullability::Nullable
                }
                _ => Nullability::NotNull,
            };
            Type::new(
                ctx.db,
                TypeKind::Intersection(Box::new([bound, declared])),
                nullability,
            )
        }
    }
}

/// Which of a wildcard's bound and its parameter's declared bound is a
/// subtype of the other.
enum Narrower {
    /// The bound the wildcard is written with.
    Written,
    /// The bound the parameter declares.
    Declared,
}

/// Which of a wildcard's bound and the declared bound of the parameter of
/// `owner` it stands for is the narrower; `None` when neither is a subtype
/// of the other.
///
/// Every type variable either bound names is one known type here: the
/// caller's own variables are in scope, and the capture's self placeholder
/// (owned by `owner`) stands for the capture being made. So the comparison
/// holds them rigid. A variable doesn't widen to the declared bound its own
/// bound happens to reach (`? extends B` for an unbounded `B` against `Node`
/// is `B & Node`), and a recursive declared bound keeps its placeholder
/// (`? extends BaseStream<T, ?>` against `BaseStream<T, CAP>` is the latter).
fn narrower_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    bound: Type<'db>,
    declared: Type<'db>,
    mode: CaptureMode,
) -> Option<Narrower> {
    let declared_is_top = declared.is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
        || (declared.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
            && declared.nullability(ctx.db) == Nullability::Nullable);
    if declared_is_top || matches!(bound.kind(ctx.db), TypeKind::Error) {
        return Some(Narrower::Written);
    }
    let owners = rigid_type_param_owners(ctx);
    let rigid = if owners.contains(&owner) {
        owners.clone()
    } else {
        let mut with_owner = rustc_hash::FxHashSet::clone(owners);
        with_owner.insert(owner);
        std::sync::Arc::new(with_owner)
    };
    let mut checker = crate::subtype_checker::SubtypeChecker::with_rigid(ctx.db, ctx.view, rigid);
    // A Java type has no nullness (JLS 4.1), so which bound is the narrower
    // is decided on the types alone: `? extends T` for `<T extends Node>`
    // against a declared `Node` is `T`, whatever nullness either spells.
    let (cmp_bound, cmp_declared) = match mode {
        CaptureMode::Java => (
            bound.with_nullability_stripped(ctx.db),
            declared.with_nullability_stripped(ctx.db),
        ),
        CaptureMode::Kotlin => (bound, declared),
    };
    if checker.is_subtype(cmp_bound, cmp_declared) {
        Some(Narrower::Written)
    } else {
        checker
            .is_subtype(cmp_declared, cmp_bound)
            .then_some(Narrower::Declared)
    }
}

/// The upward projection of `ty` with respect to every capture it mentions
/// (JLS 4.10.5), the type a Java `var` declares (JLS 14.4.1): a capture
/// becomes its upper bound's projection; a type argument that is a capture
/// becomes `? super L` for a lower bound `L` without a projected capture,
/// `?` for one bounded by `Object` and `? extends` its upper bound's projection
/// otherwise; and a type argument that mentions a capture deeper becomes `?
/// extends` its own projection, or `?` in a `? super` position.
pub(super) fn upward_projection<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    project_captures(db, view, ty, &|_| true)
}

/// Upward projection with respect to the captures selected by `project`.
/// Captures that belong to a Java expression retain their identity when
/// only invocation-local captures are projected.
fn project_captures<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    project: &impl Fn(CaptureSite) -> bool,
) -> Type<'db> {
    let mut projector = CaptureProjector {
        db,
        view,
        project,
        mentions_memo: rustc_hash::FxHashMap::default(),
    };
    let mut project_memo = rustc_hash::FxHashMap::default();
    projector.project_captures_inner(ty, &mut Vec::new(), 0, &mut project_memo)
}

/// Memoized, depth-bounded capture projection for [`upward_projection`],
/// [`project_invocation_captures`], and [`project_callback_type`].
struct CaptureProjector<'a, 'db, F> {
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    project: &'a F,
    mentions_memo: rustc_hash::FxHashMap<Type<'db>, bool>,
}

impl<'db, F: Fn(CaptureSite) -> bool> CaptureProjector<'_, 'db, F> {
    /// [`project_captures`] of a type in the bounds of the captures `within`. One
    /// of them met again there ends the projection (JLS 4.10.5): it is `?` as a
    /// type argument and `Object` elsewhere.
    fn project_captures_inner(
        &mut self,
        ty: Type<'db>,
        within: &mut Vec<Type<'db>>,
        depth: usize,
        project_memo: &mut rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
    ) -> Type<'db> {
        if depth >= MAX_DEPTH {
            return ty;
        }
        if let Some(&cached) = project_memo.get(&ty) {
            return cached;
        }
        if !self.mentions_projected(ty) {
            project_memo.insert(ty, ty);
            return ty;
        }
        let db = self.db;
        let result = match ty.kind(db) {
            TypeKind::Captured { site, .. } if (self.project)(*site) && within.contains(&ty) => {
                // javac's `Types.TypeProjection.visitTypeVar`.
                super::entry::object_type(db, self.view)
            }
            TypeKind::Captured { upper, site, .. } if (self.project)(*site) => {
                let upper = ty.captured_upper(db).unwrap_or(*upper);
                within.push(ty);
                let mut inner_memo = rustc_hash::FxHashMap::default();
                let projected =
                    self.project_captures_inner(upper, within, depth + 1, &mut inner_memo);
                within.pop();
                projected
            }
            captured @ TypeKind::Captured { .. } => {
                let kind = captured.replace_capture_bounds(|bound| CaptureBounds {
                    index: bound.index,
                    upper: self.project_captures_inner(
                        bound.upper,
                        within,
                        depth + 1,
                        project_memo,
                    ),
                    lower: bound.lower.filter(|t| !self.mentions_projected(*t)),
                });
                Type::new(db, kind, ty.nullability(db))
            }
            TypeKind::Applied { base, args, outer } => {
                let args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .map(|a| self.project_argument(a, true, within, depth + 1, project_memo))
                    .collect();
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args,
                        outer: outer.map(|o| {
                            self.project_captures_inner(o, within, depth + 1, project_memo)
                        }),
                    },
                    ty.nullability(db),
                )
            }
            TypeKind::Array(elem) => Type::new(
                db,
                TypeKind::Array(self.project_captures_inner(
                    *elem,
                    within,
                    depth + 1,
                    project_memo,
                )),
                ty.nullability(db),
            ),
            TypeKind::Intersection(parts) => Type::new(
                db,
                TypeKind::Intersection(
                    parts
                        .iter()
                        .map(|p| self.project_captures_inner(*p, within, depth + 1, project_memo))
                        .collect(),
                ),
                ty.nullability(db),
            ),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver
                        .map(|r| self.project_captures_inner(r, within, depth + 1, project_memo)),
                    params: params
                        .iter()
                        .map(|p| self.project_captures_inner(*p, within, depth + 1, project_memo))
                        .collect(),
                    ret: self.project_captures_inner(*ret, within, depth + 1, project_memo),
                    suspend: *suspend,
                },
                ty.nullability(db),
            ),
            TypeKind::Flexible { lower, upper } => Type::new(
                db,
                TypeKind::Flexible {
                    lower: self.project_captures_inner(*lower, within, depth + 1, project_memo),
                    upper: self.project_captures_inner(*upper, within, depth + 1, project_memo),
                },
                ty.nullability(db),
            ),
            TypeKind::Alias {
                alias_id,
                expansion,
            } => Type::new(
                db,
                TypeKind::Alias {
                    alias_id: *alias_id,
                    expansion: self.project_captures_inner(
                        *expansion,
                        within,
                        depth + 1,
                        project_memo,
                    ),
                },
                ty.nullability(db),
            ),
            _ => ty,
        };
        project_memo.insert(ty, result);
        result
    }

    /// Project an argument of a parameterized type. The result of projecting a
    /// nested invariant argument is covariant for an ordinary upward projection.
    /// When recording a SAM type, its already instantiated argument is projected
    /// in its own right, keeping the variance of the interface's argument slot.
    fn project_argument(
        &mut self,
        arg: &TypeArg<'db>,
        widen_nested: bool,
        within: &mut Vec<Type<'db>>,
        depth: usize,
        project_memo: &mut rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
    ) -> TypeArg<'db> {
        let db = self.db;
        match arg {
            TypeArg::Invariant(t) => match t.kind(db) {
                TypeKind::Captured { site, .. } if (self.project)(*site) && within.contains(t) => {
                    TypeArg::Star
                }
                TypeKind::Captured {
                    lower: Some(lower),
                    site,
                    ..
                } if (self.project)(*site) => {
                    if self.mentions_projected(*lower) {
                        TypeArg::Star
                    } else {
                        TypeArg::Contravariant(*lower)
                    }
                }
                TypeKind::Captured { upper, site, .. } if (self.project)(*site) => {
                    if upper.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject)
                        || (upper.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
                            && upper.nullability(db) == Nullability::Nullable)
                    {
                        TypeArg::Star
                    } else {
                        TypeArg::Covariant(self.project_captures_inner(
                            *t,
                            within,
                            depth,
                            project_memo,
                        ))
                    }
                }
                _ if self.mentions_projected(*t) => {
                    let projected = self.project_captures_inner(*t, within, depth, project_memo);
                    if widen_nested && !matches!(t.kind(db), TypeKind::Captured { .. }) {
                        TypeArg::Covariant(projected)
                    } else {
                        TypeArg::Invariant(projected)
                    }
                }
                _ => arg.clone(),
            },
            TypeArg::Covariant(t) if within.contains(t) => TypeArg::Star,
            TypeArg::Covariant(t) => {
                TypeArg::Covariant(self.project_captures_inner(*t, within, depth, project_memo))
            }
            TypeArg::Contravariant(t) if self.mentions_projected(*t) => TypeArg::Star,
            TypeArg::Contravariant(_) | TypeArg::Star => arg.clone(),
        }
    }

    fn project_callback_inner(
        &mut self,
        ty: Type<'db>,
        depth: usize,
        project_memo: &mut rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
    ) -> Type<'db> {
        let db = self.db;
        if depth >= MAX_DEPTH || !ty.has_transient_capture(db) {
            return ty;
        }
        match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args: args
                        .iter()
                        .map(|a| {
                            self.project_argument(
                                a,
                                false,
                                &mut Vec::new(),
                                depth + 1,
                                project_memo,
                            )
                        })
                        .collect(),
                    outer: outer.map(|o| self.project_callback_inner(o, depth + 1, project_memo)),
                },
                ty.nullability(db),
            ),
            TypeKind::Intersection(parts) => Type::new(
                db,
                TypeKind::Intersection(
                    parts
                        .iter()
                        .map(|p| self.project_callback_inner(*p, depth + 1, project_memo))
                        .collect(),
                ),
                ty.nullability(db),
            ),
            _ => self.project_captures_inner(ty, &mut Vec::new(), depth, project_memo),
        }
    }

    /// Whether `ty` mentions a selected capture at any depth, in the bounds of
    /// another capture too.
    fn mentions_projected(&mut self, ty: Type<'db>) -> bool {
        if let Some(&cached) = self.mentions_memo.get(&ty) {
            return cached;
        }
        let db = self.db;
        let mut stack: Vec<(Type<'db>, bool)> = vec![(ty, false)];
        let mut active = rustc_hash::FxHashSet::default();
        while let Some((cur, expanded)) = stack.pop() {
            if self.mentions_memo.contains_key(&cur) {
                continue;
            }
            if !expanded {
                if !active.insert(cur) {
                    continue;
                }
                if let TypeKind::Captured { site, .. } = cur.kind(db)
                    && (self.project)(*site)
                {
                    active.remove(&cur);
                    self.mentions_memo.insert(cur, true);
                    continue;
                }
                stack.push((cur, true));
                push_type_children(db, cur, true, &mut stack);
            } else {
                active.remove(&cur);
                let found = any_type_child(db, cur, true, |child| {
                    self.mentions_memo.get(&child).copied().unwrap_or(false)
                });
                self.mentions_memo.insert(cur, found);
            }
        }
        self.mentions_memo.get(&ty).copied().unwrap_or(false)
    }
}

fn invocation_capture(site: CaptureSite) -> bool {
    !matches!(site, CaptureSite::Expression(_))
}

/// Upward projection with respect to invocation-local captures. Use this
/// for a lambda body's final target and types recorded from a joint solve:
/// a separate attribution cannot name the enclosing invocation's captures.
pub(crate) fn project_invocation_captures<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if !ty.has_transient_capture(db) {
        return ty;
    }
    project_captures(db, view, ty, &invocation_capture)
}

/// The callback type to record after checking against a live invocation's
/// function type. Project each instantiation in the SAM, preserving the
/// interface's argument slots (e.g. `Supplier<Map<Object, ?>>`).
pub(super) fn project_callback_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if !ty.has_transient_capture(db) {
        return ty;
    }
    let mut projector = CaptureProjector {
        db,
        view,
        project: &invocation_capture,
        mentions_memo: rustc_hash::FxHashMap::default(),
    };
    let mut project_memo = rustc_hash::FxHashMap::default();
    projector.project_callback_inner(ty, 0, &mut project_memo)
}

/// The upper bound a wildcard argument in `owner`'s `index`-th type-parameter
/// position captures to: *every* declared bound, or `Object` when it has
/// none.
///
/// JLS §5.1.10 gives the fresh capture variable the parameter's whole
/// declared bound, and a variable is a subtype of each member of an
/// intersection (§4.9) — so `K extends Comparable<K> & Cloneable` captures
/// to both, and assigning it to either is legal. Keeping only the first
/// bound rejected the other (mockito's `ReturnsGenericDeepStubsTest`,
/// J08001). A single bound stays a plain `Applied`: a one-element
/// intersection would perturb printing and equality everywhere for nothing.
///
/// The bound is applied with wildcard arguments of its own rather than being
/// substituted recursively — an F-bounded parameter names itself
/// (`B extends MapperBuilder<M, B>`), so recursing would not terminate, and
/// one level (`MapperBuilder<?, ?>`) is what the following call in a builder
/// chain actually needs: its own wildcards capture again on the next step.
fn star_capture_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    star_capture_bound_in_mode(ctx, owner, index, args, CaptureMode::Java)
}

fn star_capture_bound_in_mode<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
    args: &[TypeArg<'db>],
    mode: CaptureMode,
) -> Type<'db> {
    // JLS 5.1.10: the capture of the `index`-th argument is bounded by the
    // parameter's declared bound with the receiver's own arguments put in
    // for `owner`'s parameters, so `CollAssert<?, Collection<? extends E>,
    // E>`'s `SELF` reaches a `CollAssert<?, Collection<? extends E>, E>`
    // whose `ELEMENT` is `E`. A bound written raw stays raw, so the capture
    // of `?` for `<T extends Collection>` converts to a `Collection<String>`
    // unchecked (spring's `Jaxb2CollectionHttpMessageConverter<?>`); one known
    // only by its class keeps `?` for each argument.
    let written =
        crate::declared_bounds::declared_bounds_as_written(ctx.db, ctx.view, owner, index);
    let known_raw = written.is_some();
    let applied: Vec<Type<'db>> = written
        .unwrap_or_else(|| super::call::resolve_type_param_bound_types(ctx, owner, index))
        .into_iter()
        .flat_map(|bound| match bound.kind(ctx.db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![bound],
        })
        .filter_map(|bound| match bound.kind(ctx.db) {
            TypeKind::Applied { .. }
                if known_raw && crate::supertypes::is_raw_class_type(ctx.db, ctx.view, bound) =>
            {
                Some(bound)
            }
            TypeKind::Applied {
                base,
                args: bound_args,
                ..
            } if bound_args.is_empty() => {
                let arity = vlie_hir::class_type_params(ctx.db, ctx.view, *base).len();
                Some(Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: *base,
                        args: std::iter::repeat_n(TypeArg::Star, arity).collect(),
                        outer: None,
                    },
                    bound.nullability(ctx.db),
                ))
            }
            TypeKind::Applied { .. } | TypeKind::TypeParam { .. } => {
                Some(substitute_capture_args(ctx, bound, owner, args))
            }
            _ => None,
        })
        .collect();
    match applied.len() {
        0 => match mode {
            CaptureMode::Kotlin if !super::call::owner_is_java(ctx, owner) => {
                let any = crate::kotlin_view::builtin(ctx.db, ctx.view, "Any");
                Type::new(ctx.db, any.kind(ctx.db).clone(), Nullability::Nullable)
            }
            _ => object_type(ctx.db, ctx.view),
        },
        1 => applied[0],
        _ => {
            let nullability = match mode {
                CaptureMode::Kotlin
                    if applied
                        .iter()
                        .all(|t| crate::kotlin_view::holds_null(ctx.db, ctx.view, *t)) =>
                {
                    Nullability::Nullable
                }
                _ => Nullability::NotNull,
            };
            Type::new(
                ctx.db,
                TypeKind::Intersection(applied.into_boxed_slice()),
                nullability,
            )
        }
    }
}

/// `ty` with each placeholder of `owner`'s type parameters replaced by the
/// receiver's argument at that index. A wildcard argument takes a type
/// argument position as itself (`? extends ?` being `?`), and a top-level
/// position as its upper bound, `Object` for `?` and `? super`. A
/// placeholder with no argument, which a raw receiver leaves, becomes `?`.
fn substitute_capture_args<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    substitute_capture_args_depth(ctx, ty, owner, args, 0)
}

fn substitute_capture_args_depth<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    depth: usize,
) -> Type<'db> {
    let db = ctx.db;
    if depth >= MAX_DEPTH || !ty.has_type_param(db) {
        return ty;
    }
    let arg_of = |index: u16| {
        args.get(usize::from(index))
            .cloned()
            .unwrap_or(TypeArg::Star)
    };
    match ty.kind(db) {
        TypeKind::TypeParam { owner: o, index } if *o == owner => match arg_of(*index) {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) => t,
            TypeArg::Contravariant(_) | TypeArg::Star => object_type(db, ctx.view),
        },
        TypeKind::Applied {
            base,
            args: inner,
            outer,
        } => {
            let inner: Box<[TypeArg<'db>]> = inner
                .iter()
                .map(|a| substitute_capture_arg(ctx, a, owner, args, depth + 1))
                .collect();
            let outer =
                outer.map(|o| substitute_capture_args_depth(ctx, o, owner, args, depth + 1));
            Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args: inner,
                    outer,
                },
                ty.nullability(db),
            )
        }
        TypeKind::Array(elem) => Type::new(
            db,
            TypeKind::Array(substitute_capture_args_depth(
                ctx,
                *elem,
                owner,
                args,
                depth + 1,
            )),
            ty.nullability(db),
        ),
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => Type::new(
            db,
            TypeKind::Function {
                receiver: receiver
                    .map(|r| substitute_capture_args_depth(ctx, r, owner, args, depth + 1)),
                params: params
                    .iter()
                    .map(|p| substitute_capture_args_depth(ctx, *p, owner, args, depth + 1))
                    .collect(),
                ret: substitute_capture_args_depth(ctx, *ret, owner, args, depth + 1),
                suspend: *suspend,
            },
            ty.nullability(db),
        ),
        TypeKind::Flexible { lower, upper } => Type::new(
            db,
            TypeKind::Flexible {
                lower: substitute_capture_args_depth(ctx, *lower, owner, args, depth + 1),
                upper: substitute_capture_args_depth(ctx, *upper, owner, args, depth + 1),
            },
            ty.nullability(db),
        ),
        TypeKind::Alias {
            alias_id,
            expansion,
        } => Type::new(
            db,
            TypeKind::Alias {
                alias_id: *alias_id,
                expansion: substitute_capture_args_depth(ctx, *expansion, owner, args, depth + 1),
            },
            ty.nullability(db),
        ),
        TypeKind::Intersection(parts) => Type::new(
            db,
            TypeKind::Intersection(
                parts
                    .iter()
                    .map(|p| substitute_capture_args_depth(ctx, *p, owner, args, depth + 1))
                    .collect(),
            ),
            ty.nullability(db),
        ),
        _ => ty,
    }
}

/// One type argument of a bound under [`substitute_capture_args`].
fn substitute_capture_arg<'db>(
    ctx: &InferenceContext<'db>,
    arg: &TypeArg<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    depth: usize,
) -> TypeArg<'db> {
    let placeholder = |t: &Type<'db>| match t.kind(ctx.db) {
        TypeKind::TypeParam { owner: o, index } if *o == owner => Some(
            args.get(usize::from(*index))
                .cloned()
                .unwrap_or(TypeArg::Star),
        ),
        _ => None,
    };
    match arg {
        TypeArg::Invariant(t) => placeholder(t).unwrap_or_else(|| {
            TypeArg::Invariant(substitute_capture_args_depth(ctx, *t, owner, args, depth))
        }),
        TypeArg::Covariant(t) => match placeholder(t) {
            Some(TypeArg::Invariant(x) | TypeArg::Covariant(x)) => TypeArg::Covariant(x),
            Some(_) => TypeArg::Star,
            None => TypeArg::Covariant(substitute_capture_args_depth(ctx, *t, owner, args, depth)),
        },
        TypeArg::Contravariant(t) => match placeholder(t) {
            Some(TypeArg::Invariant(x) | TypeArg::Contravariant(x)) => TypeArg::Contravariant(x),
            Some(_) => TypeArg::Star,
            None => {
                TypeArg::Contravariant(substitute_capture_args_depth(ctx, *t, owner, args, depth))
            }
        },
        TypeArg::Star => TypeArg::Star,
    }
}

/// The component types of the record a record pattern names (JLS 14.30.1),
/// in declaration order, with the record's type arguments substituted from
/// the pattern's own type or, for a raw pattern, from the matched value's
/// type through the record's corresponding supertype. A class-file record
/// answers from its `Record` attribute. `None` for
/// a generic record no type argument reaches, so its component patterns stay
/// untyped. `record` is the record type resolved in the pattern's scope.
pub(super) fn record_component_types<'db>(
    ctx: &InferenceContext<'db>,
    record: Type<'db>,
    matched: &InferTy<'db>,
) -> Option<Vec<Type<'db>>> {
    let TypeKind::Applied { base, args, .. } = record.kind(ctx.db) else {
        return None;
    };
    let declared: Vec<Type<'db>> = match base.origin(ctx.db) {
        DeclOrigin::Source(file) => {
            let sf = ctx.db.lookup_file(file)?;
            let tree = ctx.declarations(sf);
            let class = vlie_def::class_item_for_fqn(tree, &base.fqn(ctx.db))?;
            if class.kind != vlie_def::ClassKind::Record {
                return None;
            }
            let owner_fim = vlie_resolve::file_import_map(ctx.db, sf);
            class
                .record_components
                .iter()
                .map(|c| resolve_member_type_ref(ctx, *base, &owner_fim, &c.type_ref))
                .collect()
        }
        _ => ctx
            .type_decl(*base)
            .record_component_type_refs(ctx.db)?
            .iter()
            .map(|t| crate::context::resolve_type_ref_with_owner(ctx.db, ctx.fim(), t, Some(*base)))
            .collect(),
    };
    if vlie_hir::class_type_params(ctx.db, ctx.view, *base).is_empty() {
        return Some(declared);
    }
    let instantiated = if args.is_empty() {
        let InferTy::Resolved(matched) = matched else {
            return None;
        };
        let TypeKind::Applied {
            base: matched_base,
            args: matched_args,
            ..
        } = matched.kind(ctx.db)
        else {
            return None;
        };
        // An empty argument list on a non-generic supertype still permits
        // inferring the record's wildcard arguments from its declared bounds.
        // A genuinely raw generic matched type supplies no such arguments.
        if matched_args.is_empty()
            && !vlie_hir::class_type_params(ctx.db, ctx.view, *matched_base).is_empty()
        {
            return None;
        }
        if matched_base == base {
            *matched
        } else {
            // A record's arguments can also be fixed by its parameterized
            // supertype, e.g. Wrapper<T> implements G<T> matched by G<Shape>.
            if !super::flow::is_java(ctx)
                || crate::castability::pattern_subtype_applicable(ctx.db, ctx.view, *matched, *base)
                    != Some(true)
            {
                return None;
            }
            crate::castability::as_sub(ctx.db, ctx.view, *matched, *base)?
        }
    } else {
        record
    };
    let TypeKind::Applied {
        args: type_args, ..
    } = instantiated.kind(ctx.db)
    else {
        return None;
    };
    let solved = type_args_as_solved(ctx, *base, type_args);
    Some(
        declared
            .into_iter()
            .map(|t| substitute_class_type_params(ctx, *base, t, &solved))
            .collect(),
    )
}

/// The type of `owner`'s field `member_idx`, declared `ty`, read through the
/// receiver type `site`, which sees `owner` as `owner_ty`: `owner`'s own
/// parameters take `owner_ty`'s arguments, and an enclosing class's take the
/// arguments of `owner_ty`'s enclosing type, so `Outer<String>.Inner`'s
/// `T val` is a `String`. An instance field of a raw type has its erased
/// type (JLS 4.8): a raw `Settings`'s `Class<T> type` is a raw `Class`, not
/// `Class<Object>`, and so does one `site` reaches through a raw supertype. A
/// static field is no member of any parameterization, so it keeps its
/// declared type.
fn field_type_through_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_idx: u32,
    ty: Type<'db>,
    site: Type<'db>,
    owner_ty: Type<'db>,
) -> Type<'db> {
    let (receiver_args, outer): (&[TypeArg<'db>], _) = match owner_ty.kind(ctx.db) {
        TypeKind::Applied { args, outer, .. } => (args, *outer),
        _ => (&[], None),
    };
    let decl = ctx.type_decl(owner);
    // An interface's fields are implicitly static (JLS 9.3).
    let is_static = matches!(
        decl.kind(ctx.db),
        vlie_def::DeclKind::Interface
            | vlie_def::DeclKind::FunInterface
            | vlie_def::DeclKind::AnnotationDecl
    ) || decl
        .member(ctx.db, member_idx)
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC));
    if !is_static
        && super::flow::is_java(ctx)
        && super::overload::member_of_raw_type(ctx, owner, site)
    {
        return super::overload::erasure(ctx, ty);
    }
    let ty = crate::context::substitute_enclosing(ctx.db, outer, ty);
    substitute_receiver_args(ctx, owner, ty, receiver_args)
}

/// `ty`, a member type `owner` declares, as a receiver whose `owner` type
/// arguments are `receiver_args` sees it: captured and projected upward, so
/// a wildcard argument takes its bound and a `? super` of it widens to `?`
/// (see [`project_wildcard_args`]).
fn substitute_receiver_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    receiver_args: &[TypeArg<'db>],
) -> Type<'db> {
    let ty = project_wildcard_args(ctx, owner, ty, receiver_args);
    substitute_class_type_params(
        ctx,
        owner,
        ty,
        &type_args_as_solved(ctx, owner, receiver_args),
    )
}

/// Substitute `TypeKind::TypeParam { owner, index }` placeholders in `ty`
/// with entries from `solved`.
///
/// A placeholder with no solved entry becomes `Object`: these are *class*
/// type parameters, where a gap means the owner was used raw, not that
/// anything failed.
fn substitute_class_type_params<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    solved: &[Type<'db>],
) -> Type<'db> {
    crate::context::substitute_owner_type_params(
        ctx.db,
        owner,
        ty,
        solved,
        Some(object_type(ctx.db, ctx.view)),
    )
}

#[cfg(test)]
mod tests;
