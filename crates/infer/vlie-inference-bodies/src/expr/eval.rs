// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use vlie_hir_queries::{BinaryOp, ClassRefTarget, Expr, ExprId, LiteralKind, UnaryOp};
pub(super) use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

pub(super) use vlie_inference_context::context::{
    Expected, InferenceContext, resolve_type_ref_with_owner,
};
pub(super) use vlie_type_relations::SubtypeChecker;

use super::post::{
    array_creation_type, check_catch_parameter_throwable, eval_leaf, expected_array_component,
};
pub(super) use crate::worklist_walk::run_worklist;
pub(super) use vlie_inference_call_completion::kotlin_call_postponed::schedule_call;
pub(super) use vlie_inference_call_selection::branch_type_join::lub_infer;
pub(super) use vlie_inference_call_selection::unstable_smartcast::Settled;
pub(super) use vlie_inference_callback_attribution::method_reference_attribution::infer_method_ref_combine;
pub(super) use vlie_inference_candidate_mapping::setter_access::Write;
pub(super) use vlie_inference_context::expression_walk::{
    PostStep, Step, push_post, sched_child, sched_child_with_expected,
};
pub(super) use vlie_inference_context::utils::is_java;
pub(super) use vlie_inference_context::utils::{java_class_type, string_type};
pub(super) use vlie_inference_expression_disambiguation::path_and_field_attribution::infer_path;
pub(super) use vlie_inference_expressions::expression_lookup::{infer_field_access, infer_index};
pub(super) use vlie_inference_expressions::lambda_and_constructor_scheduling::schedule_lambda;
pub(super) use vlie_inference_flow_attribution::smart_cast_invalidation::clear_narrowings_for_target;
pub(super) use vlie_inference_member_attribution::member_access_and_type_resolution::enclosing_superclass_type;
pub(super) use vlie_inference_receiver_lookup::call_site::AnonymousDiamond;
pub(super) use vlie_inference_receiver_lookup::operand_types::strip_nullable_infer;
pub(super) use vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id;
pub(super) use vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type_with_identity_args;

// ── Expressions ──────────────────────────────────────────────────────────

/// Infer the type of `root` and every expression under it, driving the walk with
/// the non-recursive worklist. On return, `root`'s type is recorded and returned.
pub fn infer_expr<'db>(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) -> InferTy<'db> {
    run_worklist(ctx, root);
    ctx.expr_ty(root)
}

/// A block-bodied Kotlin function discards its last expression. Its declared
/// result targets explicit returns, whereas a lambda literal's tail supplies
/// its result. A synthetic block in an expression body is still a value.
fn discarded_function_tail<'db>(ctx: &InferenceContext<'db>, block: ExprId<'db>) -> bool {
    if is_java(ctx)
        || !ctx
            .bwsm
            .source_map
            .expr_source(block)
            .and_then(|ptr| ptr.as_ref())
            .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_BLOCK)
    {
        return false;
    }
    if ctx.bwsm.body.body_expr == Some(block) {
        return true;
    }
    ctx.lambda_return_frames.last().is_some_and(|frame| {
        matches!(
            frame.scope,
            vlie_hir_queries::ReturnScope::KotlinFunction { .. }
        ) && matches!(ctx.bwsm.body.exprs[frame.lambda], Expr::Lambda { body, .. } if body == block)
    })
}

/// Evaluate one expression node in the non-recursive walk. Leaves are typed and
/// recorded directly; every other node schedules its children (with any
/// per-child expected type) and pushes a [`PostStep`] naming its post-child
/// logic, [`super::post_expr`], which reads the children's recorded types and records
/// this node's type. No arm recurses into a child — the driver
/// ([`run_worklist`]) does the descent.
pub fn eval_one<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    stack: &mut Vec<Step<'db>>,
) {
    vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::EvalOne, || {
        // The frame lies around every step the expression schedules.
        let informed =
            vlie_inference_type_lookup::implicit_parameter_context::informed_frame(ctx, expr_id);
        if informed.is_some() {
            stack.push(Step::PopExpected);
        }
        eval_one_counted(ctx, expr_id, stack);
        if let Some(frame) = informed {
            stack.push(Step::PushExpected(frame));
        }
    });
}

