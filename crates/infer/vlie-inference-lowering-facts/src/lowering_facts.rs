// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opt-in per-body lowering facts extraction.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_hir_queries::{DefKind, Expr, ExprId, SparseMap};
use vlie_inference_context::context::{ground, member_def_id, substitute_owner_type_params};
use vlie_inference_context::state::{
    BodyLoweringFacts, Coercion, CoercionKind, LoweringFactsInput, LoweringInvocation,
    LoweringLambdaReceiver, LoweringReferenceSite,
};
use vlie_inference_context::utils::substitute_solved_infer_vars;
use vlie_salsa::Db;
use vlie_type_model::{Type, TypeKind};

use crate::coercions::{
    classify_value_coercions, is_eligible_coercion_pair, is_valid_sam_target,
};

/// Extract grounded [`BodyLoweringFacts`] and validated coercions from the
/// inference tables collected during a single body walk.
pub fn extract_lowering_facts<'db>(input: LoweringFactsInput<'_, 'db>) -> BodyLoweringFacts<'db> {
    let LoweringFactsInput {
        db,
        file,
        view,
        sam_rule,
        body,
        expr_types,
        solved_postponed,
        members,
        method_type_args,
        java_invocations,
        kotlin_invocations,
        intrinsic_signatures,
        polymorphic_cast_targets,
        assignment_targets,
        functional_targets,
        lambda_targets,
        reference_sites,
        raw_method_ref_qualifiers,
        kotlin_callable_refs,
        kotlin_reference_sites,
        lambda_receiver_scopes,
        implicit_lambda_labels,
        captured_mutable_locals,
        valid_conversions,
        call_arg_targets,
        operator_targets,
        sam_conversions,
        smart_casts,
        smart_cast_declared_types,
        contextual_integer_types,
        discarded_lambda_values,
    } = input;

    let is_java = !sam_rule.is_kotlin();
    let unit_ty = if is_java {
        Type::new_unit(db)
    } else {
        vlie_type_views::kotlin_view::unit_type(db, view)
    };
    let expr_type_at = |expr: ExprId<'db>| {
        expr_types
            .get(expr.into_raw().into_u32() as usize)
            .copied()
            .flatten()
    };
    let ground_opt = |ty: Type<'db>, label: &str| {
        let ty = substitute_solved_infer_vars(db, ty, solved_postponed);
        // A selected invocation checks arguments with its live captures.
        // Once the facts leave the body, publish the same projection or
        // approximation as the attributed callback type. Java retains
        // captures that belong to source expressions.
        let ty = if is_java {
            vlie_inference_type_lookup::body_scope_type_lookup::project_invocation_captures(
                db, view, ty,
            )
        } else if ty.has_transient_capture(db) {
            vlie_inference_constraints_kotlin::approximate_exit_captures(db, view, ty)
        } else {
            ty
        };
        ground(db, ty, label)
    };

    // 1. Invocations & varargs shapes (Java + Kotlin, including constructors).
    let mut inv_entries: Vec<(ExprId<'db>, LoweringInvocation<'db>)> = Vec::new();
    let mut seen_inv_exprs = FxHashSet::default();
    let mut coercion_entries: Vec<(ExprId<'db>, Coercion<'db>)> = Vec::new();

    for (call_expr, inv) in java_invocations {
        seen_inv_exprs.insert(call_expr);
        let member = member_def_id(
            db,
            file,
            members,
            inv.member.0,
            inv.member.1,
            DefKind::Function,
        );
        let solved_for_call = method_type_args.get(call_expr);
        let subst_method = |ty: Type<'db>| {
            let ty = if let Some(tp_owner) = inv.method_type_params
                && let Some(solved) = solved_for_call
                && solved.owner == tp_owner
            {
                substitute_owner_type_params(db, tp_owner, ty, &solved.args, None)
            } else {
                ty
            };
            ground_opt(ty, "an invocation type")
        };
        let vararg_element = inv.vararg_element.map(subst_method);
        let mut unchecked_args: Vec<(ExprId<'db>, Type<'db>)> = inv
            .unchecked_args
            .into_iter()
            .map(|(arg_expr, param_ty)| {
                let target_ty = subst_method(param_ty);
                if let Some(from_ty) = expr_type_at(arg_expr)
                    && is_eligible_coercion_pair(db, from_ty, target_ty)
                {
                    coercion_entries.push((
                        arg_expr,
                        Coercion {
                            kind: CoercionKind::UncheckedErasure,
                            from: from_ty,
                            to: target_ty,
                        },
                    ));
                }
                (arg_expr, target_ty)
            })
            .collect();
        unchecked_args.sort_unstable_by_key(|(expr, _)| expr.into_raw().into_u32());
        unchecked_args.dedup_by_key(|(expr, _)| *expr);
        let polymorphic_cast_target = polymorphic_cast_targets
            .get(&call_expr)
            .copied()
            .map(|ty| ground_opt(ty, "a polymorphic cast target"));
        inv_entries.push((
            call_expr,
            LoweringInvocation {
                member,
                polymorphic_signature: inv.polymorphic_signature,
                vararg_element,
                unchecked_args: unchecked_args.into_boxed_slice(),
                unchecked_bound: inv.unchecked_bound,
                polymorphic_cast_target,
                signature_parameters: inv
                    .signature_parameters
                    .map(|params| params.iter().copied().map(subst_method).collect()),
                signature_result: inv.signature_result.map(subst_method),
                extension_receiver: None,
                suspend: false,
            },
        ));
    }

    let unfinished_calls: FxHashSet<_> = kotlin_invocations
        .iter()
        .filter_map(|(&call, fact)| {
            (fact.awaits_completion && method_type_args.get(call).is_none()).then_some(call)
        })
        .collect();
    for (call_expr, fact) in kotlin_invocations {
        if unfinished_calls.contains(&call_expr) {
            continue;
        }
        if !seen_inv_exprs.insert(call_expr) {
            continue;
        }
        let member = if fact.is_constructor {
            member_def_id(
                db,
                file,
                members,
                fact.member.0,
                fact.member.1,
                DefKind::Constructor,
            )
        } else {
            member_def_id(
                db,
                file,
                members,
                fact.member.0,
                fact.member.1,
                DefKind::Function,
            )
        };
        let solved_for_call = method_type_args.get(call_expr);
        let vararg_element = fact.vararg_element.map(|ty| {
            let ty = if let Some(solved) = solved_for_call {
                substitute_owner_type_params(db, solved.owner, ty, &solved.args, None)
            } else {
                ty
            };
            ground_opt(ty, "a Kotlin vararg type")
        });
        let ground_signature = |ty: Type<'db>| {
            let ty = if let Some(solved) = solved_for_call {
                substitute_owner_type_params(db, solved.owner, ty, &solved.args, None)
            } else {
                ty
            };
            ground_opt(ty, "a selected Kotlin signature type")
        };
        inv_entries.push((
            call_expr,
            LoweringInvocation {
                member,
                polymorphic_signature: false,
                vararg_element,
                unchecked_args: Box::new([]),
                unchecked_bound: false,
                polymorphic_cast_target: None,
                signature_parameters: fact
                    .signature_parameters
                    .map(|params| params.iter().copied().map(ground_signature).collect()),
                signature_result: fact.signature_result.map(ground_signature),
                extension_receiver: fact.extension_receiver.map(ground_signature),
                suspend: fact.suspend,
            },
        ));
    }
    let invocations = SparseMap::from_entries(inv_entries);
    let intrinsic_signatures = SparseMap::from_entries(
        intrinsic_signatures
            .into_iter()
            .map(|(expr, ty)| (expr, ground_opt(ty, "an intrinsic signature")))
            .collect(),
    );

    // 2. Assignment, functional (SAM-only), and lambda targets.
    let assignment_targets = SparseMap::from_entries(
        assignment_targets
            .into_iter()
            .map(|(expr, ty)| (expr, ground_opt(ty, "an assignment target")))
            .collect(),
    );
    let functional_targets = SparseMap::from_entries(
        functional_targets
            .into_iter()
            .filter_map(|(expr, ty)| {
                let grounded = ground_opt(ty, "a functional target");
                is_valid_sam_target(db, view, grounded, sam_rule).then_some((expr, grounded))
            })
            .collect(),
    );
    let lambda_targets = SparseMap::from_entries(
        lambda_targets
            .into_iter()
            .map(|(expr, ty)| (expr, ground_opt(ty, "a lambda target")))
            .collect(),
    );

    // 3. Reference sites (Java method refs + Kotlin callable refs).
    let mut ref_entries: Vec<(ExprId<'db>, LoweringReferenceSite<'db>)> = Vec::new();
    let mut seen_refs = FxHashSet::default();
    for (expr, site) in reference_sites {
        seen_refs.insert(expr);
        let raw_qualifier = raw_method_ref_qualifiers
            .get(&expr)
            .copied()
            .unwrap_or(false);
        let kt_meta = kotlin_callable_refs.get(&expr).copied();
        ref_entries.push((
            expr,
            LoweringReferenceSite {
                qualifier_type: Some(ground_opt(site.qualifier, "a reference site qualifier")),
                bound: site.bound,
                name: site.name,
                raw_qualifier,
                kotlin_adapted: kt_meta.is_some_and(|m| m.adapted),
                kotlin_property_mutable: kt_meta.and_then(|m| m.property_mutable),
            },
        ));
    }
    for (expr, (qualifier, bound, name)) in kotlin_reference_sites {
        if !seen_refs.insert(expr) {
            continue;
        }
        let kt_meta = kotlin_callable_refs.get(&expr).copied();
        let qualifier_type = qualifier.map(|q| ground_opt(q, "a Kotlin reference qualifier"));
        ref_entries.push((
            expr,
            LoweringReferenceSite {
                qualifier_type,
                bound,
                name,
                raw_qualifier: false,
                kotlin_adapted: kt_meta.is_some_and(|m| m.adapted),
                kotlin_property_mutable: kt_meta.and_then(|m| m.property_mutable),
            },
        ));
    }
    for (expr, meta) in kotlin_callable_refs {
        if !seen_refs.insert(expr) {
            continue;
        }
        let (bound, name, qualifier_type) = match &body.exprs[expr] {
            Expr::MethodRef {
                receiver,
                method_name,
                ..
            } => (
                receiver.is_some(),
                method_name.clone(),
                receiver
                    .and_then(expr_type_at)
                    .map(|q| ground_opt(q, "a Kotlin reference qualifier")),
            ),
            _ => (false, SmolStr::default(), None),
        };
        ref_entries.push((
            expr,
            LoweringReferenceSite {
                qualifier_type,
                bound,
                name,
                raw_qualifier: false,
                kotlin_adapted: meta.adapted,
                kotlin_property_mutable: meta.property_mutable,
            },
        ));
    }
    let reference_sites = SparseMap::from_entries(ref_entries);

    // 4. Lambda receiver scopes (retaining `lambda` ExprId, type, label).
    let lambda_receiver_scopes = SparseMap::from_entries(
        lambda_receiver_scopes
            .iter()
            .filter_map(|(scope, literal)| {
                let ty = substitute_solved_infer_vars(db, literal.ty, solved_postponed);
                let ty = if !is_java && ty.has_transient_capture(db) {
                    vlie_inference_constraints_kotlin::approximate_exit_captures(db, view, ty)
                } else {
                    ty
                };
                if ty.has_solver_state(db) {
                    return None;
                }
                let label = match body.exprs[literal.lambda] {
                    Expr::Lambda {
                        label: Some(written),
                        ..
                    } => Some(body.labels[written].name.clone()),
                    _ => implicit_lambda_labels.get(&literal.lambda).cloned(),
                };
                Some((
                    *scope,
                    LoweringLambdaReceiver {
                        lambda: literal.lambda,
                        ty,
                        label,
                    },
                ))
            })
            .collect(),
    );

    // 5. Coercions: only from validated conversion decisions at owning sites.
    let mut per_expr = Vec::new();
    for (expr, conv) in valid_conversions {
        let target = ground_opt(conv.target, "a conversion target");
        if let Some(from) = expr_type_at(expr) {
            per_expr.clear();
            classify_value_coercions(
                db,
                view,
                sam_rule,
                from,
                target,
                conv.constant_narrowing,
                &mut per_expr,
            );
            for c in per_expr.drain(..) {
                coercion_entries.push((expr, c));
            }
        }
    }
    let mut argument_targets = Vec::new();
    for (call_expr, pairs) in call_arg_targets {
        if unfinished_calls.contains(&call_expr) {
            continue;
        }
        for (arg_expr, target) in pairs {
            let target = method_type_args.get(call_expr).map_or(target, |solved| {
                substitute_owner_type_params(db, solved.owner, target, &solved.args, None)
            });
            let target = ground_opt(target, "a call argument target");
            argument_targets.push((arg_expr, target));
            if let Some(from) = expr_type_at(arg_expr) {
                per_expr.clear();
                classify_value_coercions(db, view, sam_rule, from, target, false, &mut per_expr);
                for c in per_expr.drain(..) {
                    coercion_entries.push((arg_expr, c));
                }
            }
        }
    }
    for (operand_expr, target) in operator_targets {
        let target = ground_opt(target, "an operator operand target");
        if let Some(from) = expr_type_at(operand_expr) {
            per_expr.clear();
            classify_value_coercions(db, view, sam_rule, from, target, false, &mut per_expr);
            for c in per_expr.drain(..) {
                coercion_entries.push((operand_expr, c));
            }
        }
    }
    for (expr, (pre_ty, target)) in &sam_conversions {
        let from = ground_opt(*pre_ty, "a SAM source type");
        let to = ground_opt(*target, "a SAM target type");
        if is_valid_sam_target(db, view, to, sam_rule) && is_eligible_coercion_pair(db, from, to) {
            coercion_entries.push((
                *expr,
                Coercion {
                    kind: CoercionKind::SamConversion,
                    from,
                    to,
                },
            ));
        }
    }
    for (expr, target) in functional_targets.iter() {
        if !sam_conversions.contains_key(&expr)
            && let Some(from) = expr_type_at(expr)
            && matches!(from.kind(db), TypeKind::Function { .. })
            && is_eligible_coercion_pair(db, from, *target)
        {
            coercion_entries.push((
                expr,
                Coercion {
                    kind: CoercionKind::SamConversion,
                    from,
                    to: *target,
                },
            ));
        }
    }
    for (expr, (declared, narrowed)) in smart_cast_declared_types {
        if smart_casts.contains(&expr) {
            let declared = ground_opt(declared, "a smart-cast declared type");
            let narrowed = ground_opt(narrowed, "a smart-cast narrowed type");
            if is_eligible_coercion_pair(db, declared, narrowed) {
                coercion_entries.push((
                    expr,
                    Coercion {
                        kind: CoercionKind::SmartCast,
                        from: declared,
                        to: narrowed,
                    },
                ));
            }
        }
    }
    for (&expr, &ctx_ty) in contextual_integer_types {
        if let Some(from) = expr_type_at(expr) {
            let to = ground_opt(ctx_ty, "a contextual integer type");
            if is_eligible_coercion_pair(db, from, to) {
                coercion_entries.push((
                    expr,
                    Coercion {
                        kind: CoercionKind::PrimitiveNarrowing,
                        from,
                        to,
                    },
                ));
            }
        }
    }
    for &lambda_expr in discarded_lambda_values {
        if let Expr::Lambda {
            body: lambda_body, ..
        } = body.exprs[lambda_expr]
        {
            let mut tail = lambda_body;
            let mut has_value = true;
            loop {
                match &body.exprs[tail] {
                    Expr::Block { tail: Some(t), .. } => tail = *t,
                    Expr::Block { tail: None, .. } => {
                        has_value = false;
                        break;
                    }
                    _ => break,
                }
            }
            if has_value
                && let Some(from) = expr_type_at(tail)
                && is_eligible_coercion_pair(db, from, unit_ty)
                && !vlie_type_views::kotlin_view::is_unit(db, view, from)
                && !from.is_nothing(db)
            {
                coercion_entries.push((
                    tail,
                    Coercion {
                        kind: CoercionKind::UnitCoercion,
                        from,
                        to: unit_ty,
                    },
                ));
            }
        }
    }

    sort_and_dedup_argument_targets(db, &mut argument_targets);
    sort_and_dedup_coercions(db, &mut coercion_entries);

    BodyLoweringFacts {
        invocations,
        intrinsic_signatures,
        method_type_args: method_type_args.clone(),
        assignment_targets,
        argument_targets: argument_targets.into_boxed_slice(),
        functional_targets,
        lambda_targets,
        reference_sites,
        lambda_receiver_scopes,
        captured_mutable_locals,
        coercions: coercion_entries.into_boxed_slice(),
    }
}

fn sort_and_dedup_argument_targets<'db>(
    db: &'db dyn Db,
    targets: &mut Vec<(ExprId<'db>, Type<'db>)>,
) {
    targets.sort_by_cached_key(|&(expr, ty)| {
        (
            expr.into_raw().into_u32(),
            vlie_type_views::type_keys::canonical_type_key(db, ty),
        )
    });
    targets.dedup();
}

fn sort_and_dedup_coercions<'db>(db: &'db dyn Db, entries: &mut Vec<(ExprId<'db>, Coercion<'db>)>) {
    entries.sort_by_cached_key(|&(expr, c)| {
        (
            expr.into_raw().into_u32(),
            c.kind,
            vlie_type_views::type_keys::canonical_type_key(db, c.from),
            vlie_type_views::type_keys::canonical_type_key(db, c.to),
        )
    });
    entries.dedup();
}
