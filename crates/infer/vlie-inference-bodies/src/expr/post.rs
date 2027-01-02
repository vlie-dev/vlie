// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-child expression completion logic.

use super::eval::*;

/// Run the post-child step [`eval_one`](crate::expr::eval_one) scheduled for `expr_id` once the
/// children it scheduled are recorded: read their types, check the
/// expression, and record its type, or schedule the next stage of a staged
/// expression. Every field it needs it reads from the expression's HIR node,
/// so the scheduled step carries nothing but the id.
pub fn post_expr<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    stack: &mut Vec<Step<'db>>,
) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    match &hir.body.exprs[expr_id] {
        Expr::FieldAccess { receiver, name } => {
            let receiver = *receiver;
            vlie_inference_receiver_lookup::receiver_scope::select_super(ctx, receiver, name, None);
            vlie_inference_call_selection::unstable_smartcast::settle_receiver(
                ctx,
                receiver,
                |ctx, declared| {
                    vlie_inference_candidate_mapping::extension_property_receiver_fit::takes_receiver::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, name, declared)
                },
            );
            let recv_ty = ctx.access_receiver_ty(expr_id, receiver);
            // K46001: a property access on a Java platform-type receiver
            // (`javaObj.field`) dereferences it as a member call does.
            vlie_inference_type_attribution::application_diagnostics::maybe_emit_platform_coercion(
                ctx, expr_id, &recv_ty,
            );
            let intrinsic = vlie_inference_member_attribution::class_ref::java_class_of_kclass(
                ctx, &recv_ty, name,
            );
            let known_intrinsic = intrinsic.is_some();
            let ty = intrinsic.unwrap_or_else(|| {
                infer_field_access::<crate::worklist_walk::WorklistWalk>(
                    ctx, expr_id, receiver, &recv_ty, name,
                )
            });
            let resolved = ctx
                .in_progress
                .field_resolutions
                .get(expr_id)
                .and_then(|r| {
                    r.map(
                        |(owner, member_index)| vlie_name_resolution::ResolvedName::Member {
                            owner,
                            member_index,
                        },
                    )
                })
                .or_else(|| {
                    ctx.in_progress.call_resolutions.get(expr_id).and_then(|r| {
                        r.map(
                            |(owner, member_index)| vlie_name_resolution::ResolvedName::Member {
                                owner,
                                member_index,
                            },
                        )
                    })
                })
                .or_else(|| ctx.in_progress.path_resolutions.get(expr_id).cloned());
            if known_intrinsic || resolved.is_some() {
                vlie_inference_expressions::statement_attribution::check_unsafe_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, receiver, &recv_ty, name);
            }
            if let Some(resolved) = resolved {
                if let Some(range) =
                    vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, receiver)
                {
                    vlie_inference_context::pcla::report_stub_receiver(ctx, range);
                }
                if let vlie_name_resolution::ResolvedName::Member {
                    owner,
                    member_index,
                } = resolved
                {
                    vlie_inference_receiver_lookup::call_site::report_abstract_super_call(
                        ctx,
                        expr_id,
                        owner,
                        member_index,
                    );
                }
                vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                    ctx,
                    expr_id,
                    receiver,
                    &recv_ty,
                    &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                        resolved: &resolved,
                        member_name: name,
                        arity: 0,
                        is_property: true,
                    },
                );
            }
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::Index { base, index } => {
            if vlie_inference_context::utils::is_java(ctx) {
                vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_index(
                    ctx, *index,
                );
            }
            let base_ty = ctx.expr_ty(*base);
            // K12005: `a[i]` desugars to `a.get(i)`, unsafe on a nullable base.
            vlie_inference_expressions::statement_attribution::check_unsafe_operator::<
                crate::worklist_walk::WorklistWalk,
            >(
                ctx,
                expr_id,
                vlie_name_resolution::ConventionName::Get,
                *base,
                &base_ty,
            );
            let ty = infer_index::<crate::worklist_walk::WorklistWalk>(ctx, expr_id, *base, *index);
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::UnaryOp { expr: inner, op } => {
            let inner_ty = ctx.expr_ty(*inner);
            // A loop's synthetic `!cond` is checked as a condition, not as
            // an operator the source never wrote.
            if vlie_inference_context::utils::is_java(ctx)
                && !vlie_inference_context::utils::is_synthetic(ctx, expr_id)
                && let Some(ty) = java_unary_type(ctx, expr_id, &inner_ty, *op)
            {
                ctx.in_progress.record_expr(expr_id, ty);
                return;
            }
            // A Kotlin prefix operator on a class is the convention call it
            // stands for, `-a` the call `a.unaryMinus()`.
            if !vlie_inference_context::utils::is_java(ctx)
                && let Some(convention) =
                    vlie_inference_receiver_lookup::intrinsic_operator_shapes::unary_convention(*op)
                && let Some(ty) =
                    vlie_inference_expressions::operator_attribution::infer_operator_call::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, *inner, convention, &[])
            {
                ctx.in_progress.record_expr(expr_id, ty);
                return;
            }
            let ty = match op {
                UnaryOp::Neg
                    if !vlie_inference_context::utils::is_java(ctx)
                        && let Some(minimum) =
                            vlie_inference_expression_disambiguation::integer_literal::negated_minimum(
                                ctx, *inner,
                            ) =>
                {
                    minimum
                }
                // Java gives an erroneous operand no operator, so its
                // negation is erroneous too (`Attr.visitUnary`).
                UnaryOp::Not
                    if vlie_inference_context::utils::is_java(ctx)
                        && matches!(&inner_ty, InferTy::Resolved(t)
                            if matches!(t.kind(ctx.db), TypeKind::Error)) =>
                {
                    inner_ty
                }
                UnaryOp::Not => InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
                UnaryOp::Plus | UnaryOp::Neg if !vlie_inference_context::utils::is_java(ctx) => {
                    vlie_inference_receiver_lookup::intrinsic_operator_shapes::built_in_sign(
                        ctx, inner_ty,
                    )
                }
                UnaryOp::Plus | UnaryOp::Neg | UnaryOp::BitNot => inner_ty,
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::Assign { target, value } => {
            let (target, value) = (*target, *value);
            // A Java assignment is an expression whose value has its left-hand
            // variable's type (JLS 15.26), so `var v = x = 1;` declares an
            // `int`; a Kotlin assignment is a statement with no value.
            let java = vlie_inference_context::utils::is_java(ctx);
            if vlie_inference_candidate_mapping::assignment_plugin_receiver_fit::takes(ctx, target)
            {
                vlie_inference_expressions::assignment_plugin_attribution::infer_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, target, value);
                let unit = InferTy::Resolved(ctx.unit_type());
                ctx.in_progress.record_expr(expr_id, unit);
                return;
            }
            maybe_emit_assign_platform_coercion(ctx, target, value);
            vlie_inference_candidate_mapping::setter_access::check(ctx, target, Write::Assign);
            // `x = e` converts `e` to the variable's type (JLS 15.26.1).
            if java {
                let target_ty = ctx.expr_ty(target);
                let value_ty = ctx.expr_ty(value);
                vlie_inference_invocation_checks::assignment_and_nullability_checks::check_java_assignment(
                    ctx, value, &value_ty, &target_ty,
                );
                clear_narrowings_for_target::<crate::worklist_walk::WorklistWalk>(ctx, target);
            } else {
                let calls_set =
                    vlie_inference_expressions::operator_attribution::record_indexed_assignment::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, target, value);
                let target_ty = ctx.expr_ty(target);
                let mut stored = ctx.expr_ty(value);
                if !calls_set
                    && let InferTy::Resolved(t) = target_ty
                    && let Settled::AsDeclared(declared) =
                        vlie_inference_call_selection::unstable_smartcast::settle_for_target(
                            ctx, value, t,
                        )
                {
                    stored = InferTy::Resolved(declared);
                }
                if !calls_set
                    && ctx.record_lowering_facts
                    && let InferTy::Resolved(t) = target_ty
                {
                    ctx.in_progress.assignment_targets.insert(value, t);
                    if let InferTy::Resolved(actual) = &stored
                        && SubtypeChecker::new(ctx.db, ctx.view)
                            .with_sam_rule(ctx.sam_rule())
                            .is_assignable(*actual, t)
                    {
                        ctx.valid_conversions.insert(
                            value,
                            vlie_inference_context::context::ValidConversion {
                                target: t,
                                constant_narrowing: false,
                            },
                        );
                    }
                }
                let written = ctx
                    .in_progress
                    .contextual_integer_types
                    .get(&value)
                    .copied()
                    .map_or_else(|| stored.clone(), InferTy::Resolved);
                ctx.record_assignment_value(expr_id, Some(written));
                let actual = match ctx.table.shallow_resolve(stored.clone()) {
                    InferTy::IntLiteral => {
                        vlie_inference_expression_disambiguation::integer_literal::given_type(
                            ctx, value,
                        )
                    }
                    actual => actual,
                };
                if let (InferTy::Resolved(actual), InferTy::Resolved(expected)) =
                    (actual, ctx.table.shallow_resolve(target_ty))
                {
                    vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected(
                        ctx,
                        value,
                        actual,
                        expected,
                        Some(vlie_inference_context::context::DeferredAssignabilityKind::Assignment),
                    );
                    vlie_inference_nullability_kotlin::check_enhanced_type_mismatch(
                        ctx, value, actual, expected,
                    );
                }
                let _ = vlie_inference_expressions::statement_attribution::narrow_to_assigned::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, target, Some(stored));
                if let Some(place) =
                    vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, target)
                {
                    vlie_inference_flow_attribution::smart_cast_invalidation::alias_assigned::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, &place, value);
                }
            }
            let ty = if java {
                ctx.expr_ty(target)
            } else {
                InferTy::Resolved(ctx.unit_type())
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::CompoundAssign { target, value, op } => {
            let target = *target;
            // JLS §15.26.2: a compound assignment's value — and thus its
            // type when used as an expression, not just a statement — is
            // the (possibly narrowed) result stored back into the
            // target, not `void`/`Unit`. `long n = this.value += delta;`
            // is ordinary, valid Java; typing the right-hand side as
            // Unit read as a type mismatch against `n`'s declared type.
            let ty = ctx.expr_ty(target);
            if vlie_inference_context::utils::is_java(ctx) {
                check_java_compound_assignment(ctx, expr_id, target, *value, *op);
                clear_narrowings_for_target::<crate::worklist_walk::WorklistWalk>(ctx, target);
            } else {
                vlie_inference_context::pcla::semi_fix_receiver(ctx, target);
                let reported = check_kotlin_compound_assignment(ctx, expr_id, target, *value, *op);
                let stored =
                    vlie_inference_expressions::assign_operator::record_kotlin_compound_assignment::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, target, *value, *op, reported);
                // `plusAssign` changes the value the target holds and
                // leaves the target as it is.
                let operator = ctx.compound_assign_operators.get(&expr_id).copied();
                if operator != Some(vlie_hir_queries::CompoundAssignOperator::Assign) {
                    let write = match operator {
                        Some(_) => Write::Update,
                        None => Write::Undecided,
                    };
                    vlie_inference_candidate_mapping::setter_access::check(ctx, target, write);
                    ctx.record_assignment_value(expr_id, stored.clone());
                    let _ = vlie_inference_expressions::statement_attribution::narrow_to_assigned::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, target, stored);
                } else {
                    // K2's capture scan records an augmented assignment
                    // before overload selection. When it selects plusAssign
                    // there is no visitAssignment supplying a stored type.
                    ctx.record_assignment_value(expr_id, None);
                }
            }
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => {
            let target = *target;
            let (symbol, prefix) = match &hir.body.exprs[expr_id] {
                Expr::PreIncrement { .. } => ("++", true),
                Expr::PostIncrement { .. } => ("++", false),
                Expr::PreDecrement { .. } => ("--", true),
                _ => ("--", false),
            };
            let ty = ctx.expr_ty(target);
            // JLS 15.14.2, 15.15.1: the operand has to be numeric after
            // unboxing.
            if vlie_inference_context::utils::is_java(ctx)
                && let Some(
                    vlie_type_model::constant::Operand::Primitive(PrimitiveType::Boolean)
                    | vlie_type_model::constant::Operand::Boxed(PrimitiveType::Boolean)
                    | vlie_type_model::constant::Operand::String
                    | vlie_type_model::constant::Operand::Reference,
                ) =
                    vlie_inference_type_attribution::operand_attribution::java_operand(ctx.db, &ty)
            {
                let range =
                    vlie_inference_receiver_lookup::operand_types::operator_range(ctx, expr_id);
                vlie_inference_receiver_lookup::operand_types::report_operator_not_applicable(
                    ctx,
                    range,
                    symbol,
                    &[&ty],
                );
            }
            vlie_inference_candidate_mapping::setter_access::check(ctx, target, Write::Update);
            let ty = if vlie_inference_context::utils::is_java(ctx) {
                clear_narrowings_for_target::<crate::worklist_walk::WorklistWalk>(ctx, target);
                ty
            } else {
                let convention = if symbol == "++" {
                    vlie_name_resolution::ConventionName::Inc
                } else {
                    vlie_name_resolution::ConventionName::Dec
                };
                let stored = vlie_inference_expressions::operator_attribution::record_increment::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, target, convention);
                let ty = ctx.expr_ty(target);
                ctx.record_assignment_value(expr_id, stored.clone());
                let read = vlie_inference_expressions::statement_attribution::narrow_to_assigned::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, target, stored);
                // K2 (KT-57178) types prefix updates as a read after the
                // write, while postfix updates yield the old operand.
                if prefix {
                    read.map_or(ty, InferTy::Resolved)
                } else {
                    ty
                }
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::Assert { condition, message } => {
            vlie_inference_operand_attribution::numeric_and_condition_attribution::post_assert_condition::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stack, expr_id, *condition, *message);
        }
        Expr::ForEach { source, op } => {
            let ty = crate::call_entry::infer_for_each(ctx, expr_id, *source, *op);
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::Loop { .. } => {
            if vlie_inference_context::utils::is_java(ctx) {
                ctx.refinements.follow_continuation();
            } else {
                ctx.refinements
                    .finish_loop(expr_id, &ctx.inline_loop_lambdas);
            }
            let ty = if vlie_inference_flow_attribution::loop_control_facts::can_exit(ctx, expr_id)
            {
                ctx.unit_type()
            } else {
                Type::new_never(ctx.db, Nullability::NotNull)
            };
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }
        Expr::Break { .. } | Expr::Yield { .. } => {
            if let Expr::Break { .. } = &hir.body.exprs[expr_id] {
                vlie_inference_flow_attribution::loop_control_facts::record_jump(
                    ctx,
                    expr_id,
                    vlie_inference_flow_facts::LoopJump::Break,
                );
            }
            ctx.in_progress.record_expr(
                expr_id,
                InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)),
            );
        }

        Expr::Return { value, .. } => {
            let inferred_val = value.map(|v| ctx.expr_ty(v));
            let owner_lambda =
                vlie_inference_type_attribution::functional_targets::record_local_lambda_return(
                    ctx,
                    expr_id,
                    inferred_val.clone(),
                );
            if let (Some(v), Some(inferred)) = (*value, inferred_val) {
                if !vlie_inference_context::utils::is_java(ctx) {
                    let declared = if owner_lambda.is_none() {
                        crate::entry::kotlin_written_return_ty(ctx)
                    } else {
                        match vlie_inference_type_attribution::functional_targets::kotlin_return_target(ctx, expr_id).ty() {
                            Some(&InferTy::Resolved(ty)) => Some(ty),
                            _ => None,
                        }
                    };
                    if owner_lambda.is_none()
                        && let Some(expected) = declared
                    {
                        vlie_inference_call_selection::unstable_smartcast::settle_for_target(
                            ctx, v, expected,
                        );
                    }
                    if ctx.record_lowering_facts
                        && let Some(expected) = declared
                    {
                        ctx.in_progress.assignment_targets.insert(v, expected);
                        if let InferTy::Resolved(actual) = &inferred
                            && SubtypeChecker::new(ctx.db, ctx.view)
                                .with_sam_rule(ctx.sam_rule())
                                .is_assignable(*actual, expected)
                        {
                            ctx.valid_conversions.insert(
                                v,
                                vlie_inference_context::context::ValidConversion {
                                    target: expected,
                                    constant_narrowing: false,
                                },
                            );
                        }
                    }
                }
                // K46001: `return platformValue` against a non-null Kotlin
                // declared return type. Skipped inside lambdas, matching
                // the K12002 null-return check `eval_one` makes.
                if ctx.lambda_depth == 0 {
                    crate::entry::maybe_emit_return_platform_coercion(
                        ctx,
                        v,
                        &inferred,
                        crate::entry::ReturnForm::Statement,
                    );
                }
                // A Java `return` value is in an assignment context whose
                // target is the method's declared return type (JLS 14.17).
                if ctx.lambda_depth == 0
                    && vlie_inference_context::utils::is_java(ctx)
                    && let vlie_inference_context::context::ReturnExpectation::Value(declared) =
                        ctx.fn_return
                {
                    vlie_inference_invocation_checks::assignment_and_nullability_checks::check_java_assignment(
                        ctx,
                        v,
                        &inferred,
                        &InferTy::Resolved(declared),
                    );
                }
                if owner_lambda.is_none() {
                    ctx.table.unify(ctx.db, inferred, ctx.return_ty.clone());
                }
            }
            ctx.in_progress.record_expr(
                expr_id,
                InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)),
            );
        }

        Expr::Throw(e) => {
            let operand_ty = ctx.expr_ty(*e);
            maybe_emit_throwable_type_mismatch(ctx, expr_id, *e, &operand_ty);
            if !vlie_inference_context::utils::is_java(ctx)
                && let InferTy::Resolved(actual) = ctx.table.shallow_resolve(operand_ty)
                && let Some(throwable_id) = vlie_declaration_index::kotlin_builtin_type_id_in_view(
                    ctx.db,
                    ctx.view,
                    "Throwable",
                )
            {
                let throwable = Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: throwable_id,
                        args: Box::default(),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                vlie_inference_nullability_kotlin::check_enhanced_type_mismatch(
                    ctx, *e, actual, throwable,
                );
            }
            ctx.in_progress.record_expr(
                expr_id,
                InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)),
            );
        }

        Expr::New {
            type_ref,
            args,
            outer,
            diamond,
            ..
        } => {
            let (outer, diamond) = (*outer, *diamond);
            // JLS §15.9.1: in `outer.new Inner()` the simple name `Inner`
            // is a member type of the outer expression's own type, so the
            // type it was inferred to is what resolves the name.
            let outer_ty = outer.and_then(|o| match ctx.expr_ty(o) {
                InferTy::Resolved(t) => Some(t),
                _ => None,
            });
            // An enum constant's creation creates its own enum, whatever
            // its name resolves to (JLS 8.9.1).
            let enum_constant = is_enum_constant_creation(ctx, expr_id);
            let ty = if enum_constant {
                vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type(ctx)
            } else {
                vlie_inference_expressions::expression_lookup::resolve_new_expr_type::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, type_ref, args, outer_ty, diamond)
            };
            // A qualified creation whose name resolved through the outer
            // type is not unknown; the reporter re-resolves from the file
            // scope alone and cannot see a member type reached that way.
            if !enum_constant && (outer.is_none() || matches!(ty.kind(ctx.db), TypeKind::Error)) {
                vlie_inference_member_attribution::member_access_and_type_resolution::report_unresolved_type_ref(ctx, expr_id, type_ref);
            }
            if let Some(outer) = outer
                && !enum_constant
            {
                report_qualified_creation_of_non_inner(ctx, expr_id, outer, ty, false);
            }
            vlie_inference_type_attribution::member_type_projection::report_diamond_on_non_generic(
                ctx, expr_id, ty, diamond,
            );
            maybe_emit_abstract_instantiation(ctx, expr_id, ty);
            // An abstract class's creation already reports its one root
            // cause, so its constructors aren't also checked (ADR-0404).
            let is_abstract = matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
                    if ctx.type_decl(*base)
                        .modifiers(ctx.db)
                        .contains(vlie_item_tree::Modifiers::ABSTRACT));
            let mut ty = ty;
            if !is_abstract {
                let arg_tys: Vec<InferTy<'_>> = args
                    .iter()
                    .map(|a| {
                        vlie_inference_expression_disambiguation::integer_literal::given_type(
                            ctx, *a,
                        )
                    })
                    .collect();
                // A diamond creation of a generic class invokes a generic
                // method over the class's type parameters (JLS 15.9.3):
                // its constructor selection, then its applicability
                // inference, can fail as the diamond's.
                let generic_diamond = diamond
                    .then(|| match ty.kind(ctx.db) {
                        TypeKind::Applied { base, .. }
                            if !vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base)
                                .is_empty() =>
                        {
                            Some(*base)
                        }
                        _ => None,
                    })
                    .flatten();
                let reported = ctx.in_progress.diagnostics.len();
                vlie_inference_expressions::invocation_attribution::diagnose_constructor_call::<
                    crate::worklist_walk::WorklistWalk,
                >(
                    ctx,
                    expr_id,
                    ty,
                    args,
                    &arg_tys,
                    true,
                    generic_diamond.is_some(),
                );
                if let Some(base) = generic_diamond
                    && vlie_inference_context::utils::is_java(ctx)
                    && ctx.in_progress.diagnostics.len() == reported
                    && vlie_inference_candidate_preparation::candidate_preparation::diamond_applicability_fails(
                        ctx, expr_id, base, args,
                    )
                {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::new(
                            vlie_diagnostics::DiagnosticKind::DiamondInferenceFailure,
                            ctx.expr_diagnostic_range(expr_id),
                        ));
                }
                if let Some(base) = generic_diamond
                    && let Some(erased) =
                        vlie_inference_expressions::invocation_attribution::erased_unchecked_diamond::<
                            crate::worklist_walk::WorklistWalk,
                        >(ctx, expr_id, base, args)
                {
                    ty = erased;
                }
            }
            let ty = Type::new(ctx.db, ty.kind(ctx.db).clone(), Nullability::NotNull);
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }

        // The constructor type arguments are read at the selection, by
        // `diagnose_constructor_call`, as a plain creation's are.
        Expr::NewAnonymous {
            base_type,
            args,
            anonymous_type_id,
            outer,
            type_args: _,
        } => {
            let (anonymous_type_id, outer) = (*anonymous_type_id, *outer);
            let anon_index = match anonymous_type_id.origin(ctx.db) {
                vlie_salsa::DeclOrigin::Anonymous { anon_index, .. } => Some(anon_index),
                _ => None,
            };
            if let Some(index) = anon_index
                && !vlie_inference_context::utils::is_java(ctx)
            {
                vlie_inference_type_attribution::class_facts::record::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, vlie_hir_queries::InnerClass::Anonymous(index));
            }
            // A qualified creation's class is a member type of the outer
            // instance's type (JLS 15.9.1), which only this walk knows, so
            // the body records it as the anonymous class's supertype, for
            // the class's supertype query and the name resolution of its
            // members' bodies. The expression takes that class type,
            // because this creation's own walk reads the supertypes of
            // the anonymous class before the body records them. A
            // diamond's type arguments are unknown until it is inferred.
            let diamond =
                vlie_type_hierarchy::supertypes::is_diamond_anonymous(ctx.db, anonymous_type_id);
            let qualified = outer.and_then(|o| match ctx.expr_ty(o) {
                InferTy::Resolved(outer_ty) => {
                    let ty = vlie_inference_expressions::expression_lookup::resolve_new_expr_type::<
                        crate::worklist_walk::WorklistWalk,
                    >(
                        ctx, expr_id, base_type, args, Some(outer_ty), false
                    );
                    match ty.kind(ctx.db) {
                        TypeKind::Error => None,
                        TypeKind::Applied { base, outer, .. } if diamond => {
                            Some(vlie_type_hierarchy::supertypes::unsettled_diamond(
                                ctx.db,
                                ctx.view,
                                *base,
                                *outer,
                                ty.nullability(ctx.db),
                            ))
                        }
                        _ => Some(ty),
                    }
                }
                _ => None,
            });
            // The class the creation extends or implements is named as a
            // plain creation's is, in the scope where it is written, or as a
            // member type of the outer instance's type (JLS 15.9.1); one
            // that names nothing is reported, unless the outer instance's
            // own type is already unknown.
            let outer_known = outer.is_some_and(|o| {
                matches!(ctx.expr_ty(o), InferTy::Resolved(t)
                    if !matches!(t.kind(ctx.db), TypeKind::Error))
            });
            if (outer.is_none() || (outer_known && qualified.is_none()))
                && !is_enum_constant_creation(ctx, expr_id)
            {
                vlie_inference_member_attribution::member_access_and_type_resolution::report_unresolved_type_ref(ctx, expr_id, base_type);
            }
            // Recorded as a written clause resolves its supertype: Java
            // types carry no nullness (JLS 4.10), and the outer
            // instance's type here carries the one its expression read.
            if let (Some(outer), Some(created)) = (outer, qualified) {
                report_qualified_creation_of_non_inner(ctx, expr_id, outer, created, true);
            }
            if let (Some(supertype), Some(anon_index)) = (qualified, anon_index) {
                ctx.in_progress
                    .anonymous_supertypes
                    .insert(anon_index, supertype.with_nullability_stripped(ctx.db));
            }
            // The anonymous class's constructor passes the arguments to a
            // constructor of the class it extends, chosen as a simple
            // creation of that class would choose it (JLS 15.9.3, 15.9.5.1),
            // except that a protected one is accessible from any package
            // (JLS 6.6.2.2).
            let extended = qualified
                .filter(|t| {
                    matches!(t.kind(ctx.db), TypeKind::Applied { base, .. }
                            if ctx.type_decl(*base).kind(ctx.db)
                               .is_class_like())
                })
                .or_else(|| {
                    vlie_type_hierarchy::supertypes::anonymous_class_superclass(
                        ctx.db,
                        anonymous_type_id,
                    )
                });
            let reported = ctx.in_progress.diagnostics.len();
            if let Some(extended) = extended {
                vlie_inference_expressions::invocation_attribution::check_supertype_constructor::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, extended, args);
                let arg_tys: Vec<InferTy<'_>> = args
                    .iter()
                    .map(|a| {
                        vlie_inference_expression_disambiguation::integer_literal::given_type(
                            ctx, *a,
                        )
                    })
                    .collect();
                vlie_inference_expressions::invocation_attribution::diagnose_constructor_call::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, expr_id, extended, args, &arg_tys, false, diamond);
            }
            // A diamond infers the arguments of the class or the
            // interface the creation names (JLS 15.9.3), an interface's
            // as if it had a constructor with no parameters, and the
            // anonymous class's members read them through its
            // supertype: `new Publisher<>() {}` returned as a
            // `Publisher<T>` implements `Publisher<T>`.
            let created = extended.or_else(|| {
                diamond
                    .then(|| {
                        vlie_type_hierarchy::supertypes::anonymous_class_interface(
                            ctx.db,
                            anonymous_type_id,
                        )
                    })
                    .flatten()
            });
            let mut qualified = qualified;
            if diamond
                && ctx.in_progress.diagnostics.len() == reported
                && let Some(created) = created
                && let Some(supertype) = check_anonymous_diamond(ctx, expr_id, created, args)
                && let Some(anon_index) = anon_index
            {
                ctx.in_progress
                    .anonymous_supertypes
                    .insert(anon_index, supertype);
                qualified = qualified.map(|_| supertype);
            }
            let ty = qualified.unwrap_or_else(|| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: anonymous_type_id,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            });
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }

        Expr::ArrayNew {
            element_type,
            dimensions,
            ..
        } => {
            // A dimension promotes to `int` like an index (JLS 15.10.1).
            if vlie_inference_context::utils::is_java(ctx) {
                for &dim in dimensions.iter() {
                    vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_index(
                        ctx, dim,
                    );
                }
            }
            vlie_inference_member_attribution::member_access_and_type_resolution::report_unresolved_type_ref(ctx, expr_id, element_type);
            let ty = array_creation_type(
                ctx,
                element_type,
                dimensions.len(),
                ctx.expr_position(expr_id),
            );
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }

        Expr::ArrayInit {
            element_type,
            elements,
        } => {
            // The frame `eval_one` read the expected component type from is
            // still on top: every element pushed and popped its own.
            let expected_elem = expected_array_component(ctx, element_type);
            let elem_var = ctx.table.fresh_var();
            for e in elements.iter() {
                let t = ctx.expr_ty(*e);
                ctx.table.unify(ctx.db, t, elem_var.clone());
            }
            let kotlin = !vlie_inference_context::utils::is_java(ctx);
            let expected_elem = expected_elem.filter(|&expected| {
                if !kotlin {
                    return true;
                }
                let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
                elements.iter().all(|&element| {
                    let actual = vlie_inference_receiver_lookup::overload_inputs::arg_type(
                        ctx,
                        &ctx.expr_ty(element),
                    );
                    checker.is_assignable(actual, expected)
                })
            });
            let component_known = element_type.is_some() || expected_elem.is_some();
            let elem = if let Some(et) = element_type {
                vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, et, ctx.expr_position(expr_id))
            } else if let Some(expected) = expected_elem {
                expected
            } else {
                // `{expr, ...}` with no declared element type *and* no
                // expected context (e.g. a nested initializer's own
                // elements) — `elem_var` is a fresh unification
                // variable, not yet a concrete `Type`; resolving it
                // completely reads back what the elements above unified
                // it to (`resolve_completely` on an unresolved `Var`
                // falls back to `Object` only when nothing constrained
                // it, e.g. an empty `{}`).
                ctx.table.resolve_completely(elem_var, None, ctx.db)
            };
            // Each element converts to the component type as in an
            // assignment (JLS 10.6).
            if component_known && vlie_inference_context::utils::is_java(ctx) {
                for e in elements.iter() {
                    let t = ctx.expr_ty(*e);
                    vlie_inference_invocation_checks::assignment_and_nullability_checks::check_java_assignment(
                        ctx,
                        *e,
                        &t,
                        &InferTy::Resolved(elem),
                    );
                }
            }
            let ty = if kotlin {
                // A Kotlin collection literal constructs a Kotlin array, not
                // a JVM array type. The expected primitive array is retained
                // only when its element type fits every element.
                expected_elem
                    .and_then(|_| expected_primitive_array(ctx))
                    .or_else(|| {
                        vlie_type_views::kotlin_view::kotlin_class(
                            ctx.db,
                            ctx.view,
                            "Array",
                            Box::new([vlie_type_model::TypeArg::Invariant(elem)]),
                        )
                    })
                    .unwrap_or_else(|| Type::new_error(ctx.db))
            } else {
                Type::new(ctx.db, TypeKind::Array(elem), Nullability::NotNull)
            };
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }

        Expr::SafeCall { receiver, call } => {
            // `x?.f()` takes `x` as it is, nullable.
            vlie_inference_call_selection::unstable_smartcast::settle_in_nullable_value(
                ctx, *receiver,
            );
            let inner = ctx.expr_ty(*call);
            let ty = match inner {
                InferTy::Resolved(t) => InferTy::Resolved(t.or_null(ctx.db)),
                other => other,
            };
            // The value of `x?.y` is nullable whatever `y` is, so a smart
            // cast `y` can't keep matters only where it names another class.
            if let Some(mut cast) = ctx.in_progress.unstable_smartcasts.remove(call) {
                cast.declared = cast.declared.or_null(ctx.db);
                if ty != InferTy::Resolved(cast.declared) {
                    ctx.in_progress.unstable_smartcasts.insert(expr_id, cast);
                }
            }
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::Elvis {
            expr: lhs_e,
            fallback,
        } => {
            // `x ?: y` takes `x` as it is, nullable.
            vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, *lhs_e);
            vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, *fallback);
            vlie_inference_call_selection::unstable_smartcast::settle_in_nullable_value(
                ctx, *lhs_e,
            );
            let lhs = ctx.expr_ty(*lhs_e);
            let rhs = ctx.expr_ty(*fallback);
            if ctx.refinements.right_ends_normal_flow(*lhs_e, *fallback) {
                // The fallback never completes, so discard any writes it made
                // and keep the facts from after `lhs_e`, then prove `lhs_e`
                // non-null (or `x` a non-null `T` for `x as? T ?: return`)
                // on the only continuing path.
                ctx.refinements.follow_continuation();
                if !vlie_inference_context::utils::is_java(ctx) {
                    for (target, fact) in
                        vlie_inference_flow_attribution::refinements_facts::elvis_non_null_facts::<
                            crate::worklist_walk::WorklistWalk,
                        >(ctx, *lhs_e)
                    {
                        ctx.refinements.narrow_target(&target, fact);
                    }
                }
            } else {
                ctx.refinements.join_continuation();
            }
            let lhs_nonnull = strip_nullable_infer(ctx, lhs);
            let joined = lub_infer(ctx, lhs_nonnull, rhs);
            let ty = vlie_inference_call_completion::branch_join::complete_nested::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, joined);
            vlie_inference_call_completion::branch_join::inform_calls(
                ctx,
                [*lhs_e, *fallback],
                &ty,
            );
            if !vlie_inference_context::utils::is_java(ctx)
                && vlie_inference_context::utils::is_never(ctx, &ty)
            {
                // Completion can establish a bottom result even when a
                // postponed left operand couldn't close its bypass earlier.
                ctx.refinements.end_normal_flow();
            }
            ctx.in_progress.record_expr(expr_id, ty);
            vlie_inference_call_selection::unstable_smartcast::carry_to(
                ctx,
                expr_id,
                [*lhs_e, *fallback],
                true,
            );
        }

        Expr::NotNullAssert(inner) => {
            // `x!!` takes `x` as it is, so a smart cast `x` can't keep isn't
            // needed there.
            vlie_inference_call_selection::unstable_smartcast::take_asserted(ctx, *inner);
            let ty = match ctx.expr_ty(*inner) {
                InferTy::Resolved(t) => InferTy::Resolved(
                    vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, t),
                ),
                other => other,
            };
            crate::worklist_walk::assume_expr_non_null(ctx, *inner);
            ctx.in_progress.record_expr(expr_id, ty);
            vlie_inference_call_selection::unstable_smartcast::carry_to(
                ctx,
                expr_id,
                [*inner],
                true,
            );
        }

        Expr::Try {
            body,
            catches,
            finally,
            ..
        } => {
            vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, *body);
            for catch in catches.iter() {
                vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, catch.body);
            }
            let mut ty = ctx.expr_ty(*body);
            let finally_diverges = finally.is_some_and(|f| {
                let fin_ty = ctx.expr_ty(f);
                if vlie_inference_context::utils::is_never(ctx, &fin_ty) {
                    ty = fin_ty;
                    true
                } else {
                    false
                }
            });
            if !finally_diverges {
                if !vlie_inference_context::utils::is_java(ctx) {
                    let branches = std::iter::once(*body).chain(catches.iter().map(|c| c.body));
                    if branches.clone().any(|b| {
                        matches!(ctx.expr_ty(b), InferTy::Resolved(r) if r.nullability(ctx.db) == Nullability::Nullable)
                    }) {
                        for branch in branches.clone() {
                            vlie_inference_call_selection::unstable_smartcast::settle_in_nullable_value(ctx, branch);
                        }
                    }
                    ty = vlie_inference_call_completion::branch_join::of_branches::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, branches);
                } else if vlie_inference_context::utils::is_never(ctx, &ty)
                    && let Some(exit) = catches
                        .iter()
                        .map(|c| ctx.expr_ty(c.body))
                        .find(|exit| !vlie_inference_context::utils::is_never(ctx, exit))
                {
                    // A catch that completes normally also reaches the continuation.
                    ty = exit;
                }
            }
            ctx.in_progress.record_expr(expr_id, ty);
            if !finally_diverges {
                let branches = std::iter::once(*body).chain(catches.iter().map(|c| c.body));
                vlie_inference_call_selection::unstable_smartcast::carry_to(
                    ctx, expr_id, branches, false,
                );
            }
        }
        Expr::Synchronized { lock, body } => {
            let (lock, body) = (*lock, *body);
            // A Java lock must be a reference (JLS 14.19).
            if vlie_inference_context::utils::is_java(ctx) {
                let primitive = match ctx.expr_ty(lock) {
                    InferTy::Resolved(t) => match t.kind(ctx.db) {
                        TypeKind::Primitive(_) => Some(ctx.type_printer().display_type(t)),
                        _ => None,
                    },
                    InferTy::IntLiteral => Some("int".to_string()),
                    InferTy::LongLiteral => Some("long".to_string()),
                    InferTy::FloatLiteral => Some("float".to_string()),
                    InferTy::DoubleLiteral => Some("double".to_string()),
                    InferTy::Var(_) => None,
                };
                if let Some(found) = primitive {
                    // The lock is the wrong construct, and javac reports
                    // it at the statement's `synchronized` (ADR-0531).
                    let range = ctx.expr_diagnostic_range(lock);
                    let mut diagnostic = vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::ReferenceTypeRequired,
                        range,
                        [smol_str::SmolStr::new(found)],
                    );
                    if let Some(keyword) = ctx.bwsm.source_map.statement_keyword_in_body(&expr_id) {
                        diagnostic = diagnostic.with_reported_at(keyword.start());
                    }
                    ctx.in_progress.diagnostics.push(diagnostic);
                }
                synchronized_on_value_based(ctx, expr_id, lock);
            }
            let ty = ctx.expr_ty(body);
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::Spread(inner) | Expr::Annotated { expr: inner, .. } => {
            let ty = ctx.expr_ty(*inner);
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::StringConcat(parts) => {
            if !vlie_inference_context::utils::is_java(ctx) {
                for part in parts {
                    vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(
                        ctx, *part,
                    );
                }
            }
            let ty = string_type(ctx.db, ctx.view);
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }

        Expr::Cast {
            expr: operand,
            target_type,
            safe,
        } => {
            if !vlie_inference_context::utils::is_java(ctx) {
                vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(
                    ctx, *operand,
                );
            }
            let operand_ty = ctx.expr_ty(*operand);
            let ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                ctx,
                target_type,
                ctx.expr_position(expr_id),
            );
            let ty = vlie_inference_type_lookup::bare_type::complete(ctx, &operand_ty, ty);
            vlie_inference_member_attribution::member_access_and_type_resolution::report_unresolved_type_ref(ctx, expr_id, target_type);
            vlie_inference_overload_applicability::functional_descriptors::report_intersection_conflict(ctx, expr_id, ty);
            vlie_inference_receiver_lookup::operand_types::check_inconvertible_cast(
                ctx,
                expr_id,
                &operand_ty,
                ty,
            );
            // A Kotlin safe cast `x as? T` yields `T?`: it produces `null`
            // rather than throwing when the operand is not a `T`.
            let result = if *safe { ty.or_null(ctx.db) } else { ty };
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(result));
            // A Kotlin cast `x as T` that completes proves `x` a `T` for the
            // code that follows it, as `x!!` proves it non-null.
            if !*safe && !vlie_inference_context::utils::is_java(ctx) && !ty.has_error(ctx.db) {
                for (target, fact) in vlie_inference_flow_attribution::refinements_facts::type_facts::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, *operand, ty)
                {
                    ctx.refinements.narrow_target(&target, fact);
                }
            }
        }

        Expr::TypeCheck {
            expr: operand,
            target_type,
            binding,
            pattern,
            ..
        } => {
            if !vlie_inference_context::utils::is_java(ctx) {
                vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(
                    ctx, *operand,
                );
            }
            let (binding, pattern, tested) = (*binding, *pattern, *operand);
            let narrow_ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_tested_type(
                ctx,
                target_type,
                ctx.expr_position(expr_id),
                &ctx.expr_ty(tested),
                Some(expr_id),
            );
            let narrow_ty = vlie_inference_type_lookup::bare_type::complete(
                ctx,
                &ctx.expr_ty(tested),
                narrow_ty,
            );
            ctx.in_progress.type_ref_resolutions.insert(
                vlie_hir_queries::TypeRefSource::TypeCheck { expr: expr_id },
                narrow_ty,
            );
            if let Some(b) = binding {
                ctx.binding_types.insert(b, InferTy::Resolved(narrow_ty));
            }
            // An `instanceof` may test a type that isn't reifiable only
            // where the operand's type makes the test safe (JLS 15.20.2).
            // Before Java 16 no such test is allowed at all, which the
            // version gate reports alone.
            if vlie_inference_context::utils::is_java(ctx) {
                let versions = vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db));
                let operand_ty = ctx.expr_ty(tested);
                if versions.java_preview {
                    vlie_inference_receiver_lookup::operand_types::check_primitive_inconvertible(
                        ctx,
                        ctx.expr_diagnostic_range(expr_id),
                        &operand_ty,
                        narrow_ty,
                    );
                }
                if pattern.is_none()
                    && versions.java >= vlie_core::JavaVersion::V16
                    && let InferTy::Resolved(from) = operand_ty
                    && vlie_inference_diagnostics::lint::is_unchecked_conversion(
                        ctx, from, narrow_ty,
                    )
                {
                    let printer = ctx.type_printer();
                    let args = [
                        smol_str::SmolStr::new(printer.display_type(from)),
                        smol_str::SmolStr::new(printer.display_type(narrow_ty)),
                    ];
                    let range = ctx.expr_diagnostic_range(expr_id);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::InstanceofReifiableNotSafe,
                            range,
                            args,
                        ));
                }
            }
            // A record pattern types its components from the record the
            // operand is tested against, as a switch arm's pattern does.
            if let Some(p) = pattern {
                let matched = ctx.expr_ty(tested);
                vlie_inference_expression_disambiguation::patterns::infer_pat::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, p, matched);
            }
            ctx.in_progress.record_expr(
                expr_id,
                InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
            );
        }

        Expr::BinaryOp { lhs, rhs, op } => {
            vlie_inference_expressions::statement_attribution::post_binary_op::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stack, expr_id, *lhs, *rhs, *op);
        }

        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => vlie_inference_expressions::statement_attribution::post_if_condition::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, stack, expr_id, *condition, *then_branch, *else_branch),

        Expr::WhenIn {
            subject, container, ..
        } => {
            vlie_inference_expressions::operator_attribution::infer_when_in::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, *subject, *container);
            let boolean = ctx.value_type(PrimitiveType::Boolean);
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(boolean));
        }

        Expr::Match {
            scrutinee, arms, ..
        } => {
            vlie_inference_expressions::statement_attribution::post_match_scrutinee::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stack, expr_id, *scrutinee, arms);
        }

        Expr::Block { stmts, tail, .. } => {
            for &stmt in stmts {
                if let vlie_hir_queries::Stmt::Expr(discarded) = hir.body.stmts[stmt] {
                    vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(
                        ctx, discarded,
                    );
                }
            }
            let ty = match *tail {
                Some(t) => ctx.expr_ty(t),
                None => InferTy::Resolved(ctx.unit_type()),
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }

        // A Kotlin call's receiver is typed; a Java call schedules
        // `PostStep::CallAfterArgs` in place of this step.
        Expr::Call { .. } => {
            vlie_inference_call_completion::kotlin_call_postponed::post_call_receiver::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stack, expr_id);
        }

        Expr::MethodRef {
            receiver: Some(r),
            type_ref,
            method_name,
            ..
        } => {
            let r = *r;
            let recv_ty = ctx.expr_ty(r);
            let ty = infer_method_ref_combine::<crate::worklist_walk::WorklistWalk>(
                ctx,
                expr_id,
                Some(r),
                type_ref.as_ref(),
                method_name,
            );
            // K12011: a bound callable reference (`s::length`) on a
            // nullable receiver (unless it resolved to a nullable-receiver
            // extension such as `String?.ext`).
            vlie_inference_invocation_checks::assignment_and_nullability_checks::check_unsafe_callable_reference(ctx, expr_id, r, &recv_ty);
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::Lambda { body, .. } => {
            vlie_inference_expressions::lambda_and_constructor_scheduling::post_lambda::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, *body);
        }

        Expr::ClassRef(ClassRefTarget::Expr(of)) => {
            vlie_inference_member_attribution::class_ref::infer_class_ref_expr(ctx, expr_id, *of);
        }

        // A leaf, and a method reference with no receiver expression, is
        // typed when `eval_one` meets it and schedules no step.
        Expr::MethodRef { receiver: None, .. }
        | Expr::Missing
        | Expr::Literal(_)
        | Expr::LocalRef(_)
        | Expr::Path(_)
        | Expr::This { .. }
        | Expr::Super { .. }
        | Expr::ClassLiteral(_)
        | Expr::ClassRef(ClassRefTarget::Type(_))
        | Expr::Continue { .. } => {}
    }
}

