// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invalidates smart casts on assignment, loop entry and escaping writes.

use vlie_hir_queries::{Expr, ExprId, ReturnScope};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};
use vlie_type_relations::functional::is_kotlin_function_type;

use vlie_inference_context::context::{Expected, InferenceContext, LambdaReturnFrame};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
use vlie_inference_context::utils::is_java;
use vlie_inference_type_attribution::operand_attribution::narrowings_of;

/// Record that `target`, which now holds the value of `value`, shares what is
/// known of the place `value` reads, when that place is stable.
pub fn alias_assigned<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    target: &NarrowTarget<'db>,
    value: ExprId<'db>,
) {
    let read = vlie_inference_flow_facts::place_read(&ctx.bwsm.body, value);
    if !vlie_inference_contract_attribution_kotlin::narrow_places::is_stable_sink::<Walk>(
        ctx, value,
    ) {
        return;
    }
    let Some(source) =
        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<Walk>(
            ctx, read,
        )
    else {
        return;
    };
    if !matches!(
        target,
        NarrowTarget::Local(_) | NarrowTarget::Captured { .. }
    ) || vlie_inference_contract_attribution_kotlin::narrow_places::root_binding(ctx, target)
        .is_some_and(|(owner, binding)| {
            vlie_inference_candidate_preparation::value_member_lookup::local_property_instability(
                ctx, owner, binding, value,
            )
            .is_some()
        })
        || source.is_within(target)
        || vlie_inference_contract_attribution_kotlin::narrow_places::identity_unstable(
            ctx, read, &source,
        )
    {
        return;
    }
    ctx.refinements.alias(target, &source);
}

/// K12006 / K17006: an implicit `invoke` (`g()`) on a value of nullable
/// function type, including an explicit Kotlin function class.
///
/// The callee is a bare name that resolves to a local binding (`binding`).
/// `Expr::Call` has no separate callee `ExprId` for a bare call, so this is the
/// only site that narrows/checks the callee's stability — the ordinary local
/// read checks in `apply_local_smartcast` never run for it, matching
/// kotlinc's FIR treating `SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER` as
/// a distinct factory from plain-read `SMARTCAST_IMPOSSIBLE`.
///
/// - If the flow-narrowed type is still `Nullable`, invoking it implicitly is
///   unsafe outright: K12006 (`g?.invoke()`/`g!!()` required).
/// - If reaching a non-null function type requires narrowing a binding
///   with candidate closure writes, defer its stability check to fixup
///   (K17006).
/// - Otherwise the call is sound; no diagnostic.
pub fn check_unsafe_implicit_invoke<'db>(
    ctx: &mut InferenceContext<'db>,
    call_expr: ExprId<'db>,
    owner: vlie_hir_queries::FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) {
    if is_java(ctx) {
        return;
    }
    let (base, target) = if owner == ctx.func {
        let Some(InferTy::Resolved(base)) = ctx.binding_types.get(&binding) else {
            return;
        };
        (
            *base,
            vlie_inference_flow_facts::NarrowTarget::Local(binding),
        )
    } else {
        let Some(base) = vlie_inference_type_attribution::class_facts::captured_declared_type(
            ctx, owner, binding,
        ) else {
            return;
        };
        (
            base,
            vlie_inference_flow_facts::NarrowTarget::Captured { owner, binding },
        )
    };
    let narrowed = ctx.callee_type(call_expr, &target, base);
    if !is_kotlin_function_type(
        ctx.db,
        narrowed.with_top_nullability(ctx.db, Nullability::NotNull),
    ) {
        return;
    }
    if narrowed.nullability(ctx.db) == Nullability::Nullable {
        if vlie_inference_context::utils::has_unprintable_type(ctx.db, narrowed) {
            return;
        }
        let display = ctx.type_printer().display_type(narrowed);
        let range = ctx.expr_diagnostic_range(call_expr);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KUnsafeImplicitInvokeCall,
                range,
                [smol_str::SmolStr::new(&display)],
            ));
        return;
    }
    if narrowed != base
        && let Some(kind) =
            vlie_inference_candidate_preparation::value_member_lookup::local_property_instability(
                ctx, owner, binding, call_expr,
            )
    {
        if !vlie_inference_context::utils::has_unprintable_type(ctx.db, narrowed) {
            let display = ctx.type_printer().display_type(narrowed);
            let name = if owner == ctx.func {
                ctx.bwsm.body.bindings[binding].name.clone()
            } else {
                vlie_hir_queries::function_body(ctx.db, owner).body.bindings[binding]
                    .name
                    .clone()
            };
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    kind,
                    ctx.expr_diagnostic_range(call_expr),
                    [smol_str::SmolStr::new(&display), name],
                ));
        }
        ctx.smart_casts.remove(&call_expr);
        return;
    }
    if !is_kotlin_function_type(ctx.db, base) && ctx.has_capture_candidates(owner, binding)
    {
        let read = vlie_inference_context::refinements::LocalRead {
            body: ctx.func,
            expr: call_expr,
            scope: ctx.bwsm.scopes.scope_of(call_expr),
            at: ctx.expr_diagnostic_range(call_expr).start(),
            narrowed: Some(narrowed),
        };
        ctx.in_progress.pending_local_smartcasts.insert(
            call_expr,
            vlie_inference_context::context::PendingLocalSmartcast {
                read_expr: call_expr,
                owner,
                binding,
                read,
                kind:
                    vlie_diagnostics::DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver,
                declared: base,
                narrowed,
                recorded_smart_cast: ctx.smart_casts.contains(&call_expr),
                suppress_diagnostic: false,
            },
        );
    }
}

