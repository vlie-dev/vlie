// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Top-level call attribution entry points bridging Java, Kotlin, and operator dispatch.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_inference_type_attribution::application_diagnostics::CallDiagnosisOps as _;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_call_completion::call_result_completion::{
    classifier_fallback_applicable, infer_call_result, local_extension, receiver_miss,
    report_refused_value, type_value_call,
};
use vlie_inference_candidate_mapping::receiver_call_candidates::{
    has_static_property, record_value_callee,
};
use vlie_inference_candidate_preparation::candidate_preparation::{
    check_completed_call_method_refs, erased_invocation_type, hidden_extensions_in_scope,
    kotlin_constructors, property_of_receiver, unfit_extension, value_callee_type,
};
use vlie_inference_context::utils::begin_call;
use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
use vlie_inference_expression_disambiguation::qualified_call_candidates::{
    argument_types, package_qualified_class, package_qualified_functions,
};
use vlie_inference_expressions::invocation_attribution::{
    check_selected_arguments, check_supertype_constructor, class_name_miss,
    diagnose_constructor_call, erased_unchecked_diamond, finish_receiver_call,
    infer_anonymous_diamond, infer_constructor_call, kotlin_call_on_classes,
    lookup_receiver_method, static_miss, type_class_call,
};
use vlie_inference_invocation_checks::receiver_and_constructor_selection::{
    SelectionLookup, delegated_class_type, report_resource_not_auto_closeable,
};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::{
    ReceiverCall, check_self_recursion, java_get_class_result, kotlin_constructor_outer,
    record_dispatch_receiver, record_retyped_poly_arg,
};
use vlie_inference_receiver_lookup::call_site::{
    AnonymousDiamond, CallSite, ReceiverAccess, captured_bound_classes, invocation_is_unchecked,
    is_anonymous_class, is_enum, is_infix_call_expr, is_kotlin_inner_class,
    is_local_function_declaration, is_synthetic_componentn_call, is_synthetic_iterator_call,
    is_written_receiver_call, type_param_member_bounds,
};
use vlie_inference_type_attribution::application_diagnostics::maybe_emit_platform_coercion;
use vlie_inference_type_attribution::invocation_types::{
    Pass, check_ambiguous_context_argument, explicit_superclass_type, is_extension_function,
    is_lexical_function_value, is_poly_argument, is_unchecked_invocation, nested_class_of_name,
    record_call_resolution, reference_conditional_arms, value_name_in_scope,
};

/// A call's step once its receiver and arguments are typed: select the
/// callee and record the call's type.
pub fn post_call_args<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    let hir = Arc::clone(&ctx.bwsm);
    let Expr::Call {
        receiver,
        method_name,
        args,
        type_args,
        ..
    } = &hir.body.exprs[expr_id]
    else {
        return;
    };
    let ty = match (
        vlie_inference_receiver_lookup::intrinsic_operator_shapes::lowered_convention(ctx, expr_id),
        *receiver,
    ) {
        (Some(convention), Some(receiver)) => {
            let receiver_ty = ctx.access_receiver_ty(expr_id, receiver);
            vlie_inference_expressions::statement_attribution::check_unsafe_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, receiver, &receiver_ty, method_name);
            vlie_inference_expressions::operator_attribution::infer_operator_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, receiver, convention, args)
            .unwrap_or_else(|| ctx.error_ty())
        }
        _ => infer_call_combine(ctx, expr_id, *receiver, method_name, args, type_args),
    };
    ctx.in_progress.record_expr(expr_id, ty);
}

/// Resolve and type a call given that its receiver and arguments have already
/// been evaluated (their types read from [`InferenceContext::expr_ty`]).
/// The type of an operation of Java's enhanced `for` on `source` (JLS
/// 14.14.2). An array stands for its own iteration and gives its elements,
/// where an `Iterable` or its iterator is asked by the method the operation
/// calls.
pub fn infer_for_each<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    source: ExprId<'db>,
    op: vlie_hir_queries::ForEachOp,
) -> InferTy<'db> {
    use vlie_hir_queries::ForEachOp;
    vlie_inference_context::pcla::semi_fix_receiver(ctx, source);
    if let InferTy::Resolved(array) = ctx.receiver_ty(source)
        && let Some(element) = vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, array)
    {
        return InferTy::Resolved(match op {
            ForEachOp::Start => array,
            ForEachOp::HasNext => ctx.value_type(vlie_type_model::PrimitiveType::Boolean),
            ForEachOp::Next => element,
        });
    }
    infer_call_combine(ctx, expr_id, Some(source), op.method_name(), &[], &[])
}

pub fn infer_call_combine<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    type_args: &[vlie_item_tree::TypeRef],
) -> InferTy<'db> {
    begin_call(ctx, expr_id);
    if !vlie_inference_context::utils::is_java(ctx) {
        ctx.in_progress.constructor_resolutions.remove(&expr_id);
        ctx.in_progress.path_resolutions.remove(expr_id);
    }
    if let Some(receiver) = receiver {
        vlie_inference_context::pcla::semi_fix_receiver(ctx, receiver);
    }
    let stub_receiver = receiver
        .filter(|_| !is_synthetic_iterator_call(ctx, expr_id, method_name, args))
        .and_then(|r| vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, r));
    let mut ty = infer_call(ctx, expr_id, receiver, method_name, args, type_args);
    if let Some(range) = stub_receiver
        && (ctx
            .in_progress
            .call_resolutions
            .get(expr_id)
            .is_some_and(Option::is_some)
            || ctx.in_progress.path_resolutions.get(expr_id).is_some())
    {
        vlie_inference_context::pcla::report_stub_receiver(ctx, range);
    }
    if !vlie_inference_context::utils::is_java(ctx) {
        vlie_inference_contract_attribution_kotlin::contracts::refine_selected_in_place_lambda_args(
            ctx, expr_id,
        );
        ty = vlie_inference_dataframe_kotlin::refine_result(ctx, expr_id, receiver, args, ty);
        // A callback passed to a call may run even without a calls-in-place
        // contract. Its body restores entry facts when typed, but its writes
        // can invalidate them once the call has run.
        for &arg in args {
            if let Some(lambda) = vlie_hir_model::unwrap_annotated_lambda(&ctx.bwsm.body, arg)
                && !ctx.in_place_closures.contains(&lambda)
                && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda]
            {
                vlie_inference_flow_attribution::smart_cast_invalidation::invalidate_callback_writes(ctx, expr_id, body);
            }
        }
    }
    vlie_inference_flow_attribution::contract_returns::apply_return_contracts::<
        crate::worklist_walk::WorklistWalk,
    >(ctx, expr_id, receiver, args, type_args);
    let refused = ctx.in_progress.refused_call_candidates.remove(&expr_id);
    if !vlie_inference_context::utils::is_java(ctx)
        && let Some(mut candidates) = ctx.in_progress.call_candidates.remove(&expr_id)
    {
        if let Some(refused) = refused {
            candidates.extend(refused);
        }
        // Constructors have a class's own overload pool, independent of the
        // functions that happen to share the class's name.
        if !candidates.iter().any(|name| matches!(name, ResolvedName::Member { owner, member_index }
            if ctx.type_decl(*owner).member(ctx.db, *member_index)
                .is_some_and(|member| matches!(member.kind, vlie_declaration_types::MemberDeclKind::Constructor { .. }))))
        {
            vlie_inference_candidate_mapping::bare_candidate_mapping::extend_navigation_candidates(
                ctx, expr_id, receiver, method_name, &mut candidates,
            );
        }
        ctx.in_progress.call_candidates.insert(expr_id, candidates);
    }
    if vlie_inference_expression_disambiguation::integer_literal::is_constant_call(
        ctx,
        receiver,
        method_name,
        args,
    ) {
        return InferTy::IntLiteral;
    }
    if ctx
        .in_progress
        .invocations
        .get(&expr_id)
        .is_some_and(|i| i.polymorphic_signature)
    {
        vlie_inference_invocation_checks::java_polymorphic_argument_checks::check_polymorphic_arguments::<crate::worklist_walk::WorklistWalk>(
            ctx, args,
        );
        return vlie_inference_functional::java_poly_arguments::polymorphic_result(
            ctx, expr_id, ty,
        );
    }
    if vlie_inference_context::utils::is_java(ctx)
        && let Some(selected) = ctx
            .in_progress
            .call_resolutions
            .get(expr_id)
            .copied()
            .flatten()
    {
        // A type qualifier supplies no receiver. A simple call needs the
        // nearest lexical instance that declares or inherits the method.
        let (owner, index) = selected;
        if receiver.is_none_or(|r| ctx.in_progress.is_type_name(r))
            && ctx
                .method_modifiers(owner, index)
                .is_some_and(|m| !m.contains(vlie_item_tree::Modifiers::STATIC))
            && (receiver.is_some()
                || vlie_inference_type_lookup::body_scope_type_lookup::member_scope_is_static_context(ctx, owner))
        {
            let diagnostic = vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::NonStaticReferenceFromStaticContext,
                ctx.expr_diagnostic_range(expr_id),
                [smol_str::SmolStr::new(method_name)],
            )
            .with_reported_at(ctx.invocation_range(expr_id).start());
            ctx.in_progress.diagnostics.push(diagnostic);
        }
        // A generic method's own inference checked the arguments; any other
        // member's formals are their targets as the site gives them (JLS
        // 15.12.2.6).
        if !ctx.inferred_invocations.contains(&expr_id) {
            let was_unchecked = invocation_is_unchecked(ctx, expr_id);
            // The receiver as selection saw it, its value's capture (JLS
            // 6.5.6.1, 15.12.3), so the arguments meet the captures the
            // body's result keeps and not a fresh one of this check's own.
            match receiver.map(|r| ctx.receiver_ty(r)) {
                None => check_selected_arguments::<crate::worklist_walk::WorklistWalk>(
                    ctx, expr_id, selected, true, None, args,
                ),
                Some(InferTy::Resolved(site)) => {
                    check_selected_arguments::<crate::worklist_walk::WorklistWalk>(
                        ctx,
                        expr_id,
                        selected,
                        false,
                        Some(site),
                        args,
                    );
                }
                Some(_) => {}
            }
            // An argument the check found to convert only unchecked, a poly
            // argument erased by its own unchecked invocation or a lambda
            // result, makes this invocation unchecked as a standalone one
            // would have at selection, so its type is erased (JLS 15.12.2.6).
            if !was_unchecked
                && invocation_is_unchecked(ctx, expr_id)
                && let InferTy::Resolved(t) = &ty
            {
                let erased =
                    vlie_inference_type_attribution::application_diagnostics::erasure(ctx, *t);
                if !erased.has_error(ctx.db) {
                    ty = InferTy::Resolved(erased);
                }
            }
        }
        check_completed_call_method_refs(ctx, expr_id);
    }
    if method_name == "getClass"
        && args.is_empty()
        && type_args.is_empty()
        && matches!(ctx.fim().language, vlie_core::Language::Java)
    {
        return java_get_class_result(ctx, receiver, ty);
    }
    ty
}