/// Resolve a receiver qualifier as a type in the scope of its use.
fn receiver_qualifier<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    qualifier: &str,
) -> Type<'db> {
    let type_ref = qualifier_type_ref(qualifier);
    vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
        ctx,
        &type_ref,
        ctx.expr_position(expr_id),
    )
}

/// The class a receiver qualifier such as `a.b.Outer` names.
fn qualifier_type_ref(qualifier: &str) -> vlie_item_tree::TypeRef {
    let mut segments = qualifier.split('.');
    let name = vlie_item_tree::Name::new(segments.next_back().unwrap_or(qualifier));
    let path: Vec<_> = segments.map(vlie_item_tree::Name::new).collect();
    vlie_item_tree::TypeRef::named(path, name)
}

/// A Java `Q.this` or `Q.super` whose `Q` names no type is that unresolved
/// name alone, as javac reports it (JLS 15.8.4, 15.12.1). A `Q` the file
/// declares out of scope here is instead no enclosing class.
fn report_unresolved_qualifier<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    let (Expr::This {
        qualifier: Some(q), ..
    }
    | Expr::Super {
        qualifier: Some(q), ..
    }) = &ctx.bwsm.body.exprs[expr_id]
    else {
        return;
    };
    let type_ref = qualifier_type_ref(q);
    let reported = ctx.in_progress.diagnostics.len();
    vlie_inference_member_attribution::member_access_and_type_resolution::report_unresolved_type_ref(
        ctx, expr_id, &type_ref,
    );
    if ctx.in_progress.diagnostics.len() == reported {
        report_not_enclosing(ctx, expr_id);
    }
}