/// The body of [`eval_one`], split out so the allocation span wraps exactly one
/// node's dispatch. Post steps run later, from the driver loop, so their cost
/// lands outside the span — the count is what evaluating a node costs *before*
/// its children are typed.
fn eval_one_counted<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    stack: &mut Vec<Step<'db>>,
) {
    // Hold the body alive by refcount rather than deep-cloning the node, so
    // the match binds by reference into storage that outlives the whole walk
    // while the arms take `ctx` mutably.
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    match &hir.body.exprs[expr_id] {
        Expr::FieldAccess { receiver, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            // A safe call's receiver is already evaluated and settled by
            // `sched_safe_chain`; re-scheduling it here would re-apply an
            // unstable smart cast before the selector resolves.
            if !ctx.safe_call_inner.contains_key(&expr_id) {
                // A field access's receiver is a standalone expression in both
                // languages (JLS 15.11.1), as a call's is: `int a =
                // pair.apply(f)._2;` gives `apply` no target, nor does Kotlin's
                // `val a: Int = make(sink).length` give `make` one.
                crate::worklist_walk::sched_child_with_expected(
                    stack,
                    *receiver,
                    Expected::Nothing,
                );
            }
        }

        Expr::Index { base, index } => {
            push_post(stack, PostStep::Expr(expr_id));
            // Neither the base nor the index takes the enclosing expression's
            // expected type: in Java it is not a poly context, and in Kotlin
            // `base[index]` desugars to `base.get(index)` where `base` is the
            // receiver and `index` is the call's argument.
            vlie_inference_operand_attribution::operator_argument_shapes::schedule_argument(
                ctx, stack, expr_id, *index, true,
            );
            crate::worklist_walk::sched_operand(stack, *base, true);
        }

        Expr::UnaryOp { op, expr: inner } => {
            push_post(stack, PostStep::Expr(expr_id));
            let java = vlie_inference_context::utils::is_java(ctx);
            if java
                && *op == vlie_hir_queries::UnaryOp::Not
                && vlie_inference_context::utils::is_synthetic(ctx, expr_id)
            {
                // The synthetic `!cond` of a loop or an `assert` stands for
                // its condition, which has target type `boolean` as an `if`'s
                // has (`flow::schedule_if`, JLS 14.10, 14.12-14.14):
                // `while (inv.getArgument(4))` infers `Boolean` and unboxes.
                let bool_ty = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
                crate::worklist_walk::sched_child_with_expected(
                    stack,
                    *inner,
                    Expected::Type(bool_ty),
                );
            } else {
                crate::worklist_walk::sched_operand(stack, *inner, java);
            }
        }

        Expr::Assign { target, value } => {
            push_post(stack, PostStep::Expr(expr_id));
            if vlie_inference_context::utils::is_java(ctx) {
                // The value is in an assignment context (JLS 15.26), so a
                // generic call or a diamond on the right infers against the
                // variable's type, as a declaration's initializer does: the
                // target is typed first, then the value under it.
                push_post(
                    stack,
                    PostStep::AssignValue {
                        target: *target,
                        value: *value,
                    },
                );
                sched_child(stack, *target);
            } else if vlie_inference_receiver_lookup::assignment_plugin_configuration::is_configured(
                ctx,
            ) {
                let expected =
                    vlie_inference_candidate_mapping::property_assignment_types::assigned_type::<
                        crate::worklist_walk::WorklistWalk,
                    >(ctx, *target);
                push_post(
                    stack,
                    PostStep::KotlinAssignValue {
                        target: *target,
                        value: *value,
                        expected,
                    },
                );
                sched_child(stack, *target);
            } else {
                // An indexed target is a call of `set`, so its receiver and
                // index run standalone before the value. Any other Kotlin
                // target (local, property, or member property `a.b`) evaluates
                // first so its type supplies the expected type of `value`.
                match &hir.body.exprs[*target] {
                    Expr::Index { base, index } => {
                        push_post(
                            stack,
                            PostStep::IndexedAssignmentValue {
                                target: *target,
                                value: *value,
                            },
                        );
                        crate::worklist_walk::sched_operand(stack, *index, true);
                        crate::worklist_walk::sched_operand(stack, *base, true);
                    }
                    Expr::Call {
                        receiver: Some(base),
                        args,
                        ..
                    } if vlie_inference_receiver_lookup::call_site::is_index_call(ctx, *target) => {
                        push_post(
                            stack,
                            PostStep::IndexedAssignmentValue {
                                target: *target,
                                value: *value,
                            },
                        );
                        for &index in args.iter().rev() {
                            crate::worklist_walk::sched_operand(stack, index, true);
                        }
                        crate::worklist_walk::sched_operand(stack, *base, true);
                    }
                    _ => {
                        push_post(
                            stack,
                            PostStep::AssignValue {
                                target: *target,
                                value: *value,
                            },
                        );
                        sched_child(stack, *target);
                    }
                }
            }
        }

        Expr::CompoundAssign { target, value, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            vlie_inference_operand_attribution::operator_argument_shapes::schedule_argument(
                ctx, stack, expr_id, *value, false,
            );
            sched_child(stack, *target);
        }

        Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => {
            push_post(stack, PostStep::Expr(expr_id));
            sched_child(stack, *target);
        }

        Expr::Loop { body, step, .. } => {
            vlie_inference_flow_attribution::smart_cast_invalidation::clear_loop_narrowings(
                ctx, *body,
            );
            if let Some(step) = *step {
                vlie_inference_flow_attribution::smart_cast_invalidation::clear_loop_narrowings(
                    ctx, step,
                );
            }
            let java = vlie_inference_context::utils::is_java(ctx);
            if java {
                ctx.refinements.defer_continuation();
            } else {
                ctx.refinements
                    .begin_loop(expr_id, ctx.lambda_return_frames.len());
            }
            push_post(stack, PostStep::Expr(expr_id));
            if let Some(step) = *step {
                sched_child(stack, step);
                if !java {
                    push_post(stack, PostStep::LoopAfterBody(expr_id));
                }
            }
            sched_child(stack, *body);
        }

        Expr::Assert { condition, .. } => {
            vlie_inference_receiver_lookup::operand_types::schedule_if(
                ctx, stack, expr_id, *condition,
            );
        }

        Expr::ForEach { source, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            sched_child_with_expected(stack, *source, Expected::Nothing);
        }

        Expr::Break { value, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            if let Some(v) = value {
                sched_child(stack, *v);
            }
        }

        Expr::Return { value, .. } => {
            // J20004/J20005: reconcile the return value's presence with the
            // enclosing method's declared return kind (pre-child; needs only
            // whether a value is present). Skipped inside lambdas.
            if ctx.lambda_depth == 0 {
                use vlie_inference_context::context::ReturnExpectation;
                match (&ctx.fn_return, &value) {
                    (ReturnExpectation::Value(ty), None) if !ty.has_error(ctx.db) => {
                        let want = ctx.type_printer().display_type(*ty);
                        ctx.in_progress
                            .diagnostics
                            .push(vlie_diagnostics::Diagnostic::with_args(
                                vlie_diagnostics::DiagnosticKind::MissingReturnValue,
                                ctx.expr_diagnostic_range(expr_id),
                                [smol_str::SmolStr::new(&want)],
                            ));
                    }
                    (ReturnExpectation::Void, Some(_)) => {
                        let diagnostic = vlie_diagnostics::Diagnostic::new(
                            vlie_diagnostics::DiagnosticKind::UnexpectedReturnValue,
                            ctx.expr_diagnostic_range(expr_id),
                        )
                        .with_before_attribution();
                        // javac reports it at the value, before it attributes
                        // that (`Attr.visitReturn`).
                        let value_at = ctx.java_sites().return_value_position_in_body(&expr_id);
                        let diagnostic = match value_at {
                            Some(&at) => diagnostic.with_reported_at(at),
                            None => diagnostic,
                        };
                        ctx.in_progress.diagnostics.push(diagnostic);
                    }
                    _ => {}
                }
                // K12002: `return null` against a non-null Kotlin declared return
                // type. Structural (literal-null) check — no typing of `v` needed.
                if let Some(v) = value {
                    crate::entry::maybe_emit_null_return(ctx, *v);
                }
            }
            push_post(stack, PostStep::Expr(expr_id));
            if let Some(v) = *value {
                // A Java block hides the expected type from its statements
                // (`Expr::Block`), so a `return` value takes its target from
                // the return-target stack instead: the enclosing method's or
                // lambda's return type, and nothing else (JLS §14.17).
                if matches!(ctx.fim().language, vlie_core::Language::Java) {
                    crate::worklist_walk::sched_child_with_expected(
                        stack,
                        v,
                        ctx.return_target().into(),
                    );
                } else {
                    let target =
                        vlie_inference_type_attribution::functional_targets::kotlin_return_target(
                            ctx, expr_id,
                        );
                    vlie_inference_type_attribution::implicit_parameter_inference::inform_by_return(
                        ctx, &target, v,
                    );
                    crate::worklist_walk::sched_child_with_expected(stack, v, target);
                }
            }
        }

        Expr::Yield { value } => {
            push_post(stack, PostStep::Expr(expr_id));
            // Like `return`: a Java `yield` sits in an arm block whose
            // statements see no target, so its value takes the switch
            // expression's own target from the yield-target stack (JLS §15.28).
            if matches!(ctx.fim().language, vlie_core::Language::Java) {
                crate::worklist_walk::sched_child_with_expected(
                    stack,
                    *value,
                    ctx.yield_target().into(),
                );
            } else {
                sched_child(stack, *value);
            }
        }

        Expr::Throw(e) => {
            push_post(stack, PostStep::Expr(expr_id));
            // What the `throw` itself is expected to be says nothing about
            // its operand. Kotlin infers a generic call there as a
            // `Throwable`.
            let throwable = (!is_java(ctx))
                .then(|| {
                    vlie_declaration_index::resolve_type_id_from(
                        ctx.db,
                        ctx.file,
                        "java.lang",
                        "Throwable",
                    )
                })
                .flatten()
                .map(|class| {
                    InferTy::Resolved(vlie_type_hierarchy::supertypes::erased_class_type(
                        ctx.db,
                        ctx.view,
                        class,
                        Nullability::NotNull,
                    ))
                });
            crate::worklist_walk::sched_child_with_expected(stack, *e, throwable.into());
        }

        Expr::New { args, outer, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            // A constructor argument's target is the parameter of the
            // constructor chosen, never the type the creation itself is
            // expected to have (JLS 15.9.3), so none is inherited.
            for &arg in args.iter().rev() {
                crate::worklist_walk::sched_child_with_expected(stack, arg, Expected::Nothing);
            }
            if let Some(o) = *outer {
                crate::worklist_walk::sched_child_with_expected(stack, o, Expected::Nothing);
            }
        }

        Expr::NewAnonymous {
            base_type,
            args,
            outer,
            ..
        } => {
            push_post(stack, PostStep::Expr(expr_id));
            let expected = vlie_inference_expressions::lambda_and_constructor_scheduling::superclass_constructor_signature::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, expr_id, base_type, args);
            for (i, &arg) in args.iter().enumerate().rev() {
                let expected = expected.as_ref().and_then(|e| e.get(i).cloned());
                let expected = expected.unwrap_or(Expected::Unknown);
                crate::worklist_walk::sched_child_with_expected(stack, arg, expected);
            }
            if let Some(o) = *outer {
                crate::worklist_walk::sched_child_with_expected(stack, o, Expected::Nothing);
            }
        }
        Expr::ArrayNew {
            element_type,
            dimensions,
            initializer,
        } => {
            push_post(stack, PostStep::Expr(expr_id));
            // Each child gets its own expected type, never the creation's
            // context: a size expression has none, and the initializer is
            // typed by the creation's own array type (JLS 15.10.1), whatever
            // array type the context expects, as when the creation is the
            // one argument of a varargs `E...` whose `E` is itself an array.
            if let Some(init) = *initializer {
                let ty = array_creation_type(ctx, element_type, dimensions.len());
                sched_child_with_expected(stack, init, Expected::Type(InferTy::Resolved(ty)));
            }
            for &dim in dimensions.iter().rev() {
                sched_child_with_expected(stack, dim, Expected::Nothing);
            }
        }

        Expr::ArrayInit {
            element_type,
            elements,
        } => {
            // A literal element defaults through the expected component type
            // too, so it is its target.
            let expected_elem = expected_array_component(ctx, element_type);
            push_post(stack, PostStep::Expr(expr_id));
            for &e in elements.iter().rev() {
                sched_child_with_expected(
                    stack,
                    e,
                    Expected::of_argument(expected_elem.map(InferTy::Resolved)),
                );
            }
        }

        Expr::SafeCall { .. } => {
            let receiver = crate::worklist_walk::sched_safe_chain(ctx, stack, expr_id);
            // K12003: a `?.` whose receiver is `super`, which can never be null —
            // a plain `.` is required. Structural (the receiver is the `super`
            // node), so zero false positives; no nullability or resolution needed.
            if !vlie_inference_context::utils::is_java(ctx)
                && matches!(hir.body.exprs[receiver], Expr::Super { .. })
            {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::KUnexpectedSafeCall,
                        ctx.expr_diagnostic_range(receiver),
                    ));
            }
        }

        Expr::Elvis {
            expr: lhs_e,
            fallback,
        } => {
            push_post(stack, PostStep::Expr(expr_id));
            sched_child(stack, *fallback);
            if !vlie_inference_context::utils::is_java(ctx) {
                stack.push(Step::ForkElvis(*lhs_e));
            } else {
                stack.push(Step::SaveRefinements);
            }
            // The left-hand side of `a ?: b` may evaluate to `null`, so an
            // expected non-null type `T` for the Elvis expression expects `T?`
            // from `a`.
            if !vlie_inference_context::utils::is_java(ctx)
                && let Expected::Type(InferTy::Resolved(expected)) = ctx.expected()
                && !expected.has_error(ctx.db)
            {
                let nullable = expected.or_null(ctx.db);
                sched_child_with_expected(
                    stack,
                    *lhs_e,
                    Expected::Type(InferTy::Resolved(nullable)),
                );
            } else {
                sched_child(stack, *lhs_e);
            }
        }

        Expr::Try {
            body,
            catches,
            finally,
            ..
        } => {
            // Bind each catch variable's type (pre-child); catch bodies reference
            // only their own binding, so binding all up front is equivalent to the
            // recursive per-catch binding.
            // A multi-catch parameter has the least upper bound of its
            // alternatives as its type where a value is assigned or read
            // (JLS 14.20, 15.12.2.6), so `NullPointerException |
            // IllegalArgumentException e` is a `RuntimeException`.
            let at = ctx.expr_position(expr_id);
            for catch in catches.iter() {
                let mut alternatives = catch.exception_types.iter();
                let exc_ty = match alternatives.next() {
                    Some(tr) => {
                        let first = InferTy::Resolved(
                            vlie_inference_type_lookup::body_scope_type_lookup::resolve_catch_type_ref(ctx, tr, at),
                        );
                        alternatives.fold(first, |lub, tr| {
                            let next = InferTy::Resolved(
                                vlie_inference_type_lookup::body_scope_type_lookup::resolve_catch_type_ref(ctx, tr, at),
                            );
                            vlie_inference_call_selection::branch_type_join::lub_infer(ctx, lub, next)
                        })
                    }
                    None => ctx.table.fresh_var(),
                };
                check_catch_parameter_throwable(ctx, catch, &exc_ty);
                ctx.binding_types.insert(catch.binding, exc_ty);
            }
            ctx.refinements.begin_try(expr_id);
            push_post(stack, PostStep::Expr(expr_id));
            if let Some(f) = finally {
                push_post(stack, PostStep::TryAfterFinally(*f));
                sched_child_with_expected(stack, *f, Expected::Nothing);
                push_post(stack, PostStep::TryBeforeFinally);
            } else {
                push_post(stack, PostStep::TryFinish);
            }
            for catch in catches.iter().rev() {
                push_post(stack, PostStep::TryAfterCatch(catch.body));
                sched_child(stack, catch.body);
            }
            push_post(stack, PostStep::TryAfterBody(*body));
            sched_child(stack, *body);
        }

        Expr::Synchronized { lock, body } => {
            push_post(stack, PostStep::Expr(expr_id));
            sched_child(stack, *body);
            sched_child_with_expected(stack, *lock, Expected::Nothing);
        }

        Expr::ClassRef(ClassRefTarget::Expr(inner)) => {
            push_post(stack, PostStep::Expr(expr_id));
            sched_child_with_expected(stack, *inner, Expected::Nothing);
        }

        Expr::NotNullAssert(inner) | Expr::Spread(inner) | Expr::Annotated { expr: inner, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            sched_child(stack, *inner);
        }

        Expr::StringConcat(parts) => {
            push_post(stack, PostStep::Expr(expr_id));
            for &p in parts.iter().rev() {
                sched_child_with_expected(stack, p, Expected::Nothing);
            }
        }

        Expr::Cast {
            expr: operand,
            target_type,
            safe,
        } => {
            let operand = *operand;
            push_post(stack, PostStep::Expr(expr_id));
            // JLS §15.12: a cast is not a poly context for a method invocation,
            // so a Java operand takes no target from whatever encloses the
            // cast — `(Map<?, ?>) readValue(json, Object.class)` must not solve
            // `readValue` against `Map<?, ?>`. A lambda or method-reference
            // operand is the exception (§15.27.3): the cast is its target, as
            // javac's `Attr.visitTypeCast` attributes it against the cast
            // type, never against whatever encloses the cast.
            let operand_is_function = matches!(
                hir.body.exprs[operand],
                Expr::Lambda { .. } | Expr::MethodRef { .. }
            );
            if matches!(ctx.fim().language, vlie_core::Language::Java) {
                if matches!(hir.body.exprs[operand], Expr::Call { .. }) {
                    let target = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                        ctx,
                        target_type,
                        ctx.expr_position(expr_id),
                    );
                    ctx.polymorphic_cast_targets.insert(operand, target);
                }
                let expected = operand_is_function.then(|| {
                    InferTy::Resolved(
                        vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                            ctx,
                            target_type,
                            ctx.expr_position(expr_id),
                        ),
                    )
                });
                sched_child_with_expected(stack, operand, expected.into());
            } else {
                // K2's cast-target feature applies only to a direct invocation
                // (including the selector of a safe call). The selected method
                // checks the signature before it takes this as a constraint.
                let call = match hir.body.exprs[operand] {
                    Expr::SafeCall { call, .. } => call,
                    _ => operand,
                };
                if matches!(hir.body.exprs[call], Expr::Call { .. }) {
                    let mut target = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                        ctx,
                        target_type,
                        ctx.expr_position(expr_id),
                    );
                    let bare = matches!(target.kind(ctx.db), TypeKind::Applied { base, args, .. }
                        if args.is_empty() && !vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).is_empty());
                    if !bare && !target.has_error(ctx.db) {
                        if *safe {
                            target = target.or_null(ctx.db);
                        }
                        ctx.kotlin_cast_targets.insert(call, target);
                    }
                }
                // A lambda or any other operand stands on its own, even when
                // the enclosing cast occurs in an expected-type context.
                sched_child_with_expected(stack, operand, Expected::Nothing);
            }
        }

        Expr::TypeCheck { expr: operand, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            // An `instanceof` operand is not a poly context.
            crate::worklist_walk::sched_operand(
                stack,
                *operand,
                vlie_inference_context::utils::is_java(ctx),
            );
        }

        Expr::BinaryOp { lhs, rhs, op } => {
            push_post(stack, PostStep::Expr(expr_id));
            // An operator's operands are not poly contexts (JLS §15.12): in
            // Java they take no target from whatever encloses the operator.
            // An operator that narrows its right operand schedules it once
            // the left is typed.
            // Kotlin's convention operators (`+`, `-`, `*`, `/`, `%`, `in`,
            // `!in`) desugar to calls whose receiver and argument take no
            // target from whatever encloses the operator.
            let java = vlie_inference_context::utils::is_java(ctx);
            let convention = vlie_inference_context::utils::binary_convention(*op);
            let standalone = java || convention.is_some();
            // For a Kotlin contains convention the right operand is the
            // receiver. Attribute it first, so a callback on the left can
            // take its expected type from the contains parameter.
            let (receiver, argument) = match convention {
                Some((_, vlie_inference_context::utils::Receives::Right)) if !java => (*rhs, *lhs),
                _ => (*lhs, *rhs),
            };
            // A bare right operand of a Kotlin equality can name a value
            // of the left operand's type, so it waits for that type.
            if !java
                && matches!(
                    op,
                    BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe
                )
                && matches!(&ctx.bwsm.body.exprs[*rhs], Expr::Path(path) if path.segments.len() == 1)
            {
                push_post(
                    stack,
                    PostStep::EqualityOperand {
                        lhs: *lhs,
                        rhs: *rhs,
                    },
                );
            } else if !vlie_inference_receiver_lookup::operand_types::narrows_rhs(*op) {
                vlie_inference_operand_attribution::operator_argument_shapes::schedule_argument(
                    ctx, stack, expr_id, argument, standalone,
                );
            }
            crate::worklist_walk::sched_operand(stack, receiver, standalone);
        }

        Expr::If { condition, .. } => {
            vlie_inference_receiver_lookup::operand_types::schedule_if(
                ctx, stack, expr_id, *condition,
            );
        }

        Expr::WhenIn { container, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            crate::worklist_walk::sched_operand(stack, *container, false);
        }

        Expr::Match { scrutinee, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            // The scrutinee is not a poly context; only the arms carry the switch's
            // target. Inheriting it made `return switch (mode()) { case SAME_THREAD
            // -> … }` type `mode()` against the method's return type.
            crate::worklist_walk::sched_operand(
                stack,
                *scrutinee,
                vlie_inference_context::utils::is_java(ctx),
            );
        }

        Expr::Block { stmts, tail, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            if let Some(t) = *tail {
                if discarded_function_tail(ctx, expr_id) {
                    sched_child_with_expected(stack, t, Expected::Nothing);
                } else {
                    sched_child(stack, t);
                }
            }
            // A block's statements take no target from whatever encloses
            // the block: only an assignment or invocation context gives a call
            // a target (JLS §15.12), and a statement is neither. Without this, a
            // method's return type, pushed for the whole body, reached every
            // statement-position call. The tail, when there is one, is the
            // block's value and keeps the enclosing frame; `return` and `yield`
            // take their targets from their own stacks.
            let isolate = !stmts.is_empty();
            if isolate {
                stack.push(Step::PopExpected);
            }
            vlie_inference_type_attribution::class_facts::schedule_statements(
                ctx, stack, expr_id, stmts,
            );
            if isolate {
                stack.push(Step::PushExpected(Expected::Nothing));
            }
        }

        Expr::Call {
            receiver,
            args,
            outer,
            ..
        } => {
            if vlie_inference_context::utils::is_java(ctx) {
                vlie_inference_receiver_lookup::java_invocation_parts::schedule_call(
                    stack, expr_id, *receiver, *outer, args,
                );
            } else {
                schedule_call::<crate::worklist_walk::WorklistWalk>(
                    stack, expr_id, *receiver, *outer,
                );
            }
        }

        Expr::MethodRef {
            receiver,
            type_ref,
            method_name,
            ..
        } => {
            ctx.record_functional_target(expr_id);
            if let Some(r) = *receiver {
                push_post(stack, PostStep::Expr(expr_id));
                // A method or callable reference's receiver expression is
                // inferred in a standalone context, never against the enclosing
                // expected function type (JLS §15.13; Kotlin callable
                // references).
                stack.push(Step::PopExpected);
                sched_child(stack, r);
                stack.push(Step::PushExpected(Expected::Nothing));
            } else {
                let ty = infer_method_ref_combine::<crate::worklist_walk::WorklistWalk>(
                    ctx,
                    expr_id,
                    None,
                    type_ref.as_ref(),
                    method_name,
                );
                ctx.in_progress.record_expr(expr_id, ty);
            }
        }

        Expr::Lambda {
            params,
            param_types,
            return_type,
            body,
            ..
        } => {
            ctx.record_functional_target(expr_id);
            schedule_lambda::<crate::worklist_walk::WorklistWalk>(
                ctx,
                stack,
                expr_id,
                params,
                param_types,
                return_type.as_ref(),
                *body,
            );
        }

        Expr::Missing
        | Expr::Literal(_)
        | Expr::LocalRef(_)
        | Expr::Path(_)
        | Expr::This { .. }
        | Expr::Super { .. }
        | Expr::ClassLiteral(_)
        | Expr::ClassRef(ClassRefTarget::Type(_))
        | Expr::Continue { .. } => eval_leaf(ctx, expr_id),
    }
}
