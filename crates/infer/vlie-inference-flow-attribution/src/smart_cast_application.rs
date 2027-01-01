// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applies retained narrowing facts to local and member reads at an expression.

use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc};
use vlie_inference_candidate_preparation::candidate_preparation::value_callee_type;
use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_candidate_preparation::value_member_lookup::local_property_instability;
use vlie_inference_type_lookup::body_scope_type_lookup::member_property_stability;
/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner;
use vlie_inference_type_attribution::member_type_projection::CalleeCast;
use vlie_inference_type_attribution::member_type_projection::note_smart_cast;
use vlie_inference_type_attribution::member_type_projection::record_local_smartcast;

/// The demand on a local read is the same when the local is captured by a
/// class member. A binding representing a property gets property stability.
pub fn apply_local_smartcast<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    base: Type<'db>,
    narrowed: Type<'db>,
) -> Type<'db> {
    if narrowed != base
        && !vlie_inference_context::utils::is_java(ctx)
        && let Some(kind) = local_property_instability(ctx, owner, binding, expr_id)
    {
        let name = if owner == ctx.func {
            ctx.bwsm.body.bindings[binding].name.clone()
        } else {
            vlie_hir_queries::function_body(ctx.db, owner).body.bindings[binding]
                .name
                .clone()
        };
        let stability =
            vlie_inference_contract_attribution_kotlin::narrow_places::ChainStability::Unstable {
                kind,
                property_name: name,
            };
        return match apply_member_smartcast::<Walk, _>(
            ctx,
            expr_id,
            InferTy::Resolved(base),
            |_| stability,
        ) {
            InferTy::Resolved(ty) => ty,
            _ => base,
        };
    }
    record_local_smartcast(ctx, expr_id, owner, binding, base, narrowed);
    narrowed
}

/// Apply smart-cast narrowing and stability reporting for a member or
/// qualified property read, computing `stability` only after confirming the
/// read is a Kotlin non-assignment with an active narrowing that changes `base`.
pub fn apply_member_smartcast<
    'db,
    Walk: vlie_inference_context::ExprWalk<'db>,
    F: FnOnce(
        &InferenceContext<'db>,
    ) -> vlie_inference_contract_attribution_kotlin::narrow_places::ChainStability,