/// J07003 at a `Q.this` or `Q.super` whose `Q` is no enclosing class.
fn report_not_enclosing<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    let (Expr::This {
        qualifier: Some(q), ..
    }
    | Expr::Super {
        qualifier: Some(q), ..
    }) = &ctx.bwsm.body.exprs[expr_id]
    else {
        return;
    };
    let name = smol_str::SmolStr::new(q.rsplit('.').next().unwrap_or(q));
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::NotAnEnclosingClass,
            ctx.expr_diagnostic_range(expr_id),
            [name],
        ));
}

/// A static boundary leaves the receiver type known. An invalid super
/// qualifier has no such type, so calls on it cannot select a method.
fn checked_receiver_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    qualifier: Option<Type<'db>>,
    ty: Type<'db>,
) -> Type<'db> {
    let expr = &ctx.bwsm.body.exprs[expr_id];
    let is_super = matches!(expr, Expr::Super { .. });
    let crossed = match qualifier.map(|q| q.kind(ctx.db)) {
        None => vlie_inference_type_lookup::body_scope_type_lookup::immediate_body_is_static(ctx),
        Some(TypeKind::Applied { base, .. }) => {
            let classes =
                vlie_inference_type_lookup::body_scope_type_lookup::lexical_enclosing_classes(ctx);
            // I.super selects a default method on the immediate receiver
            // (JLS 15.12.1). A class qualifier requires that exact instance.
            let owner = if is_super && is_interface(ctx, *base) {
                classes.first().filter(|(class, crossed)| {
                    !crossed
                        && vlie_type_hierarchy::supertypes::direct_supertypes(
                            ctx.db, ctx.view, *class,
                        )
                        .contains(base)
                })
            } else {
                classes.iter().find(|(class, _)| class == base)
            };
            let Some((_, crossed)) = owner else {
                report_not_enclosing(ctx, expr_id);
                return Type::new_error(ctx.db);
            };
            *crossed
        }
        Some(TypeKind::Error) => {
            report_unresolved_qualifier(ctx, expr_id);
            return ty;
        }
        Some(_) => return ty,
    };
    if crossed {
        let name = if is_super { "super" } else { "this" };
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::NonStaticReferenceFromStaticContext,
                ctx.expr_diagnostic_range(expr_id),
                [smol_str::SmolStr::new_static(name)],
            ));
    }
    ty
}

