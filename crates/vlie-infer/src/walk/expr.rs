// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir::{BinaryOp, ClassRefTarget, Expr, ExprId, LiteralKind, UnaryOp};
use vlie_types::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::SubtypeChecker;
use crate::context::{Expected, InferenceContext, resolve_type_ref_with_owner};

use super::call::AnonymousDiamond;
use super::drive::{
    PostStep, Step, push_post, run_worklist, sched_child, sched_child_with_expected,
};
use super::entry::{java_class_type, string_type};
use super::flow::{clear_narrowings_for_target, is_java, lub_infer, strip_nullable_infer};
use super::func::{infer_method_ref_combine, schedule_lambda};
use super::kotlin_call::schedule_call;
use super::resolve::{
    enclosing_class_type_with_identity_args, enclosing_owner_type_id, enclosing_superclass_type,
    infer_field_access, infer_index, infer_path,
};
use super::setter_access::Write;
use super::unstable_smartcast::Settled;

// ── Expressions ──────────────────────────────────────────────────────────

/// Infer the type of `root` and every expression under it, driving the walk with
/// the non-recursive worklist. On return, `root`'s type is recorded and returned.
pub(super) fn infer_expr<'db>(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) -> InferTy<'db> {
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
            .is_some_and(|ptr| ptr.kind() == vlie_common::SyntaxKind::KT_BLOCK)
    {
        return false;
    }
    if ctx.bwsm.body.body_expr == Some(block) {
        return true;
    }
    ctx.lambda_return_frames.last().is_some_and(|frame| {
        matches!(frame.scope, vlie_hir::ReturnScope::KotlinFunction { .. })
            && matches!(ctx.bwsm.body.exprs[frame.lambda], Expr::Lambda { body, .. } if body == block)
    })
}

