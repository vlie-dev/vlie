// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opt-in per-body lowering facts extraction.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_hir_queries::{DefKind, Expr, ExprId, SparseMap};
use vlie_inference_context::context::{ground, member_def_id, substitute_owner_type_params};
use vlie_inference_context::utils::substitute_solved_infer_vars;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};
use vlie_type_relations::functional::{FunctionalShape, SamRule, functional_shape};
use vlie_type_relations::subtype_checker::{SamDescriptorAdaptation, SubtypeChecker};

pub use vlie_inference_context::state::{
    BodyInferenceWithFacts, BodyLoweringFacts, CapturedMutableLocal, CapturedWrite, Coercion,
    CoercionKind, LoweringFactsInput, LoweringInvocation, LoweringLambdaReceiver,
    LoweringReferenceSite,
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
            vlie_inference_functional::body_scope_type_lookup::project_invocation_captures(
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
                if let Some(from_ty) = expr_type_at(arg_expr) {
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
                receiver.and_then(expr_type_at),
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
        if is_valid_sam_target(db, view, to, sam_rule)
            && !is_coercion_error(db, from)
            && !is_coercion_error(db, to)
            && from != to
        {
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
            && !is_coercion_error(db, from)
            && !is_coercion_error(db, *target)
            && from != *target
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
            if !is_coercion_error(db, declared) && !is_coercion_error(db, narrowed) {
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
            if from != to && !is_coercion_error(db, from) && !is_coercion_error(db, to) {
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
                && !is_coercion_error(db, from)
                && !from.has_solver_state(db)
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

pub fn sort_and_dedup_argument_targets<'db>(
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

pub fn sort_and_dedup_coercions<'db>(
    db: &'db dyn Db,
    entries: &mut Vec<(ExprId<'db>, Coercion<'db>)>,
) {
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

/// Whether `ty` is a valid functional (SAM) interface target under `rule`.
pub fn is_valid_sam_target<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    rule: SamRule,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => matches!(
            functional_shape(db, view, *base, rule),
            Some(FunctionalShape::Functional { .. })
        ),
        _ => false,
    }
}

/// Whether `ty` is or contains a genuine unresolved error type rather than a
/// modeled Kotlin builtin class in a compilation without the standard library.
pub fn is_coercion_error<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if !ty.has_error(db) {
        return false;
    }
    let mut stack = vec![ty];
    let mut seen = FxHashSet::default();
    while let Some(cur) = stack.pop() {
        if !cur.has_error(db) || !seen.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            TypeKind::Error => return true,
            TypeKind::Applied { base, args, outer } => {
                if matches!(base.origin_ref(db), vlie_salsa::DeclOrigin::Error)
                    && !vlie_declaration_index::is_kotlin_builtin(base.fqn_ref(db))
                {
                    return true;
                }
                if let Some(o) = outer {
                    stack.push(*o);
                }
                for arg in args.iter() {
                    if let Some(t) = arg.inner() {
                        stack.push(t);
                    }
                }
            }
            TypeKind::Array(elem) => stack.push(*elem),
            TypeKind::Flexible { lower, upper } => {
                stack.push(*lower);
                stack.push(*upper);
            }
            TypeKind::Intersection(parts) => stack.extend(parts.iter().copied()),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(r) = receiver {
                    stack.push(*r);
                }
                stack.extend(params.iter().copied());
                stack.push(*ret);
            }
            captured @ TypeKind::Captured { .. } => {
                stack.extend(captured.capture_bounds());
            }
            _ => return true,
        }
    }
    false
}

/// Classify value-level coercions converting `from` to `to` for Java or Kotlin
/// and append each applied [`Coercion`] to `out`.
pub fn classify_value_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sam_rule: SamRule,
    from: Type<'db>,
    to: Type<'db>,
    constant_narrowing: bool,
    out: &mut Vec<Coercion<'db>>,
) {
    if from == to
        || is_coercion_error(db, from)
        || is_coercion_error(db, to)
        || from.has_solver_state(db)
        || to.has_solver_state(db)
        || matches!(from.kind(db), TypeKind::Never | TypeKind::Unit)
        || matches!(to.kind(db), TypeKind::Never | TypeKind::Unit)
    {
        return;
    }

    if sam_rule.is_kotlin() {
        classify_kotlin_coercions(db, view, sam_rule, from, to, out);
    } else {
        classify_java_coercions(db, view, from, to, constant_narrowing, out);
    }
}

