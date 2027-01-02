// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks statements, declared locals and unsafe calls during the body walk.

use vlie_hir_queries::{BinaryOp, Expr, ExprId, MatchArm, Pat, PatId, Stmt, StmtId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::expression_walk::{
    PostStep, Step, push_post, sched_child, sched_child_with_expected,
};

use vlie_inference_call_selection::branch_type_join::lub_infer;
use vlie_inference_callback_attribution::deferred_lambda_compatibility::deferred_lambda_meets_no_interface;
/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
use vlie_inference_context::utils::is_java;
use vlie_inference_context::utils::unboxed_primitive_infer;
use vlie_inference_expression_disambiguation::callable_values::can_call;
use vlie_inference_expression_disambiguation::callable_values::extension_function_takes;
use vlie_inference_expression_disambiguation::patterns::infer_pat;
use vlie_inference_flow_attribution::smart_cast_invalidation::alias_assigned;
use vlie_inference_flow_attribution::smart_cast_invalidation::clear_assigned_narrowings;
use vlie_inference_flow_attribution::smart_cast_invalidation::record_local_implications;
use vlie_inference_flow_attribution::smart_cast_invalidation::record_ruled_out;
use vlie_inference_invocation_checks::assignment_and_nullability_checks::check_java_assignment;
use vlie_inference_invocation_checks::assignment_and_nullability_checks::known_unsafe_call_receiver;
use vlie_inference_invocation_checks::assignment_and_nullability_checks::receiver_is_local;
use vlie_inference_operand_attribution::numeric_and_condition_attribution::binary_op_combine;
use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_java_condition;
use vlie_inference_operand_attribution::numeric_and_condition_attribution::kotlin_operator_call;
use vlie_inference_receiver_lookup::operand_types::NullableAccess;
use vlie_inference_receiver_lookup::operand_types::as_primitive;
use vlie_inference_receiver_lookup::operand_types::is_literal_ty;
use vlie_inference_receiver_lookup::operand_types::narrows_rhs;
use vlie_inference_receiver_lookup::operand_types::no_type_to_infer;
use vlie_inference_receiver_lookup::operand_types::nullable_receiver_display;
use vlie_inference_receiver_lookup::operand_types::platform_coercion_checked;
use vlie_inference_receiver_lookup::operand_types::report_null_for_non_null;
use vlie_inference_receiver_lookup::operand_types::report_unsafe_receiver;
use vlie_inference_receiver_lookup::operand_types::same_wrapper_class;
use vlie_inference_receiver_lookup::operand_types::settle_unstable_comparison_operand;
use vlie_inference_receiver_lookup::operand_types::var_initializer_is_non_denotable;
use vlie_inference_receiver_lookup::operand_types::var_initializer_reads_itself;
use vlie_inference_type_attribution::operand_attribution::is_member_body;
use vlie_inference_type_attribution::operand_attribution::narrowings_of;
use vlie_inference_type_attribution::operand_attribution::nullable_access;

/// K12004: a member access on a nullable receiver without `?.` or `!!`.
///
/// `access_expr` is the member-access expression (a `Call` with a receiver or a
/// `FieldAccess`); `receiver` is its receiver sub-expression, whose already-
/// inferred (and flow-narrowed) type decides the outcome. The diagnostic fires
/// only in Kotlin, only when the narrowed receiver type is `Nullable` — not
/// `NotNull` (a `!!`, a narrowing guard, or a non-null declaration), and not
/// `Unknown` (a Java platform type `T!`, which is `KPlatformTypeCoercion`'s
/// domain). Accesses that are the inner `call` of a `SafeCall` are skipped: the
/// `?.` already guards them even though the inner node still holds the nullable
/// receiver.
///
/// Check local receivers, completed generic calls, and resolved operator
/// calls with a known declared result (`REQ-9207` sound-subset gating).
pub fn check_unsafe_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    access_expr: ExprId<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
    name: &str,
) {
    // Skip synthetic desugar calls (no source range): a `for (x in xs)` lowers to
    // `xs.iterator()` / `.next()`, each carrying the real `xs` receiver, so without
    // this guard a nullable iterable would be flagged once per synthetic call. Only
    // user-written accesses are flagged; the desugared iterator/component cases are
    // deferred to their own dedicated checks.
    if ctx.safe_call_inner.contains_key(&access_expr)
        || ctx.expr_range(access_expr).is_empty()
        || !known_unsafe_call_receiver(ctx, receiver, recv_ty)
    {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    if nullable_receiver_extension_in_scope::<Walk>(ctx, access_expr, name, recv_ty) {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver);
    report_unsafe_receiver(ctx, range, &display);
}

/// K12005: an operator convention (`+`, `<`, `[]`, `+=`, …) applied to a
/// nullable receiver. Kotlin desugars these to member calls (`a.plus(b)`,
/// `a.compareTo(b)`, `a.get(i)`), which — like any member call — are illegal on
/// a nullable receiver. `receiver` is the operator's left operand / base, whose
/// flow-narrowed type decides the outcome. Kotlin's `==`/`!=` are deliberately
/// **not** routed here: they desugar to a null-safe `equals` and are allowed on
/// nullable operands. An extension operator that accepts the nullable
/// receiver, as the standard library's `String?.plus(Any?)`, makes `operator`,
/// the call of `convention`, safe.
pub fn check_unsafe_operator<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    operator: ExprId<'db>,
    convention: vlie_name_resolution::ConventionName,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    if nullable_receiver_extension_in_scope::<Walk>(ctx, operator, convention.as_str(), recv_ty) {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KUnsafeOperatorCall,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// Whether `type_ref` on a Java local variable `pat` in `file` asks for
/// local-variable type inference (`var`, JLS 14.4.1) rather than naming an
/// explicit declared type. Below the release that restricts `var` (Java 10),
/// `var` is a type name like any other (JLS 3.9). A variable after the first
/// of a `var` declaration is inferred with brackets too, as javac reads it.
pub fn is_java_var_local<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_core::FileId,
    java_sites: &vlie_hir_queries::JavaSites<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    pat: PatId<'db>,
) -> bool {
    let named = if java_sites.is_later_var_declarator(&pat) {
        type_ref.innermost_element()
    } else {
        type_ref
    };
    named.is_var()
        && vlie_salsa::resolve_target_versions(db, file)
            .java
            .restricts_type_name("var")
}

/// The type a Java `Stmt::Let` declares, or `None` where its type is inferred
/// from the initializer — either by Java LVTI (`var`, JLS 14.4.1) or by a
/// processor plugin local type such as Lombok's `val` (ADR-0687).
pub fn declared_java_local_type_ref<'a, 'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    body: &std::sync::Arc<vlie_hir_queries::BodyWithSourceMap<'db>>,
    java_sites: &vlie_hir_queries::JavaSites<'db>,
    stmt_id: StmtId<'db>,
    type_ref: Option<&'a vlie_item_tree::TypeRef>,
) -> Option<&'a vlie_item_tree::TypeRef> {
    let tr = type_ref?;
    let Stmt::Let { pat, .. } = body.body.stmts[stmt_id] else {
        return Some(tr);
    };
    let file_id = func.file(db);
    if is_java_var_local(db, file_id, java_sites, tr, pat) {
        return None;
    }
    let Some(file) = db.lookup_file(file_id) else {
        return Some(tr);
    };
    if vlie_extension_declarations::extensions::extension_local_types(db, file).is_empty() {
        return Some(tr);
    }
    let at = body
        .source_map
        .stmt_source(stmt_id)
        .and_then(Option::as_ref)
        .map(|ptr| ptr.range_in_body())
        .filter(|range| !range.is_empty())
        .map(|range| range.start());
    let fim = vlie_name_resolution::file_import_map(db, file);
    let ctx = InferenceContext::new(db, func, std::sync::Arc::clone(body), fim);
    crate::processor_facts::inferred_local(&ctx, tr, at)
        .is_none()
        .then_some(tr)
}