fn is_interface<'db>(ctx: &InferenceContext<'db>, owner: vlie_salsa::TypeId<'db>) -> bool {
    match vlie_hir_queries::local_class_item(ctx.db, owner) {
        Some(item) => matches!(
            item.kind,
            vlie_item_tree::ClassKind::Interface | vlie_item_tree::ClassKind::AnnotationDecl
        ),
        None => matches!(
            ctx.type_decl(owner).kind(ctx.db),
            vlie_declaration_types::DeclKind::Interface
                | vlie_declaration_types::DeclKind::FunInterface
                | vlie_declaration_types::DeclKind::AnnotationDecl
        ),
    }
}

/// Type a leaf expression, which has no children to schedule: a literal, a
/// name, `this`, `super`, a class literal or `continue`.
pub(super) fn eval_leaf<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    match &hir.body.exprs[expr_id] {
        Expr::Missing => {
            let ty = ctx.error_ty();
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::Literal(lit) => {
            let ty = infer_literal(ctx, &lit.kind);
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::LocalRef(binding_id) => {
            let base = ctx
                .binding_types
                .get(binding_id)
                .cloned()
                .unwrap_or_else(|| ctx.error_ty());
            let ty = if let InferTy::Resolved(t) = &base {
                InferTy::Resolved(
                    vlie_inference_expression_disambiguation::path_and_field_attribution::local_smartcast::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, expr_id, *binding_id, *t),
                )
            } else {
                base
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::Path(path) => {
            let ty = vlie_runtime::alloc_stats::measure_allocs(
                vlie_runtime::alloc_stats::Phase::EvalPath,
                || infer_path::<crate::worklist_walk::WorklistWalk>(ctx, expr_id, &path.segments),
            );
            let ty = if vlie_inference_diagnostics::kind_check::is_type_as_value(ctx, expr_id) {
                ctx.error_ty()
            } else {
                ty
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::This {
            qualifier: Some(qualifier),
        } if vlie_inference_context::utils::is_java(ctx) => {
            // JLS 15.8.4: `Outer.this` is the instance of the lexically
            // enclosing class `Outer`, whose name is in scope here.
            let resolved = receiver_qualifier(ctx, expr_id, qualifier);
            let ty = match resolved.kind(ctx.db) {
                TypeKind::Applied { base, .. } => {
                    vlie_inference_type_attribution::member_type_projection::identity_class_type(
                        ctx, *base,
                    )
                }
                _ => resolved,
            };
            let ty = checked_receiver_type(ctx, expr_id, Some(resolved), ty);
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }
        Expr::This { qualifier } if !is_java(ctx) => {
            let ty = match vlie_inference_receiver_lookup::receiver_scope::kotlin_this(
                ctx,
                expr_id,
                qualifier.as_deref(),
            ) {
                Some((id, declared)) => {
                    let narrowed =
                        vlie_inference_receiver_lookup::lexical_receiver_tower::smart_cast_receiver(
                            ctx, id, declared,
                        );
                    vlie_inference_type_attribution::member_type_projection::note_smart_cast(
                        ctx, expr_id, declared, narrowed,
                    );
                    InferTy::Resolved(narrowed)
                }
                None => ctx.error_ty(),
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::This { .. } => {
            // An explicit `this` must carry the enclosing class's own type
            // parameters symbolically (`FutureImpl<T>`, not raw `FutureImpl`)
            // — real Java never treats `this` as a raw-typed receiver inside
            // a generic class. A *bare* (implicit-`this`) field/method access
            // already resolves this way (`infer_path`'s `ResolvedName::Member`
            // branch uses `enclosing_class_type_with_identity_args`); only an
            // *explicit* `this.field` went through this different, raw path,
            // so `infer_field_access`'s substitution had no real type argument
            // to substitute the field's own declared type-parameter
            // occurrence with, and fell back to `Object` — e.g. vavr's
            // `FutureImpl<T>.toString()`: `final Option<Try<T>> value =
            // this.value;` (an explicit `this.` needed only to disambiguate
            // the field from a same-named local) inferred `this.value` as
            // `Option<Try<Object>>` instead of `Option<Try<T>>`.
            let mut ty = enclosing_class_type_with_identity_args(ctx);
            if is_java(ctx) {
                ty = checked_receiver_type(ctx, expr_id, None, ty);
            }
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }
        Expr::Super {
            qualifier,
            supertype,
        } if !is_java(ctx) => {
            let ty = vlie_inference_receiver_lookup::receiver_scope::kotlin_super(
                ctx,
                expr_id,
                qualifier.as_deref(),
                supertype.as_ref(),
            )
            .map_or_else(|| ctx.error_ty(), InferTy::Resolved);
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::Super { qualifier, .. } => {
            let mut super_ty = enclosing_superclass_type(ctx, qualifier.as_deref());
            let owner = qualifier
                .as_deref()
                .map(|q| receiver_qualifier(ctx, expr_id, q));
            if let Some(owner) = owner {
                ctx.in_progress.type_ref_resolutions.insert(
                    vlie_hir_queries::TypeRefSource::SuperQualifier { expr: expr_id },
                    owner,
                );
            }
            super_ty = checked_receiver_type(ctx, expr_id, owner, super_ty);
            if qualifier.is_some() {
                vlie_inference_type_attribution::member_type_projection::report_redundant_super_interface(ctx, expr_id, super_ty);
            }
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(super_ty));
        }
        Expr::ClassLiteral(type_ref) => {
            // Resolved in the body's scope, not through the import map alone:
            // `Bean.class` naming a nested type of the enclosing class is the
            // common shape, and import-only resolution silently produced
            // `Class<Error>` for it.
            let inner = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                ctx,
                type_ref,
                ctx.expr_position(expr_id),
            );
            // The literal names a type as a cast does, so a name that resolves
            // to none, or to two on-demand imports, is reported the same way.
            vlie_inference_member_attribution::member_access_and_type_resolution::report_unresolved_type_ref(ctx, expr_id, type_ref);
            // The literal's name names its class, `Foo` in `Foo[].class` the
            // element class.
            let mut named = inner;
            while let TypeKind::Array(element) = named.kind(ctx.db) {
                named = *element;
            }
            if let TypeKind::Applied { base, .. } = named.kind(ctx.db) {
                ctx.in_progress
                    .type_names
                    .insert(expr_id, vlie_hir_queries::TypeName::ClassLiteral(*base));
            }
            // JLS 15.8.2: a primitive class literal (`boolean.class`) has
            // type `Class<Boolean>` — a primitive can never itself be a
            // generic type argument, so `Class`'s own invariant `T` is
            // always the *boxed* wrapper, never the bare primitive. Without
            // this, `boolean.class` typed as `Class<boolean>`, structurally
            // distinct from the real `Class<Boolean>` any other expression
            // (`someObj.getClass()`, a `Class<Boolean>`-typed field, …)
            // produces — so comparing the two with `==` (a completely
            // ordinary, always-legal reference comparison in real Java)
            // read as comparing two unrelated types, spuriously reported as
            // `J08005 IncomparableTypes`.
            // `void.class` is a `Class<Void>` by the same rule.
            let inner = match inner.kind(ctx.db) {
                TypeKind::Primitive(p) => {
                    vlie_type_relations::subtype_checker::primitives::boxed_type(
                        *p, ctx.db, ctx.view,
                    )
                }
                TypeKind::Unit => crate::entry::java_lang_type(ctx.db, ctx.view, "Void"),
                // `C.class` is a `Class<|C|>`, so an inner class named bare
                // in its enclosing class's body loses that class's arguments.
                _ => vlie_inference_type_attribution::application_diagnostics::erasure(ctx, inner),
            };
            let ty = InferTy::Resolved(java_class_type(ctx.db, ctx.view, inner));
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::ClassRef(ClassRefTarget::Type(type_ref)) => {
            vlie_inference_member_attribution::class_ref::infer_class_ref_type(
                ctx, expr_id, type_ref,
            );
        }
        Expr::Continue { .. } => {
            vlie_inference_flow_attribution::loop_control_facts::record_jump(
                ctx,
                expr_id,
                vlie_inference_flow_facts::LoopJump::Continue,
            );
            let ty = InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull));
            ctx.in_progress.record_expr(expr_id, ty);
        }
        // A composite expression is scheduled by `eval_one`.
        Expr::Call { .. }
        | Expr::FieldAccess { .. }
        | Expr::Index { .. }
        | Expr::MethodRef { .. }
        | Expr::ClassRef(ClassRefTarget::Expr(_))
        | Expr::BinaryOp { .. }
        | Expr::UnaryOp { .. }
        | Expr::Assign { .. }
        | Expr::CompoundAssign { .. }
        | Expr::PreIncrement { .. }
        | Expr::PreDecrement { .. }
        | Expr::PostIncrement { .. }
        | Expr::PostDecrement { .. }
        | Expr::If { .. }
        | Expr::Loop { .. }
        | Expr::Assert { .. }
        | Expr::ForEach { .. }
        | Expr::Break { .. }
        | Expr::Return { .. }
        | Expr::Yield { .. }
        | Expr::Throw(_)
        | Expr::Block { .. }
        | Expr::Match { .. }
        | Expr::WhenIn { .. }
        | Expr::Cast { .. }
        | Expr::TypeCheck { .. }
        | Expr::New { .. }
        | Expr::NewAnonymous { .. }
        | Expr::ArrayNew { .. }
        | Expr::ArrayInit { .. }
        | Expr::Lambda { .. }
        | Expr::SafeCall { .. }
        | Expr::Elvis { .. }
        | Expr::NotNullAssert(_)
        | Expr::Try { .. }
        | Expr::Synchronized { .. }
        | Expr::StringConcat(_)
        | Expr::Spread(_)
        | Expr::Annotated { .. } => {}
    }
}

/// The type of an array creation whose element type is `element_type`, with
/// one array layer per size expression of its `dimensions`.
pub(super) fn array_creation_type<'db>(
    ctx: &InferenceContext<'db>,
    element_type: &vlie_item_tree::TypeRef,
    dimensions: usize,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    let mut ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
        ctx, element_type, at,
    );
    // One array layer per size expression (`new String[n][2]` is
    // rank 2); lowering already folded each unsized `[]` into the
    // element type, so `new int[]{…}` adds none.
    for _ in 0..dimensions {
        ty = Type::new(ctx.db, TypeKind::Array(ty), Nullability::NotNull);
    }
    ty
}

/// The component type the context expects of a bare `{expr, ...}` array
/// initializer, one with no declared `element_type` of its own.
///
/// JLS §10.6: such an initializer checks each element against the array's
/// *declared* component type from the surrounding context (`final long[] xs
/// = {-1};` widens the `int` literal `-1` to `long`), exactly like an
/// assignment — not against whatever the elements' own default types happen
/// to unify to.
pub(super) fn expected_array_component<'db>(
    ctx: &InferenceContext<'db>,
    element_type: &Option<vlie_item_tree::TypeRef>,
) -> Option<Type<'db>> {
    match (element_type, ctx.current_expected()) {
        (None, Some(InferTy::Resolved(t))) if !vlie_inference_context::utils::is_java(ctx) => {
            vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, *t)
        }
        (None, Some(InferTy::Resolved(t))) => match t.kind(ctx.db) {
            TypeKind::Array(elem) => Some(*elem),
            _ => None,
        },
        _ => None,
    }
}

