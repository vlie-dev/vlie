// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks delegate-receiver constraints and conventional property operator contracts.

use vlie_hir_queries::ExprId;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{DelegateConstraint, InferenceContext};
use vlie_type_relations::SubtypeChecker;

use vlie_inference_call_selection::delegate_operator_selection::lookup_operator;
/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by [`super::iteration_and_component_conventions`] for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
use vlie_inference_member_attribution::delegate_receiver_constraints::probe_delegate_receiver_ty;
use vlie_inference_member_attribution::delegate_receiver_constraints::record_delegate_constraints;
use vlie_inference_member_attribution::delegate_receiver_constraints::this_ref_type;
use vlie_inference_receiver_lookup::delegate_operator_contracts::DelegateContractKinds;
use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;
use vlie_inference_receiver_lookup::delegate_operator_contracts::kproperty_star_type;
use vlie_inference_receiver_lookup::delegate_operator_contracts::push_ambiguity_error;
use vlie_inference_receiver_lookup::delegate_operator_contracts::push_contract_error;
use vlie_inference_receiver_lookup::delegate_operator_contracts::record_delegate_operators;
use vlie_inference_receiver_lookup::delegate_operator_contracts::shares_delegate_constraints;

/// Validate a delegated property's `by <expr>` against the delegate operator
/// contract and return the type to bind the property to. `kinds` selects which
/// cards the contract violations are reported under — the local or
/// top-level codes, or the class-level (member) ones.
///
/// `delegate_expr` must already be typed (`ctx.expr_ty` resolvable). Returns
/// `None` when the delegate's own type does not resolve (soundness bottom — the
/// contract cannot be checked without a concrete receiver type, so this stays
/// silent rather than guessing) or when `provideDelegate`/`getValue` resolution
/// could not determine a return type; the caller falls back to the property's
/// declared type (if any) or an error type.
///
/// A `getValue` whose result isn't of the `declared` type is reported where
/// no type argument is left to infer: kotlinc infers a generic delegate
/// together with the property's type.
pub fn check_delegate_contract<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    delegate_expr: ExprId<'db>,
    is_mutable: bool,
    declared: Option<&InferTy<'db>>,
    kinds: DelegateContractKinds,
    is_property: bool,
) -> Option<InferTy<'db>> {
    // A literal is a delegate too, of its default type.
    let delegate_ty = ctx.expr_ty(delegate_expr);
    let delegate_type =
        vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &delegate_ty);
    if matches!(
        delegate_type.kind(ctx.db),
        TypeKind::Error | TypeKind::InferVar { .. } | TypeKind::Never
    ) {
        return None;
    }
    let range = ctx.expr_diagnostic_range(delegate_expr);
    // A body typed again keeps only its last selection.
    ctx.delegate_operators.remove(&delegate_expr);
    // `thisRef` and `property`: the instance a property is read through, or
    // `null` for one with none, and the property itself. `Nothing` stands for
    // the latter, so that it rules out no overload.
    let this_ref = is_property
        .then(|| this_ref_type(ctx))
        .flatten()
        .unwrap_or_else(|| Type::new_never(ctx.db, Nullability::Nullable));
    let property = Type::new_never(ctx.db, Nullability::NotNull);
    // `provideDelegate(thisRef, property): OperatorDelegate`, if present and
    // applicable, redirects `getValue`/`setValue` resolution to its return
    // type instead of the delegate expression's own type.
    let provide_args = [this_ref, property];
    let provided = lookup_operator::<Walk>(
        ctx,
        delegate_expr,
        delegate_type,
        "provideDelegate",
        &provide_args,
    );
    let accessors = match provided {
        OperatorLookup::Found(InferTy::Resolved(provided), functions, false, pairs) => {
            record_delegate_operators(ctx, delegate_expr, functions);
            record_delegate_constraints(ctx, delegate_expr, pairs);
            match provided.kind(ctx.db) {
                TypeKind::Error | TypeKind::InferVar { .. } | TypeKind::Never => return None,
                _ => provided,
            }
        }
        // kotlinc takes the delegate itself where `provideDelegate` doesn't
        // resolve, lacks the `operator` modifier, or is ambiguous.
        _ => delegate_type,
    };

    let get_ty = match lookup_operator::<Walk>(
        ctx,
        delegate_expr,
        accessors,
        "getValue",
        &[this_ref, property],
    ) {
        OperatorLookup::Missing => {
            push_contract_error(ctx, kinds.missing, range, &["getValue"]);
            None
        }
        OperatorLookup::NoneApplicable | OperatorLookup::Found(_, _, true, _) => {
            push_contract_error(ctx, kinds.none_applicable, range, &["getValue"]);
            None
        }
        OperatorLookup::Ambiguous => {
            push_ambiguity_error(ctx, range, "getValue");
            None
        }
        OperatorLookup::Found(ty, functions, false, pairs) => {
            record_delegate_operators(ctx, delegate_expr, functions);
            let applicable = !pairs.is_empty();
            record_delegate_constraints(ctx, delegate_expr, pairs);
            if applicable
                && shares_delegate_constraints(ctx, delegate_expr)
                && let (InferTy::Resolved(actual), Some(InferTy::Resolved(expected))) =
                    (&ty, declared)
            {
                vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected(
                    ctx,
                    delegate_expr,
                    *actual,
                    *expected,
                    None,
                );
            }
            Some(ty)
        }
    };

    let monomorphic = |ty: &Type<'db>| {
        matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
            if vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).is_empty())
    };
    if let (Some(result), Some(InferTy::Resolved(declared))) = (&get_ty, declared)
        && let result = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, result)
        && let comparison = if [delegate_type, accessors, result, *declared]
            .iter()
            .all(monomorphic)
        {
            Some(result)
        } else if !shares_delegate_constraints(ctx, delegate_expr)
            && vlie_inference_context::utils::type_contains_any_postponed(ctx, result)
            && !declared.has_solver_state(ctx.db)
        {
            // A non-resolvable delegate expression has no delegate candidate
            // to join. Its getter must fit the declared type through the open
            // variables' declared bounds, before body constraints fix them.
            Some(vlie_inference_context::utils::replace_infer_vars(
                ctx.db,
                result,
                &|id, _| {
                    let bounds: Vec<_> = ctx
                        .pcla
                        .bounds(id)
                        .filter(|bound| {
                            bound.source.is_from_declared_bound()
                                && !bound.ty.has_solver_state(ctx.db)
                        })
                        .map(|bound| bound.ty)
                        .collect();
                    match bounds.as_slice() {
                        [] => vlie_type_views::kotlin_view::top_class(ctx.db, ctx.view)
                            .with_top_nullability(ctx.db, Nullability::Nullable),
                        [bound] => *bound,
                        _ => Type::new(
                            ctx.db,
                            TypeKind::Intersection(bounds.into_boxed_slice()),
                            Nullability::NotNull,
                        ),
                    }
                },
            ))
        } else {
            None
        }
        && let Some(comparison) = comparison
        && !comparison.has_infer_var(ctx.db)
        && !declared.has_infer_var(ctx.db)
        && vlie_type_views::kotlin_view::type_is_known_for_comparison(ctx.db, comparison)
        && vlie_type_views::kotlin_view::type_is_known_for_comparison(ctx.db, *declared)
        && !SubtypeChecker::new(ctx.db, ctx.view).is_assignable(comparison, *declared)
    {
        let printer = ctx.type_printer();
        let (found, wanted) = (
            printer.display_type(comparison),
            printer.display_type(*declared),
        );
        push_contract_error(ctx, kinds.return_type_mismatch, range, &[&found, &wanted]);
    }

    if is_mutable {
        let value = declared.or(get_ty.as_ref()).map_or_else(
            || Type::new_error(ctx.db),
            |ty| vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, ty),
        );
        let set_args = [this_ref, property, value];
        match lookup_operator::<Walk>(ctx, delegate_expr, accessors, "setValue", &set_args) {
            OperatorLookup::Missing => {
                push_contract_error(ctx, kinds.missing, range, &["setValue"]);
            }
            OperatorLookup::NoneApplicable | OperatorLookup::Found(_, _, true, _) => {
                push_contract_error(ctx, kinds.none_applicable, range, &["setValue"]);
            }
            OperatorLookup::Ambiguous => {
                push_ambiguity_error(ctx, range, "setValue");
            }
            OperatorLookup::Found(_, functions, false, pairs) => {
                record_delegate_operators(ctx, delegate_expr, functions);
                record_delegate_constraints(ctx, delegate_expr, pairs);
            }
        }
    }

    get_ty
}