/// The type a local, `for` variable or resource declares, or `None` where
/// its type is inferred from the initializer. A Java `var` asks for
/// inference from the release that restricts it (JLS 14.4.1); below that
/// release it is a type name like any other (JLS 3.9), so the local takes
/// the type `var` names. A variable after the first of a `var` declaration is
/// inferred with brackets too, as javac reads it. `pat` is the declared
/// variable and `at` where the declaration stands.
pub fn declared_local_type<'a, 'db>(
    ctx: &InferenceContext<'db>,
    type_ref: Option<&'a vlie_item_tree::TypeRef>,
    pat: PatId<'db>,
    at: Option<rowan::TextSize>,
) -> Option<&'a vlie_item_tree::TypeRef> {
    type_ref.filter(|tr| {
        if !is_java(ctx) {
            return true;
        }
        let restricted_var =
            is_java_var_local(ctx.db, ctx.func.file(ctx.db), ctx.java_sites(), tr, pat);
        // A type a processor plugin names, Lombok's `val`, asks for the
        // initializer's type too (ADR-0687).
        !restricted_var && crate::processor_facts::inferred_local(ctx, tr, at).is_none()
    })
}

/// Evaluate a statement in the non-recursive walk.
pub fn eval_stmt_one<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stmt_id: StmtId<'db>,
    stack: &mut Vec<Step<'db>>,
) {
    let stmt = ctx.bwsm.body.stmts[stmt_id].clone();
    match stmt {
        Stmt::Let {
            pat,
            type_ref,
            initializer,
            delegate,
            ..
        } => {
            let at = ctx.stmt_position(stmt_id);
            let declared_ty = declared_local_type(ctx, type_ref.as_ref(), pat, at).map(|tr| {
                InferTy::Resolved(
                    vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at),
                )
            });
            // A local whose written type a plugin names final, Lombok's
            // `val`, is checked as a `final` one (REQ-1496).
            if declared_ty.is_none()
                && is_java(ctx)
                && let Some(tr) = type_ref.as_ref()
                && crate::processor_facts::inferred_local(ctx, tr, at)
                    == Some(vlie_extension_declarations::extensions::LocalKind::Final)
                && let vlie_hir_queries::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat]
            {
                ctx.final_bindings.insert(binding);
            }
            // A Kotlin local function can call itself, so its name has its
            // declared type while its body is typed.
            if let Some(function) = initializer
                && let vlie_hir_queries::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat]
                && let Some(ty) = vlie_inference_invocation_checks::functional_argument_checks::declared_function_type(ctx, function)
            {
                ctx.binding_types.insert(binding, InferTy::Resolved(ty));
            }
            push_post(
                stack,
                PostStep::Let {
                    stmt: stmt_id,
                    declared: declared_ty.clone(),
                },
            );
            if let Some(i) = initializer {
                sched_child_with_expected(stack, i, declared_ty.clone().into());
            }
            if let Some(d) = delegate {
                // What `getValue` returns decides the delegate's type
                // arguments too, which its own typing doesn't see.
                let is_property = matches!(
                    &ctx.bwsm.body.pats[pat],
                    vlie_hir_queries::Pat::Bind { binding, .. } if ctx.bwsm.body.is_property(*binding)
                );
                let _ = crate::delegate_contract_attribution::prepare_delegate_constraint::<Walk>(
                    ctx,
                    d,
                    declared_ty.as_ref(),
                    is_property,
                );
                let expected = Expected::Type(ctx.table.fresh_var());
                sched_child_with_expected(stack, d, expected);
            }
        }
        Stmt::Expr(e) => {
            sched_child(stack, e);
        }
    }
}

/// Whether a callable lexical value accepts the nullable receiver in a
/// dotted call. The implicit lambda parameter uses the same receiver slot
/// as an explicitly named value of an extension-function type.
pub fn extension_function_value_takes<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> bool {
    let accepts = |value| {
        vlie_inference_member_attribution::function_receiver_calls::receiver_function_params(
            ctx, value, receiver,
        )
        .is_some()
    };
    if vlie_inference_call_completion::implicit_parameter_candidates::call_candidates(ctx, expr)
        .iter()
        .filter_map(|candidate| match candidate.value::<Walk>(ctx, expr) {
            Some(InferTy::Resolved(value)) => Some(value),
            _ => None,
        })
        .any(accepts)
        || vlie_inference_candidate_mapping::property_invoke_candidates::member_value_before(
            ctx,
            expr,
            name,
            &[],
            None,
            &accepts,
        )
        .is_some()
    {
        return true;
    }
    !vlie_inference_expression_disambiguation::qualified_call_candidates::extensions_in_scope_matching(
        ctx,
        expr,
        name,
        receiver,
        &|candidate| {
            match vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(
                ctx, expr, candidate,
            ) {
                Some(InferTy::Resolved(value)) => accepts(value),
                _ => false,
            }
        },
    )
    .is_empty()
}