/// The array class of a primitive type, such as `kotlin.IntArray`, that the
/// context expects of a Kotlin collection literal, which then makes one:
/// `[0]` is an `IntArray` where an annotation parameter declares one.
fn expected_primitive_array<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let InferTy::Resolved(expected) = ctx.current_expected()? else {
        return None;
    };
    let TypeKind::Applied { base, .. } = expected.kind(ctx.db) else {
        return None;
    };
    let fqn = base.fqn(ctx.db);
    let [class] = &fqn.class_path[..] else {
        return None;
    };
    let element = class.strip_suffix("Array")?;
    (fqn.package == "kotlin" && !element.is_empty()).then_some(*expected)
}

/// A Java diamond anonymous class creation whose constructor selection
/// passed: its class type arguments are inferred as a plain diamond's are,
/// from the arguments, and the target (JLS 15.9.3), and become the anonymous
/// class's supertype, which this returns (ADR-0543). A creation that applies
/// only by an unchecked conversion gives the raw class. An applicability
/// contradiction, or an inferred argument a program couldn't write, a
/// capture or an intersection, is `J10001`, javac's `cant.apply.diamond.1`
/// with `diamond.invalid.arg` or `diamond.invalid.args`
/// (`Attr.visitNewClass`, `Check.checkDiamondDenotable`), and leaves the
/// supertype's arguments unknown.
fn check_anonymous_diamond<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    extended: Type<'db>,
    args: &[ExprId<'db>],
) -> Option<Type<'db>> {
    if !is_java(ctx) {
        return None;
    }
    let TypeKind::Applied { base, .. } = extended.kind(ctx.db) else {
        return None;
    };
    let base = *base;
    if vlie_hir_queries::class_type_params(ctx.db, ctx.view, base).is_empty() {
        return None;
    }
    let inferred =
        if vlie_inference_candidate_preparation::candidate_preparation::diamond_applicability_fails(
            ctx, expr_id, base, args,
        ) {
            Some(AnonymousDiamond::Rejected)
        } else {
            vlie_inference_expressions::invocation_attribution::infer_anonymous_diamond::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, extended, args)
        };
    match inferred {
        // A type argument that mentions a type that didn't resolve leaves the
        // creation without a type of its own.
        Some(AnonymousDiamond::Supertype(supertype)) => {
            let TypeKind::Applied { args, .. } = supertype.kind(ctx.db) else {
                return None;
            };
            (!args
                .iter()
                .any(|a| a.inner().is_some_and(|t| t.has_error(ctx.db))))
            .then_some(supertype)
        }
        None => None,
        Some(AnonymousDiamond::Rejected) => {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::new(
                    vlie_diagnostics::DiagnosticKind::DiamondInferenceFailure,
                    ctx.expr_diagnostic_range(expr_id),
                ));
            None
        }
    }
}