/// Evaluate one expression node in the non-recursive walk. Leaves are typed and
/// recorded directly; every other node schedules its children (with any
/// per-child expected type) and pushes a [`PostStep`] naming its post-child
/// logic, [`post_expr`], which reads the children's recorded types and records
/// this node's type. No arm recurses into a child — the driver
/// ([`run_worklist`]) does the descent.
pub(super) fn eval_one<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    stack: &mut Vec<Step<'db>>,
) {
    vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::EvalOne, || {
        // The frame lies around every step the expression schedules.
        let informed = super::implicit_it::informed_frame(ctx, expr_id);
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
                super::drive::sched_child_with_expected(stack, *receiver, Expected::Nothing);
            }
        }

        Expr::Index { base, index } => {
            push_post(stack, PostStep::Expr(expr_id));
            // Neither the base nor the index takes the enclosing expression's
            // expected type: in Java it is not a poly context, and in Kotlin
            // `base[index]` desugars to `base.get(index)` where `base` is the
            // receiver and `index` is the call's argument.
            super::operator_call::schedule_argument(ctx, stack, expr_id, *index, true);
            super::drive::sched_operand(stack, *base, true);
        }

        Expr::UnaryOp { op, expr: inner } => {
            push_post(stack, PostStep::Expr(expr_id));
            let java = super::flow::is_java(ctx);
            if java && *op == vlie_hir::UnaryOp::Not && super::flow::is_synthetic(ctx, expr_id) {
                // The synthetic `!cond` of a loop or an `assert` stands for
                // its condition, which has target type `boolean` as an `if`'s
                // has (`flow::schedule_if`, JLS 14.10, 14.12-14.14):
                // `while (inv.getArgument(4))` infers `Boolean` and unboxes.
                let bool_ty = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
                super::drive::sched_child_with_expected(stack, *inner, Expected::Type(bool_ty));
            } else {
                super::drive::sched_operand(stack, *inner, java);
            }
        }

        Expr::Assign { target, value } => {
            push_post(stack, PostStep::Expr(expr_id));
            if super::flow::is_java(ctx) {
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
            } else if super::assign_plugin::is_configured(ctx) {
                let expected = super::property::assigned_type(ctx, *target);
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
                        super::drive::sched_operand(stack, *index, true);
                        super::drive::sched_operand(stack, *base, true);
                    }
                    Expr::Call {
                        receiver: Some(base),
                        args,
                        ..
                    } if super::call::is_index_call(ctx, *target) => {
                        push_post(
                            stack,
                            PostStep::IndexedAssignmentValue {
                                target: *target,
                                value: *value,
                            },
                        );
                        for &index in args.iter().rev() {
                            super::drive::sched_operand(stack, index, true);
                        }
                        super::drive::sched_operand(stack, *base, true);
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
            super::operator_call::schedule_argument(ctx, stack, expr_id, *value, false);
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
            super::flow::clear_loop_narrowings(ctx, *body);
            if let Some(step) = *step {
                super::flow::clear_loop_narrowings(ctx, step);
            }
            let java = super::flow::is_java(ctx);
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
            super::flow::schedule_if(ctx, stack, expr_id, *condition);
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
                use crate::context::ReturnExpectation;
                match (&ctx.fn_return, &value) {
                    (ReturnExpectation::Value(ty), None) if !ty.has_error(ctx.db) => {
                        let want = ctx.type_printer().display_type(*ty);
                        ctx.in_progress
                            .diagnostics
                            .push(vlie_common::Diagnostic::with_args(
                                vlie_common::DiagnosticKind::MissingReturnValue,
                                ctx.expr_diagnostic_range(expr_id),
                                [smol_str::SmolStr::new(&want)],
                            ));
                    }
                    (ReturnExpectation::Void, Some(_)) => {
                        let diagnostic = vlie_common::Diagnostic::new(
                            vlie_common::DiagnosticKind::UnexpectedReturnValue,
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
                    super::entry::maybe_emit_null_return(ctx, *v);
                }
            }
            push_post(stack, PostStep::Expr(expr_id));
            if let Some(v) = *value {
                // A Java block hides the expected type from its statements
                // (`Expr::Block`), so a `return` value takes its target from
                // the return-target stack instead: the enclosing method's or
                // lambda's return type, and nothing else (JLS §14.17).
                if matches!(ctx.fim().language, vlie_common::Language::Java) {
                    super::drive::sched_child_with_expected(stack, v, ctx.return_target().into());
                } else {
                    let target = super::func::kotlin_return_target(ctx, expr_id);
                    super::implicit_it::inform_by_return(ctx, &target, v);
                    super::drive::sched_child_with_expected(stack, v, target);
                }
            }
        }

        Expr::Yield { value } => {
            push_post(stack, PostStep::Expr(expr_id));
            // Like `return`: a Java `yield` sits in an arm block whose
            // statements see no target, so its value takes the switch
            // expression's own target from the yield-target stack (JLS §15.28).
            if matches!(ctx.fim().language, vlie_common::Language::Java) {
                super::drive::sched_child_with_expected(stack, *value, ctx.yield_target().into());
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
                .then(|| vlie_def::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Throwable"))
                .flatten()
                .map(|class| {
                    InferTy::Resolved(crate::supertypes::erased_class_type(
                        ctx.db,
                        ctx.view,
                        class,
                        Nullability::NotNull,
                    ))
                });
            super::drive::sched_child_with_expected(stack, *e, throwable.into());
        }

        Expr::New { args, outer, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            // A constructor argument's target is the parameter of the
            // constructor chosen, never the type the creation itself is
            // expected to have (JLS 15.9.3), so none is inherited.
            for &arg in args.iter().rev() {
                super::drive::sched_child_with_expected(stack, arg, Expected::Nothing);
            }
            if let Some(o) = *outer {
                super::drive::sched_child_with_expected(stack, o, Expected::Nothing);
            }
        }

        Expr::NewAnonymous {
            base_type,
            args,
            outer,
            ..
        } => {
            push_post(stack, PostStep::Expr(expr_id));
            let expected =
                super::func::superclass_constructor_signature(ctx, expr_id, base_type, args);
            for (i, &arg) in args.iter().enumerate().rev() {
                let expected = expected.as_ref().and_then(|e| e.get(i).cloned());
                let expected = expected.unwrap_or(Expected::Unknown);
                super::drive::sched_child_with_expected(stack, arg, expected);
            }
            if let Some(o) = *outer {
                super::drive::sched_child_with_expected(stack, o, Expected::Nothing);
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
            let receiver = super::drive::sched_safe_chain(ctx, stack, expr_id);
            // K12003: a `?.` whose receiver is `super`, which can never be null —
            // a plain `.` is required. Structural (the receiver is the `super`
            // node), so zero false positives; no nullability or resolution needed.
            if !super::flow::is_java(ctx) && matches!(hir.body.exprs[receiver], Expr::Super { .. })
            {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::new(
                        vlie_common::DiagnosticKind::KUnexpectedSafeCall,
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
            if !super::flow::is_java(ctx) {
                stack.push(Step::ForkElvis(*lhs_e));
            } else {
                stack.push(Step::SaveRefinements);
            }
            // The left-hand side of `a ?: b` may evaluate to `null`, so an
            // expected non-null type `T` for the Elvis expression expects `T?`
            // from `a`.
            if !super::flow::is_java(ctx)
                && let Expected::Type(InferTy::Resolved(expected)) = ctx.expected()
                && !expected.has_error(ctx.db)
            {
                let nullable = crate::context::nullable_type(ctx.db, *expected);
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
                        let first =
                            InferTy::Resolved(super::resolve::resolve_catch_type_ref(ctx, tr, at));
                        alternatives.fold(first, |lub, tr| {
                            let next = InferTy::Resolved(super::resolve::resolve_catch_type_ref(
                                ctx, tr, at,
                            ));
                            super::flow::lub_infer(ctx, lub, next)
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
            if matches!(ctx.fim().language, vlie_common::Language::Java) {
                if matches!(hir.body.exprs[operand], Expr::Call { .. }) {
                    let target = super::resolve::resolve_type_ref_in_body_scope(
                        ctx,
                        target_type,
                        ctx.expr_position(expr_id),
                    );
                    ctx.polymorphic_cast_targets.insert(operand, target);
                }
                let expected = operand_is_function.then(|| {
                    InferTy::Resolved(super::resolve::resolve_type_ref_in_body_scope(
                        ctx,
                        target_type,
                        ctx.expr_position(expr_id),
                    ))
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
                    let mut target = super::resolve::resolve_type_ref_in_body_scope(
                        ctx,
                        target_type,
                        ctx.expr_position(expr_id),
                    );
                    let bare = matches!(target.kind(ctx.db), TypeKind::Applied { base, args, .. }
                        if args.is_empty() && !vlie_hir::class_type_params(ctx.db, ctx.view, *base).is_empty());
                    if !bare && !target.has_error(ctx.db) {
                        if *safe {
                            target = crate::context::nullable_type(ctx.db, target);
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
            super::drive::sched_operand(stack, *operand, super::flow::is_java(ctx));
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
            let standalone =
                super::flow::is_java(ctx) || super::operator_call::binary_convention(*op).is_some();
            // A bare right operand of a Kotlin equality can name a value
            // of the left operand's type, so it waits for that type.
            if !super::flow::is_java(ctx)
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
            } else if !super::flow::narrows_rhs(*op) {
                super::operator_call::schedule_argument(ctx, stack, expr_id, *rhs, standalone);
            }
            super::drive::sched_operand(stack, *lhs, standalone);
        }

        Expr::If { condition, .. } => {
            super::flow::schedule_if(ctx, stack, expr_id, *condition);
        }

        Expr::WhenIn { container, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            super::drive::sched_operand(stack, *container, false);
        }

        Expr::Match { scrutinee, .. } => {
            push_post(stack, PostStep::Expr(expr_id));
            // The scrutinee is not a poly context; only the arms carry the switch's
            // target. Inheriting it made `return switch (mode()) { case SAME_THREAD
            // -> … }` type `mode()` against the method's return type.
            super::drive::sched_operand(stack, *scrutinee, super::flow::is_java(ctx));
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
            super::class_facts::schedule_statements(ctx, stack, expr_id, stmts);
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
            if super::flow::is_java(ctx) {
                super::java_call::schedule_call(stack, expr_id, *receiver, *outer, args);
            } else {
                schedule_call(stack, expr_id, *receiver, *outer);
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
                let ty =
                    infer_method_ref_combine(ctx, expr_id, None, type_ref.as_ref(), method_name);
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
            schedule_lambda(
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

/// Run the post-child step [`eval_one`] scheduled for `expr_id` once the
/// children it scheduled are recorded: read their types, check the
/// expression, and record its type, or schedule the next stage of a staged
/// expression. Every field it needs it reads from the expression's HIR node,
/// so the scheduled step carries nothing but the id.
pub(super) fn post_expr<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    stack: &mut Vec<Step<'db>>,
) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    match &hir.body.exprs[expr_id] {
        Expr::FieldAccess { receiver, name } => {
            let receiver = *receiver;
            super::receivers::select_super(ctx, receiver, name, None);
            super::unstable_smartcast::settle_receiver(ctx, receiver, |ctx, declared| {
                super::extension_property::takes_receiver(ctx, expr_id, name, declared)
            });
            let recv_ty = ctx.access_receiver_ty(expr_id, receiver);
            // K46001: a property access on a Java platform-type receiver
            // (`javaObj.field`) dereferences it as a member call does.
            super::overload::maybe_emit_platform_coercion(ctx, expr_id, &recv_ty);
            let intrinsic = super::class_ref::java_class_of_kclass(ctx, &recv_ty, name);
            let known_intrinsic = intrinsic.is_some();
            let ty = intrinsic
                .unwrap_or_else(|| infer_field_access(ctx, expr_id, receiver, &recv_ty, name));
            let resolved = ctx
                .in_progress
                .field_resolutions
                .get(expr_id)
                .and_then(|r| {
                    r.map(|(owner, member_index)| vlie_resolve::ResolvedName::Member {
                        owner,
                        member_index,
                    })
                })
                .or_else(|| {
                    ctx.in_progress.call_resolutions.get(expr_id).and_then(|r| {
                        r.map(|(owner, member_index)| vlie_resolve::ResolvedName::Member {
                            owner,
                            member_index,
                        })
                    })
                })
                .or_else(|| ctx.in_progress.path_resolutions.get(expr_id).cloned());
            if known_intrinsic || resolved.is_some() {
                super::flow::check_unsafe_call(ctx, expr_id, receiver, &recv_ty, name);
            }
            if let Some(resolved) = resolved {
                if let Some(range) = super::pcla::unfixed_explicit_receiver(ctx, receiver) {
                    super::pcla::report_stub_receiver(ctx, range);
                }
                if let vlie_resolve::ResolvedName::Member {
                    owner,
                    member_index,
                } = resolved
                {
                    super::call::report_abstract_super_call(ctx, expr_id, owner, member_index);
                }
                crate::java_nullability::check_enhanced_dispatch_receiver(
                    ctx,
                    expr_id,
                    receiver,
                    &recv_ty,
                    &crate::java_nullability::SelectedReceiverTarget {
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
            if super::flow::is_java(ctx) {
                super::flow::check_java_index(ctx, *index);
            }
            let base_ty = ctx.expr_ty(*base);
            // K12005: `a[i]` desugars to `a.get(i)`, unsafe on a nullable base.
            super::flow::check_unsafe_operator(
                ctx,
                expr_id,
                vlie_resolve::ConventionName::Get,
                *base,
                &base_ty,
            );
            let ty = infer_index(ctx, expr_id, *base, *index);
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::UnaryOp { expr: inner, op } => {
            let inner_ty = ctx.expr_ty(*inner);
            // A loop's synthetic `!cond` is checked as a condition, not as
            // an operator the source never wrote.
            if super::flow::is_java(ctx)
                && !super::flow::is_synthetic(ctx, expr_id)
                && let Some(ty) = java_unary_type(ctx, expr_id, &inner_ty, *op)
            {
                ctx.in_progress.record_expr(expr_id, ty);
                return;
            }
            // A Kotlin prefix operator on a class is the convention call it
            // stands for, `-a` the call `a.unaryMinus()`.
            if !super::flow::is_java(ctx)
                && let Some(convention) = super::operator_call::unary_convention(*op)
                && let Some(ty) =
                    super::operator_call::infer_operator_call(ctx, expr_id, *inner, convention, &[])
            {
                ctx.in_progress.record_expr(expr_id, ty);
                return;
            }
            let ty = match op {
                UnaryOp::Neg
                    if !super::flow::is_java(ctx)
                        && let Some(minimum) =
                            super::integer_literal::negated_minimum(ctx, *inner) =>
                {
                    minimum
                }
                // Java gives an erroneous operand no operator, so its
                // negation is erroneous too (`Attr.visitUnary`).
                UnaryOp::Not
                    if super::flow::is_java(ctx)
                        && matches!(&inner_ty, InferTy::Resolved(t)
                            if matches!(t.kind(ctx.db), TypeKind::Error)) =>
                {
                    inner_ty
                }
                UnaryOp::Not => InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
                UnaryOp::Plus | UnaryOp::Neg if !super::flow::is_java(ctx) => {
                    super::operator_call::built_in_sign(ctx, inner_ty)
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
            let java = super::flow::is_java(ctx);
            if super::assign_plugin::takes(ctx, target) {
                super::assign_plugin::infer_call(ctx, expr_id, target, value);
                let unit = InferTy::Resolved(ctx.unit_type());
                ctx.in_progress.record_expr(expr_id, unit);
                return;
            }
            maybe_emit_assign_platform_coercion(ctx, target, value);
            super::setter_access::check(ctx, target, Write::Assign);
            // `x = e` converts `e` to the variable's type (JLS 15.26.1).
            if java {
                let target_ty = ctx.expr_ty(target);
                let value_ty = ctx.expr_ty(value);
                super::flow::check_java_assignment(ctx, value, &value_ty, &target_ty);
                clear_narrowings_for_target(ctx, target);
            } else {
                let calls_set =
                    super::operator_call::record_indexed_assignment(ctx, expr_id, target, value);
                let target_ty = ctx.expr_ty(target);
                let mut stored = ctx.expr_ty(value);
                if !calls_set
                    && let InferTy::Resolved(t) = target_ty
                    && let Settled::AsDeclared(declared) =
                        super::unstable_smartcast::settle_for_target(ctx, value, t)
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
                            crate::context::ValidConversion {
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
                    InferTy::IntLiteral => super::integer_literal::given_type(ctx, value),
                    actual => actual,
                };
                if let (InferTy::Resolved(actual), InferTy::Resolved(expected)) =
                    (actual, ctx.table.shallow_resolve(target_ty))
                {
                    super::call::record_postponed_from_expected(
                        ctx,
                        value,
                        actual,
                        expected,
                        Some(crate::context::DeferredAssignabilityKind::Assignment),
                    );
                    crate::java_nullability::check_enhanced_type_mismatch(
                        ctx, value, actual, expected,
                    );
                }
                let _ = super::flow::narrow_to_assigned(ctx, expr_id, target, Some(stored));
                if let Some(place) = super::resolve_narrow_target(ctx, target) {
                    super::flow::alias_assigned(ctx, &place, value);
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
            if super::flow::is_java(ctx) {
                check_java_compound_assignment(ctx, expr_id, target, *value, *op);
                clear_narrowings_for_target(ctx, target);
            } else {
                super::pcla::semi_fix_receiver(ctx, target);
                let reported = check_kotlin_compound_assignment(ctx, expr_id, target, *value, *op);
                let stored = super::assign_operator::record_kotlin_compound_assignment(
                    ctx, expr_id, target, *value, *op, reported,
                );
                // `plusAssign` changes the value the target holds and
                // leaves the target as it is.
                let operator = ctx.compound_assign_operators.get(&expr_id).copied();
                if operator != Some(vlie_hir::CompoundAssignOperator::Assign) {
                    let write = match operator {
                        Some(_) => Write::Update,
                        None => Write::Undecided,
                    };
                    super::setter_access::check(ctx, target, write);
                    ctx.record_assignment_value(expr_id, stored.clone());
                    let _ = super::flow::narrow_to_assigned(ctx, expr_id, target, stored);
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
            if super::flow::is_java(ctx)
                && let Some(
                    vlie_types::constant::Operand::Primitive(PrimitiveType::Boolean)
                    | vlie_types::constant::Operand::Boxed(PrimitiveType::Boolean)
                    | vlie_types::constant::Operand::String
                    | vlie_types::constant::Operand::Reference,
                ) = super::flow::java_operand(ctx.db, &ty)
            {
                let range = super::flow::operator_range(ctx, expr_id);
                super::flow::report_operator_not_applicable(ctx, range, symbol, &[&ty]);
            }
            super::setter_access::check(ctx, target, Write::Update);
            let ty = if super::flow::is_java(ctx) {
                clear_narrowings_for_target(ctx, target);
                ty
            } else {
                let convention = if symbol == "++" {
                    vlie_resolve::ConventionName::Inc
                } else {
                    vlie_resolve::ConventionName::Dec
                };
                let stored =
                    super::operator_call::record_increment(ctx, expr_id, target, convention);
                let ty = ctx.expr_ty(target);
                ctx.record_assignment_value(expr_id, stored.clone());
                let read = super::flow::narrow_to_assigned(ctx, expr_id, target, stored);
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
            super::flow::post_assert_condition(ctx, stack, expr_id, *condition, *message);
        }
        Expr::ForEach { source, op } => {
            let ty = super::call::infer_for_each(ctx, expr_id, *source, *op);
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::Loop { .. } => {
            if super::flow::is_java(ctx) {
                ctx.refinements.follow_continuation();
            } else {
                ctx.refinements
                    .finish_loop(expr_id, &ctx.inline_loop_lambdas);
            }
            let ty = if super::loops::can_exit(ctx, expr_id) {
                ctx.unit_type()
            } else {
                Type::new_never(ctx.db, Nullability::NotNull)
            };
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }
        Expr::Break { .. } | Expr::Yield { .. } => {
            if let Expr::Break { .. } = &hir.body.exprs[expr_id] {
                super::loops::record_jump(ctx, expr_id, crate::refinements::LoopJump::Break);
            }
            ctx.in_progress.record_expr(
                expr_id,
                InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)),
            );
        }

        Expr::Return { value, .. } => {
            let inferred_val = value.map(|v| ctx.expr_ty(v));
            let owner_lambda =
                super::func::record_local_lambda_return(ctx, expr_id, inferred_val.clone());
            if let (Some(v), Some(inferred)) = (*value, inferred_val) {
                if !super::flow::is_java(ctx) {
                    let declared = if owner_lambda.is_none() {
                        super::entry::kotlin_written_return_ty(ctx)
                    } else {
                        match super::func::kotlin_return_target(ctx, expr_id).ty() {
                            Some(&InferTy::Resolved(ty)) => Some(ty),
                            _ => None,
                        }
                    };
                    if owner_lambda.is_none()
                        && let Some(expected) = declared
                    {
                        super::unstable_smartcast::settle_for_target(ctx, v, expected);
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
                                crate::context::ValidConversion {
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
                    super::entry::maybe_emit_return_platform_coercion(
                        ctx,
                        v,
                        &inferred,
                        super::entry::ReturnForm::Statement,
                    );
                }
                // A Java `return` value is in an assignment context whose
                // target is the method's declared return type (JLS 14.17).
                if ctx.lambda_depth == 0
                    && super::flow::is_java(ctx)
                    && let crate::context::ReturnExpectation::Value(declared) = ctx.fn_return
                {
                    super::flow::check_java_assignment(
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
            if !super::flow::is_java(ctx)
                && let InferTy::Resolved(actual) = ctx.table.shallow_resolve(operand_ty)
                && let Some(throwable_id) =
                    vlie_def::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, "Throwable")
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
                crate::java_nullability::check_enhanced_type_mismatch(ctx, *e, actual, throwable);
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
                super::resolve::enclosing_class_type(ctx)
            } else {
                super::resolve::resolve_new_expr_type(
                    ctx, expr_id, type_ref, args, outer_ty, diamond,
                )
            };
            // A qualified creation whose name resolved through the outer
            // type is not unknown; the reporter re-resolves from the file
            // scope alone and cannot see a member type reached that way.
            if !enum_constant && (outer.is_none() || matches!(ty.kind(ctx.db), TypeKind::Error)) {
                super::resolve::report_unresolved_type_ref(ctx, expr_id, type_ref);
            }
            if let Some(outer) = outer
                && !enum_constant
            {
                report_qualified_creation_of_non_inner(ctx, expr_id, outer, ty, false);
            }
            super::resolve::report_diamond_on_non_generic(ctx, expr_id, ty, diamond);
            maybe_emit_abstract_instantiation(ctx, expr_id, ty);
            // An abstract class's creation already reports its one root
            // cause, so its constructors aren't also checked (ADR-0404).
            let is_abstract = matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
                    if ctx.type_decl(*base)
                        .modifiers(ctx.db)
                        .contains(vlie_def::Modifiers::ABSTRACT));
            let mut ty = ty;
            if !is_abstract {
                let arg_tys: Vec<InferTy<'_>> = args
                    .iter()
                    .map(|a| super::integer_literal::given_type(ctx, *a))
                    .collect();
                // A diamond creation of a generic class invokes a generic
                // method over the class's type parameters (JLS 15.9.3):
                // its constructor selection, then its applicability
                // inference, can fail as the diamond's.
                let generic_diamond = diamond
                    .then(|| match ty.kind(ctx.db) {
                        TypeKind::Applied { base, .. }
                            if !vlie_hir::class_type_params(ctx.db, ctx.view, *base).is_empty() =>
                        {
                            Some(*base)
                        }
                        _ => None,
                    })
                    .flatten();
                let reported = ctx.in_progress.diagnostics.len();
                super::call::diagnose_constructor_call(
                    ctx,
                    expr_id,
                    ty,
                    args,
                    &arg_tys,
                    true,
                    generic_diamond.is_some(),
                );
                if let Some(base) = generic_diamond
                    && super::flow::is_java(ctx)
                    && ctx.in_progress.diagnostics.len() == reported
                    && super::call::diamond_applicability_fails(ctx, expr_id, base, args)
                {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::new(
                            vlie_common::DiagnosticKind::DiamondInferenceFailure,
                            ctx.expr_diagnostic_range(expr_id),
                        ));
                }
                if let Some(base) = generic_diamond
                    && let Some(erased) =
                        super::call::erased_unchecked_diamond(ctx, expr_id, base, args)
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
                && !super::flow::is_java(ctx)
            {
                super::class_facts::record(ctx, vlie_hir::InnerClass::Anonymous(index));
            }
            // A qualified creation's class is a member type of the outer
            // instance's type (JLS 15.9.1), which only this walk knows, so
            // the body records it as the anonymous class's supertype, for
            // the class's supertype query and the name resolution of its
            // members' bodies. The expression takes that class type,
            // because this creation's own walk reads the supertypes of
            // the anonymous class before the body records them. A
            // diamond's type arguments are unknown until it is inferred.
            let diamond = crate::supertypes::is_diamond_anonymous(ctx.db, anonymous_type_id);
            let qualified = outer.and_then(|o| match ctx.expr_ty(o) {
                InferTy::Resolved(outer_ty) => {
                    let ty = super::resolve::resolve_new_expr_type(
                        ctx,
                        expr_id,
                        base_type,
                        args,
                        Some(outer_ty),
                        false,
                    );
                    match ty.kind(ctx.db) {
                        TypeKind::Error => None,
                        TypeKind::Applied { base, outer, .. } if diamond => {
                            Some(crate::supertypes::unsettled_diamond(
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
                super::resolve::report_unresolved_type_ref(ctx, expr_id, base_type);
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
                    crate::supertypes::anonymous_class_superclass(ctx.db, anonymous_type_id)
                });
            let reported = ctx.in_progress.diagnostics.len();
            if let Some(extended) = extended {
                super::call::check_supertype_constructor(ctx, expr_id, extended, args);
                let arg_tys: Vec<InferTy<'_>> = args
                    .iter()
                    .map(|a| super::integer_literal::given_type(ctx, *a))
                    .collect();
                super::call::diagnose_constructor_call(
                    ctx, expr_id, extended, args, &arg_tys, false, diamond,
                );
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
                        crate::supertypes::anonymous_class_interface(ctx.db, anonymous_type_id)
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
            if super::flow::is_java(ctx) {
                for &dim in dimensions.iter() {
                    super::flow::check_java_index(ctx, dim);
                }
            }
            let ty = array_creation_type(ctx, element_type, dimensions.len());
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
            let kotlin = !super::flow::is_java(ctx);
            let expected_elem = expected_elem.filter(|&expected| {
                if !kotlin {
                    return true;
                }
                let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
                elements.iter().all(|&element| {
                    let actual = super::overload::arg_type(ctx, &ctx.expr_ty(element));
                    checker.is_assignable(actual, expected)
                })
            });
            let component_known = element_type.is_some() || expected_elem.is_some();
            let elem = if let Some(et) = element_type {
                resolve_type_ref_with_owner(ctx.db, ctx.fim(), et, enclosing_owner_type_id(ctx))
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
            if component_known && super::flow::is_java(ctx) {
                for e in elements.iter() {
                    let t = ctx.expr_ty(*e);
                    super::flow::check_java_assignment(ctx, *e, &t, &InferTy::Resolved(elem));
                }
            }
            let ty = if kotlin {
                // A Kotlin collection literal constructs a Kotlin array, not
                // a JVM array type. The expected primitive array is retained
                // only when its element type fits every element.
                expected_elem
                    .and_then(|_| expected_primitive_array(ctx))
                    .or_else(|| {
                        crate::kotlin_view::kotlin_class(
                            ctx.db,
                            ctx.view,
                            "Array",
                            Box::new([vlie_types::TypeArg::Invariant(elem)]),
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
            super::unstable_smartcast::settle_in_nullable_value(ctx, *receiver);
            let inner = ctx.expr_ty(*call);
            let ty = match inner {
                InferTy::Resolved(t) => InferTy::Resolved(crate::context::nullable_type(ctx.db, t)),
                other => other,
            };
            // The value of `x?.y` is nullable whatever `y` is, so a smart
            // cast `y` can't keep matters only where it names another class.
            if let Some(mut cast) = ctx.in_progress.unstable_smartcasts.remove(call) {
                cast.declared = crate::context::nullable_type(ctx.db, cast.declared);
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
            super::unstable_smartcast::take_declared(ctx, *lhs_e);
            super::unstable_smartcast::take_declared(ctx, *fallback);
            super::unstable_smartcast::settle_in_nullable_value(ctx, *lhs_e);
            let lhs = ctx.expr_ty(*lhs_e);
            let rhs = ctx.expr_ty(*fallback);
            if ctx.refinements.right_ends_normal_flow(*lhs_e, *fallback) {
                // The fallback never completes, so discard any writes it made
                // and keep the facts from after `lhs_e`, then prove `lhs_e`
                // non-null (or `x` a non-null `T` for `x as? T ?: return`)
                // on the only continuing path.
                ctx.refinements.follow_continuation();
                if !super::flow::is_java(ctx) {
                    for (target, fact) in crate::refinements::elvis_non_null_facts(ctx, *lhs_e) {
                        ctx.refinements.narrow_target(&target, fact);
                    }
                }
            } else {
                ctx.refinements.join_continuation();
            }
            let lhs_nonnull = strip_nullable_infer(ctx, lhs);
            let joined = lub_infer(ctx, lhs_nonnull, rhs);
            let ty = super::branch_join::complete_nested(ctx, expr_id, joined);
            super::branch_join::inform_calls(ctx, [*lhs_e, *fallback], &ty);
            if !super::flow::is_java(ctx) && super::flow::is_never(ctx, &ty) {
                // Completion can establish a bottom result even when a
                // postponed left operand couldn't close its bypass earlier.
                ctx.refinements.end_normal_flow();
            }
            ctx.in_progress.record_expr(expr_id, ty);
            super::unstable_smartcast::carry_to(ctx, expr_id, [*lhs_e, *fallback], true);
        }

        Expr::NotNullAssert(inner) => {
            // `x!!` takes `x` as it is, so a smart cast `x` can't keep isn't
            // needed there.
            super::unstable_smartcast::take_asserted(ctx, *inner);
            let ty = match ctx.expr_ty(*inner) {
                InferTy::Resolved(t) => {
                    InferTy::Resolved(crate::kotlin_view::non_null(ctx.db, ctx.view, t))
                }
                other => other,
            };
            super::drive::assume_expr_non_null(ctx, *inner);
            ctx.in_progress.record_expr(expr_id, ty);
            super::unstable_smartcast::carry_to(ctx, expr_id, [*inner], true);
        }

        Expr::Try {
            body,
            catches,
            finally,
            ..
        } => {
            super::unstable_smartcast::take_declared(ctx, *body);
            for catch in catches.iter() {
                super::unstable_smartcast::take_declared(ctx, catch.body);
            }
            let mut ty = ctx.expr_ty(*body);
            let finally_diverges = finally.is_some_and(|f| {
                let fin_ty = ctx.expr_ty(f);
                if super::flow::is_never(ctx, &fin_ty) {
                    ty = fin_ty;
                    true
                } else {
                    false
                }
            });
            if !finally_diverges {
                if !super::flow::is_java(ctx) {
                    let branches = std::iter::once(*body).chain(catches.iter().map(|c| c.body));
                    if branches.clone().any(|b| {
                        matches!(ctx.expr_ty(b), InferTy::Resolved(r) if r.nullability(ctx.db) == Nullability::Nullable)
                    }) {
                        for branch in branches.clone() {
                            super::unstable_smartcast::settle_in_nullable_value(ctx, branch);
                        }
                    }
                    ty = super::branch_join::of_branches(ctx, expr_id, branches);
                } else if super::flow::is_never(ctx, &ty)
                    && let Some(exit) = catches
                        .iter()
                        .map(|c| ctx.expr_ty(c.body))
                        .find(|exit| !super::flow::is_never(ctx, exit))
                {
                    // A catch that completes normally also reaches the continuation.
                    ty = exit;
                }
            }
            ctx.in_progress.record_expr(expr_id, ty);
            if !finally_diverges {
                let branches = std::iter::once(*body).chain(catches.iter().map(|c| c.body));
                super::unstable_smartcast::carry_to(ctx, expr_id, branches, false);
            }
        }
        Expr::Synchronized { lock, body } => {
            let (lock, body) = (*lock, *body);
            // A Java lock must be a reference (JLS 14.19).
            if super::flow::is_java(ctx) {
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
                    let mut diagnostic = vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::ReferenceTypeRequired,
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
            if !super::flow::is_java(ctx) {
                for part in parts {
                    super::unstable_smartcast::settle_in_any_value(ctx, *part);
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
            if !super::flow::is_java(ctx) {
                super::unstable_smartcast::settle_in_any_value(ctx, *operand);
            }
            let operand_ty = ctx.expr_ty(*operand);
            let ty = super::resolve::resolve_type_ref_in_body_scope(
                ctx,
                target_type,
                ctx.expr_position(expr_id),
            );
            let ty = super::bare_type::complete(ctx, &operand_ty, ty);
            super::resolve::report_unresolved_type_ref(ctx, expr_id, target_type);
            super::functional::report_intersection_conflict(ctx, expr_id, ty);
            super::flow::check_inconvertible_cast(ctx, expr_id, &operand_ty, ty);
            // A Kotlin safe cast `x as? T` yields `T?`: it produces `null`
            // rather than throwing when the operand is not a `T`.
            let result = if *safe {
                crate::context::nullable_type(ctx.db, ty)
            } else {
                ty
            };
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(result));
            // A Kotlin cast `x as T` that completes proves `x` a `T` for the
            // code that follows it, as `x!!` proves it non-null.
            if !*safe && !super::flow::is_java(ctx) && !ty.has_error(ctx.db) {
                for (target, fact) in crate::refinements::type_facts(ctx, *operand, ty) {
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
            if !super::flow::is_java(ctx) {
                super::unstable_smartcast::settle_in_any_value(ctx, *operand);
            }
            let (binding, pattern, tested) = (*binding, *pattern, *operand);
            let narrow_ty = super::resolve::resolve_tested_type(
                ctx,
                target_type,
                ctx.expr_position(expr_id),
                &ctx.expr_ty(tested),
                Some(expr_id),
            );
            let narrow_ty = super::bare_type::complete(ctx, &ctx.expr_ty(tested), narrow_ty);
            ctx.in_progress.type_ref_resolutions.insert(
                vlie_hir::TypeRefSource::TypeCheck { expr: expr_id },
                narrow_ty,
            );
            if let Some(b) = binding {
                ctx.binding_types.insert(b, InferTy::Resolved(narrow_ty));
            }
            // An `instanceof` may test a type that isn't reifiable only
            // where the operand's type makes the test safe (JLS 15.20.2).
            // Before Java 16 no such test is allowed at all, which the
            // version gate reports alone.
            if super::flow::is_java(ctx) {
                let versions = vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db));
                let operand_ty = ctx.expr_ty(tested);
                if versions.java_preview {
                    super::flow::check_primitive_inconvertible(
                        ctx,
                        ctx.expr_diagnostic_range(expr_id),
                        &operand_ty,
                        narrow_ty,
                    );
                }
                if pattern.is_none()
                    && versions.java >= vlie_common::JavaVersion::V16
                    && let InferTy::Resolved(from) = operand_ty
                    && super::lint::is_unchecked_conversion(ctx, from, narrow_ty)
                {
                    let printer = ctx.type_printer();
                    let args = [
                        smol_str::SmolStr::new(printer.display_type(from)),
                        smol_str::SmolStr::new(printer.display_type(narrow_ty)),
                    ];
                    let range = ctx.expr_diagnostic_range(expr_id);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::InstanceofReifiableNotSafe,
                            range,
                            args,
                        ));
                }
            }
            // A record pattern types its components from the record the
            // operand is tested against, as a switch arm's pattern does.
            if let Some(p) = pattern {
                let matched = ctx.expr_ty(tested);
                super::flow::infer_pat(ctx, p, matched);
            }
            ctx.in_progress.record_expr(
                expr_id,
                InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
            );
        }

        Expr::BinaryOp { lhs, rhs, op } => {
            super::flow::post_binary_op(ctx, stack, expr_id, *lhs, *rhs, *op);
        }

        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => super::flow::post_if_condition(
            ctx,
            stack,
            expr_id,
            *condition,
            *then_branch,
            *else_branch,
        ),

        Expr::WhenIn {
            subject, container, ..
        } => {
            super::operator_call::infer_when_in(ctx, expr_id, *subject, *container);
            let boolean = ctx.value_type(PrimitiveType::Boolean);
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(boolean));
        }

        Expr::Match {
            scrutinee, arms, ..
        } => {
            super::flow::post_match_scrutinee(ctx, stack, expr_id, *scrutinee, arms);
        }

        Expr::Block { stmts, tail, .. } => {
            for &stmt in stmts {
                if let vlie_hir::Stmt::Expr(discarded) = hir.body.stmts[stmt] {
                    super::unstable_smartcast::settle_in_any_value(ctx, discarded);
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
        Expr::Call { .. } => super::kotlin_call::post_call_receiver(ctx, stack, expr_id),

        Expr::MethodRef {
            receiver: Some(r),
            type_ref,
            method_name,
            ..
        } => {
            let r = *r;
            let recv_ty = ctx.expr_ty(r);
            let ty =
                infer_method_ref_combine(ctx, expr_id, Some(r), type_ref.as_ref(), method_name);
            // K12011: a bound callable reference (`s::length`) on a
            // nullable receiver (unless it resolved to a nullable-receiver
            // extension such as `String?.ext`).
            super::flow::check_unsafe_callable_reference(ctx, expr_id, r, &recv_ty);
            ctx.in_progress.record_expr(expr_id, ty);
        }

        Expr::Lambda { body, .. } => super::func::post_lambda(ctx, expr_id, *body),

        Expr::ClassRef(ClassRefTarget::Expr(of)) => {
            super::class_ref::infer_class_ref_expr(ctx, expr_id, *of);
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
    super::resolve::resolve_type_ref_in_body_scope(ctx, &type_ref, ctx.expr_position(expr_id))
}

/// The class a receiver qualifier such as `a.b.Outer` names.
fn qualifier_type_ref(qualifier: &str) -> vlie_def::TypeRef {
    let mut segments = qualifier.split('.');
    let name = vlie_def::Name::new(segments.next_back().unwrap_or(qualifier));
    let path: Vec<_> = segments.map(vlie_def::Name::new).collect();
    vlie_def::TypeRef::named(path, name)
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
    super::resolve::report_unresolved_type_ref(ctx, expr_id, &type_ref);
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
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::NotAnEnclosingClass,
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
        None => super::resolve::immediate_body_is_static(ctx),
        Some(TypeKind::Applied { base, .. }) => {
            let classes = super::resolve::lexical_enclosing_classes(ctx);
            // I.super selects a default method on the immediate receiver
            // (JLS 15.12.1). A class qualifier requires that exact instance.
            let owner = if is_super && is_interface(ctx, *base) {
                classes.first().filter(|(class, crossed)| {
                    !crossed && crate::direct_supertypes(ctx.db, ctx.view, *class).contains(base)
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
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::NonStaticReferenceFromStaticContext,
                ctx.expr_diagnostic_range(expr_id),
                [smol_str::SmolStr::new_static(name)],
            ));
    }
    ty
}

fn is_interface<'db>(ctx: &InferenceContext<'db>, owner: vlie_salsa::TypeId<'db>) -> bool {
    match vlie_hir::local_class_item(ctx.db, owner) {
        Some(item) => matches!(
            item.kind,
            vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl
        ),
        None => matches!(
            ctx.type_decl(owner).kind(ctx.db),
            vlie_def::DeclKind::Interface
                | vlie_def::DeclKind::FunInterface
                | vlie_def::DeclKind::AnnotationDecl
        ),
    }
}

/// Type a leaf expression, which has no children to schedule: a literal, a
/// name, `this`, `super`, a class literal or `continue`.
fn eval_leaf<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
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
                InferTy::Resolved(super::resolve::local_smartcast(
                    ctx,
                    expr_id,
                    *binding_id,
                    *t,
                ))
            } else {
                base
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::Path(path) => {
            let ty = vlie_common::alloc_stats::measure_allocs(
                vlie_common::alloc_stats::Phase::EvalPath,
                || infer_path(ctx, expr_id, &path.segments),
            );
            let ty = if super::kind_check::is_type_as_value(ctx, expr_id) {
                ctx.error_ty()
            } else {
                ty
            };
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::This {
            qualifier: Some(qualifier),
        } if super::flow::is_java(ctx) => {
            // JLS 15.8.4: `Outer.this` is the instance of the lexically
            // enclosing class `Outer`, whose name is in scope here.
            let resolved = receiver_qualifier(ctx, expr_id, qualifier);
            let ty = match resolved.kind(ctx.db) {
                TypeKind::Applied { base, .. } => super::resolve::identity_class_type(ctx, *base),
                _ => resolved,
            };
            let ty = checked_receiver_type(ctx, expr_id, Some(resolved), ty);
            ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
        }
        Expr::This { qualifier } if !is_java(ctx) => {
            let ty = match super::receivers::kotlin_this(ctx, expr_id, qualifier.as_deref()) {
                Some((id, declared)) => {
                    let narrowed = super::receivers::smart_cast_receiver(ctx, id, declared);
                    super::resolve::note_smart_cast(ctx, expr_id, declared, narrowed);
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
            let ty = super::receivers::kotlin_super(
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
                    vlie_hir::TypeRefSource::SuperQualifier { expr: expr_id },
                    owner,
                );
            }
            super_ty = checked_receiver_type(ctx, expr_id, owner, super_ty);
            if qualifier.is_some() {
                super::resolve::report_redundant_super_interface(ctx, expr_id, super_ty);
            }
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(super_ty));
        }
        Expr::ClassLiteral(type_ref) => {
            // Resolved in the body's scope, not through the import map alone:
            // `Bean.class` naming a nested type of the enclosing class is the
            // common shape, and import-only resolution silently produced
            // `Class<Error>` for it.
            let inner = super::resolve::resolve_type_ref_in_body_scope(
                ctx,
                type_ref,
                ctx.expr_position(expr_id),
            );
            // The literal names a type as a cast does, so a name that resolves
            // to none, or to two on-demand imports, is reported the same way.
            super::resolve::report_unresolved_type_ref(ctx, expr_id, type_ref);
            // The literal's name names its class, `Foo` in `Foo[].class` the
            // element class.
            let mut named = inner;
            while let TypeKind::Array(element) = named.kind(ctx.db) {
                named = *element;
            }
            if let TypeKind::Applied { base, .. } = named.kind(ctx.db) {
                ctx.in_progress
                    .type_names
                    .insert(expr_id, vlie_hir::TypeName::ClassLiteral(*base));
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
                    crate::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view)
                }
                TypeKind::Unit => super::entry::java_lang_type(ctx.db, ctx.view, "Void"),
                // `C.class` is a `Class<|C|>`, so an inner class named bare
                // in its enclosing class's body loses that class's arguments.
                _ => super::overload::erasure(ctx, inner),
            };
            let ty = InferTy::Resolved(java_class_type(ctx.db, ctx.view, inner));
            ctx.in_progress.record_expr(expr_id, ty);
        }
        Expr::ClassRef(ClassRefTarget::Type(type_ref)) => {
            super::class_ref::infer_class_ref_type(ctx, expr_id, type_ref);
        }
        Expr::Continue { .. } => {
            super::loops::record_jump(ctx, expr_id, crate::refinements::LoopJump::Continue);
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
fn array_creation_type<'db>(
    ctx: &InferenceContext<'db>,
    element_type: &vlie_def::TypeRef,
    dimensions: usize,
) -> Type<'db> {
    // `new Owner.Nested[]{…}`'s element type must resolve through
    // the enclosing class the same way every other type-reference
    // position does (JLS §6.5.5) — `resolve_type_ref_impl` carries
    // no owner and can never see a nested type declared on the
    // enclosing class, so two same-named nested classes in
    // different files (e.g. two unrelated test fixtures each
    // declaring their own nested `Animal`) minted distinct
    // `TypeId`s for what printed as the same array type, firing a
    // spurious J08001 at the array's own declaration site.
    let owner = enclosing_owner_type_id(ctx);
    let mut ty = resolve_type_ref_with_owner(ctx.db, ctx.fim(), element_type, owner);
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
fn expected_array_component<'db>(
    ctx: &InferenceContext<'db>,
    element_type: &Option<vlie_def::TypeRef>,
) -> Option<Type<'db>> {
    match (element_type, ctx.current_expected()) {
        (None, Some(InferTy::Resolved(t))) if !super::flow::is_java(ctx) => {
            crate::kotlin_view::array_element(ctx.db, ctx.view, *t)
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
    if super::flow::is_java(ctx) {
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
    if vlie_hir::class_type_params(ctx.db, ctx.view, base).is_empty() {
        return None;
    }
    let inferred = if super::call::diamond_applicability_fails(ctx, expr_id, base, args) {
        Some(AnonymousDiamond::Rejected)
    } else {
        super::call::infer_anonymous_diamond(ctx, expr_id, extended, args)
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
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::DiamondInferenceFailure,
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
    let kind = vlie_common::DiagnosticKind::SynchronizedOnValueBasedClass;
    let InferTy::Resolved(ty) = ctx.expr_ty(lock) else {
        return;
    };
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return;
    };
    if !ctx.check_enabled(kind) {
        return;
    }
    vlie_common::counters::record_check(kind);
    if !crate::identity::is_value_based(ctx.db, ctx.view, *base) {
        return;
    }
    let Some(&keyword) = ctx.bwsm.source_map.statement_keyword_in_body(&statement) else {
        return;
    };
    let display_ty = if super::entry::has_unprintable_type(ctx.db, ty) {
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
        .push(vlie_common::Diagnostic::with_args(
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
    if !super::flow::is_java(ctx) {
        return;
    }
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return;
    };
    // An enum constant's own creation is the one creation of an enum javac
    // allows (`Attr.visitNewClass`), unless javac marked the enum abstract.
    let decl = ctx.type_decl(*base);
    let is_abstract_kind = if is_enum_constant_creation(ctx, expr_id) {
        crate::abstract_members::enum_marked_abstract(ctx.db, ctx.func.file(ctx.db), *base)
    } else {
        matches!(
            decl.kind(ctx.db),
            vlie_def::DeclKind::Interface
                | vlie_def::DeclKind::FunInterface
                | vlie_def::DeclKind::Enum
                | vlie_def::DeclKind::AnnotationDecl
        ) || (decl.kind(ctx.db).is_class_like()
            && decl
                .modifiers(ctx.db)
                .contains(vlie_def::Modifiers::ABSTRACT))
    };
    if !is_abstract_kind {
        return;
    }
    let display_ty = if super::entry::has_unprintable_type(ctx.db, ty) {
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
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::AbstractTypeInstantiation,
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
    if !super::flow::is_java(ctx) {
        return;
    }
    let TypeKind::Applied { base, .. } = created.kind(ctx.db) else {
        return;
    };
    let decl = ctx.type_decl(*base);
    let inner = if vlie_hir::is_local_or_anonymous(ctx.db, *base) {
        vlie_hir::is_inner_body_class(ctx.db, *base)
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
                crate::supertypes::nested_type_in(ctx.db, ctx.view, *owner, &name) == Some(*base)
            }
            _ => false,
        },
        _ => false,
    };
    if !member {
        return;
    }
    let diagnostic = if anonymous && is_interface(ctx, *base) {
        vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::AnonymousInterfaceQualifiedNew,
            ctx.expr_diagnostic_range(outer),
            [name],
        )
    } else {
        vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::QualifiedNewOfStaticClass,
            ctx.creation_range(expr_id),
            [name],
        )
    };
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// Whether `expr_id` is the creation that initializes the enum constant
/// whose body is under inference (JLS 8.9.3).
fn is_enum_constant_creation<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> bool {
    ctx.bwsm.body.body_expr == Some(expr_id) && vlie_hir::is_enum_constant(ctx.db, ctx.func)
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
        || crate::kotlin_view::holds_null(ctx.db, ctx.view, declared)
    {
        return;
    }
    let InferTy::Resolved(actual) = ctx.expr_ty(value) else {
        return;
    };
    if actual.nullability(ctx.db) != Nullability::Unknown
        || actual.warning_enhancement(ctx.db).is_some()
        || super::entry::has_unprintable_type(ctx.db, actual)
        || super::entry::has_unprintable_type(ctx.db, declared)
    {
        return;
    }
    if !super::flow::platform_coercion_checked(ctx) {
        return;
    }
    let label = ctx.type_printer().display_type(actual);
    let range = ctx.expr_diagnostic_range(value);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KPlatformTypeCoercion,
            range,
            [smol_str::SmolStr::new(&label)],
        ));
}

// ── Literals ─────────────────────────────────────────────────────────────

fn infer_literal<'db>(ctx: &InferenceContext<'db>, kind: &LiteralKind) -> InferTy<'db> {
    match kind {
        LiteralKind::Unit => InferTy::Resolved(ctx.unit_type()),
        LiteralKind::Bool(_) => InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
        LiteralKind::Int(value) => super::integer_literal::literal_type(ctx, *value),
        // A Kotlin number of any other kind has its one type.
        LiteralKind::Long(_) | LiteralKind::Float(_) | LiteralKind::Double(_)
            if !super::flow::is_java(ctx) =>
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
        LiteralKind::Null if super::flow::is_java(ctx) => {
            InferTy::Resolved(Type::java_null_type(ctx.db))
        }
        LiteralKind::Null => InferTy::Resolved(Type::null_type(ctx.db)),
        LiteralKind::UInt(value) => unsigned_literal(ctx, *value),
        LiteralKind::ULong(_) => {
            InferTy::Resolved(crate::kotlin_view::builtin(ctx.db, ctx.view, "ULong"))
        }
    }
}

/// The type of a Kotlin literal `value` with the suffix `u`: the unsigned
/// type the context expects when it holds the value, or else `UInt`, and
/// `ULong` for a value past its 32 bits.
fn unsigned_literal<'db>(ctx: &InferenceContext<'db>, value: u64) -> InferTy<'db> {
    use vlie_salsa::WellKnownType as W;
    let named = |name| InferTy::Resolved(crate::kotlin_view::builtin(ctx.db, ctx.view, name));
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
    use vlie_types::constant::{OperatorResult as R, UnaryOperator as U};
    let (operator, symbol) = match op {
        UnaryOp::Plus => (U::Plus, "+"),
        UnaryOp::Neg => (U::Neg, "-"),
        UnaryOp::BitNot => (U::BitNot, "~"),
        UnaryOp::Not => (U::Not, "!"),
    };
    let o = super::flow::java_operand(ctx.db, operand)?;
    match vlie_types::constant::unary_result(operator, o) {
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
            let range = super::flow::operator_range(ctx, expr_id);
            super::flow::report_operator_not_applicable(ctx, range, symbol, &[operand]);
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
    op: vlie_hir::BinaryOp,
) -> bool {
    use vlie_hir::BinaryOp;
    use vlie_resolve::ConventionName;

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
    let reported = super::call::value_lacks_operators(ctx, expr_id, target, value, conventions);
    if reported {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::new(
                vlie_common::DiagnosticKind::KVariableExpected,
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
    op: vlie_hir::BinaryOp,
) {
    use vlie_types::constant::{Operand as O, OperatorResult as R};
    let (target_ty, value_ty) = (ctx.expr_ty(target), ctx.expr_ty(value));
    let Some(operator) = super::flow::java_binary_operator(op) else {
        return;
    };
    let (Some(t), Some(v)) = (
        super::flow::java_operand(ctx.db, &target_ty),
        super::flow::java_operand(ctx.db, &value_ty),
    ) else {
        return;
    };
    match vlie_types::constant::binary_result(operator, t, v) {
        R::NotApplicable => {
            let symbol = format!("{}=", super::flow::binary_symbol(op));
            let range = super::flow::operator_range(ctx, expr_id);
            super::flow::report_operator_not_applicable(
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
            if crate::castability::castability(
                ctx.db,
                ctx.view,
                string_type(ctx.db, ctx.view),
                target_type,
            ) != crate::castability::Castability::Never
            {
                return;
            }
            let want = ctx.type_printer().display_type(target_type);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::TypeMismatch,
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
/// [`KThrowableTypeMismatch`]: vlie_common::DiagnosticKind::KThrowableTypeMismatch
fn maybe_emit_throwable_type_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    throw: ExprId<'db>,
    operand: ExprId<'db>,
    operand_ty: &InferTy<'db>,
) {
    // A Java `throw` operand is assigned to `Throwable` (JLS 14.18), so it
    // takes the ordinary assignment check and its `prob.found.req`, which
    // javac reports at the statement (`Attr.visitThrow`).
    if super::flow::is_java(ctx) {
        if let Some(throwable) =
            vlie_def::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Throwable")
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
            super::flow::check_java_assignment(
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
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KThrowableTypeMismatch,
            range,
            [smol_str::SmolStr::new(type_name)],
        ));
}

/// The non-null `kotlin.Throwable` (`java.lang.Throwable` when the Kotlin
/// alias is not visible, or the modeled `kotlin.Throwable` builtin when no
/// standard library is on the classpath).
fn kotlin_throwable<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    let base = vlie_def::resolve_type_id_from(ctx.db, ctx.file, "kotlin", "Throwable")
        .or_else(|| vlie_def::resolve_type_id_from(ctx.db, ctx.file, "java.lang", "Throwable"))
        .or_else(|| vlie_def::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, "Throwable"))?;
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
        TypeKind::Applied { .. } => super::resolve::supertypes_fully_resolved(ctx, type_),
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
fn check_catch_parameter_throwable<'db>(
    ctx: &mut InferenceContext<'db>,
    catch: &vlie_hir::CatchClause<'db>,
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