/// JLS 15.25 conditional expression typing (`cond ? then_expr : else_expr`):
///
/// - Boolean conditional (15.25.1, Table 15.25-A): both operands are `boolean`
///   or `Boolean` -> `boolean` (or `Boolean` when both are of class `Boolean`).
/// - Numeric conditional (15.25.2, Table 15.25-B): both operands are numeric
///   primitives, boxed numeric wrappers, or numeric literals. Equal primitive
///   types stay that type; `byte` + `short` yields `short`; a narrow type
///   (`byte`/`short`/`char`, primitive or boxed) paired with a constant `int`
///   expression whose value fits that narrow type yields the narrow type;
///   otherwise binary numeric promotion (`double`/`float`/`long`/`int`) applies.
///   Two operands of one wrapper class keep that wrapper type.
/// - Reference conditional (15.25.3): any primitive or numeric literal operand
///   boxes to its wrapper class before computing JLS 4.10.4 `lub`.
pub fn java_conditional_type<'db>(
    ctx: &mut InferenceContext<'db>,
    then_expr: ExprId<'db>,
    a: InferTy<'db>,
    else_expr: ExprId<'db>,
    b: InferTy<'db>,
) -> InferTy<'db> {
    if a == b {
        if is_literal_ty(&a)
            && let Some(prim) = unboxed_primitive_infer(ctx.db, &a)
        {
            return InferTy::Resolved(ctx.value_type(prim));
        }
        return a;
    }
    if let Some(wrapper) = same_wrapper_class(ctx, &a, &b) {
        return wrapper;
    }
    if let (Some(pa), Some(pb)) = (
        unboxed_primitive_infer(ctx.db, &a),
        unboxed_primitive_infer(ctx.db, &b),
    ) && matches!(pa, PrimitiveType::Boolean) == matches!(pb, PrimitiveType::Boolean)
    {
        if matches!(pa, PrimitiveType::Boolean) {
            return InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
        }
        // JLS 15.25.2 Table 15.25-B: narrow (byte/short/char, primitive or
        // boxed) + constant int expression fitting the narrow type -> narrow.
        let is_int_expr = |ty: &InferTy<'db>| {
            matches!(ty, InferTy::IntLiteral)
                || matches!(ty, InferTy::Resolved(t) if as_primitive(*t, ctx.db) == Some(PrimitiveType::Int))
        };
        if matches!(
            pa,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
        ) && is_int_expr(&b)
            && ctx.constant_value(else_expr).is_some_and(|c| c.fits(pa))
        {
            return InferTy::Resolved(ctx.value_type(pa));
        }
        if matches!(
            pb,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
        ) && is_int_expr(&a)
            && ctx.constant_value(then_expr).is_some_and(|c| c.fits(pb))
        {
            return InferTy::Resolved(ctx.value_type(pb));
        }
        if let Some(promoted) =
            vlie_type_relations::subtype_checker::primitives::common_primitive_widening(pa, pb)
        {
            return InferTy::Resolved(ctx.value_type(promoted));
        }
    }
    lub_infer(ctx, a, b)
}