/// The `SynchronizedOnValueBasedClass` warning: a `synchronized` statement
/// whose lock's static type is a value-based class, marked so by its class
/// file or its source declaration, whose instances have no identity a
/// monitor can rely on (JLS 14.19). Reported at the `synchronized` keyword,
/// as javac's `identity` lint does (`Attr.visitSynchronized`).
fn synchronized_on_value_based<'db>(
    ctx: &mut InferenceContext<'db>,
    statement: ExprId<'db>,
    lock: ExprId<'db>,
) {
    let kind = vlie_diagnostics::DiagnosticKind::SynchronizedOnValueBasedClass;
    let InferTy::Resolved(ty) = ctx.expr_ty(lock) else {
        return;
    };
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return;
    };
    if !ctx.check_enabled(kind) {
        return;
    }
    vlie_runtime::counters::record_check(kind);
    if !vlie_type_hierarchy::identity::is_value_based(ctx.db, ctx.view, *base) {
        return;
    }
    let Some(&keyword) = ctx.bwsm.source_map.statement_keyword_in_body(&statement) else {
        return;
    };
    let display_ty = if crate::entry::has_unprintable_type(ctx.db, ty) {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: *base,
                args: Box::default(),
                outer: None,
            },
            ty.nullability(ctx.db),
        )
    } else {
        ty
    };
    let name = ctx.type_printer().display_type(display_ty);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            keyword,
            [smol_str::SmolStr::new(name)],
        ));
}

/// J14008: flag a `new X()` whose resolved `X` is an interface, enum, or
/// abstract class — none has an invocable constructor. The result still types
/// as `X` for recovery. Java-only; anonymous-subclass creation takes the
/// separate `Expr::NewAnonymous` path and is unaffected.
fn maybe_emit_abstract_instantiation<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    ty: Type<'db>,
) {
    if !vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return;
    };
    // An enum constant's own creation is the one creation of an enum javac
    // allows (`Attr.visitNewClass`), unless javac marked the enum abstract.
    let decl = ctx.type_decl(*base);
    let is_abstract_kind = if is_enum_constant_creation(ctx, expr_id) {
        vlie_type_overrides::abstract_members::enum_marked_abstract(
            ctx.db,
            ctx.func.file(ctx.db),
            *base,
        )
    } else {
        matches!(
            decl.kind(ctx.db),
            vlie_declaration_types::DeclKind::Interface
                | vlie_declaration_types::DeclKind::FunInterface
                | vlie_declaration_types::DeclKind::Enum
                | vlie_declaration_types::DeclKind::AnnotationDecl
        ) || (decl.kind(ctx.db).is_class_like()
            && decl
                .modifiers(ctx.db)
                .contains(vlie_item_tree::Modifiers::ABSTRACT))
    };
    if !is_abstract_kind {
        return;
    }
    let display_ty = if crate::entry::has_unprintable_type(ctx.db, ty) {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: *base,
                args: Box::default(),
                outer: None,
            },
            ty.nullability(ctx.db),
        )
    } else {
        ty
    };
    let name = ctx.type_printer().display_type(display_ty);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::AbstractTypeInstantiation,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(&name)],
        ));
}