/// Prepare the directional result constraint of the selected delegate getter
/// against the written property type. Factory inference substitutes the
/// getter's result through the candidate's actual return type, so the
/// property supplies an upper bound rather than an invariant factory type.
pub fn prepare_delegate_constraint<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    delegate_expr: ExprId<'db>,
    declared: Option<&InferTy<'db>>,
    is_property: bool,
) -> Option<()> {
    ctx.delegate_constraints.remove(&delegate_expr);
    let call_expr = ctx.bwsm.body.unannotated(delegate_expr)?;
    ctx.delegate_constraints.remove(&call_expr);
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let Some(InferTy::Resolved(decl)) = declared else {
        return None;
    };
    if decl.has_error(ctx.db) {
        return None;
    }
    let vlie_hir_queries::Expr::Call { receiver, .. } = &ctx.bwsm.body.exprs[call_expr] else {
        return None;
    };
    let receiver_ty = match *receiver {
        None => None,
        Some(recv_expr) => {
            let Some(receiver_ty) = probe_delegate_receiver_ty(ctx, recv_expr) else {
                // The normal call walk has not typed a receiver whose type
                // cannot be probed. Keep the written property type until
                // that walk has evaluated the receiver.
                ctx.delegate_constraints.insert(
                    call_expr,
                    DelegateConstraint::Pending {
                        property_type: *decl,
                        is_property,
                    },
                );
                return None;
            };
            Some(receiver_ty)
        }
    };
    resolve_delegate_constraint::<Walk>(ctx, call_expr, receiver_ty.as_ref(), *decl, is_property)
}