/// Reconcile a `let`/local declaration's declared type and initializer type,
/// emitting the initializer-mismatch / lossy-narrowing / cannot-infer findings,
/// and return the type to bind the pattern to. A Java declaration goes through
/// [`check_java_assignment`], as every Java assignment context does.
pub fn let_binding_type<'db>(
    ctx: &mut InferenceContext<'db>,
    pat: Option<vlie_hir_queries::PatId<'db>>,
    initializer: Option<ExprId<'db>>,
    declared_ty: Option<InferTy<'db>>,
    init_ty: Option<InferTy<'db>>,
) -> InferTy<'db> {
    match (declared_ty, init_ty) {
        (Some(d), Some(i)) => {
            if !is_java(ctx)
                && let Some(init) = initializer
                && let InferTy::Resolved(expected) = &d
            {
                if ctx.record_lowering_facts {
                    ctx.in_progress.assignment_targets.insert(init, *expected);
                }
                if vlie_inference_call_selection::unstable_smartcast::settle_for_target(
                    ctx, init, *expected,
                ) == vlie_inference_call_selection::unstable_smartcast::Settled::Reported
                {
                    return d;
                }
            }
            // K12002: a `null` **literal** assigned to a non-null declared type.
            // This must be checked independently of the `is_assignable` gate
            // below: the subtype checker treats `Nothing?` (the null-literal type)
            // as bottom and thus assignable everywhere, so the mismatch block
            // never sees it. A literal `null` is unconditionally null — it can
            // never be smart-cast, narrowed by a `when`/`while (x != null)` guard,
            // or refined by a contract function — so this is sound with no
            // unmodeled-narrowing escape hatch. `Unknown` (Java platform type
            // `T!`) is excluded via the `NotNull` check, and a declared type
            // that doesn't resolve reports only that. Distinct from `K12001`
            // (nullable **call result**) in both emitter shape and quickfix code action.
            if !is_java(ctx)
                && let InferTy::Resolved(expected) = &d
                && let Some(init) = initializer
                && report_null_for_non_null(ctx, init, *expected)
            {
                return d;
            }
            // K46001: a Java platform-type (`Unknown` nullability) initializer
            // silently forced into a non-null declared type. Checked
            // before the assignability gate below — `Unknown` is assignable
            // to `NotNull` (the platform-type coercion rule), so the mismatch
            // branch never sees it. A platform type of another class,
            // `String!` for `Int`, isn't coerced and is a mismatch there.
            if !is_java(ctx)
                && let InferTy::Resolved(expected) = &d
                && let InferTy::Resolved(actual) = &i
                && let Some(init) = initializer
            {
                vlie_inference_nullability_kotlin::check_enhanced_type_mismatch(
                    ctx, init, *actual, *expected,
                );
            }
            if !is_java(ctx)
                && let InferTy::Resolved(expected) = &d
                && expected.nullability(ctx.db) == Nullability::NotNull
                && !vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, *expected)
                && let InferTy::Resolved(actual) = &i
                && actual.nullability(ctx.db) == Nullability::Unknown
                && actual.warning_enhancement(ctx.db).is_none()
                && let Some(init) = initializer
                && SubtypeChecker::new(ctx.db, ctx.view)
                    .with_sam_rule(ctx.sam_rule())
                    .is_assignable(*actual, *expected)
            {
                if !vlie_inference_context::utils::has_unprintable_type(ctx.db, *actual)
                    && platform_coercion_checked(ctx)
                {
                    let actual = *actual;
                    let range = ctx.expr_diagnostic_range(init);
                    let label = ctx.type_printer().display_type(actual);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::KPlatformTypeCoercion,
                            range,
                            [smol_str::SmolStr::new(&label)],
                        ));
                }
                if ctx.record_lowering_facts
                    && !vlie_inference_context::state::is_coercion_error(ctx.db, *actual)
                {
                    ctx.valid_conversions.insert(
                        init,
                        vlie_inference_context::context::ValidConversion {
                            target: *expected,
                            constant_narrowing: false,
                        },
                    );
                }
                return d;
            }
            if is_java(ctx) {
                if let Some(init) = initializer {
                    check_java_assignment(ctx, init, &i, &d);
                }
                return d;
            }
            if let Some(init) = initializer
                && deferred_lambda_meets_no_interface(ctx, init, &i, &d)
            {
                return d;
            }
            let i = match initializer {
                Some(init) if matches!(i, InferTy::IntLiteral) => {
                    vlie_inference_expression_disambiguation::integer_literal::given_type(ctx, init)
                }
                _ => i,
            };
            // A lambda converts only to an interface Kotlin admits, a
            // `fun interface` or a Java one, so `val r: Plain = {}` against a
            // Kotlin interface declared without `fun` is a mismatch.
            let kt_converted = ctx.table.unify(ctx.db, i.clone(), d.clone())
                || matches!(
                    (&i, &d),
                    (InferTy::Resolved(actual), InferTy::Resolved(expected))
                        if SubtypeChecker::new(ctx.db, ctx.view)
                            .with_sam_rule(ctx.sam_rule())
                            .is_assignable(*actual, *expected)
                )
                || matches!(
                    (initializer, &d),
                    (Some(init), InferTy::Resolved(expected))
                        if vlie_inference_expression_disambiguation::branches::each_result_fits(ctx, init, *expected)
                );
            if kt_converted {
                if ctx.record_lowering_facts
                    && let (Some(init), InferTy::Resolved(expected)) = (initializer, &d)
                {
                    ctx.valid_conversions.insert(
                        init,
                        vlie_inference_context::context::ValidConversion {
                            target: *expected,
                            constant_narrowing: false,
                        },
                    );
                }
            } else if let (InferTy::Resolved(actual), InferTy::Resolved(expected)) = (&i, &d) {
                let Some(init_expr) = initializer else {
                    return d;
                };
                let (actual, expected) = (*actual, *expected);
                // Kotlin: a mismatch attributable purely to nullability
                // (`String?` → `String`) belongs to theme 12 (NullabilityMismatch),
                // not theme 08 — skip it when the non-null forms are assignable, so
                // the nullability quickfix code actions can attach there instead.
                let nullability_only = {
                    let a_nn =
                        vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, actual);
                    let e_nn =
                        Type::new(ctx.db, expected.kind(ctx.db).clone(), Nullability::NotNull);
                    SubtypeChecker::new(ctx.db, ctx.view)
                        .with_sam_rule(ctx.sam_rule())
                        .is_assignable(a_nn, e_nn)
                };
                // Either side's type tree carries an already-`Error`-typed
                // subterm — e.g. an unconstrained generic method type
                // parameter with no argument or expected-context to solve it
                // from (`private <T> Map<Integer, T> emptyInt()` called with
                // no args). Its printed form truncates deep enough
                // (`Tuple2<..., ...>`) that this often *displays* identically
                // to the declared side while structurally still carrying
                // `Error` several levels down — a real mismatch can't be told
                // apart from that poisoned-but-otherwise-fine case here, so
                // skip rather than report on an unknowable comparison.
                let nested_error = actual.has_error(ctx.db)
                    || expected.has_error(ctx.db)
                    || actual.has_infer_var(ctx.db)
                    || expected.has_infer_var(ctx.db);
                let nullability_error =
                    vlie_inference_context::state::is_coercion_error(ctx.db, actual)
                        || vlie_inference_context::state::is_coercion_error(ctx.db, expected)
                        || vlie_inference_context::utils::has_unprintable_type(ctx.db, actual)
                        || vlie_inference_context::utils::has_unprintable_type(ctx.db, expected);
                if !nullability_only && !nested_error {
                    let range = ctx.expr_diagnostic_range(init_expr);
                    let printer = ctx.type_printer();
                    let (found, want) =
                        (printer.display_type(actual), printer.display_type(expected));
                    // Kotlin has no implicit narrowing conversions — every
                    // non-nullability mismatch is a plain type mismatch (K08001).
                    let kind = vlie_diagnostics::DiagnosticKind::KTypeMismatch;
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            kind,
                            range,
                            [
                                smol_str::SmolStr::new(&found),
                                smol_str::SmolStr::new(&want),
                            ],
                        ));
                } else if nullability_only
                    && !nullability_error
                    && actual.nullability(ctx.db) == Nullability::Nullable
                    && matches!(
                        ctx.bwsm.body.exprs[init_expr],
                        vlie_hir_queries::Expr::Call { .. }
                    )
                {
                    // K12001: a nullable **call result** assigned to a non-null slot.
                    // Restricting to a call RHS keeps this sound — a call result is
                    // never a stable expression, so Kotlin cannot smart-cast it, so
                    // no unmodeled narrowing (`when` guard, `while (x==null)`, contract
                    // functions) can make this a false positive. Stable-reference
                    // cases are deliberately under-reported until flow narrowing is
                    // fully modeled. `Unknown` (Java platform type `T!`) is excluded —
                    // that is `KPlatformTypeCoercion`'s job.
                    let range = ctx.expr_diagnostic_range(init_expr);
                    let printer = ctx.type_printer();
                    let (found, want) =
                        (printer.display_type(actual), printer.display_type(expected));
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::KNullabilityMismatch,
                            range,
                            [
                                smol_str::SmolStr::new(&found),
                                smol_str::SmolStr::new(&want),
                            ],
                        ));
                }
            }
            d
        }
        (Some(d), None) => d,
        (None, Some(i)) => {
            let mut i = i;
            if !is_java(ctx)
                && let Some(init) = initializer
            {
                // An untyped `val s = b.name` requires no smart cast: `s` has
                // the property's declared nullable type, as in kotlinc.
                if let Some(copied) =
                    vlie_inference_call_selection::unstable_smartcast::take_copied(ctx, init)
                {
                    i = copied;
                }
                if let InferTy::Resolved(t) = &i
                    && t.nullability(ctx.db) != Nullability::NotNull
                {
                    vlie_inference_call_selection::unstable_smartcast::settle_in_nullable_value(
                        ctx, init,
                    );
                }
            }
            if is_java(ctx)
                && let Some(init) = initializer
                && var_initializer_is_non_denotable(ctx, init, &i)
            {
                let diagnostic = match pat {
                    Some(pat) => no_type_to_infer(ctx, pat),
                    None => vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::CannotInferLocalVariableType,
                        ctx.expr_diagnostic_range(init),
                    ),
                };
                ctx.in_progress.diagnostics.push(diagnostic);
                InferTy::Resolved(Type::new_error(ctx.db))
            } else if is_java(ctx)
                && let InferTy::Resolved(t) = i
            {
                // A `var` declares the upward projection of its initializer's
                // type (JLS 14.4.1), so no capture names a variable's type.
                InferTy::Resolved(
                    vlie_inference_type_lookup::body_scope_type_lookup::upward_projection(
                        ctx.db, ctx.view, t,
                    ),
                )
            } else if matches!(
                i,
                InferTy::IntLiteral
                    | InferTy::LongLiteral
                    | InferTy::FloatLiteral
                    | InferTy::DoubleLiteral
            ) {
                // A literal's own type is the variable's, `int` for `1`, which
                // a later assignment converts to (JLS 14.4.1, 15.26), and
                // Kotlin's `Int`.
                InferTy::Resolved(ctx.table.resolve_completely(i, None, ctx.db))
            } else {
                i
            }
        }
        (None, None) => ctx.table.fresh_var(),
    }
}