/// J07004 and J07008: a qualified creation, `outer.new C()`, whose class `C`
/// is no inner class and so takes no enclosing instance (JLS 15.9.1). `C` is
/// the member type of the outer instance's type that `created` resolved to,
/// which only this walk knows: a type of the same simple name declared
/// around the creation is a different class. An anonymous class of an
/// interface reports its qualifier, as javac does.
fn report_qualified_creation_of_non_inner<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    outer: ExprId<'db>,
    created: Type<'db>,
    anonymous: bool,
) {
    if !vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let TypeKind::Applied { base, .. } = created.kind(ctx.db) else {
        return;
    };
    let decl = ctx.type_decl(*base);
    let inner = if vlie_hir_queries::is_local_or_anonymous(ctx.db, *base) {
        vlie_hir_queries::is_inner_body_class(ctx.db, *base)
    } else {
        decl.is_inner_class(ctx.db)
    };
    if inner {
        return;
    }
    let name = smol_str::SmolStr::new(base.fqn(ctx.db).class_path.last().map_or("", |n| n));
    // A name the outer type has no member type of is unresolved, not this.
    let member = match ctx.expr_ty(outer) {
        InferTy::Resolved(outer_ty) => match outer_ty.kind(ctx.db) {
            TypeKind::Applied { base: owner, .. } => {
                vlie_type_hierarchy::supertypes::nested_type_in(ctx.db, ctx.view, *owner, &name)
                    == Some(*base)
            }
            _ => false,
        },
        _ => false,
    };
    if !member {
        return;
    }
    let diagnostic = if anonymous && is_interface(ctx, *base) {
        vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::AnonymousInterfaceQualifiedNew,
            ctx.expr_diagnostic_range(outer),
            [name],
        )
    } else {
        vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::QualifiedNewOfStaticClass,
            ctx.creation_range(expr_id),
            [name],
        )
    };
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// Whether `expr_id` is the creation that initializes the enum constant
/// whose body is under inference (JLS 8.9.3).
fn is_enum_constant_creation<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    ctx.bwsm.body.body_expr == Some(expr_id) && vlie_hir_queries::is_enum_constant(ctx.db, ctx.func)
}

/// K46001: a Java platform-type (`Unknown` nullability) value assigned into a
/// `var` whose declared type is non-null (`javaVar = platformValue`). Mirrors
/// the `let_binding_type` initializer check for plain reassignment, since a
/// `var`'s declared type does not get re-checked by the initializer path once
/// it is a standalone statement rather than a `Stmt::Let`.
fn maybe_emit_assign_platform_coercion<'db>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
) {
    if is_java(ctx) {
        return;
    }
    let Some(binding) = ctx.resolve_local(target) else {
        return;
    };
    let Some(InferTy::Resolved(declared)) = ctx.binding_types.get(&binding).cloned() else {
        return;
    };
    if declared.nullability(ctx.db) != Nullability::NotNull
        || vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, declared)
    {
        return;
    }
    let InferTy::Resolved(actual) = ctx.expr_ty(value) else {
        return;
    };
    if actual.nullability(ctx.db) != Nullability::Unknown
        || actual.warning_enhancement(ctx.db).is_some()
        || crate::entry::has_unprintable_type(ctx.db, actual)
        || crate::entry::has_unprintable_type(ctx.db, declared)
    {
        return;
    }
    if !vlie_inference_receiver_lookup::operand_types::platform_coercion_checked(ctx) {
        return;
    }
    let label = ctx.type_printer().display_type(actual);
    let range = ctx.expr_diagnostic_range(value);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KPlatformTypeCoercion,
            range,
            [smol_str::SmolStr::new(&label)],
        ));
}

// ── Literals ─────────────────────────────────────────────────────────────

fn infer_literal<'db>(ctx: &InferenceContext<'db>, kind: &LiteralKind) -> InferTy<'db> {
    // Java assignment and return attribution keeps the error of a written
    // target type, even for an otherwise independently typed literal. An
    // unknown target is a different context, leaving the literal's type
    // available for recovery.
    if vlie_inference_context::utils::is_java(ctx)
        && matches!(ctx.expected(), Expected::Type(InferTy::Resolved(target))
            if matches!(target.kind(ctx.db), TypeKind::Error))
    {
        return ctx.error_ty();
    }
    match kind {
        LiteralKind::Unit => InferTy::Resolved(ctx.unit_type()),
        LiteralKind::Bool(_) => InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
        LiteralKind::Int(value) => {
            vlie_inference_expression_disambiguation::integer_literal::literal_type(ctx, *value)
        }
        // A Kotlin number of any other kind has its one type.
        LiteralKind::Long(_) | LiteralKind::Float(_) | LiteralKind::Double(_)
            if !vlie_inference_context::utils::is_java(ctx) =>
        {
            InferTy::Resolved(ctx.value_type(match kind {
                LiteralKind::Long(_) => PrimitiveType::Long,
                LiteralKind::Float(_) => PrimitiveType::Float,
                _ => PrimitiveType::Double,
            }))
        }
        LiteralKind::Long(_) => InferTy::LongLiteral,
        LiteralKind::Float(_) => InferTy::FloatLiteral,
        LiteralKind::Double(_) => InferTy::DoubleLiteral,
        LiteralKind::Char(_) => InferTy::Resolved(ctx.value_type(PrimitiveType::Char)),
        LiteralKind::String(_) => InferTy::Resolved(string_type(ctx.db, ctx.view)),
        LiteralKind::Null if vlie_inference_context::utils::is_java(ctx) => {
            InferTy::Resolved(Type::java_null_type(ctx.db))
        }
        LiteralKind::Null => InferTy::Resolved(Type::null_type(ctx.db)),
        LiteralKind::UInt(value) => unsigned_literal(ctx, *value),
        LiteralKind::ULong(_) => InferTy::Resolved(vlie_type_views::kotlin_view::builtin(
            ctx.db, ctx.view, "ULong",
        )),
    }
}

/// The type of a Kotlin literal `value` with the suffix `u`: the unsigned
/// type the context expects when it holds the value, or else `UInt`, and
/// `ULong` for a value past its 32 bits.
fn unsigned_literal<'db>(ctx: &InferenceContext<'db>, value: u64) -> InferTy<'db> {
    use vlie_salsa::WellKnownType as W;
    let named = |name| {
        InferTy::Resolved(vlie_type_views::kotlin_view::builtin(
            ctx.db, ctx.view, name,
        ))
    };
    if let Some(InferTy::Resolved(expected)) = ctx.current_expected() {
        for (class, name, max) in [
            (W::KotlinUByte, "UByte", u64::from(u8::MAX)),
            (W::KotlinUShort, "UShort", u64::from(u16::MAX)),
            (W::KotlinULong, "ULong", u64::MAX),
        ] {
            if value <= max && expected.is_bare(ctx.db, class) {
                return named(name);
            }
        }
    }
    named(if u32::try_from(value).is_ok() {
        "UInt"
    } else {
        "ULong"
    })
}

/// The type of a Java unary operation by the operator table (JLS 15.15),
/// reporting J08008 where no rule applies, or `None` to leave it to the
/// general rules: an operand that didn't resolve, and a sign on a literal,
/// whose literal type keeps the constant narrowable.
fn java_unary_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    operand: &InferTy<'db>,
    op: UnaryOp,
) -> Option<InferTy<'db>> {
    use vlie_type_model::constant::{OperatorResult as R, UnaryOperator as U};
    let (operator, symbol) = match op {
        UnaryOp::Plus => (U::Plus, "+"),
        UnaryOp::Neg => (U::Neg, "-"),
        UnaryOp::BitNot => (U::BitNot, "~"),
        UnaryOp::Not => (U::Not, "!"),
    };
    let o = vlie_inference_type_attribution::operand_attribution::java_operand(ctx.db, operand)?;
    match vlie_type_model::constant::unary_result(operator, o) {
        R::Primitive(p) => {
            if ctx.record_lowering_facts
                && let Expr::UnaryOp { expr: inner, .. } = ctx.bwsm.body.exprs[expr_id]
            {
                ctx.operator_targets.insert(inner, ctx.value_type(p));
            }
            if matches!(
                operand,
                InferTy::IntLiteral
                    | InferTy::LongLiteral
                    | InferTy::FloatLiteral
                    | InferTy::DoubleLiteral
            ) {
                None
            } else {
                Some(InferTy::Resolved(ctx.value_type(p)))
            }
        }
        R::NotApplicable => {
            let range = vlie_inference_receiver_lookup::operand_types::operator_range(ctx, expr_id);
            vlie_inference_receiver_lookup::operand_types::report_operator_not_applicable(
                ctx,
                range,
                symbol,
                &[operand],
            );
            Some(InferTy::Resolved(Type::new_error(ctx.db)))
        }
        R::String | R::ReferenceComparison | R::Incomparable => None,
    }
}