/// Drop facts about targets a back edge or exceptional exit may have changed.
pub fn clear_assigned_narrowings<'db>(ctx: &mut InferenceContext<'db>, body: ExprId<'db>) {
    for target in vlie_inference_context::refinements::collect_assigned_targets(ctx, body) {
        ctx.refinements.clear_target(&target);
    }
}

/// Clear the facts a later iteration may change before typing a loop.
pub fn clear_loop_narrowings<'db>(ctx: &mut InferenceContext<'db>, body: ExprId<'db>) {
    if is_java(ctx) {
        clear_assigned_narrowings(ctx, body);
    } else {
        for target in vlie_inference_context::refinements::collect_loop_assigned_targets(ctx, body)
        {
            ctx.refinements.clear_target(&target);
        }
    }
}

/// Clear narrowings for target.
pub fn clear_narrowings_for_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
) {
    if let Some(key) =
        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<Walk>(
            ctx, target,
        )
    {
        ctx.refinements.clear_target(&key);
    }
}

/// Whether the single extension candidate `extension` accepts a nullable
/// receiver of type `actual` (including nullability of its declared receiver
/// or type-parameter bounds).
pub fn extension_accepts_nullable_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    extension: &vlie_inference_overload_applicability::receiver_reachability::Reached<'db>,
    actual: Type<'db>,
) -> bool {
    let site = extension.site(ctx);
    if let Some(function) =
        vlie_inference_context::state::Candidate::extension_function(ctx, extension, site)
    {
        return vlie_inference_candidate_preparation::delegate_extension_probe::extension_result(
            ctx, &function, actual,
        )
        .is_some();
    }
    if let Some((receiver_ref, imports)) =
        vlie_inference_receiver_lookup::call_site::declared_extension_receiver(ctx, extension)
    {
        let imports = imports.as_deref().unwrap_or(ctx.fim());
        let declared =
            vlie_inference_context::context::resolve_type_ref_impl(ctx.db, imports, &receiver_ref);
        return !matches!(declared.kind(ctx.db), TypeKind::Error)
            && vlie_inference_overload_applicability::delegate_receiver_solving::solve_receiver(
                ctx, declared, None, actual,
            )
            .is_some();
    }
    if let Some(InferTy::Resolved(value_ty)) =
        vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(
            ctx, expr, extension,
        )
        && let TypeKind::Function {
            receiver: Some(ext_recv),
            ..
        } = value_ty.kind(ctx.db)
    {
        return vlie_inference_overload_applicability::delegate_receiver_solving::solve_receiver(
            ctx, *ext_recv, None, actual,
        )
        .is_some();
    }
    false
}