/// Drop what is known of `target`, which an assignment in Kotlin writes a
/// value of type `stored` to, and smart cast a local variable to that type
/// when it is narrower than the declared one, or else to a non-null value
/// when the value is one. The ordered stability check judges each
/// subsequent read. A variable written `null` or an unknown value keeps
/// its declared type. Returns the local's effective
/// type after the write when its declared type is resolved, and `None`
/// for other targets.
pub fn narrow_to_assigned<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    write: ExprId<'db>,
    target: ExprId<'db>,
    stored: Option<InferTy<'db>>,
) -> Option<Type<'db>> {
    let key = vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<
        Walk,
    >(ctx, target)?;
    ctx.refinements.clear_target(&key);
    let (owner, binding, declared) = match key {
        NarrowTarget::Local(local) => {
            let Some(&InferTy::Resolved(declared)) = ctx.binding_types.get(&local) else {
                return None;
            };
            (ctx.func, local, declared)
        }
        NarrowTarget::Captured { owner, binding } => (
            owner,
            binding,
            vlie_inference_type_attribution::class_facts::captured_declared_type(
                ctx, owner, binding,
            )?,
        ),
        _ => return None,
    };
    if vlie_inference_candidate_preparation::value_member_lookup::local_property_instability(
        ctx, owner, binding, target,
    )
    .is_some()
    {
        return Some(declared);
    }
    let Some(stored) = stored else {
        return Some(declared);
    };
    let stored = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &stored);
    if stored == declared
        || vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, stored)
            .is_nothing(ctx.db)
        || matches!(stored.kind(ctx.db), TypeKind::Error)
        || declared.has_error(ctx.db)
    {
        return Some(declared);
    }
    let narrowing = if !stored.has_error(ctx.db)
        && !vlie_inference_call_selection::kotlin_call_diagnostics::mentions_function_type::<Walk>(
            ctx.db, stored,
        )
        && SubtypeChecker::new(ctx.db, ctx.view).is_subtype(stored, declared)
    {
        Narrowing::IsType(stored)
    } else if vlie_inference_flow_facts::facts::excludes_null(ctx.db, ctx.view, stored) {
        Narrowing::NotNull
    } else {
        return Some(declared);
    };
    ctx.refinements.narrow_target(&key, narrowing);
    let narrowed = ctx.refinements.narrowed_type_target(&key, declared, ctx.db);
    // A prefix update reads the variable after its write. Its result has
    // the declared type if another capturing write invalidates this fact.
    let read = vlie_inference_context::refinements::LocalRead {
        body: ctx.func,
        expr: write,
        scope: ctx.bwsm.scopes.scope_of(write),
        at: ctx.bwsm.source_map.expr_range_in_body(write).end(),
        narrowed: Some(narrowed),
    };
    if ctx.local_read_unstable(owner, binding, &read, |lambda| {
        ctx.in_place_closures.contains(&lambda)
    }) {
        Some(declared)
    } else {
        Some(narrowed)
    }
}

/// Whether an extension visible at this access takes the nullable receiver as
/// it is: one whose receiver type is nullable and takes the receiver's, or a
/// type parameter that can be nullable. Only a declaration the access can
/// select counts, so a name alone never makes an unsafe access safe.
pub fn nullable_receiver_extension_in_scope<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    access_expr: ExprId<'db>,
    name: &str,
    recv_ty: &InferTy<'db>,
) -> bool {
    let InferTy::Resolved(actual) = recv_ty else {
        return false;
    };
    let function = || extension_function_takes(ctx, access_expr, name, *actual);
    let property =
        |accepts: &dyn Fn(Type<'db>) -> bool| {
            vlie_inference_candidate_mapping::extension_property_receiver_fit::taking_receiver::<
            Walk,
        >(ctx, access_expr, name, *actual, &|property| {
            accepts(property.ty)
        })
        .is_some()
        };
    match nullable_access(ctx, access_expr) {
        NullableAccess::Read => property(&|_| true),
        NullableAccess::Call => {
            function()
                || extension_function_value_takes::<Walk>(ctx, access_expr, name, *actual)
                || property(&|value| can_call(ctx, access_expr, value))
        }
        NullableAccess::Function => function(),
    }
}