fn infer_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    type_args: &[vlie_item_tree::TypeRef],
) -> InferTy<'db> {
    // Java constructor-delegation call: bare `this(...)`/`super(...)` inside
    // a constructor body, lowered (see `lower_call_expr`) with `receiver:
    // None` and `method_name` literally `"this"`/`"super"`. Resolve and
    // diagnose against the current class's or explicit superclass's
    // constructors (JLS 15.12 via 8.8.7.1) and return `void`.
    if receiver.is_none()
        && (method_name == "this" || method_name == "super")
        && matches!(ctx.fim().language, vlie_core::Language::Java)
    {
        // JLS 15.12 via 8.8.7.1: the delegated constructor is chosen among
        // the class's or its superclass's constructors like any invocation.
        let own = vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type_with_identity_args(ctx);
        let target = if method_name == "this" {
            Some(own)
        } else if is_enum(ctx, own) {
            // An enum constructor may not call `super(...)` at all
            // (J24005), and javac reports that alone, never a mismatch with
            // `Enum`'s own constructor.
            None
        } else {
            // javac's `Attr.visitApply` prefixes a `super(...)` call into
            // `java.lang.Enum` with the implicit `String` and `int` that
            // `Enum`'s one constructor takes, so `super()` in a class that
            // extends `Enum` (J14021) selects it.
            explicit_superclass_type(ctx, own).filter(|target| {
                !is_anonymous_class(ctx, *target)
                    && !(args.is_empty()
                        && matches!(target.kind(ctx.db), TypeKind::Applied { base, .. }
                        if vlie_declaration_index::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Enum")
                            == Some(*base)))
            })
        };
        if let Some(target) = target {
            let arg_tys: Vec<InferTy<'db>> = args
                .iter()
                .map(|a| {
                    vlie_inference_expression_disambiguation::integer_literal::given_type(ctx, *a)
                })
                .collect();
            diagnose_constructor_call::<crate::worklist_walk::WorklistWalk>(
                ctx, expr_id, target, args, &arg_tys, false, false,
            );
        }
        return InferTy::Resolved(ctx.unit_type());
    }

    // A constructor run on the instance under construction creates none.
    if let Some(class) = delegated_class_type(ctx, expr_id) {
        check_supertype_constructor::<crate::worklist_walk::WorklistWalk>(
            ctx, expr_id, class, args,
        );
        return InferTy::Resolved(class);
    }

    // `a.b.f()` through a package name has no receiver: the package names
    // the candidates.
    let package_functions = receiver
        .filter(|_| !vlie_inference_context::utils::is_java(ctx))
        .map(|r| {
            package_qualified_functions::<crate::worklist_walk::WorklistWalk>(
                ctx,
                expr_id,
                r,
                method_name,
            )
        })
        .unwrap_or_default();
    // The package such a call names, which its class is looked up in too.
    let package = receiver
        .filter(|_| !package_functions.is_empty())
        .and_then(|r| {
            vlie_inference_type_attribution::member_type_projection::qualifier_prefix_package(
                ctx, r,
            )
        });
    let receiver = receiver.filter(|_| package_functions.is_empty());
    let receiver_ty = receiver.map(|r| ctx.access_receiver_ty(expr_id, r));
    // Check synthesized convention calls for ambiguity. Nullability is
    // diagnosed only after lookup has considered applicable extensions.
    if let (Some(r), Some(rt)) = (receiver, receiver_ty.as_ref()) {
        if is_synthetic_iterator_call(ctx, expr_id, method_name, args) {
            // K06015: the for-loop's `iterator`/`hasNext`/`next` convention
            // facet. Resolve all three together at the iterable so each
            // ambiguity has one source location.
            if ctx.fim().language.is_kotlin() {
                vlie_inference_expressions::iteration_and_component_conventions::check_for_loop_convention_ambiguity::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, r, rt);
            }
        }
        // K06015: the destructuring-declaration `componentN` facet, checked
        // independently per position (every `componentN()` names a distinct
        // convention function), alongside whichever nullable-receiver branch
        // above matched (or didn't — an ordinary, non-nullable receiver still
        // needs its `componentN` ambiguity checked).
        if is_synthetic_componentn_call(ctx, expr_id, method_name, args) {
            vlie_inference_expressions::iteration_and_component_conventions::check_componentn_convention_ambiguity::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, r, rt, method_name);
        }
    }
    let arg_tys = argument_types(ctx, args);

    // A literal in receiver position has no expected type, so a Kotlin call
    // selects among the members of the class it is by default.
    let receiver_ty = match receiver_ty {
        Some(ref receiver)
            if !vlie_inference_context::utils::is_java(ctx)
                && !matches!(receiver, InferTy::Var(_)) =>
        {
            Some(InferTy::Resolved(
                vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, receiver),
            ))
        }
        other => other,
    };
    if let Some(InferTy::Resolved(resource)) = &receiver_ty
        && report_resource_not_auto_closeable(ctx, expr_id, *resource)
    {
        return ctx.error_ty();
    }

    // J08003: a method selected on a primitive receiver has no member table to
    // consult (a primitive is never boxed implicitly for member access). Flag it
    // and poison the call so sibling typing continues, rather than falling through
    // to scope resolution and reporting a misleading "unresolved method".
    if vlie_inference_context::utils::is_java(ctx)
        && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
        && let TypeKind::Primitive(_) = recv_t.kind(ctx.db)
    {
        let label = ctx.type_printer().display_type(*recv_t);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::CannotDereference,
                ctx.expr_diagnostic_range(expr_id),
                [smol_str::SmolStr::new(&label)],
            ));
        return ctx.error_ty();
    }

    // J07019: `K.super.m()` whose method another direct supertype overrides.
    if let Some(r) = receiver
        && matches!(
            ctx.bwsm.body.exprs[r],
            vlie_hir_queries::Expr::Super {
                qualifier: Some(_),
                ..
            }
        )
        && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
    {
        let recv_t = *recv_t;
        vlie_inference_type_lookup::body_scope_type_lookup::report_overridden_default_super_call(
            ctx,
            expr_id,
            recv_t,
            method_name,
            args.len(),
        );
    }

    // JLS §10.7: an array type's members include a `clone()` that is
    // *covariantly* overridden to return the array type itself, not
    // `Object.clone()`'s `Object`. An array has no `Applied` owner to look a
    // member up on (the same reason `.length` is special-cased in
    // `resolve.rs`), so without this the call fell through to scope
    // resolution and typed as `Object` — jackson-databind's
    // `JavaType[] newTypes = _types.clone();` then reported J08001.
    //
    // Corpus-verified only: the JDK-free unit harness has no array `clone()`
    // member to resolve against either way, so it cannot tell the two
    // behaviors apart.
    if let Some(InferTy::Resolved(recv_type)) = &receiver_ty
        && method_name == "clone"
        && args.is_empty()
        && vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, *recv_type).is_some()
    {
        return InferTy::Resolved(*recv_type);
    }

    // A processor plugin's extension classes that suppress the receiver's
    // own methods, Lombok's `@ExtensionMethod` by default, win over them
    // when one applies (ADR-0688, REQ-1499).
    if vlie_inference_context::utils::is_java(ctx)
        && let Some(recv) = receiver
        && !ctx.in_progress.is_type_name(recv)
        && matches!(&receiver_ty, Some(InferTy::Resolved(t))
            if !matches!(t.kind(ctx.db), TypeKind::Error))
        && let Some(result) = vlie_inference_expressions::processor_facts::extension_call::<
            crate::worklist_walk::WorklistWalk,
        >(
            ctx,
            expr_id,
            recv,
            method_name,
            args,
            type_args,
            vlie_inference_expressions::processor_facts::ExtensionPass::BeforeBase,
        )
    {
        return result;
    }

    let site = CallSite {
        receiver,
        receiver_ty,
        package_functions,
        package,
    };
    let search = |ctx: &mut InferenceContext<'db>, arg_tys: &[InferTy<'db>], pass| {
        let call = ReceiverCall {
            expr_id,
            method_name,
            args,
            arg_tys,
            type_args,
            pass,
        };
        infer_call_at(ctx, &call, site.clone())
    };
    // A candidate that needs an unstable smart cast doesn't end the search of
    // the scope tower while one further out needs none (SPC-0550).
    let found =
        match vlie_inference_call_selection::unstable_smartcast::searches(ctx, args, &arg_tys) {
            Some([declared, narrowed]) => search(ctx, &declared, Pass::Declared).or_else(|| {
                ctx.in_progress.refused_call_candidates.remove(&expr_id);
                search(ctx, &narrowed, Pass::Final)
            }),
            None => search(ctx, &arg_tys, Pass::Final),
        };
    found.unwrap_or_else(|| ctx.error_ty())
}