fn classify_java_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    from: Type<'db>,
    to: Type<'db>,
    constant_narrowing: bool,
    out: &mut Vec<Coercion<'db>>,
) {
    use vlie_type_relations::castability::boxed_primitive_of;
    use vlie_type_relations::subtype_checker::primitives::{boxed_type, can_widen_primitive};

    let unboxed_primitive = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Applied { base, .. } => boxed_primitive_of(db, *base),
        _ => None,
    };

    match (from.kind(db), to.kind(db)) {
        (TypeKind::Primitive(p_from), TypeKind::Primitive(p_to)) if p_from != p_to => {
            if can_widen_primitive(*p_from, *p_to) {
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveWidening,
                    from,
                    to,
                });
            } else if constant_narrowing
                && matches!(
                    p_from,
                    PrimitiveType::Byte
                        | PrimitiveType::Short
                        | PrimitiveType::Char
                        | PrimitiveType::Int
                )
                && matches!(
                    p_to,
                    PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
                )
            {
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from,
                    to,
                });
            }
        }
        (TypeKind::Primitive(p_from), _) => {
            // JLS 5.2 constant narrowing followed by boxing (`Byte b = 1`).
            if constant_narrowing
                && matches!(
                    p_from,
                    PrimitiveType::Byte
                        | PrimitiveType::Short
                        | PrimitiveType::Char
                        | PrimitiveType::Int
                )
                && let Some(target_prim) = unboxed_primitive(to)
                && target_prim != *p_from
                && !can_widen_primitive(*p_from, target_prim)
            {
                let narrowed = Type::new_primitive(db, target_prim);
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from,
                    to: narrowed,
                });
                out.push(Coercion {
                    kind: CoercionKind::Boxing,
                    from: narrowed,
                    to,
                });
                return;
            }
            // Boxing is valid only when `boxed(p_from)` converts to `to`
            // (never for invalid assignments such as `String s = 1`).
            let boxed = boxed_type(*p_from, db, view);
            let same_wrapper = unboxed_primitive(to) == Some(*p_from);
            if same_wrapper
                || (!boxed.has_error(db)
                    && SubtypeChecker::new(db, view).is_assignable(
                        boxed.with_nullability_stripped(db),
                        to.with_nullability_stripped(db),
                    ))
            {
                out.push(Coercion {
                    kind: CoercionKind::Boxing,
                    from,
                    to,
                });
            }
        }
        (_, TypeKind::Primitive(p_to)) => {
            if let Some(unboxed_prim) = unboxed_primitive(from)
                && (unboxed_prim == *p_to || can_widen_primitive(unboxed_prim, *p_to))
            {
                let unboxed = Type::new_primitive(db, unboxed_prim);
                out.push(Coercion {
                    kind: CoercionKind::Unboxing,
                    from,
                    to: unboxed,
                });
                if unboxed_prim != *p_to {
                    out.push(Coercion {
                        kind: CoercionKind::PrimitiveWidening,
                        from: unboxed,
                        to,
                    });
                }
            }
        }
        _ => {
            if vlie_type_relations::override_return::raw_unchecked_conversion(db, view, from, to) {
                out.push(Coercion {
                    kind: CoercionKind::UncheckedErasure,
                    from,
                    to,
                });
            }
        }
    }
}