/// A binary operation's step after `eval_one` scheduled it: with both
/// operands typed, combine them; for an operator that [`narrows_rhs`], with
/// the left typed, apply its narrowings and schedule the right.
pub fn post_binary_op<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
    op: BinaryOp,
) {
    if narrows_rhs(op) {
        let lhs_ty = ctx.expr_ty(lhs);
        if !is_java(ctx)
            && matches!(op, BinaryOp::And | BinaryOp::Or)
            && let InferTy::Resolved(lhs_resolved) = ctx.table.shallow_resolve(lhs_ty.clone())
        {
            let bool_ty = ctx.value_type(PrimitiveType::Boolean);
            vlie_inference_nullability_kotlin::check_enhanced_type_mismatch(
                ctx,
                lhs,
                lhs_resolved,
                bool_ty,
            );
        }
        let (pos, neg) = narrowings_of::<Walk>(ctx, lhs);
        let narrowings = if matches!(op, BinaryOp::And | BinaryOp::BitAnd) {
            pos
        } else {
            neg
        };
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            ctx.refinements.fork_condition(lhs, op == BinaryOp::And);
        } else {
            ctx.refinements.defer_continuation();
        }
        for (b, n) in &narrowings {
            ctx.refinements.narrow_target(b, n.clone());
        }
        push_post(
            stack,
            PostStep::NarrowingAfterRhs {
                expr: expr_id,
                rhs,
                op,
                lhs_ty,
            },
        );
        // An operator's operands are not poly contexts (JLS §15.12).
        vlie_inference_context::expression_walk::sched_operand(stack, rhs, is_java(ctx));
        return;
    }
    if !is_java(ctx)
        && matches!(
            op,
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe
        )
    {
        settle_unstable_comparison_operand(ctx, lhs);
        settle_unstable_comparison_operand(ctx, rhs);
        vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(ctx, lhs);
        vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(ctx, rhs);
    }
    let lhs_ty = ctx.expr_ty(lhs);
    let rhs_ty = ctx.expr_ty(rhs);
    // K12005: arithmetic (`+ - * / %`) and comparison (`< > <= >=`) operators
    // desugar to a member call on the left operand, so a nullable left
    // operand is an unsafe operator call. `==`/`!=` (null-safe `equals`) and
    // the bitwise/`in` infix forms are excluded.
    let on_left =
        vlie_inference_operand_attribution::operator_argument_shapes::left_receiver_convention(op);
    if let Some(convention) = on_left {
        check_unsafe_operator::<Walk>(ctx, expr_id, convention, lhs, &lhs_ty);
    }
    if !is_java(ctx) {
        if let Some(ty) = kotlin_operator_call::<Walk>(ctx, expr_id, lhs, rhs, op) {
            ctx.in_progress.record_expr(expr_id, ty);
            return;
        }
        // A comparison is `Boolean` whatever its `compareTo` returns.
        if let Some(convention @ vlie_name_resolution::ConventionName::CompareTo) = on_left {
            crate::operator_attribution::record_function::<Walk>(
                ctx,
                expr_id,
                lhs,
                convention,
                &[rhs],
            );
        }
    }
    let ty = binary_op_combine(ctx, expr_id, lhs_ty, rhs_ty, op);
    ctx.in_progress.record_expr(expr_id, ty);
}

/// Stage (A) of [`schedule_if`](vlie_inference_receiver_lookup::operand_types::schedule_if):
/// the condition is typed.
pub fn post_if_condition<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    condition: ExprId<'db>,
    then_branch: ExprId<'db>,
    else_branch: Option<ExprId<'db>>,
) {
    if is_java(ctx) {
        check_java_condition(ctx, condition);
    } else if let InferTy::Resolved(cond_ty) = ctx.table.shallow_resolve(ctx.expr_ty(condition)) {
        let bool_ty = ctx.value_type(PrimitiveType::Boolean);
        vlie_inference_nullability_kotlin::check_enhanced_type_mismatch(
            ctx, condition, cond_ty, bool_ty,
        );
    }
    // Extract narrowings from the condition (structural — no inference).
    let (pos_narrowings, neg_narrowings) = narrowings_of::<Walk>(ctx, condition);
    ctx.refinements.fork_condition(condition, true);
    for (b, n) in &pos_narrowings {
        ctx.refinements.narrow_target(b, n.clone());
    }
    if ctx.refinements.has_active_loop()
        && ctx.bwsm.body.loop_condition_tests.contains(&expr_id)
        && vlie_inference_flow_attribution::loop_control_facts::constant_true_test(
            &ctx.bwsm.body,
            condition,
        )
    {
        ctx.refinements.end_normal_flow();
    }
    push_post(
        stack,
        PostStep::IfAfterThen {
            expr: expr_id,
            then_branch,
            else_branch,
            neg_narrowings: neg_narrowings.into_boxed_slice(),
        },
    );
    sched_child(stack, then_branch);
}

/// Stage (C) of [`schedule_if`](vlie_inference_receiver_lookup::operand_types::schedule_if):
/// the else-branch is typed.
pub fn post_if_else<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    then_branch: ExprId<'db>,
    else_expr: ExprId<'db>,
) {
    vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, then_branch);
    vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, else_expr);
    let then_ty = ctx.expr_ty(then_branch);
    let else_ty = ctx.expr_ty(else_expr);
    ctx.refinements.join_continuation();
    let ty = if is_java(ctx) {
        java_conditional_type(ctx, then_branch, then_ty, else_expr, else_ty)
    } else {
        let branch_nullable = |t: &InferTy<'db>| matches!(t, InferTy::Resolved(r) if r.nullability(ctx.db) == Nullability::Nullable);
        if branch_nullable(&then_ty) || branch_nullable(&else_ty) {
            vlie_inference_call_selection::unstable_smartcast::settle_in_nullable_value(
                ctx,
                then_branch,
            );
            vlie_inference_call_selection::unstable_smartcast::settle_in_nullable_value(
                ctx, else_expr,
            );
        }
        vlie_inference_call_completion::branch_join::of_branches::<Walk>(
            ctx,
            expr_id,
            [then_branch, else_expr],
        )
    };
    ctx.in_progress.record_expr(expr_id, ty);
    vlie_inference_call_selection::unstable_smartcast::carry_to(
        ctx,
        expr_id,
        [then_branch, else_expr],
        false,
    );
}

/// Stage (B) of [`schedule_if`](vlie_inference_receiver_lookup::operand_types::schedule_if):
/// the then-branch is typed. `neg_narrowings` are the ones the condition
/// makes when it doesn't hold, read in stage (A).
pub fn post_if_then<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    then_branch: ExprId<'db>,
    else_branch: Option<ExprId<'db>>,
    neg_narrowings: &[(NarrowTarget<'db>, Narrowing<'db>)],
) {
    let then_layer = ctx.refinements.freeze_point();
    ctx.refinements.follow_continuation();
    for (b, n) in neg_narrowings {
        ctx.refinements.narrow_target(b, n.clone());
    }
    match else_branch {
        Some(else_expr) => {
            ctx.refinements.hold_continuation(then_layer);
            push_post(
                stack,
                PostStep::IfAfterElse {
                    expr: expr_id,
                    then_branch,
                    else_branch: else_expr,
                },
            );
            sched_child(stack, else_expr);
        }
        None => {
            vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(
                ctx,
                then_branch,
            );
            // The implicit else is the false path. A returning then-branch
            // cannot reach this join, but a write on a live path must survive.
            ctx.refinements.hold_continuation(then_layer);
            ctx.refinements.join_continuation();
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(ctx.unit_type()));
        }
    }
}