/// Complete a delayed delegate constraint once the normal Kotlin call walk
/// has typed the receiver, before it chooses any argument targets.
pub fn complete_pending_delegate_constraint<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call_expr: ExprId<'db>,
) {
    let Some(DelegateConstraint::Pending {
        property_type,
        is_property,
    }) = ctx.delegate_constraints.get(&call_expr).copied()
    else {
        return;
    };
    ctx.delegate_constraints.remove(&call_expr);
    let vlie_hir_queries::Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[call_expr]
    else {
        return;
    };
    let receiver_ty = ctx.access_receiver_ty(call_expr, receiver);
    let _ = resolve_delegate_constraint::<Walk>(
        ctx,
        call_expr,
        Some(&receiver_ty),
        property_type,
        is_property,
    );
}

fn resolve_delegate_constraint<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call_expr: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    property_type: Type<'db>,
    is_property: bool,
) -> Option<()> {
    let vlie_hir_queries::Expr::Call {
        method_name, args, ..
    } = &ctx.bwsm.body.exprs[call_expr]
    else {
        return None;
    };
    let candidates =
        match vlie_inference_call_completion::invocation_and_lambda_attribution::call_candidates::<
            Walk,
        >(ctx, call_expr, receiver_ty, method_name.as_str(), args, &[])
        {
            vlie_inference_context::state::CallCandidates::Functions(list)
            | vlie_inference_context::state::CallCandidates::Extensions(list) => list,
            vlie_inference_context::state::CallCandidates::SamConstructor(_)
            | vlie_inference_context::state::CallCandidates::Inaccessible(_) => return None,
        };
    if candidates.is_empty() {
        return None;
    }
    let matching: Vec<_> = candidates
        .iter()
        .filter(|c| c.takes_arity(args.len()))
        .collect();
    let pool: Vec<_> = if matching.is_empty() {
        candidates.iter().collect()
    } else {
        matching
    };
    let mut return_base: Option<TypeId<'db>> = None;
    for c in pool {
        let ret = c.result.probe();
        let TypeKind::Applied { base, args, .. } = ret.kind(ctx.db) else {
            return None;
        };
        if args.is_empty() {
            return None;
        }
        match return_base {
            None => return_base = Some(*base),
            Some(prev) if prev == *base => {}
            Some(_) => return None,
        }
    }
    let base = return_base?;
    let param_count = vlie_hir_queries::class_type_params(ctx.db, ctx.view, base).len();
    if param_count == 0 {
        return None;
    }
    let identity =
        vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, base);
    let this_ref = is_property
        .then(|| this_ref_type(ctx))
        .flatten()
        .unwrap_or_else(|| Type::new_never(ctx.db, Nullability::Nullable));
    let property =
        kproperty_star_type(ctx).unwrap_or_else(|| Type::new_never(ctx.db, Nullability::NotNull));
    let effective_delegate = match lookup_operator::<Walk>(
        ctx,
        call_expr,
        identity,
        "provideDelegate",
        &[this_ref, property],
    ) {
        OperatorLookup::Found(InferTy::Resolved(provided), _, false, pairs)
            if !provided.has_error(ctx.db) && !pairs.is_empty() =>
        {
            provided
        }
        _ => identity,
    };
    let OperatorLookup::Found(InferTy::Resolved(get_ret), _, false, pairs) = lookup_operator::<Walk>(
        ctx,
        call_expr,
        effective_delegate,
        "getValue",
        &[this_ref, property],
    ) else {
        return None;
    };
    if pairs.is_empty() || !get_ret.mentions_type_param_of(ctx.db, base) {
        return None;
    }
    ctx.delegate_constraints.insert(
        call_expr,
        DelegateConstraint::Resolved {
            base,
            getter_result: get_ret,
            property_type,
        },
    );
    Some(())
}