fn classify_kotlin_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sam_rule: SamRule,
    from: Type<'db>,
    to: Type<'db>,
    out: &mut Vec<Coercion<'db>>,
) {
    let mut checker = SubtypeChecker::new(db, view).with_sam_rule(sam_rule);
    let kotlin_prim = |ty: Type<'db>| {
        vlie_type_views::kotlin_view::primitive_of(db, ty)
            .or_else(|| vlie_type_views::kotlin_view::primitive_of_kotlin_class(db, ty))
            .or_else(|| match ty.kind(db) {
                TypeKind::Applied { base, .. } => {
                    vlie_type_relations::castability::boxed_primitive_of(db, *base)
                }
                _ => None,
            })
    };
    let from_prim = kotlin_prim(from);
    let to_prim = kotlin_prim(to);
    let from_platform = from.nullability(db) == Nullability::Unknown;

    // A coercion is recorded only when `from` actually converts to `to` under
    // Kotlin's assignability / SAM / suspend rules.
    let same_prim_platform_unbox = from_platform
        && from_prim.is_some()
        && from_prim == to_prim
        && to.nullability(db) == Nullability::NotNull;
    let suspend_conversion = match (from.kind(db), to.kind(db)) {
        (
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend: false,
            },
            TypeKind::Function { suspend: true, .. },
        ) => {
            let lifted = Type::new(
                db,
                TypeKind::Function {
                    receiver: *receiver,
                    params: params.clone(),
                    ret: *ret,
                    suspend: true,
                },
                from.nullability(db),
            );
            checker.is_assignable(lifted, to)
        }
        _ => false,
    };
    let sam_conversion = sam_conversion_compatible(db, view, sam_rule, &mut checker, from, to);

    if !same_prim_platform_unbox
        && !suspend_conversion
        && !sam_conversion
        && !checker.is_assignable(from, to)
    {
        return;
    }

    // Platform type (`T!`) checked against a non-null Kotlin target (`T`).
    if from_platform
        && to.nullability(db) == Nullability::NotNull
        && vlie_inference_flow_attribution_kotlin::refinements_facts::type_excludes_null(
            db, view, to,
        )
    {
        out.push(Coercion {
            kind: CoercionKind::NullCheck,
            from,
            to,
        });
    }

    // Function value or lambda converted to a Kotlin `fun interface` or Java
    // functional (SAM) interface.
    if sam_conversion {
        out.push(Coercion {
            kind: CoercionKind::SamConversion,
            from,
            to,
        });
    }

    // Plain function converted to a `suspend` function target.
    if suspend_conversion {
        out.push(Coercion {
            kind: CoercionKind::SuspendConversion,
            from,
            to,
        });
    }

    // Kotlin JVM primitive boxing / unboxing (`Int` -> `Int?` / `Any` / `T`,
    // or platform `Integer!` -> `Int`).
    let from_non_null_prim = from_prim.is_some() && from.nullability(db) == Nullability::NotNull;
    let to_non_null_prim = to_prim.is_some() && to.nullability(db) == Nullability::NotNull;
    if from_non_null_prim && !to_non_null_prim {
        out.push(Coercion {
            kind: CoercionKind::Boxing,
            from,
            to,
        });
    } else if !from_non_null_prim && to_non_null_prim && from_prim == to_prim {
        out.push(Coercion {
            kind: CoercionKind::Unboxing,
            from,
            to,
        });
    }
}

pub fn sam_conversion_compatible<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sam_rule: SamRule,
    checker: &mut SubtypeChecker<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    let TypeKind::Function {
        receiver, params, ..
    } = from.kind(db)
    else {
        return false;
    };
    let TypeKind::Applied { base, args, outer } = to.kind(db) else {
        return false;
    };
    if from.nullability(db) == Nullability::Nullable && to.nullability(db) != Nullability::Nullable
    {
        return false;
    }
    let Some(FunctionalShape::Functional {
        method: (owner, member_index),
        ..
    }) = functional_shape(db, view, *base, sam_rule)
    else {
        return false;
    };
    if !checker.is_assignable(from, to) {
        return false;
    }
    let Some(sam_params) = vlie_type_relations::member_parameters::member_parameters_in_view(
        db,
        view,
        *base,
        owner,
        member_index,
    ) else {
        return true;
    };
    if sam_params.method_owner.is_some() {
        return true;
    }
    let from_arity = usize::from(receiver.is_some()) + params.len();
    if from_arity != sam_params.types.len() {
        return false;
    }
    let Some(adaptation) = SamDescriptorAdaptation::new(db, view, *base, args, *outer) else {
        return true;
    };
    receiver
        .iter()
        .chain(params.iter())
        .zip(sam_params.types.iter())
        .all(|(&from_p, &sam_p)| {
            let sam_p = adaptation.adapt(db, view, sam_p);
            checker.is_assignable(sam_p, from_p)
        })
}