/// A local declaration's step once its initializer or delegate is typed:
/// type its binding, against `declared` when it has a written type.
pub fn post_let<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stmt_id: StmtId<'db>,
    declared: Option<InferTy<'db>>,
) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    // A `Let` step is scheduled only for a `let` statement.
    let Stmt::Let {
        pat,
        initializer,
        delegate,
        is_mutable,
        ..
    } = &hir.body.stmts[stmt_id]
    else {
        return;
    };
    let (pat, initializer) = (*pat, *initializer);
    let has_explicit_type = declared.is_some();
    let is_mutable = *is_mutable;
    let is_delegate = delegate.is_some();
    let binding_ty = if let Some(d) = *delegate {
        // A `by`-delegated property has its written type, or else the one
        // `getValue` returns, not the delegate expression's own.
        let member = matches!(&hir.body.pats[pat],
            vlie_hir_queries::Pat::Bind { binding, .. } if hir.body.is_property(*binding));
        let kinds = if member && is_member_body(ctx) {
            vlie_inference_receiver_lookup::delegate_operator_contracts::DelegateContractKinds::MEMBER
        } else {
            vlie_inference_receiver_lookup::delegate_operator_contracts::DelegateContractKinds::LOCAL
        };
        let get_ty = crate::delegate_contract_attribution::check_delegate_contract::<Walk>(
            ctx,
            d,
            is_mutable,
            declared.as_ref(),
            kinds,
            member,
        );
        declared.or(get_ty).unwrap_or_else(|| ctx.error_ty())
    } else if declared.is_none()
        && let Some(init) = initializer
        && var_initializer_reads_itself(ctx, pat, init)
    {
        // `var x = m(x);`: the type of `x` would depend on itself
        // (JLS 14.4.1).
        let diagnostic = no_type_to_infer(ctx, pat);
        ctx.in_progress.diagnostics.push(diagnostic);
        InferTy::Resolved(Type::new_error(ctx.db))
    } else {
        let init_ty = initializer.map(|i| ctx.expr_ty(i));
        if !is_java(ctx)
            && let (Some(init_expr), Some(InferTy::Resolved(expected)), Some(actual_ty)) =
                (initializer, declared.as_ref(), init_ty.as_ref())
        {
            let actual = ctx
                .table
                .resolve_completely(actual_ty.clone(), None, ctx.db);
            vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected(
                ctx,
                init_expr,
                actual,
                *expected,
                Some(vlie_inference_context::context::DeferredAssignabilityKind::Assignment),
            );
        }
        let_binding_type(ctx, Some(pat), initializer, declared, init_ty)
    };
    infer_pat::<Walk>(ctx, pat, binding_ty);
    if !is_java(ctx)
        && !is_delegate
        && let Some(init) = initializer
        && let vlie_hir_queries::Pat::Bind { binding, .. } = hir.body.pats[pat]
    {
        // A variable without a written type holds the value its initializer
        // read. kotlinc makes one with a type no alias of it.
        if !has_explicit_type {
            alias_assigned::<Walk>(ctx, &NarrowTarget::Local(binding), init);
        }
        record_local_implications::<Walk>(ctx, binding, init, has_explicit_type, is_mutable);
    }
}

/// A `match`'s step once arm `arm` is typed: fold its type into `result` and
/// move on to the next arm.
pub fn post_match_arm<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    arm: u32,
    result: InferTy<'db>,
    lub_from_first: bool,
) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    // A `MatchArmDone` step is scheduled only for a `match`.
    let Expr::Match {
        scrutinee, arms, ..
    } = &hir.body.exprs[expr_id]
    else {
        return;
    };
    let Some((idx, typed)) = usize::try_from(arm)
        .ok()
        .and_then(|idx| Some((idx, arms.get(idx)?)))
    else {
        return;
    };
    if typed.falls_through {
        ctx.refinements.join_continuation();
    } else {
        ctx.refinements.finish_alternative();
        // A failed pattern condition or guard can write a target before the
        // next arm is tested.
        let mut pat_exprs = Vec::new();
        vlie_hir_queries::each_pat_expr(&hir.body, typed.pat, |e| pat_exprs.push(e));
        for expr in pat_exprs {
            clear_assigned_narrowings(ctx, expr);
        }
        if let Some(guard) = typed.guard {
            clear_assigned_narrowings(ctx, guard);
        } else if !is_java(ctx) {
            // The next entry is asked only where this one's conditions
            // failed, and nothing follows an `else`.
            if matches!(hir.body.pats[typed.pat], Pat::Wild) {
                ctx.refinements.end_normal_flow();
            }
            let facts = vlie_inference_flow_attribution::when_facts::of_entry::<Walk>(
                ctx, expr_id, *scrutinee, typed.pat,
            );
            for (target, fact) in facts.failed {
                ctx.refinements.narrow_target(&target, fact);
            }
        }
        if !is_java(ctx) {
            vlie_inference_flow_attribution::when_facts::record_writes(
                ctx,
                expr_id,
                typed.pat,
                typed.guard,
            );
        }
    }
    vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, typed.body);
    let result_ty = if !is_java(ctx) {
        // The entries of a `when` give its type together, once all are typed.
        result
    } else if lub_from_first {
        ctx.expr_ty(typed.body)
    } else {
        let arm_ty = ctx.expr_ty(typed.body);
        lub_infer(ctx, result, arm_ty)
    };
    schedule_match_arm::<Walk>(ctx, stack, expr_id, *scrutinee, arms, idx + 1, result_ty);
}

/// A `match`/`when`/`switch`'s step once its scrutinee is typed: type its
/// arms. Arms are processed **sequentially** — each arm's pattern is bound
/// immediately before its guard and body are evaluated, exactly as the
/// recursive path did, because sibling arms may share a binding (two `case
/// String s` cases lower to one binding `s`), and a guard must see the binding
/// from its own arm, not a later one. The branch types fold into a least upper
/// bound.
pub fn post_match_scrutinee<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    scrutinee: ExprId<'db>,
    arms: &[MatchArm<'db>],
) {
    if !is_java(ctx) {
        // A Kotlin when subject is evaluated once and may be nullable. An
        // unstable property read needs no smart cast merely to be that value.
        vlie_inference_call_selection::unstable_smartcast::take_declared(ctx, scrutinee);
        vlie_inference_call_selection::unstable_smartcast::settle_in_any_value(ctx, scrutinee);
        record_ruled_out::<Walk>(ctx, expr_id, scrutinee);
        ctx.condition_writes.remove(&expr_id);
    }
    if arms.is_empty() {
        // An empty when or switch falls through without taking any arm.
        ctx.in_progress
            .record_expr(expr_id, InferTy::Resolved(ctx.unit_type()));
        return;
    }
    // Include the path on which no arm is selected in the common exit. A
    // Kotlin `when` reaches that one only past its last entry.
    if is_java(ctx) {
        ctx.refinements.defer_continuation();
    } else {
        ctx.refinements.hold_unreached_join();
    }
    let result_ty = ctx.table.fresh_var();
    schedule_match_arm::<Walk>(ctx, stack, expr_id, scrutinee, arms, 0, result_ty);
}