/// A Kotlin augmented assignment (`+=`, `-=`, `*=`, `/=`, `%=`) on a
/// definitely non-lvalue target is valid only when the target's type provides
/// a matching `*Assign` member or in-scope extension operator (e.g.
/// `plusAssign`). When the target is a non-lvalue and provably lacks such an
/// operator, report `K21003` (`KVariableExpected`) at the target expression.
/// Whether it did.
fn check_kotlin_compound_assignment<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
    op: vlie_hir_queries::BinaryOp,
) -> bool {
    use vlie_hir_queries::BinaryOp;
    use vlie_name_resolution::ConventionName;

    // Parenthesized LHS is already reported by `KWrappedLhsInAssignment` (K01066).
    if ctx
        .bwsm
        .source_map
        .parenthesized_range_in_body(&target)
        .is_some()
    {
        return false;
    }
    let conventions: &[ConventionName] = match op {
        BinaryOp::Add => &[ConventionName::PlusAssign],
        BinaryOp::Sub => &[ConventionName::MinusAssign],
        BinaryOp::Mul => &[ConventionName::TimesAssign],
        BinaryOp::Div => &[ConventionName::DivAssign],
        BinaryOp::Mod => &[ConventionName::RemAssign, ConventionName::ModAssign],
        _ => return false,
    };
    let mut inner = target;
    while let Expr::Annotated { expr, .. } = &ctx.bwsm.body.exprs[inner] {
        inner = *expr;
    }
    let definitely_not_lvalue = matches!(
        ctx.bwsm.body.exprs[inner],
        Expr::Literal(_)
            | Expr::StringConcat(_)
            | Expr::This { .. }
            | Expr::ClassLiteral(_)
            | Expr::Call { .. }
            | Expr::MethodRef { .. }
            | Expr::BinaryOp { .. }
            | Expr::UnaryOp { .. }
            | Expr::PreIncrement { .. }
            | Expr::PreDecrement { .. }
            | Expr::PostIncrement { .. }
            | Expr::PostDecrement { .. }
            | Expr::If { .. }
            | Expr::Match { .. }
            | Expr::Try { .. }
            | Expr::Cast { .. }
            | Expr::TypeCheck { .. }
            | Expr::Lambda { .. }
            | Expr::Elvis { .. }
            | Expr::NotNullAssert(_)
            | Expr::ArrayInit { .. }
    );
    if !definitely_not_lvalue {
        return false;
    }
    let reported = vlie_inference_expressions::invocation_attribution::value_lacks_operators::<
        crate::worklist_walk::WorklistWalk,
    >(ctx, expr_id, target, value, conventions);
    if reported {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::new(
                vlie_diagnostics::DiagnosticKind::KVariableExpected,
                ctx.expr_diagnostic_range(target),
            ));
    }
    reported
}

/// A Java compound assignment `t op= v` is `t = (T) (t op v)` (JLS
/// 15.26.2): J08008 when `op` doesn't apply to the operands, and J08001 when
/// the result is a `String` the target can't hold, as `int i; i += "a";`.
fn check_java_compound_assignment<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
    op: vlie_hir_queries::BinaryOp,
) {
    use vlie_type_model::constant::{Operand as O, OperatorResult as R};
    let (target_ty, value_ty) = (ctx.expr_ty(target), ctx.expr_ty(value));
    let Some(operator) = vlie_inference_receiver_lookup::operand_types::java_binary_operator(op)
    else {
        return;
    };
    let (Some(t), Some(v)) = (
        vlie_inference_type_attribution::operand_attribution::java_operand(ctx.db, &target_ty),
        vlie_inference_type_attribution::operand_attribution::java_operand(ctx.db, &value_ty),
    ) else {
        return;
    };
    match vlie_type_model::constant::binary_result(operator, t, v) {
        R::NotApplicable => {
            let symbol = format!(
                "{}=",
                vlie_inference_receiver_lookup::operand_types::binary_symbol(op)
            );
            let range = vlie_inference_receiver_lookup::operand_types::operator_range(ctx, expr_id);
            vlie_inference_receiver_lookup::operand_types::report_operator_not_applicable(
                ctx,
                range,
                &symbol,
                &[&target_ty, &value_ty],
            );
        }
        R::String if t != O::String => {
            let InferTy::Resolved(target_type) = target_ty else {
                return;
            };
            // The result of string concatenation undergoes the implicit cast
            // to the left-hand type (JLS 15.26.2), including its supertypes.
            if vlie_type_relations::castability::castability(
                ctx.db,
                ctx.view,
                string_type(ctx.db, ctx.view),
                target_type,
            ) != vlie_type_relations::castability::Castability::Never
            {
                return;
            }
            let want = ctx.type_printer().display_type(target_type);
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::TypeMismatch,
                    ctx.expr_diagnostic_range(expr_id),
                    [
                        smol_str::SmolStr::new("String"),
                        smol_str::SmolStr::new(&want),
                    ],
                ));
        }
        _ => {}
    }
}

/// Emit [`KThrowableTypeMismatch`] (K23001) when a Kotlin `throw` operand is
/// not a subtype of `kotlin.Throwable`.
///
/// The operand is tested with [`is_subtype`](SubtypeChecker::is_subtype)
/// against the non-null `Throwable`, so a nullable `Throwable?` operand and the
/// `null` literal are reported, as kotlinc does. A type the engine could not
/// resolve (an error type, an unsolved variable, or a platform type of unknown
/// nullability) stays silent.
///
/// [`KThrowableTypeMismatch`]: vlie_diagnostics::DiagnosticKind::KThrowableTypeMismatch
fn maybe_emit_throwable_type_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    throw: ExprId<'db>,
    operand: ExprId<'db>,
    operand_ty: &InferTy<'db>,
) {
    // A Java `throw` operand is assigned to `Throwable` (JLS 14.18), so it
    // takes the ordinary assignment check and its `prob.found.req`, which
    // javac reports at the statement (`Attr.visitThrow`).
    if vlie_inference_context::utils::is_java(ctx) {
        if let Some(throwable) =
            vlie_declaration_index::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Throwable")
        {
            let target = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: throwable,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::Unknown,
            );
            let before = ctx.in_progress.diagnostics.len();
            vlie_inference_invocation_checks::assignment_and_nullability_checks::check_java_assignment(
                ctx,
                operand,
                operand_ty,
                &InferTy::Resolved(target),
            );
            if ctx.in_progress.diagnostics.len() > before
                && let Some(&at) = ctx.java_sites().throw_position_in_body(&throw)
            {
                for diagnostic in &mut ctx.in_progress.diagnostics[before..] {
                    *diagnostic = diagnostic.clone().with_reported_at(at);
                }
            }
        }
        return;
    }
    if !operand_is_unnarrowable(ctx, operand) {
        return;
    }
    let Some(type_name) = non_throwable_name(ctx, operand_ty, false) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(operand);
    push_throwable_mismatch(ctx, range, &type_name);
}

/// Report K23001 at `range` for the non-`Throwable` type `type_name`.
fn push_throwable_mismatch(
    ctx: &mut InferenceContext<'_>,
    range: rowan::TextRange,
    type_name: &str,
) {
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KThrowableTypeMismatch,
            range,
            [smol_str::SmolStr::new(type_name)],
        ));
}

/// The non-null `kotlin.Throwable` (`java.lang.Throwable` when the Kotlin
/// alias is not visible, or the modeled `kotlin.Throwable` builtin when no
/// standard library is on the classpath).
fn kotlin_throwable<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    let base =
        vlie_declaration_index::resolve_type_id_from(ctx.db, ctx.file, "kotlin", "Throwable")
            .or_else(|| {
                vlie_declaration_index::resolve_type_id_from(
                    ctx.db,
                    ctx.file,
                    "java.lang",
                    "Throwable",
                )
            })
            .or_else(|| {
                vlie_declaration_index::kotlin_builtin_type_id_in_view(
                    ctx.db,
                    ctx.view,
                    "Throwable",
                )
            })?;
    Some(Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Whether `type_` is a kind whose supertype chain the engine reads in full:
/// a primitive, `Unit`, `Nothing`, or a class whose every ancestor resolves.
/// A type parameter, an intersection, or a class with an unresolved or aliased
/// supertype may still extend `Throwable`, so it is not.
fn supertypes_known<'db>(ctx: &InferenceContext<'db>, type_: Type<'db>) -> bool {
    match type_.kind(ctx.db) {
        TypeKind::Primitive(_) | TypeKind::Unit | TypeKind::Never => true,
        TypeKind::Applied { .. } => {
            vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved(
                ctx, type_,
            )
        }
        _ => false,
    }
}

/// The printed name of `ty` when it is definitely not a subtype of
/// `kotlin.Throwable`; `None` when it is, or when that cannot be decided.
/// `Nothing` is reported when `reject_nothing` is set (a `catch` parameter at
/// a language level with `ProhibitNothingAsCatchParameter`).
fn non_throwable_name<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
    reject_nothing: bool,
) -> Option<String> {
    let throwable = kotlin_throwable(ctx)?;
    let name = match ty {
        // A bare numeric literal (`throw 42`, `throw 3.14`) is a primitive.
        InferTy::IntLiteral => "Int".to_string(),
        InferTy::LongLiteral => "Long".to_string(),
        InferTy::FloatLiteral => "Float".to_string(),
        InferTy::DoubleLiteral => "Double".to_string(),
        InferTy::Var(_) => return None,
        InferTy::Resolved(t) => {
            if t.has_error(ctx.db)
                || t.nullability(ctx.db) == Nullability::Unknown
                || !supertypes_known(ctx, *t)
            {
                return None;
            }
            let rejected_nothing = reject_nothing
                && match t.kind(ctx.db) {
                    TypeKind::Never => true,
                    TypeKind::Applied { base, .. } => {
                        base.is(ctx.db, vlie_salsa::WellKnownType::KotlinNothing)
                    }
                    _ => false,
                };
            if !rejected_nothing && SubtypeChecker::new(ctx.db, ctx.view).is_subtype(*t, throwable)
            {
                return None;
            }
            let name = ctx.type_printer().display_type(*t);
            // An anonymous object has no simple name.
            if name == "<empty>" {
                "<anonymous>".to_string()
            } else {
                name
            }
        }
    };
    Some(name)
}

/// Whether the `throw` operand `operand` is an expression no smart cast can
/// narrow: a literal or a call result, or a name read exactly once (the
/// `throw` itself), so no check, elvis, or `is` test on it can precede it.
/// Any other reference (`this`, a property, a name read again elsewhere) may
/// carry a narrowing the flow model does not cover, so it is not reported.
fn operand_is_unnarrowable<'db>(ctx: &InferenceContext<'db>, operand: ExprId<'db>) -> bool {
    match &ctx.bwsm.body.exprs[operand] {
        Expr::Literal(_)
        | Expr::StringConcat(_)
        | Expr::Call { .. }
        | Expr::New { .. }
        | Expr::NewAnonymous { .. } => true,
        // A bare name, matched by spelling so a shadowing name only widens
        // what stays silent.
        Expr::Path(path) if path.segments.len() == 1 => {
            ctx.bwsm
                .body
                .exprs
                .iter()
                .filter(|(_, e)| matches!(e, Expr::Path(other) if other.segments == path.segments))
                .count()
                == 1
        }
        _ => false,
    }
}

/// Report K23001 for each `catch` parameter type that is not a subtype of
/// `kotlin.Throwable`, anchored on the parameter name.
pub(super) fn check_catch_parameter_throwable<'db>(
    ctx: &mut InferenceContext<'db>,
    catch: &vlie_hir_queries::CatchClause<'db>,
    exc_ty: &InferTy<'db>,
) {
    if ctx.fim().language.is_kotlin()
        && let Some(range) = ctx.bwsm.source_map.binding_name_range_in_body(catch.binding)
        // A type parameter in a `catch` clause is K09014's.
        && !matches!(exc_ty, InferTy::Resolved(t) if t.has_type_param(ctx.db))
        && let reject_nothing =
            vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db))
                .kotlin_feature_enabled("ProhibitNothingAsCatchParameter")
        && let Some(type_name) = non_throwable_name(ctx, exc_ty, reject_nothing)
    {
        push_throwable_mismatch(ctx, range, &type_name);
    }
}