/// The type of `call` as the call of what its name means at `site`: the
/// receiver's members first, then what the scopes around the call declare.
/// `None` when [`Pass::Declared`] finds nothing that takes the arguments.
fn infer_call_at<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: CallSite<'db>,
) -> Option<InferTy<'db>> {
    let ReceiverCall {
        expr_id,
        method_name,
        args,
        arg_tys,
        type_args,
        pass,
    } = *call;
    let CallSite {
        receiver,
        receiver_ty,
        package_functions,
        package,
    } = site;
    // When the receiver type is known (Applied → TypeId), try member lookup in the
    // receiver's class first — more precise than scope-based resolution. Pass the
    // receiver's actual type args for class-level type parameter substitution.
    // A Kotlin member of the name whose arity the call can't meet doesn't
    // end the search: an extension found in scope is a candidate on the same
    // receiver, which kotlinc takes when no member applies, as pmd's
    // `XPathRule(...).apply { }` takes the scope function `apply` over the
    // rule's own `apply(Node, RuleContext)`. That member stays the
    // best-effort answer below, when no extension of the name is in scope.
    let kotlin_caller = !vlie_inference_context::utils::is_java(ctx);
    // `a.b.C(x)` through a package name constructs the class `a.b.C`.
    if package_functions.is_empty()
        && kotlin_caller
        && let Some(tid) = receiver.and_then(|r| {
            package_qualified_class::<crate::worklist_walk::WorklistWalk>(
                ctx,
                expr_id,
                r,
                method_name,
            )
        })
    {
        return type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, tid);
    }
    // `a.b.missing()` through an existing package qualifier whose head is not
    // shadowed by a value or type: `receiver_ty` is `Error` only because a
    // package has no value type, so report `K06004` rather than swallowing the
    // unresolved package-qualified call.
    if package_functions.is_empty()
        && kotlin_caller
        && let Some(r) = receiver
        && matches!(
            receiver_ty.as_ref(),
            Some(InferTy::Resolved(t)) if matches!(t.kind(ctx.db), TypeKind::Error)
        )
        && let Some(pkg) =
            vlie_inference_type_attribution::member_type_projection::qualifier_prefix_package(
                ctx, r,
            )
        && let Some(head) = pkg.split('.').next()
        && !vlie_inference_expression_disambiguation::path_and_field_attribution::names_a_value_or_type::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr_id, head)
        && vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &pkg)
        && vlie_declaration_index::source_package_members(ctx.db, ctx.file, &pkg, method_name)
            .is_empty()
        && vlie_declaration_index::classpath_package_members(ctx.db, ctx.view, &pkg, method_name)
            .next()
            .is_none()
    {
        let range = ctx.expr_diagnostic_range(expr_id);
        if !range.is_empty() {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                    range,
                    [smol_str::SmolStr::new(method_name)],
                ));
        }
        return Some(ctx.error_ty());
    }
    // A Kotlin function type `(P...) -> R` or `T.(P...) -> R` declares its own
    // built-in `invoke` member before any extension `invoke` in scope; check
    // actual argument applicability so an incompatible call falls back to an
    // applicable extension `invoke`.
    // On a nullable Kotlin receiver outside a safe call (`?.`), ordinary
    // member functions and member properties require a non-null dispatch
    // receiver and are not applicable: Kotlin selects any applicable
    // nullable-receiver extension first, falling back to unsafe member
    // recovery (with K12004/K12008) only when none applies.
    let unsafe_nullable_receiver = kotlin_caller
        && !ctx.safe_call_inner.contains_key(&expr_id)
        && matches!(
            &receiver_ty,
            Some(InferTy::Resolved(t))
                if t.nullability(ctx.db) == Nullability::Nullable
                    && !matches!(t.kind(ctx.db), TypeKind::Never | TypeKind::Error)
        );
    let mut builtin_invoke_fallback: Option<(
        vlie_inference_call_selection::kotlin_call_selection::KotlinSelection<'db>,
        Type<'db>,
    )> = None;
    if kotlin_caller
        && method_name == ConventionName::Invoke.as_str()
        && let Some(InferTy::Resolved(recv_type)) = &receiver_ty
        && let TypeKind::Function { ret, .. } = recv_type.kind(ctx.db)
    {
        let invoke_candidates =
            vlie_inference_member_attribution::function_receiver_calls::function_invocations(
                ctx, expr_id, *recv_type,
            );
        let invoke_selection =
            vlie_inference_call_selection::kotlin_call_selection::KotlinSelection::of_candidates::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, invoke_candidates, expr_id, arg_tys, args, &[]);
        if !unsafe_nullable_receiver && let Some(invoke) = invoke_selection.applicable_candidate() {
            return Some(type_value_call::<crate::worklist_walk::WorklistWalk>(
                ctx, call, invoke,
            ));
        }
        builtin_invoke_fallback = Some((invoke_selection, *ret));
    }
    // `Outer.Nested(x)` creates a nested class, which the class's own scope
    // declares, so its constructors come before the companion's functions. An
    // inner class needs an instance of the outer one.
    let nested = match (receiver, &receiver_ty) {
        (Some(outer), Some(InferTy::Resolved(ty))) if kotlin_caller => {
            nested_class_of_name(ctx, outer, *ty, method_name)
        }
        _ => None,
    };
    let constructed = nested.filter(|nested| {
        matches!(
            ctx.type_decl(*nested).kind(ctx.db),
            vlie_declaration_types::DeclKind::Class | vlie_declaration_types::DeclKind::ValueClass
        )
    });

    // A class's name reaches the class's static members and nested classes,
    // and then stands for its companion object, which is the receiver of the
    // rest of the call (REQ-9948). `static_scope` is the class a call that the
    // companion doesn't take is diagnosed against.
    let mut receiver_ty = receiver_ty;
    let mut static_scope = None;
    if let Some(InferTy::Resolved(class_ty)) = receiver_ty
        && kotlin_caller
        && let Some(class) = vlie_inference_receiver_lookup::receiver_scope::call_class_qualifier(
            ctx, expr_id, class_ty,
        )
    {
        if let Some(result) =
            SelectionLookup::at_class_name(ctx, call, class_ty).and_then(|lookup| {
                vlie_inference_call_completion::kotlin_receiver_completion::type_receiver_call::<
                    crate::worklist_walk::WorklistWalk,
                >(
                    ctx,
                    &lookup,
                    vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
                )
            })
        {
            return Some(finish_receiver_call::<crate::worklist_walk::WorklistWalk>(
                ctx, call, class_ty, result,
            ));
        }
        if has_static_property(ctx, class_ty, method_name)
            && let Some(result) =
                vlie_inference_expressions::property_call_dispatch::member_property_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call, class_ty, CalledOn::Written)
        {
            return Some(result);
        }
        if let Some(nested) = constructed
            && let Some(result) =
                type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, nested)
        {
            return Some(result);
        }
        match vlie_inference_receiver_lookup::receiver_scope::companion_value(ctx, class) {
            Some(companion) => {
                if pass == Pass::Final
                    && let Some(written) = receiver
                    && let TypeKind::Applied { base: comp_tid, .. } = *companion.kind(ctx.db)
                    && vlie_inference_member_attribution::member_access_and_type_resolution::inaccessible_type_visibility(ctx, comp_tid)
                        .is_some()
                {
                    let range = ctx.selected_name_range(written);
                    vlie_inference_member_attribution::member_access_and_type_resolution::report_inaccessible_type(ctx, comp_tid, range);
                }
                receiver_ty = Some(InferTy::Resolved(companion));
                static_scope = Some(class_ty);
            }
            // Without one, the name reaches no value, so no extension takes it
            // either; an object nested in the class still takes the arguments.
            None => {
                return match nested {
                    Some(nested) => {
                        type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, nested)
                    }
                    None if pass == Pass::Declared => None,
                    None => Some(class_name_miss::<crate::worklist_walk::WorklistWalk>(
                        ctx, call, class_ty,
                    )),
                };
            }
        }
    }

    if !unsafe_nullable_receiver
        && let Some(recv) = &receiver_ty
        && let InferTy::Resolved(recv_type) = recv
        && let Some((site, result)) = if kotlin_caller {
            let classes =
                vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, *recv_type);
            kotlin_call_on_classes::<crate::worklist_walk::WorklistWalk, _>(
                ctx,
                call,
                classes,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
            )
        } else {
            lookup_receiver_method::<crate::worklist_walk::WorklistWalk>(ctx, call, *recv_type)
                .map(|result| (*recv_type, result))
        }
    {
        maybe_emit_platform_coercion(ctx, expr_id, recv);
        return Some(finish_receiver_call::<crate::worklist_walk::WorklistWalk>(
            ctx, call, site, result,
        ));
    }

    // A property of the receiver whose value takes the arguments comes after
    // the member functions and before every extension.
    if kotlin_caller
        && !unsafe_nullable_receiver
        && let Some(InferTy::Resolved(recv_type)) = receiver_ty
        && let Some(result) =
            vlie_inference_expressions::property_call_dispatch::member_property_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, call, recv_type, CalledOn::Written)
    {
        return Some(result);
    }

    // The companion's nested classes are none the class's name reaches.
    if static_scope.is_none()
        && let Some(nested) = constructed
        && let Some(result) =
            type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, nested)
    {
        return Some(result);
    }

    // `Outer.Object(x)` calls the `invoke` of an object nested in the class.
    if constructed.is_none()
        && let Some(nested) = nested
        && let Some(result) =
            type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, nested)
    {
        return Some(result);
    }

    // In Java an intersection, a type variable and a captured variable
    // expose the members of their bounds (JLS 4.4, 4.9, 5.1.10). Kotlin
    // already selected among these through its common receiver projection.
    if !kotlin_caller && let Some(InferTy::Resolved(recv_type)) = &receiver_ty {
        let classes = match recv_type.kind(ctx.db) {
            TypeKind::Intersection(parts) => parts
                .iter()
                .copied()
                .filter(|part| matches!(part.kind(ctx.db), TypeKind::Applied { .. }))
                .collect(),
            TypeKind::TypeParam { owner, index } => type_param_member_bounds(ctx, *owner, *index),
            TypeKind::Captured { upper, .. } => {
                let upper = recv_type.captured_upper(ctx.db).unwrap_or(*upper);
                captured_bound_classes(ctx, upper)
            }
            _ => Vec::new(),
        };
        if !classes.is_empty() {
            // javac selects in the capture of the bound (`Attr.visitSelect`),
            // identified by the receiver expression as its own capture is.
            let classes: Vec<_> = match receiver {
                Some(receiver) => classes
                    .into_iter()
                    .map(|class| {
                        vlie_inference_context::utils::capture_at_expression(ctx, receiver, class)
                    })
                    .collect(),
                None => classes,
            };
            if let Some((site, result)) =
                vlie_inference_expressions::java_member_attribution::type_selection_among::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call, &classes)
            {
                return Some(finish_receiver_call::<crate::worklist_walk::WorklistWalk>(
                    ctx, call, site, result,
                ));
            }
        }
    }

    // Every array, type variable, captured variable and intersection has
    // `Object`'s members (JLS 4.3.2, 4.4, 10.7): a receiver none of the arms
    // above answered for asks them last, so a Java call with a receiver
    // never needs the enclosing scope to find `getClass()` or `equals`.
    if vlie_inference_context::utils::is_java(ctx)
        && let Some(InferTy::Resolved(recv_type)) = &receiver_ty
        && matches!(
            recv_type.kind(ctx.db),
            TypeKind::Array(_)
                | TypeKind::TypeParam { .. }
                | TypeKind::Captured { .. }
                | TypeKind::Intersection(_)
        )
        && let Some(object) =
            vlie_declaration_index::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Object")
    {
        let site = vlie_type_hierarchy::supertypes::erased_class_type(
            ctx.db,
            ctx.view,
            object,
            Nullability::NotNull,
        );
        if let Some(result) =
            lookup_receiver_method::<crate::worklist_walk::WorklistWalk>(ctx, call, site)
        {
            return Some(finish_receiver_call::<crate::worklist_walk::WorklistWalk>(
                ctx, call, site, result,
            ));
        }
    }

    // A lambda's implicit parameter is a local callable value, including
    // when an extension function type takes the receiver before the dot.
    let implicit_it = kotlin_caller
        .then(|| vlie_inference_type_lookup::implicit_parameter_context::implicit_it(ctx, expr_id))
        .flatten();
    let actual = match receiver_ty {
        Some(InferTy::Resolved(actual)) => Some(actual),
        _ => None,
    };
    let lexical_it = if kotlin_caller && actual.is_some() {
        vlie_inference_call_completion::implicit_parameter_candidates::call_candidates(ctx, expr_id)
    } else {
        Vec::new()
    };
    if let Some(actual) = actual {
        if let Some(candidate) = lexical_it.iter().find(|candidate| {
            candidate.applies::<crate::worklist_walk::WorklistWalk>(ctx, call, actual)
        }) && let Some(result) = candidate.invoke::<crate::worklist_walk::WorklistWalk>(
            ctx,
            call,
            actual,
            vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
        ) {
            return Some(result);
        }
    } else if receiver.is_none()
        && let Some(it) = implicit_it
        && let Some(result) =
            vlie_inference_call_completion::function_value_dispatch::implicit_it_call::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                call,
                it,
                None,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
            )
    {
        return Some(result);
    }
    let lexical_it_recovery = lexical_it.iter().find(|candidate| {
        candidate.is_recovery_candidate::<crate::worklist_walk::WorklistWalk>(ctx, expr_id)
    });

    // A bare call inside a builder lambda's body (`buildList { add(x) }`)
    // resolves against the lambda's own extension-function-type receiver
    // before falling to ordinary scope-based resolution, unless a local
    // declaration inside the lambda has the name.
    if receiver.is_none()
        && kotlin_caller
        && package_functions.is_empty()
        && let Some(result) =
            vlie_inference_expressions::literal_receiver_dispatch::on_literal_receiver::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                call,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
            )
    {
        return Some(result);
    }

    // Fallback: scope-based resolution.
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);

    // JLS §15.12.1: in **Java**, a call with an explicit receiver is searched in
    // the receiver's type and nowhere else. This scope-based tower is for the
    // receiverless form. Falling through to it binds the call to whatever
    // same-named method the enclosing scope happens to offer, and the wrong
    // binding is the real damage: hover, go-to-definition and the result type
    // all follow it, not just the diagnostic.
    //
    // Applied here only when the receiver's type is **unknown**, which is what
    // makes the fallback unambiguously wrong — there is no type left to search,
    // so the tower can only invent an answer:
    //
    // - lombok's `tb.isClass()` on an `org.eclipse.jdt` `TypeBinding` off the classpath
    //   bound `EclipseHandlerUtil`'s own static `isClass(EclipseNode)`, and
    //   J11001 reported that unrelated method's arity;
    // - vavr's `obj -> type.isAssignableFrom(obj.getClass())` reached
    //   `getClass` as an *inherited member of the enclosing class* and typed
    //   the call from `Predicates.this.getClass()`.
    //
    // The JLS rule is unconditional, so a receiver that resolves and lacks
    // the member doesn't reach the tower either: lombok's `type.isPrimitive()`
    // must not bind a static-imported `isPrimitive(JCTree)`. The receiver
    // shapes the tower used to mask, an array's `Object` members, an
    // unbounded type parameter's implicit `Object` bound and each arm of a
    // multi-bound one, are answered by the `Object` arm above, so any
    // resolved receiver is final here and a miss is reported below.
    //
    // Kotlin is excluded deliberately: an extension callable is declared
    // *outside* the receiver's type and found through exactly this tower, so
    // the scope walk is part of resolving an explicit-receiver call there
    // (`a to b` reaches `kotlin.TuplesKt.to` this way).
    let java_explicit_receiver = vlie_inference_context::utils::is_java(ctx)
        && receiver.is_some()
        && matches!(&receiver_ty, Some(InferTy::Resolved(t)) if matches!(
            t.kind(ctx.db),
            TypeKind::Error
                | TypeKind::Applied { .. }
                | TypeKind::Array(_)
                | TypeKind::TypeParam { .. }
                | TypeKind::Captured { .. }
                | TypeKind::Intersection(_)
                | TypeKind::Primitive(_)
        ));

    // A helper local class, Lombok's `@Helper`, lends its methods to the
    // unqualified calls after it in its block before any enclosing class's
    // (ADR-0688, REQ-1494).
    if receiver.is_none()
        && vlie_inference_context::utils::is_java(ctx)
        && let Some(result) = vlie_inference_expressions::processor_facts::helper_call::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr_id, method_name, args, type_args)
    {
        return Some(result);
    }

    // The callee of an invocation resolves in the method namespace (JLS
    // §6.5.7.1), so a same-named field neither matches nor hides a statically
    // imported method — see `resolve_callee_in_body`.
    let mut implicit_extension = None;
    let mut takes_call = true;
    // How the call reaches each Kotlin function among `candidates`.
    let mut reached =
        vlie_inference_candidate_preparation::bare_call_receiver_selection::Names::new();
    let candidates = if !package_functions.is_empty() {
        package_functions.clone()
    } else if java_explicit_receiver {
        Default::default()
    } else if kotlin_caller && let Some(InferTy::Resolved(actual)) = &receiver_ty {
        let (names, applicable) =
            vlie_inference_call_completion::extension_applicability::call_names_with_applicability::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, call, *actual, pass.fallback());
        takes_call = applicable;
        reached = names;
        vlie_inference_candidate_preparation::bare_call_receiver_selection::declarations(&reached)
    } else if kotlin_caller && receiver.is_none() {
        let callees = vlie_inference_call_completion::bare_call_applicability::callees::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, call);
        if let Some(result) =
            vlie_inference_expressions::property_call_dispatch::bare_java_property_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, call, &callees)
        {
            return Some(result);
        }
        if (!callees.applicable || callees.names.is_empty())
            && let Some(result) =
                vlie_inference_expressions::property_call_dispatch::deferred_member_property_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call)
        {
            return Some(result);
        }
        takes_call = callees.applicable;
        if pass == Pass::Declared && !takes_call {
            Default::default()
        } else {
            if let [callee] = &callees.names[..]
                && let ResolvedName::Type(class) = callee.name
            {
                return type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, class);
            }
            implicit_extension = callees.extended;
            reached = callees.names;
            vlie_inference_candidate_preparation::bare_call_receiver_selection::declarations(
                &reached,
            )
        }
    } else {
        vlie_type_hierarchy::qualified_anonymous::resolve_callee_in_body(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            method_name,
            &ctx.resolution_facts(),
        )
    };
    if kotlin_caller
        && package_functions.is_empty()
        && let Some(result) =
            vlie_inference_expressions::property_call_dispatch::extension_property_call::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                call,
                match receiver_ty {
                    Some(InferTy::Resolved(ty)) => Some(ty),
                    _ => None,
                },
                if takes_call { &candidates } else { &[] },
                true,
            )
    {
        return Some(result);
    }
    // K12004/K12008: when a Kotlin receiver call has a nullable receiver
    // outside `?.` and no applicable nullable-receiver extension answered it,
    // report the unsafe receiver only for a known callable. An absent name
    // on a nullable receiver does not establish an unsafe invocation.
    let report_nullable_receiver = |ctx: &mut InferenceContext<'db>, rt: &InferTy<'db>| {
        let Some(r) = receiver else { return };
        if is_synthetic_iterator_call(ctx, expr_id, method_name, args) {
            vlie_inference_invocation_checks::assignment_and_nullability_checks::check_iterator_on_nullable(ctx, r, rt);
        } else if is_synthetic_componentn_call(ctx, expr_id, method_name, args) {
            vlie_inference_invocation_checks::assignment_and_nullability_checks::check_component_on_nullable(ctx, r, rt);
        } else if is_infix_call_expr(ctx, expr_id) {
            vlie_inference_invocation_checks::assignment_and_nullability_checks::report_unsafe_infix_call(ctx, r, rt);
        } else if method_name == ConventionName::Invoke.as_str()
            && ctx.bwsm.source_map.member_name_in_body(&expr_id).is_none()
            && let InferTy::Resolved(callee) = rt
            && matches!(callee.kind(ctx.db), TypeKind::Function { .. })
            && !callee.has_error(ctx.db)
            && !callee.has_solver_state(ctx.db)
        {
            // An expression used directly as a callee, such as a function
            // result `f()()`, invokes the selected function value implicitly.
            vlie_inference_functional::function_value_checks::report_nullable_function(
                ctx, call, *callee,
            );
        } else {
            vlie_inference_invocation_checks::assignment_and_nullability_checks::report_unsafe_call(
                ctx, expr_id, r, rt,
            );
        }
    };
    if kotlin_caller && let Some(actual) = actual {
        if pass == Pass::Final
            && !takes_call
            && !candidates.is_empty()
            && let Some(candidate) = lexical_it_recovery
            && let Some(result) = candidate.invoke::<crate::worklist_walk::WorklistWalk>(
                ctx,
                call,
                actual,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
            )
        {
            return Some(result);
        }
        if let [name] = candidates.as_slice()
            && let Some(value) =
                vlie_inference_call_completion::extension_applicability::receiver_function_value(
                    ctx, call, name,
                )
            && let Some(result) =
                vlie_inference_call_completion::function_value_dispatch::extension_value_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call, Some(&value), actual, pass.fallback())
        {
            record_value_callee(ctx, expr_id, name);
            record_call_resolution(ctx, expr_id, name);
            record_dispatch_receiver(ctx, expr_id, name, None);
            return Some(result);
        }
    }
    // Lexical receiver-function recovery diagnoses its selected receiver.
    let nullable_recovery =
        pass == Pass::Final && unsafe_nullable_receiver && (!takes_call || candidates.is_empty());
    let reported_nullable = nullable_recovery
        && (!candidates.is_empty()
            || builtin_invoke_fallback.is_some()
            || is_synthetic_iterator_call(ctx, expr_id, method_name, args)
            || is_synthetic_componentn_call(ctx, expr_id, method_name, args));
    if reported_nullable && let Some(rt) = receiver_ty.as_ref() {
        report_nullable_receiver(ctx, rt);
    }
    // The function literals around the class this body belongs to give their
    // receivers' members where no nearer declaration has the name.
    if receiver.is_none() && kotlin_caller && candidates.is_empty() {
        let around = vlie_inference_receiver_lookup::receiver_scope::receivers_around_class(ctx);
        if let Some(result) = vlie_inference_expressions::literal_receiver_dispatch::on_receivers::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, call, around, pass.fallback())
        {
            return Some(result);
        }
    }
    // What follows recovers a call that nothing takes, which the final pass
    // does.
    if pass == Pass::Declared && candidates.is_empty() {
        return match receiver_ty {
            Some(InferTy::Resolved(actual)) => {
                vlie_inference_expressions::property_call_dispatch::implicit_member_value_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call, actual)
            }
            _ => None,
        };
    }
    // No declaration in scope takes the call either, so a member of a
    // function literal's receiver, the nearest of all, answers it as the
    // best effort.
    if receiver.is_none()
        && kotlin_caller
        && candidates.is_empty()
        && let Some(result) =
            vlie_inference_expressions::literal_receiver_dispatch::on_literal_receiver::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                call,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
            )
    {
        return Some(result);
    }
    // Resolve then flag (SPC-0600): a bare Kotlin callee that only its
    // visibility hides, such as another file's private top-level function,
    // is still the call's declaration. K04002 reports the access, and the
    // call resolves to it, as kotlinc's does.
    let candidates = if candidates.is_empty()
        && receiver.is_none()
        && !vlie_inference_context::utils::is_java(ctx)
    {
        let hidden = vlie_name_resolution::resolve_name_in_body_any(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            method_name,
            vlie_name_resolution::Namespace::Value,
            &ctx.resolution_facts(),
        );
        // A member extension that no implicit receiver fits is a miss of its
        // receiver, not of its name.
        let hidden = if hidden.is_empty() {
            vlie_inference_candidate_preparation::bare_call_receiver_selection::declarations(
                &vlie_inference_expression_disambiguation::member_extension_candidates::member_extensions(
                    ctx,
                    expr_id,
                    method_name,
                    &|_| true,
                ),
            )
        } else {
            hidden
        };
        match hidden.first() {
            Some(name) if let Some(kind) = unfit_extension(ctx, expr_id, name) => {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        kind,
                        ctx.expr_diagnostic_range(expr_id),
                        [smol_str::SmolStr::new(method_name)],
                    ));
                return Some(ctx.error_ty());
            }
            Some(ResolvedName::TopLevelFn { file, item_index }) => {
                vlie_inference_type_lookup::body_scope_type_lookup::check_top_level_visible(
                    ctx,
                    *file,
                    *item_index,
                    expr_id,
                );
                hidden
            }
            Some(
                ResolvedName::Member {
                    owner,
                    member_index,
                }
                | ResolvedName::Extension {
                    receiver: owner,
                    member_index,
                },
            ) => {
                vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible(
                        ctx,
                        *owner,
                        *member_index,
                        expr_id,
                    );
                hidden
            }
            _ => candidates,
        }
    } else {
        candidates
    };

    // A receiver whose own type is unknown cannot establish that the method is
    // missing either, so that case resolves to `Error` *silently* — reporting
    // J06005 would trade one invented fact for another, and the receiver
    // already carries the root-cause diagnostic. The declaration of a type
    // variable that is its own bound carries it for the variable and its
    // captures. A receiver that resolved and genuinely lacks the member falls
    // through to the ordinary report below.
    if java_explicit_receiver
        && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
        && match recv_t.capture_upper_bound(ctx.db).kind(ctx.db) {
            TypeKind::Error => true,
            TypeKind::TypeParam { owner, index } => {
                vlie_type_hierarchy::declared_bounds::bound_is_cyclic(
                    ctx.db, ctx.view, *owner, *index,
                )
            }
            _ => false,
        }
    {
        return Some(ctx.error_ty());
    }

    // No extension of the name is in scope, so a Kotlin receiver's member of
    // another arity answers the call after all, as the best effort its
    // first lookup refused. An enclosing class's own member of the name
    // takes no explicit receiver, so it is no extension: `super.f()` in an
    // override `f(x)` is the superclass's `f(x: Int = 5)`, not the
    // override itself. A local extension function or value is one when it
    // accepts the arguments.
    let extension_in_scope = (!unsafe_nullable_receiver || takes_call)
        && candidates.iter().any(|c| match c {
            ResolvedName::Local(binding) => {
                local_extension::<crate::worklist_walk::WorklistWalk>(ctx, *binding, call, None)
                    .is_some()
            }
            ResolvedName::Captured { .. } => {
                vlie_inference_candidate_preparation::bare_call_receiver_selection::candidate(
                    ctx,
                    expr_id,
                    &Reached::declared(c.clone()),
                )
                .is_some_and(|candidate| {
                    vlie_inference_call_completion::bare_call_applicability::takes_arguments::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, call, candidate)
                })
            }
            ResolvedName::Extension { .. } | ResolvedName::TopLevelFn { .. } => true,
            ResolvedName::Member { owner, .. } => {
                ctx.type_decl(*owner).is_kotlin_file_facade(ctx.db) || is_extension_function(ctx, c)
            }
            _ => false,
        });
    if kotlin_caller
        && candidates.is_empty()
        && let Some(InferTy::Resolved(actual)) = receiver_ty
        && let Some(result) =
            vlie_inference_expressions::property_call_dispatch::implicit_member_value_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, call, actual)
    {
        return Some(result);
    }
    // Demand-driven smart-cast failure for an unstable non-null property
    // receiver: ordinary applicable member, property, and extension lookup on
    // the declared receiver found no match. Try the tested subtype before
    // falling back to wrong-arity / best-effort recovery on the declared type
    // (`lookup_receiver_method`), so `if (p is Sub) p.f(1)` reports stability
    // even when `Base` declares `f()`.
    let (candidates, receiver_ty) = if !extension_in_scope
        && kotlin_caller
        && let Some(recv) = receiver
        && let Some(InferTy::Resolved(actual)) = &receiver_ty
        && let Some(test) = vlie_inference_call_selection::unstable_smartcast::take_receiver_test(
            ctx, recv, *actual,
        ) {
        let classes =
            vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, test.narrowed);
        let member = kotlin_call_on_classes::<crate::worklist_walk::WorklistWalk, _>(
            ctx,
            call,
            classes,
            vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
        )
        .map(|(site, result)| {
            finish_receiver_call::<crate::worklist_walk::WorklistWalk>(ctx, call, site, result)
        });
        if let Some(result) = member.or_else(|| {
            vlie_inference_expressions::property_call_dispatch::member_property_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, call, test.narrowed, CalledOn::Written)
        }) {
            ctx.in_progress.require_type_test(test);
            return Some(result);
        }
        let ext = vlie_inference_call_completion::extension_applicability::call_names::<
            crate::worklist_walk::WorklistWalk,
        >(
            ctx,
            call,
            test.narrowed,
            vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
        );
        if !ext.is_empty() {
            let narrowed = test.narrowed;
            ctx.in_progress.require_type_test(test);
            reached = ext;
            takes_call = true;
            (
                vlie_inference_candidate_preparation::bare_call_receiver_selection::declarations(
                    &reached,
                ),
                Some(InferTy::Resolved(narrowed)),
            )
        } else {
            ctx.in_progress.unstable_type_tests.insert(recv, test);
            (candidates, receiver_ty)
        }
    } else {
        (candidates, receiver_ty)
    };
    let extension_in_scope =
        extension_in_scope || ((!unsafe_nullable_receiver || takes_call) && !candidates.is_empty());

    // Prefer the member's recovery if it maps the arguments, or if no
    // extension maps them. Extension lookup supplies only mapped recovery
    // candidates for a function value's invoke.
    if let Some((invoke_selection, ret)) = &builtin_invoke_fallback
        && (candidates.is_empty() || (!takes_call && invoke_selection.has_mapped_candidate()))
    {
        vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_call_application::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr_id, method_name, invoke_selection, args, arg_tys);
        return Some(InferTy::Resolved(*ret));
    }

    if !extension_in_scope
        && kotlin_caller
        && let Some(recv) = &receiver_ty
        && let InferTy::Resolved(recv_type) = recv
        && let Some((site, result)) = {
            let classes =
                vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, *recv_type);
            kotlin_call_on_classes::<crate::worklist_walk::WorklistWalk, _>(
                ctx,
                call,
                classes,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
            )
        }
    {
        if nullable_recovery && !reported_nullable {
            report_nullable_receiver(ctx, recv);
        }
        maybe_emit_platform_coercion(ctx, expr_id, recv);
        return Some(finish_receiver_call::<crate::worklist_walk::WorklistWalk>(
            ctx, call, site, result,
        ));
    }

    if nullable_recovery
        && !extension_in_scope
        && let Some(InferTy::Resolved(recv_type)) = receiver_ty
        && let Some(result) =
            vlie_inference_expressions::property_call_dispatch::member_property_call::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                call,
                vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, recv_type),
                CalledOn::Written,
            )
    {
        if !reported_nullable {
            report_nullable_receiver(ctx, &InferTy::Resolved(recv_type));
        }
        return Some(result);
    }

    // A member that only the Java class of a mapped Kotlin type declares.
    if kotlin_caller {
        let receivers = match &receiver_ty {
            Some(InferTy::Resolved(ty)) => vec![*ty],
            Some(_) => Vec::new(),
            None if candidates.is_empty() => {
                vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id)
            }
            None => Vec::new(),
        };
        for own in receivers {
            if let Some(java) =
                vlie_inference_candidate_preparation::mapped_member_projection::java_receiver(
                    ctx,
                    own,
                    method_name,
                )
                && !vlie_inference_candidate_mapping::mapped_members::takes_shape(
                    ctx,
                    own,
                    &candidates,
                    expr_id,
                    args,
                )
                && let Some(result) =
                    lookup_receiver_method::<crate::worklist_walk::WorklistWalk>(ctx, call, java)
            {
                if nullable_recovery
                    && !reported_nullable
                    && let Some(rt) = receiver_ty.as_ref()
                {
                    report_nullable_receiver(ctx, rt);
                }
                return Some(finish_receiver_call::<crate::worklist_walk::WorklistWalk>(
                    ctx, call, java, result,
                ));
            }
        }
    }

    // Resolve then flag (SPC-0600), through a receiver: an extension that
    // only its visibility hides, such as another file's private one, is the
    // call's declaration when the receiver has no member of the name.
    // K04002 reports the access, as kotlinc's `INVISIBLE_REFERENCE` does.
    let candidates = match &receiver_ty {
        Some(InferTy::Resolved(actual)) if kotlin_caller && candidates.is_empty() => {
            let hidden = hidden_extensions_in_scope(ctx, expr_id, method_name, *actual);
            match hidden.first() {
                Some(ResolvedName::TopLevelFn { file, item_index }) => {
                    vlie_inference_type_lookup::body_scope_type_lookup::check_top_level_visible(
                        ctx,
                        *file,
                        *item_index,
                        expr_id,
                    );
                    hidden
                }
                Some(
                    ResolvedName::Member {
                        owner,
                        member_index,
                    }
                    | ResolvedName::Extension {
                        receiver: owner,
                        member_index,
                    },
                ) => {
                    vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible(
                        ctx,
                        *owner,
                        *member_index,
                        expr_id,
                    );
                    hidden
                }
                _ => candidates,
            }
        }
        _ => candidates,
    };

    if candidates.is_empty() {
        // K06006 (call form): `o.Nested()` constructs a nested class through an
        // instance receiver instead of the enclosing class name. The receiver is an
        // instance exactly when it is not a recorded static type reference; a static
        // `Outer.Nested()` is a legitimate construction and is left alone.
        if matches!(
            ctx.fim().language,
            vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
        ) && let Some(recv_expr) = receiver
            && !ctx.in_progress.is_type_name(recv_expr)
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && let TypeKind::Applied { base, .. } = recv_t.kind(ctx.db)
            && let Some(nested) = vlie_type_hierarchy::supertypes::nested_type_in(
                ctx.db,
                ctx.view,
                *base,
                method_name,
            )
        {
            // `outer.Inner()` creates an inner class on its instance.
            if is_kotlin_inner_class(ctx, nested) {
                return type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, nested);
            }
            let owner_ty = if recv_t.has_error(ctx.db) || recv_t.has_infer_var(ctx.db) {
                vlie_type_hierarchy::supertypes::erased_class_type(
                    ctx.db,
                    ctx.view,
                    *base,
                    Nullability::NotNull,
                )
            } else {
                *recv_t
            };
            if !owner_ty.has_error(ctx.db) && !owner_ty.has_infer_var(ctx.db) {
                let owner_label = ctx.type_printer().display_type(owner_ty);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KNestedClassViaInstance,
                        ctx.expr_diagnostic_range(expr_id),
                        [
                            smol_str::SmolStr::new(method_name),
                            smol_str::format_smolstr!("{owner_label}.{method_name}"),
                        ],
                    ));
            }
            return Some(ctx.error_ty());
        }
        // A call of the implicit parameter whose value takes no such call.
        if let Some(actual) = actual
            && let Some(candidate) = lexical_it_recovery
            && let Some(result) = candidate.invoke::<crate::worklist_walk::WorklistWalk>(
                ctx,
                call,
                actual,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
            )
        {
            return Some(result);
        }
        if receiver.is_none()
            && let Some(it) = implicit_it
            && let Some(result) =
                vlie_inference_call_completion::function_value_dispatch::implicit_it_call::<crate::worklist_walk::WorklistWalk>(
                    ctx,
                    call,
                    it,
                    None,
                    vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
                )
        {
            return Some(result);
        }
        if kotlin_caller
            && let Some(actual) = actual
            && let Some(name) = value_name_in_scope(ctx, expr_id, method_name)
            && is_lexical_function_value(ctx, &name)
            && let Some(value) = value_callee_type(ctx, expr_id, &name)
            && let Some(result) = vlie_inference_call_completion::function_value_dispatch::extension_value_call::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                call,
                Some(&value),
                actual,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
            )
        {
            record_value_callee(ctx, expr_id, &name);
            return Some(result);
        }
        // K14031/K14032 (use-site constructor-call resolution): a bare
        // (no-receiver) Kotlin call whose name is not a value anywhere in the
        // tower — the only shape a constructor call to a top-level/imported
        // class can take, since Kotlin has no `new` keyword to mark it
        // structurally. `resolve_name_in_body` above never surfaces
        // `ResolvedName::Type` for `Namespace::Value` (a class name is not a
        // value), so this is the first point the callee is re-resolved as a
        // type. A hit here is unambiguously a constructor-call use site: if it
        // were a real function/member/local, the `Namespace::Value` lookup
        // above would already have found it.
        if receiver.is_none()
            && matches!(
                ctx.fim().language,
                vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
            )
            && let Some(tid) =
                vlie_inference_type_lookup::body_scope_type_lookup::resolve_callable_name_as_type_id(
                    ctx,
                    method_name,
                    ctx.expr_position(expr_id),
                )
        {
            return type_class_call::<crate::worklist_walk::WorklistWalk>(ctx, call, tid);
        }
        // Java reports the terse `UnresolvedMethod` (J06005); Kotlin's use-site
        // unresolved reference is K06004, carrying the callee name for the hint.
        let kotlin = matches!(
            ctx.fim().language,
            vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
        );
        // The `iterator()` an enhanced `for` desugars to, and the `close()` a
        // `try`-with-resources does, find no method when the expression isn't
        // an `Iterable` or an array (JLS 14.14.2), or the resource no
        // `AutoCloseable` (JLS 14.20.3), each an error of its own that javac
        // reports at the expression.
        if !kotlin
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && args.is_empty()
            && ctx.expr_range(expr_id).is_empty()
        {
            let kind = match method_name {
                "iterator" => Some(vlie_diagnostics::DiagnosticKind::ForeachNotApplicable),
                "close" => Some(vlie_diagnostics::DiagnosticKind::ResourceNotAutoCloseable),
                _ => None,
            };
            let range = ctx.expr_diagnostic_range(expr_id);
            if let Some(kind) = kind
                && !range.is_empty()
            {
                if !recv_t.has_error(ctx.db) && !recv_t.has_infer_var(ctx.db) {
                    let found = ctx.type_printer().display_type(*recv_t);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            kind,
                            range,
                            [smol_str::SmolStr::new(&found)],
                        ));
                }
                return Some(ctx.error_ty());
            }
        }
        // A processor plugin's extension classes, Lombok's
        // `@ExtensionMethod`, give an instance call on a receiver whose type
        // lacks the method a static method taking the receiver first
        // (ADR-0687, REQ-1473).
        // A delegate field, Lombok's `@Delegate`, gives the receiver's class
        // the delegated type's methods (REQ-1474).
        // An unqualified call reaches the methods a delegate gives an
        // enclosing class as a call on `this` does (REQ-1495).
        if receiver.is_none()
            && !kotlin
            && let Some(class) =
                vlie_inference_expressions::processor_facts::delegating_enclosing_class(
                    ctx,
                    method_name,
                )
            && let Some(result) = vlie_inference_expressions::processor_facts::delegated_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, class, method_name, args, type_args)
        {
            return Some(result);
        }
        if java_explicit_receiver
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && let TypeKind::Applied { base, .. } = recv_t.kind(ctx.db)
            && let Some(result) = vlie_inference_expressions::processor_facts::delegated_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, *base, method_name, args, type_args)
        {
            return Some(result);
        }
        if java_explicit_receiver
            && let Some(recv) = receiver
            && !ctx.in_progress.is_type_name(recv)
            && let Some(result) = vlie_inference_expressions::processor_facts::extension_call::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                expr_id,
                recv,
                method_name,
                args,
                type_args,
                vlie_inference_expressions::processor_facts::ExtensionPass::AfterBase,
            )
        {
            return Some(result);
        }
        // A Kotlin receiver whose own type is unknown cannot establish that
        // the callee is missing, and it already carries the root-cause
        // diagnostic, as a Java receiver's does above.
        if kotlin
            && let Some(InferTy::Resolved(recv_t)) = &receiver_ty
            && matches!(recv_t.kind(ctx.db), TypeKind::Error)
        {
            return Some(ctx.error_ty());
        }
        // The companion takes no such call, so a static function of the class
        // the name is diagnoses its arguments, and a static value of the name
        // is one that can't be invoked.
        if let Some(class_ty) = static_scope
            && let Some(result) =
                static_miss::<crate::worklist_walk::WorklistWalk>(ctx, call, class_ty)
        {
            return Some(result);
        }
        // The name is a property's after all: one the call can't access, one
        // whose value can't be invoked, or one of unknown type, which leaves
        // the call's type unknown.
        if let Some(property) = property_of_receiver(ctx, receiver, &receiver_ty, method_name) {
            vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible(
                ctx,
                property.owner,
                property.member_index,
                expr_id,
            );
            let cast = vlie_inference_flow_attribution::smart_cast_application::member_callee_cast::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                expr_id,
                CalledOn::Written,
                (property.owner, property.member_index),
                property.ty,
            );
            if let Some(result) =
                vlie_inference_expressions::property_call_dispatch::invoke_member_callee::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call, cast)
            {
                return Some(result);
            }
            let callee_ty = InferTy::Resolved(property.ty);
            report_refused_value::<crate::worklist_walk::WorklistWalk>(ctx, call, &callee_ty);
            return Some(ctx.error_ty());
        }
        let mut recovery = None;
        let kind = match &receiver_ty {
            Some(InferTy::Resolved(recv_t)) if kotlin && is_written_receiver_call(ctx, expr_id) => {
                let miss = receiver_miss::<crate::worklist_walk::WorklistWalk>(
                    ctx,
                    expr_id,
                    method_name,
                    *recv_t,
                    ReceiverAccess::Call,
                );
                recovery = miss.recovered_result(ctx, call);
                miss.diagnostic()
            }
            _ if kotlin => vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
            _ => vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
        };
        // A synthetic (compiler-desugared or error-recovery) call carries no
        // real source range anywhere along its receiver chain — by this
        // codebase's own convention (see the `ctx.expr_range(..).is_empty()`
        // synthetic-call checks above), an empty range marks exactly that
        // case. Emitting a diagnostic there would violate `Diagnostic`'s own
        // invariant that every diagnostic points at real source text; skip
        // it rather than report a real-looking error on invisible text.
        let range = ctx.expr_diagnostic_range(expr_id);
        if !range.is_empty() {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    kind,
                    range,
                    [smol_str::SmolStr::new(method_name)],
                ));
        }
        return Some(recovery.unwrap_or_else(|| ctx.error_ty()));
    }

    // A package-qualified call can name both a classifier and functions.
    // Offer all of them to the same selection, just as a lexical level does.
    let mut candidates = candidates;
    if kotlin_caller
        && let Some(package) = package.as_deref()
        && let Some(class) =
            vlie_name_resolution::package_callable_class(ctx.db, ctx.file, package, method_name)
    {
        candidates.push(ResolvedName::Type(
            vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, class),
        ));
    }

    // Java selects in JLS 15.12.2 phases; Kotlin selects within the applicable
    // scope level. Typing and diagnostics consume the language's selection.
    let is_implicit_self =
        receiver.is_none() && implicit_extension.is_none() && package_functions.is_empty();
    let receiver_type = match &receiver_ty {
        Some(InferTy::Resolved(t)) => Some(*t),
        _ => implicit_extension,
    };
    let sole = vlie_inference_receiver_lookup::overload_inputs::sole_meaning(&candidates)
        .filter(|name| {
            !kotlin_caller
                || (pass == Pass::Final
                    && (takes_call || builtin_invoke_fallback.is_none())
                    && !matches!(name, ResolvedName::Type(_))
                    && !is_local_function_declaration(ctx, name)
                    && !(candidates.len() > 1
                        && matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })))
        })
        .cloned();
    // A Java call is diagnosed against its selection whatever the name
    // means; a Kotlin call whose name has one meaning needs none.
    let lists = |ctx: &InferenceContext<'db>| {
        if kotlin_caller {
            candidates
                .iter()
                .flat_map(|name| match *name {
                    ResolvedName::Type(class) => kotlin_constructors(
                        ctx,
                        class,
                        kotlin_constructor_outer(ctx, expr_id, class),
                    ),
                    _ if receiver_type.is_some() && !is_implicit_self => {
                        vlie_inference_candidate_preparation::extension_candidate::candidate(
                            ctx,
                            expr_id,
                            &Reached::among(&reached, name),
                        )
                        .map(|mut c| {
                            c.called_on = receiver_type;
                            c
                        })
                        .into_iter()
                        .collect()
                    }
                    _ => vlie_inference_candidate_mapping::bare_candidate_mapping::candidates_for_bare(
                        ctx,
                        expr_id,
                        &Reached::among(&reached, name),
                    ),
                })
                .collect()
        } else {
            vlie_inference_overload_applicability::overload_selection::candidate_param_lists(
                ctx,
                &candidates,
                is_implicit_self,
                receiver_type,
            )
        }
    };
    let witnesses = vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
        ctx,
        type_args,
        ctx.expr_position(expr_id),
    );
    let selection = (!kotlin_caller).then(|| {
        vlie_inference_context::state::CallSelection::of_candidates(
            ctx,
            lists(ctx),
            arg_tys,
            args,
            &witnesses,
        )
    });
    let kotlin_selection = (kotlin_caller && sole.is_none()).then(|| {
        vlie_inference_call_selection::kotlin_call_selection::KotlinSelection::of_candidates::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, lists(ctx), expr_id, arg_tys, args, &witnesses)
    });
    // When no function or ordinary constructor applies, a SAM constructor
    // or the classifier's object or companion invoke can still answer.
    if kotlin_selection
        .as_ref()
        .is_some_and(|selection| selection.applicable_candidate().is_none())
    {
        if let Some(class) = candidates.iter().find_map(|name| match *name {
            ResolvedName::Type(class)
                if classifier_fallback_applicable::<crate::worklist_walk::WorklistWalk>(
                    ctx, call, class,
                ) =>
            {
                Some(class)
            }
            _ => None,
        }) {
            return Some(
                infer_constructor_call::<crate::worklist_walk::WorklistWalk>(
                    ctx, call, class, None,
                ),
            );
        }
        if pass == Pass::Declared {
            return None;
        }
    }
    if let Some(selection) = &selection {
        selection.record_navigation_candidates(ctx, expr_id, candidates.iter().cloned());
    } else if let Some(selection) = &kotlin_selection {
        selection.record_navigation_candidates(
            ctx,
            expr_id,
            selection
                .candidates()
                .map(|candidate| candidate.name.clone()),
        );
    } else {
        ctx.in_progress.call_candidates.remove(&expr_id);
    }
    let selected_kotlin = kotlin_selection
        .as_ref()
        .and_then(|selection| selection.typed_candidate(args.len()))
        .cloned();
    let best = sole
        .or_else(|| {
            selection
                .as_ref()
                .and_then(|selection| selection.typed_candidate(args.len()))
                .map(|sig| sig.name.clone())
        })
        .or_else(|| selected_kotlin.as_ref().map(|sig| sig.name.clone()))
        .unwrap_or_else(|| candidates[0].clone());

    if kotlin_caller && let Some(selection) = &kotlin_selection {
        let selected = selection.typed_candidate(args.len());
        let constructor = match best {
            ResolvedName::Type(class) => Some(class),
            ResolvedName::Member { owner, .. }
                if selected.is_some_and(|candidate| {
                    candidate.method_name == vlie_item_tree::CONSTRUCTOR_NAME
                }) =>
            {
                Some(owner)
            }
            _ => None,
        };
        if let Some(class) = constructor {
            vlie_inference_call_selection::kotlin_call_diagnostics::kotlin_overload_ambiguity(
                ctx,
                expr_id,
                method_name,
                selection,
                arg_tys,
                receiver_type,
            );
            let constructor = selection.applicable_candidate();
            return Some(
                infer_constructor_call::<crate::worklist_walk::WorklistWalk>(
                    ctx,
                    call,
                    class,
                    constructor,
                ),
            );
        }
    }

    // J11001/J11002/J11003: diagnose a call that overload selection could not
    // satisfy (wrong arity, no applicable overload, or an argument type mismatch).
    // Java-only.
    let diagnosis = selection.as_ref().map(|selection| {
        vlie_inference_candidate_preparation::candidate_diagnostics::diagnose_call_application(
            ctx,
            expr_id,
            method_name,
            &candidates,
            selection,
            &vlie_inference_context::state::CallArguments {
                exprs: args,
                types: arg_tys,
            },
            None,
        )
    });
    let applicability = diagnosis.as_ref().map_or(
        vlie_inference_context::state::Applicability::Applies,
        |diagnosis| diagnosis.applicability,
    );
    // Missing members in an explicit or implicit receiver's hierarchy can
    // supply a callable of the name. A bare recovery extension also leaves
    // the other implicit receiver levels open.
    let incomplete_receiver = kotlin_caller
        && (receiver_type.is_some_and(|ty| {
            receiver.is_none_or(|r| !ctx.in_progress.is_type_name(r))
                && vlie_inference_receiver_lookup::receiver_bounds::has_incomplete_members(ctx, ty)
        }) || (receiver.is_none()
            && !takes_call
            && candidates
                .iter()
                .any(|name| is_extension_function(ctx, name))
            && vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id)
                .into_iter()
                .any(|ty| {
                    vlie_inference_receiver_lookup::receiver_bounds::has_incomplete_members(ctx, ty)
                })));
    // K11002-K11009: report argument mapping and applicability diagnostics
    // directly from KotlinSelection. When a receiver call refused Java
    // member(s) due to named arguments and no extension accepted the call's
    // argument mapping, report K11006 before extension-only mapping errors.
    if let Some(selection) = &kotlin_selection
        && !incomplete_receiver
        && !vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_refused_java_named_arguments(
            ctx,
            expr_id,
            method_name,
            selection,
            args,
        )
    {
        vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_call_application::<crate::worklist_walk::WorklistWalk>(
            ctx,
            expr_id,
            method_name,
            selection,
            args,
            arg_tys,
        );
    }
    // A receiver that's still an inference variable hasn't constrained
    // the extension overloads yet. Only a bare or package-qualified call
    // needs no receiver.
    if kotlin_caller
        && !incomplete_receiver
        && (is_implicit_self
            || !package_functions.is_empty()
            || receiver_type.is_some() && is_written_receiver_call(ctx, expr_id))
        && let Some(selection) = &kotlin_selection
    {
        vlie_inference_call_selection::kotlin_call_diagnostics::kotlin_overload_ambiguity(
            ctx,
            expr_id,
            method_name,
            selection,
            arg_tys,
            receiver_type,
        );
    }

    record_call_resolution(ctx, expr_id, &best);
    record_dispatch_receiver(
        ctx,
        expr_id,
        &best,
        receiver
            .filter(|r| !ctx.in_progress.is_type_name(*r))
            .and(receiver_type),
    );
    record_value_callee(ctx, expr_id, &best);

    if let (Some(r), Some(rt)) = (receiver, receiver_ty.as_ref())
        && !kotlin_selection
            .as_ref()
            .is_some_and(|selection| selection.applicable_candidate().is_none())
    {
        vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
            ctx,
            expr_id,
            r,
            rt,
            &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                resolved: &best,
                member_name: method_name,
                arity: args.len(),
                is_property: false,
            },
        );
    }

    if let Some(selection) = &kotlin_selection {
        check_ambiguous_context_argument(ctx, expr_id, selection.context_parameters(&best));
    }

    // Local functions overload each other, and a call that none of several
    // takes means no one of them.
    if receiver.is_none()
        && !takes_call
        && matches!(best, ResolvedName::Local(_))
        && ctx.bwsm.scopes.bindings_named(scope, method_name).count() > 1
    {
        return Some(ctx.error_ty());
    }

    // K12006: `g()` where the bare callee resolves to a local of nullable function
    // type is an implicit `invoke` on a nullable value.
    if receiver.is_none() {
        match best {
            ResolvedName::Local(b) => {
                vlie_inference_flow_attribution::smart_cast_invalidation::check_unsafe_implicit_invoke(
                    ctx, expr_id, ctx.func, b,
                );
            }
            ResolvedName::Captured { owner, binding } => {
                vlie_inference_flow_attribution::smart_cast_invalidation::check_unsafe_implicit_invoke(
                    ctx, expr_id, owner, binding,
                );
            }
            _ => {}
        }
    }

    // K06007: invoking a value that is not callable. The callee resolves to a
    // value (a local/parameter, or a property member) whose type provides no way
    // to be invoked — it is not a function type and neither it, its supertypes, nor
    // an in-scope extension declares an `invoke` operator. Full callability
    // analysis, so it fires on any such type (`Int`, `String`, a user class …) and
    // never on a type that could be invoked. Kotlin only.
    if matches!(
        ctx.fim().language,
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
    ) {
        let callee_ty = value_callee_type(ctx, expr_id, &best);
        if let ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } = best
            && let Some(on) = CalledOn::found_in_scope(ctx, &best)
            && let Some(InferTy::Resolved(declared)) = callee_ty
        {
            let cast = vlie_inference_flow_attribution::smart_cast_application::member_callee_cast::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, on, (owner, member_index), declared);
            if let Some(result) =
                vlie_inference_expressions::property_call_dispatch::invoke_member_callee::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call, cast)
            {
                return Some(result);
            }
            let declared_ty = InferTy::Resolved(declared);
            report_refused_value::<crate::worklist_walk::WorklistWalk>(ctx, call, &declared_ty);
            return Some(ctx.error_ty());
        }
        // Calling a value of a function type gives the function's result.
        if let Some(InferTy::Resolved(callee)) = &callee_ty
            && let TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } = callee.kind(ctx.db)
        {
            let function = selected_kotlin
                .filter(|function| function.name == best)
                .or_else(|| {
                    lists(ctx).into_iter().find(|function| {
                        vlie_inference_call_completion::bare_call_applicability::takes_arguments::<
                            crate::worklist_walk::WorklistWalk,
                        >(ctx, call, function.clone())
                    })
                });
            return Some(match function {
                Some(function) => {
                    type_value_call::<crate::worklist_walk::WorklistWalk>(ctx, call, &function)
                }
                None => {
                    if !is_local_function_declaration(ctx, &best) {
                        vlie_inference_call_completion::function_value_dispatch::diagnose_function_value_arity::<
                            crate::worklist_walk::WorklistWalk,
                        >(ctx, call, *callee);
                    }
                    vlie_inference_call_completion::function_value_dispatch::settle_function_value_args::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, args, *receiver, params);
                    InferTy::Resolved(*ret)
                }
            });
        }
        if let Some(InferTy::Resolved(callee)) = callee_ty
            && let Some(result) =
                vlie_inference_call_completion::function_value_dispatch::value_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, call, callee)
        {
            return Some(result);
        }
        // The value's own type is no call's result.
        if let Some(callee_ty) = callee_ty {
            report_refused_value::<crate::worklist_walk::WorklistWalk>(ctx, call, &callee_ty);
            return Some(ctx.error_ty());
        }
    }

    check_self_recursion(ctx, expr_id, &best);

    // An unchecked invocation infers its type arguments from its arguments
    // alone, the target taking only the erased result (JLS 18.5.2.1).
    let unchecked =
        vlie_inference_context::utils::is_java(ctx) && is_unchecked_invocation(ctx, expr_id, &best);
    if unchecked {
        ctx.push_expected(Expected::Nothing);
    }
    // The name of a lone member extension says nothing of its dispatch
    // receiver, which lookup chose.
    let selected_kotlin = selected_kotlin.filter(|sig| sig.name == best).or_else(|| {
        let best = Reached::among(&reached, &best);
        best.is_dispatched()
            .then(|| {
                vlie_inference_candidate_preparation::extension_candidate::candidate(
                    ctx, expr_id, &best,
                )
            })
            .flatten()
    });
    let result = infer_call_result::<crate::worklist_walk::WorklistWalk>(
        ctx,
        call,
        &vlie_inference_call_completion::call_result_completion::ResultReceiver {
            expr: receiver,
            inferred: &receiver_ty,
            resolved: receiver_type,
        },
        &best,
        selected_kotlin,
        applicability,
    );
    if unchecked {
        ctx.pop_expected();
    }
    if let Some(diagnosis) = &diagnosis {
        diagnosis.check_typed(ctx, args, Some(&result));
    }
    let typed = match erased_invocation_type(ctx, expr_id, &best, receiver_type, &result) {
        Some(erased) => InferTy::Resolved(erased),
        None => result,
    };
    Some(match &selection {
        Some(selection) => selection.invocation_type(ctx, typed),
        None => typed,
    })
}