/// Join the reachable exits of a short-circuit operator after typing its
/// right operand, then combine the operand types.
pub fn post_narrowing_rhs<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    rhs: ExprId<'db>,
    op: BinaryOp,
    lhs_ty: InferTy<'db>,
) {
    let rhs_ty = ctx.expr_ty(rhs);
    if !is_java(ctx)
        && matches!(op, BinaryOp::And | BinaryOp::Or)
        && let InferTy::Resolved(rhs_resolved) = ctx.table.shallow_resolve(rhs_ty.clone())
    {
        let bool_ty = ctx.value_type(PrimitiveType::Boolean);
        vlie_inference_nullability_kotlin::check_enhanced_type_mismatch(
            ctx,
            rhs,
            rhs_resolved,
            bool_ty,
        );
    }
    if !is_java(ctx)
        && matches!(op, BinaryOp::And | BinaryOp::Or)
        && let Expr::BinaryOp { lhs, .. } = ctx.bwsm.body.exprs[expr_id]
        && ctx.refinements.right_ends_normal_flow(lhs, rhs)
    {
        // The expression completes only through the short-circuit path.
        // Restore the left operand's exit before applying that outcome,
        // since writes on the non-completing right path cannot reach here.
        ctx.refinements.follow_continuation();
        if vlie_inference_flow_facts::facts::bool_literal(lhs, &ctx.bwsm.body.exprs)
            == Some(op == BinaryOp::And)
        {
            ctx.refinements.end_normal_flow();
        } else {
            let (positive, negative) = narrowings_of::<Walk>(ctx, expr_id);
            let facts = if op == BinaryOp::Or {
                positive
            } else {
                negative
            };
            for (target, fact) in facts {
                ctx.refinements.narrow_target(&target, fact);
            }
        }
    } else {
        ctx.refinements.join_continuation();
    }
    let ty = binary_op_combine(ctx, expr_id, lhs_ty, rhs_ty, op);
    ctx.in_progress.record_expr(expr_id, ty);
}

/// Bind arm `idx`'s pattern, schedule its guard and body, then (via a
/// [`PostStep::MatchArmDone`]) fold its type into `result_ty` and move on to
/// the next arm. When all arms are done, record the accumulated result.
/// Sequential, so each arm's binding is live only while that arm's
/// guard/body are evaluated. A Kotlin `when` folds nothing on the way: its
/// entries give its type together at the end.
pub fn schedule_match_arm<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    scrutinee: ExprId<'db>,
    arms: &[MatchArm<'db>],
    idx: usize,
    result_ty: InferTy<'db>,
) {
    // The step that types the arm carries its index as a `u32`, which keeps
    // `PostStep` small; an arm past that has no step, so the switch ends.
    let (Some(arm), Ok(arm_index)) = (arms.get(idx), u32::try_from(idx)) else {
        if !is_java(ctx)
            && vlie_inference_branch_coverage::flow_match::in_progress_when_coverage(ctx, expr_id)
                == Some(vlie_hir_queries::flow::WhenCoverage::Exhaustive)
        {
            ctx.refinements.end_normal_flow();
        }
        ctx.refinements.join_continuation();
        let results = arms
            .iter()
            .filter(|arm| !arm.falls_through)
            .map(|arm| arm.body);
        // A Kotlin `when` is the common supertype of its entries' results,
        // whatever its context expects.
        let result_ty = if is_java(ctx) {
            result_ty
        } else {
            vlie_inference_call_completion::branch_join::of_branches::<Walk>(
                ctx,
                expr_id,
                results.clone(),
            )
        };
        ctx.in_progress.record_expr(expr_id, result_ty);
        vlie_inference_call_selection::unstable_smartcast::carry_to(ctx, expr_id, results, false);
        return;
    };
    // The scrutinee's recorded type, read again for each arm: nothing an
    // arm does changes it.
    ctx.refinements.defer_continuation();
    let scrutinee_ty = ctx.expr_ty(scrutinee);
    infer_pat::<Walk>(ctx, arm.pat, scrutinee_ty);
    if !is_java(ctx) {
        let facts = vlie_inference_flow_attribution::when_facts::of_entry::<Walk>(
            ctx, expr_id, scrutinee, arm.pat,
        );
        for (target, fact) in facts.matched {
            ctx.refinements.narrow_target(&target, fact);
        }
    }
    let body = arm.body;
    // A standalone Java switch expression whose results are its arms' own
    // expressions has their least upper bound as its type (JLS 15.28.1,
    // javac's `Attr.condType`), started from the first result: unifying a
    // fresh variable with each result in turn fails at the second whenever
    // two results differ, as each `List<? extends T>` result's own capture
    // does, and left the switch with no type. A switch with a target takes
    // the target, and one whose arms are blocks yields its results.
    let lub_from_first = idx == 0
        && ctx.current_expected().is_none()
        && arms
            .iter()
            .all(|a| !matches!(ctx.bwsm.body.exprs[a.body], Expr::Block { .. }));
    push_post(
        stack,
        PostStep::MatchArmDone {
            expr: expr_id,
            arm: arm_index,
            result: result_ty,
            lub_from_first,
        },
    );
    // A switch expression's arms `yield` their value to the switch's own
    // target. An arm body is a block whose statements see no target
    // (`Expr::Block`), so that target travels on its own stack; the guard
    // runs before the push and is not affected.
    stack.push(vlie_inference_context::expression_walk::Step::PopYieldTarget);
    sched_child(stack, body);
    stack.push(
        vlie_inference_context::expression_walk::Step::PushYieldTarget(
            ctx.current_expected().cloned(),
        ),
    );
    if let Some(g) = arm.guard {
        if !is_java(ctx) {
            push_post(stack, PostStep::WhenGuard(g));
        }
        sched_child(stack, g);
    }
}