>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    base: InferTy<'db>,
    stability: F,
) -> InferTy<'db> {
    use vlie_inference_contract_attribution_kotlin::narrow_places::ChainStability;
    // The target of an assignment is written, not read, so no narrowing
    // applies to it.
    if vlie_inference_context::utils::is_java(ctx) || ctx.is_assignment_target(expr_id) {
        return base;
    }
    let InferTy::Resolved(t) = base else {
        return base;
    };
    ctx.smart_casts.remove(&expr_id);
    ctx.property_receivers.remove(&expr_id);
    let Some(target) =
        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<Walk>(
            ctx, expr_id,
        )
    else {
        return base;
    };
    if ctx.refinements.narrows_receivers()
        && let vlie_inference_flow_facts::NarrowTarget::Property { receiver, .. } = &target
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
                if vlie_inference_context::utils::has_unprintable_type(ctx.db, narrowed) {
                    return base;
                }
                let display = ctx.type_printer().display_type(narrowed);
                let report = vlie_diagnostics::Diagnostic::with_args(
                    kind,
                    ctx.expr_diagnostic_range(expr_id),
                    [smol_str::SmolStr::new(&display), property_name],
                );
                ctx.in_progress.unstable_type_tests.insert(
                    expr_id,
                    vlie_inference_context::context::UnstableTypeTest {
                        narrowed,
                        demands: smallvec::smallvec![
                            vlie_inference_context::context::SmartcastDemand::Member(
                                vlie_inference_context::context::UnstableSmartcast {
                                    declared: t,
                                    report,
                                },
                            )
                        ],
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
            if !vlie_inference_context::utils::has_unprintable_type(ctx.db, narrowed) {
                let display = ctx.type_printer().display_type(narrowed);
                let report = vlie_diagnostics::Diagnostic::with_args(
                    kind,
                    ctx.expr_diagnostic_range(expr_id),
                    [smol_str::SmolStr::new(&display), property_name],
                );
                ctx.in_progress.unstable_smartcasts.insert(
                    expr_id,
                    vlie_inference_context::context::UnstableSmartcast {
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
/// [`vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target`] keys by the same receiver, including when
/// `this` has a label, and `a.x` or `a.b.x`, which it keys by a receiver
/// chain. Any untrackable receiver leaves the read at its declared type, as
/// does the target of an assignment, which is written.
pub fn field_smartcast<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    field_name: &str,
    owner: TypeId<'db>,
    member_index: u32,
    base: Type<'db>,
) -> Type<'db> {
    if vlie_inference_context::utils::is_java(ctx) || ctx.is_assignment_target(expr_id) {
        return base;
    }
    match apply_member_smartcast::<Walk, _>(ctx, expr_id, InferTy::Resolved(base), |ctx| {
        let name = smol_str::SmolStr::new(field_name);
        vlie_inference_contract_attribution_kotlin::narrow_places::receiver_chain_stability::<Walk>(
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

/// Compute the smart-cast type and any deferred stability diagnostic for the
/// member property `(owner, member_index)` of `on` invoked as a value at `call`
/// (`f()`, `this.f()`, or `a.f()`).
pub fn member_callee_cast<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    on: vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn<'db>,
    (owner, member_index): (TypeId<'db>, u32),
    declared: Type<'db>,
) -> CalleeCast<'db> {
    use vlie_inference_contract_attribution_kotlin::narrow_places::ChainStability;
    let unchanged = CalleeCast {
        declared,
        ty: declared,
        unstable_report: None,
    };
    if vlie_inference_context::utils::is_java(ctx) {
        return unchanged;
    }
    let narrowed = member_callee_type::<Walk>(ctx, call, on, declared);
    if narrowed == declared {
        return unchanged;
    }
    let callee_name = match &ctx.bwsm.body.exprs[call] {
        Expr::Call { method_name, .. } => method_name.clone(),
        _ => SmolStr::default(),
    };
    let stability =
        match (on, &ctx.bwsm.body.exprs[call]) {
            (
                vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn::Written,
                Expr::Call {
                    receiver: Some(recv),
                    ..
                },
            ) => {
                vlie_inference_contract_attribution_kotlin::narrow_places::receiver_chain_stability::<
                    Walk,
                >(ctx, *recv, owner, member_index, &callee_name)
            }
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
            let unstable_report = (!vlie_inference_context::utils::has_unprintable_type(
                ctx.db, narrowed,
            ))
            .then(|| {
                let display = ctx.type_printer().display_type(narrowed);
                let range = ctx.expr_diagnostic_range(call);
                vlie_diagnostics::Diagnostic::with_args(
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

/// The type of a member property of `on`, declared as `declared`, under the
/// smart casts that hold where `call` calls its value.
pub fn member_callee_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    on: vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn<'db>,
    declared: Type<'db>,
) -> Type<'db> {
    vlie_inference_contract_attribution_kotlin::narrow_places::callee_narrow_target::<Walk>(
        ctx, call, on,
    )
    .map_or(declared, |target| ctx.callee_type(call, &target, declared))
}

/// K17001–K17004: apply a smart cast to an unqualified member-property read, or
/// report that it is impossible. Called for a `ResolvedName::Member`
/// single-segment path, and narrows one with an active narrowing guard. When the property is stable the narrowed type is returned
/// (the smart cast); when it is unstable the reason-specific `EK17xx` code is
/// emitted and the narrowed type is still returned best-effort so downstream
/// typing continues.
pub fn member_smartcast<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &SmolStr,
    (owner, receiver): (TypeId<'db>, Type<'db>),
    member_index: u32,
    base: InferTy<'db>,
) -> InferTy<'db> {
    apply_member_smartcast::<Walk, _>(ctx, expr_id, base, |ctx| {
        match member_property_stability(ctx, owner, member_index, receiver) {
            Some(Ok(())) => {
                vlie_inference_contract_attribution_kotlin::narrow_places::ChainStability::Stable {
                    is_kotlin_property: true,
                }
            }
            Some(Err(kind)) => {
                vlie_inference_contract_attribution_kotlin::narrow_places::ChainStability::Unstable {
                    kind,
                    property_name: name.clone(),
                }
            }
            None => {
                vlie_inference_contract_attribution_kotlin::narrow_places::ChainStability::Stable {
                    is_kotlin_property: false,
                }
            }
        }
    })
}

/// The type at which `call` calls the value `best`, under the smart casts of
/// the call site. [`value_callee_type`] leaves a property at its declared type,
/// for the selection that checks whether its smart cast is stable.
pub fn called_value_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    best: &ResolvedName<'db>,
) -> Option<InferTy<'db>> {
    let ty = value_callee_type(ctx, call, best)?;
    Some(match (CalledOn::found_in_scope(ctx, best), ty) {
        (Some(on), InferTy::Resolved(declared)) if !vlie_inference_context::utils::is_java(ctx) => {
            InferTy::Resolved(member_callee_type::<Walk>(ctx, call, on, declared))
        }
        (_, ty) => ty,
    })
}

/// A name with no structural candidate can still denote a nominal value
/// whose invoke operator is resolved by the value-call path. An `invoke` of
/// its own that doesn't take the call is no such operator: only one that isn't
/// known is.
///
/// An incomplete member closure cannot establish applicability in the
/// Kotlin scope tower. The value remains available in the recovery search.
pub fn unmapped_value_can_invoke<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    called_value_type::<Walk>(ctx, expr, name).is_none_or(|ty| match ty {
        InferTy::Resolved(value) => {
            vlie_inference_functional::function_value_checks::may_have_unknown_invoke(ctx, value)
        }
        literal => {
            !vlie_inference_candidate_preparation::candidate_preparation::value_not_invokable(
                ctx, expr, &literal,
            )
        }
    })
}