/// Re-type `arg_id` against `target` in place, recording re-typed leaf arm
/// types for reference conditionals (`Expr::If`).
pub fn retype_poly_argument_in_place<'db>(
    ctx: &mut InferenceContext<'db>,
    arg_id: ExprId<'db>,
    target: Type<'db>,
) -> Option<Type<'db>> {
    if matches!(ctx.bwsm.body.exprs[arg_id], Expr::If { .. }) {
        let arms = reference_conditional_arms(ctx, arg_id)?;
        let mut checker = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view);
        for (arm, standalone) in arms {
            let ty = if is_poly_argument(ctx, arm) {
                if let Some(retyped) = retype_poly_argument_in_place(ctx, arm, target) {
                    if !matches!(ctx.bwsm.body.exprs[arm], Expr::If { .. }) {
                        record_retyped_poly_arg(ctx, arm, retyped);
                    }
                    retyped
                } else {
                    standalone
                }
            } else {
                standalone
            };
            if !checker.is_assignable(ty, target) {
                return Some(ty);
            }
        }
        return Some(target);
    }
    if let Expr::NewAnonymous {
        anonymous_type_id,
        args,
        ..
    } = &ctx.bwsm.body.exprs[arg_id]
        && vlie_type_hierarchy::supertypes::is_diamond_anonymous(ctx.db, *anonymous_type_id)
    {
        let (anonymous_type_id, args) = (*anonymous_type_id, args.clone());
        let created =
            vlie_type_hierarchy::supertypes::anonymous_class_superclass(ctx.db, anonymous_type_id)
                .or_else(|| {
                    vlie_type_hierarchy::supertypes::anonymous_class_interface(
                        ctx.db,
                        anonymous_type_id,
                    )
                })?;
        ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
        let inferred = infer_anonymous_diamond::<crate::worklist_walk::WorklistWalk>(
            ctx, arg_id, created, &args,
        );
        ctx.pop_expected();
        if let Some(AnonymousDiamond::Supertype(supertype)) = inferred {
            if let vlie_salsa::DeclOrigin::Anonymous { anon_index, .. } =
                anonymous_type_id.origin(ctx.db)
            {
                ctx.in_progress
                    .anonymous_supertypes
                    .insert(anon_index, supertype.with_nullability_stripped(ctx.db));
            }
            return Some(supertype);
        }
        return None;
    }
    if let Expr::New {
        type_ref,
        args,
        outer,
        diamond: true,
        ..
    } = &ctx.bwsm.body.exprs[arg_id]
    {
        let (type_ref, args, outer) = (type_ref.clone(), args.clone(), *outer);
        let outer_ty = outer.and_then(|o| match ctx.expr_ty(o) {
            InferTy::Resolved(t) => Some(t),
            _ => None,
        });
        ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
        let ty = vlie_inference_expressions::expression_lookup::resolve_new_expr_type::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, arg_id, &type_ref, &args, outer_ty, true);
        ctx.pop_expected();
        if let TypeKind::Applied { base, .. } = ty.kind(ctx.db)
            && let Some(erased) = erased_unchecked_diamond::<crate::worklist_walk::WorklistWalk>(
                ctx, arg_id, *base, &args,
            )
        {
            return Some(erased);
        }
        return Some(ty);
    }
    let Expr::Call {
        receiver,
        method_name,
        args,
        type_args,
        ..
    } = &ctx.bwsm.body.exprs[arg_id]
    else {
        return None;
    };
    let (receiver, method_name, args, type_args) = (
        *receiver,
        method_name.clone(),
        args.clone(),
        type_args.clone(),
    );
    // The candidate's captures belong to the invocation being checked, so
    // the argument's own solve keeps them (ADR-0541); what this re-typing
    // records for the argument is put back, so none is ever recorded.
    let recorded = ctx.recorded_ty(arg_id);
    let keep_before = std::mem::replace(&mut ctx.keep_target_captures, true);
    ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
    // A range or an index expression lowered to a call is an operator's.
    let operator =
        vlie_inference_receiver_lookup::intrinsic_operator_shapes::lowered_convention(ctx, arg_id);
    let ty = match (operator, receiver) {
        (Some(convention), Some(receiver)) => {
            vlie_inference_expressions::operator_attribution::infer_operator_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, arg_id, receiver, convention, &args)
            .unwrap_or_else(|| ctx.error_ty())
        }
        _ => infer_call_combine(ctx, arg_id, receiver, &method_name, &args, &type_args),
    };
    ctx.pop_expected();
    ctx.keep_target_captures = keep_before;
    if let InferTy::Resolved(t) = ty
        && t.has_transient_capture(ctx.db)
    {
        ctx.in_progress.record_expr(arg_id, recorded);
    }
    match ty {
        InferTy::Resolved(t) => Some(t),
        _ => None,
    }
}