/// Account for possible writes of an escaping callback at its call site.
/// A selected call lets capture stability judge a local's candidate facts;
/// an unresolved call must conservatively forget them as well. A member
/// property write, or a read through a reassigned local, loses its facts.
pub fn invalidate_callback_writes<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    body: ExprId<'db>,
) {
    let selected = ctx
        .in_progress
        .call_resolutions
        .get(call)
        .is_some_and(Option::is_some)
        || ctx
            .in_progress
            .path_resolutions
            .get(call)
            .is_some_and(|name| !matches!(name, vlie_name_resolution::ResolvedName::Error))
        || ctx.in_progress.invocations.contains_key(&call);
    for target in vlie_inference_context::refinements::collect_assigned_targets(ctx, body) {
        let captured = match target {
            NarrowTarget::Local(binding) => ctx.has_capture_candidates(ctx.func, binding),
            NarrowTarget::Captured { owner, binding } => ctx.has_capture_candidates(owner, binding),
            _ => false,
        };
        if selected && captured {
            ctx.refinements.clear_dependent_targets(&target);
        } else {
            ctx.refinements.clear_target(&target);
        }
    }
}

/// Record value-derived dataflow implications on a Kotlin local variable
/// from its initializer (matching K2's `exitVariableInitialization` rules):
/// - An untyped local initialized from a stable place (`val a = x`) aliases
///   that place so null checks and type tests on `a` narrow `x`.
/// - An immutable `val` initialized from a condition (`val ok = x != null`),
///   safe call (`val n = cid?.name`), safe cast (`val s = x as? Sub`), or
///   contract call carries those facts until any implicated target is written.
/// - A local `var` does not carry Boolean condition implications.
pub fn record_local_implications<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    init: ExprId<'db>,
    has_explicit_type: bool,
    is_mutable: bool,
) {
    let self_target = NarrowTarget::Local(binding);
    let mut imp = vlie_inference_flow_facts::VariableImplications::default();
    let keep_other = |facts: &mut Vec<(NarrowTarget<'db>, Narrowing<'db>)>| {
        facts.retain(|(t, _)| *t != self_target);
    };

    if let Some(target) =
        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target::<Walk>(
            ctx, init,
        )
    {
        if target == self_target || ctx.refinements.is_alias(&self_target) {
            // An alias reads the representative's value implications directly.
            return;
        }
        if !is_mutable && let Some(other_imp) = ctx.refinements.implications_for(&target) {
            imp = other_imp.clone();
        }
        if !is_mutable && let Some(contract) = ctx.call_contract_narrowings.get(&init) {
            imp.on_true.extend(contract.on_true.iter().cloned());
            imp.on_false.extend(contract.on_false.iter().cloned());
            imp.on_not_null.extend(contract.on_not_null.iter().cloned());
            imp.on_null.extend(contract.on_null.iter().cloned());
        }
    } else if !is_mutable || ctx.refinements.is_alias(&self_target) {
        if !is_mutable {
            let (pos, neg) = narrowings_of::<Walk>(ctx, init);
            imp.on_true = pos;
            imp.on_false = neg;
        }
        imp.on_not_null = crate::refinements_facts::non_null_facts::<Walk>(ctx, init);
        if has_explicit_type
            && let Expr::SafeCall { call, .. } = ctx.bwsm.body.exprs[init]
            && let Some(selector) =
                vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target::<Walk>(
                    ctx, call,
                )
        {
            imp.on_not_null.retain(|(place, _)| place != &selector);
        }
        if let Some(contract) = ctx.call_contract_narrowings.get(&init) {
            imp.on_null.extend(contract.on_null.iter().cloned());
        }
    }

    keep_other(&mut imp.on_true);
    keep_other(&mut imp.on_false);
    keep_other(&mut imp.on_not_null);
    keep_other(&mut imp.on_null);
    if !imp.is_empty() {
        ctx.refinements.record_implications(binding, imp);
    }
}

/// Record what data flow rules out for the subject of the Kotlin `when`
/// `when_expr`, which needs no branch for it from the language version that
/// has data-flow-based exhaustiveness.
pub fn record_ruled_out<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    when_expr: ExprId<'db>,
    subject: ExprId<'db>,
) {
    ctx.ruled_out.remove(&when_expr);
    ctx.ruled_out_locals.remove(&when_expr);
    if crate::when_facts::is_subjectless(ctx, subject)
        || !vlie_inference_contract_attribution_kotlin::narrow_places::is_stable_sink::<Walk>(
            ctx, subject,
        )
    {
        return;
    }
    let read = vlie_inference_flow_facts::place_read(&ctx.bwsm.body, subject);
    let Some(target) =
        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<Walk>(
            ctx, read,
        )
    else {
        return;
    };
    let exclusions = ctx.refinements.exclusions(&target);
    if exclusions.is_empty()
        || !vlie_salsa::resolve_target_versions(ctx.db, ctx.file)
            .kotlin_feature_enabled("DataFlowBasedExhaustiveness")
    {
        return;
    }
    // Which closures run in place is known once the body is walked. Any
    // write can store an excluded value, so the read needs the variable's
    // identity, not only its type.
    let representative = ctx.refinements.representative(&target);
    let mut candidates = smallvec::SmallVec::new();
    for place in [&target, &representative] {
        if let Some((owner, binding)) =
            vlie_inference_contract_attribution_kotlin::narrow_places::root_binding(ctx, place)
            && ctx.has_capture_candidates(owner, binding)
            && !candidates
                .iter()
                .any(|&(old_owner, old_binding, _)| old_owner == owner && old_binding == binding)
        {
            let read = vlie_inference_context::refinements::LocalRead {
                body: ctx.func,
                expr: subject,
                scope: ctx.bwsm.scopes.scope_of(subject),
                at: ctx.expr_diagnostic_range(subject).start(),
                narrowed: None,
            };
            candidates.push((owner, binding, read));
        }
    }
    if !candidates.is_empty() {
        ctx.ruled_out_locals.insert(when_expr, candidates);
    }
    ctx.ruled_out
        .insert(when_expr, exclusions.into_boxed_slice());
}

/// Save the facts available on entry and collect local returns for this body.
pub fn begin_lambda_body<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
    in_place: Option<vlie_binary_declarations::InvocationKind>,
    target: Expected<'db>,
) {
    if in_place == Some(vlie_binary_declarations::InvocationKind::AtLeastOnce)
        || (ctx.in_place_closures.contains(&lambda) && in_place.is_none())
    {
        clear_assigned_narrowings(ctx, body);
    }
    if ctx.in_place_closures.contains(&lambda) {
        ctx.refinements.record_invocation(lambda);
    }
    ctx.refinements.defer_continuation();
    ctx.refinements.enter_callable();
    let scope = if vlie_inference_context::utils::is_java(ctx) {
        ReturnScope::JavaLambda
    } else {
        ctx.bwsm
            .kotlin_return_scope(lambda, ctx.implicit_lambda_labels.get(&lambda))
    };
    ctx.lambda_return_frames.push(LambdaReturnFrame {
        lambda,
        scope,
        target,
        invocation: in_place,
        return_exits: Vec::new(),
        returns: Vec::new(),
    });
}
