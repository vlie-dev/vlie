// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `builder_input_occurs`, `builder_lambda_args_for`, and
//! `check_completed_call_method_refs` (exercising private `selected_parameter_targets`).

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, method_type_param_owner};
use vlie_inference_candidate_preparation::candidate_preparation::{
    builder_input_occurs, builder_lambda_args_for, check_completed_call_method_refs,
};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use super::{
    applied_ty, ctx_for_member_named, find_call_named, find_new_expr, java_db, kotlin_db, raw_ty,
    type_param_ty,
};
use crate::common::{context_for, find_all_exprs_sorted, fn_ty, member_index_named, resolve_class};

#[test]
fn builder_input_occurs_distinguishes_kotlin_vs_java_receiver_nominal_bare_and_sam() {
    let (db_k, sf_k) = kotlin_db(
        "package p\n\
         class Sink<T>\n\
         fun interface SinkConsumer<T> { fun accept(s: Sink<T>) }\n\
         fun interface BareConsumer<T> { fun accept(t: T) }\n\
         class Holder<T, U>\n\
         fun caller() {}\n",
    );
    let sink_k = resolve_class(db_k.db(), "p", "Sink");
    let sink_sam_k = resolve_class(db_k.db(), "p", "SinkConsumer");
    let bare_sam_k = resolve_class(db_k.db(), "p", "BareConsumer");
    let holder_k = resolve_class(db_k.db(), "p", "Holder");
    let list_k = resolve_class(db_k.db(), "kotlin.collections", "List");
    let unit_k = Type::new_unit(db_k.db());
    let ctx_k = context_for(db_k.db(), sf_k, 4, 0);

    let t0 = type_param_ty(db_k.db(), holder_k, 0);
    let t1 = type_param_ty(db_k.db(), holder_k, 1);
    let sink_t0 = applied_ty(
        db_k.db(),
        sink_k,
        &[TypeArg::Invariant(t0)],
        Nullability::NotNull,
    );
    let list_sink_t0 = applied_ty(
        db_k.db(),
        list_k,
        &[TypeArg::Invariant(sink_t0)],
        Nullability::NotNull,
    );

    // 1. Function type with receiver mentioning T0 (nominal or bare) -> true in Kotlin.
    assert!(builder_input_occurs(
        &ctx_k,
        fn_ty(db_k.db(), Some(sink_t0), &[], unit_k, false),
        holder_k,
        0,
    ));
    assert!(builder_input_occurs(
        &ctx_k,
        fn_ty(db_k.db(), Some(t0), &[], unit_k, false),
        holder_k,
        0,
    ));
    // Wrong index -> false.
    assert!(!builder_input_occurs(
        &ctx_k,
        fn_ty(db_k.db(), Some(sink_t0), &[], unit_k, false),
        holder_k,
        1,
    ));

    // 2. Nominal value parameter `Sink<T0>` or nested `List<Sink<T0>>` -> true in Kotlin.
    assert!(builder_input_occurs(
        &ctx_k,
        fn_ty(db_k.db(), None, &[sink_t0], unit_k, false),
        holder_k,
        0,
    ));
    assert!(builder_input_occurs(
        &ctx_k,
        fn_ty(db_k.db(), None, &[list_sink_t0], unit_k, false),
        holder_k,
        0,
    ));
    // Bare value parameter `T0` -> false even in Kotlin!
    assert!(!builder_input_occurs(
        &ctx_k,
        fn_ty(db_k.db(), None, &[t0], unit_k, false),
        holder_k,
        0,
    ));
    // Type parameter only in return position -> false!
    assert!(!builder_input_occurs(
        &ctx_k,
        fn_ty(db_k.db(), None, &[t1], sink_t0, false),
        holder_k,
        0,
    ));

    // 3. Kotlin SAM interface with `Sink<T0>` param -> true; bare `T0` param -> false; non-SAM -> false.
    let sam_sink_t0 = applied_ty(
        db_k.db(),
        sink_sam_k,
        &[TypeArg::Invariant(t0)],
        Nullability::NotNull,
    );
    let sam_bare_t0 = applied_ty(
        db_k.db(),
        bare_sam_k,
        &[TypeArg::Invariant(t0)],
        Nullability::NotNull,
    );
    assert!(builder_input_occurs(&ctx_k, sam_sink_t0, holder_k, 0));
    assert!(!builder_input_occurs(&ctx_k, sam_bare_t0, holder_k, 0));
    assert!(!builder_input_occurs(&ctx_k, sink_t0, holder_k, 0));

    // 4. Java context: receiver exposes T0, but nominal value params and SAM interfaces do NOT!
    let (db_j, sf_j) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         public class Sink<T> {}\n\
         public class Holder<T> { void use() {} }\n",
    );
    let sink_j = resolve_class(db_j.db(), "p", "Sink");
    let holder_j = resolve_class(db_j.db(), "p", "Holder");
    let consumer_j = resolve_class(db_j.db(), "java.util.function", "Consumer");
    let unit_j = Type::new_unit(db_j.db());
    let ctx_j = ctx_for_member_named(db_j.db(), sf_j, 1, holder_j, "use");
    let jt0 = type_param_ty(db_j.db(), holder_j, 0);
    let jsink_t0 = applied_ty(
        db_j.db(),
        sink_j,
        &[TypeArg::Invariant(jt0)],
        Nullability::NotNull,
    );
    let jconsumer_sink = applied_ty(
        db_j.db(),
        consumer_j,
        &[TypeArg::Invariant(jsink_t0)],
        Nullability::NotNull,
    );

    assert!(builder_input_occurs(
        &ctx_j,
        fn_ty(db_j.db(), Some(jsink_t0), &[], unit_j, false),
        holder_j,
        0,
    ));
    assert!(!builder_input_occurs(
        &ctx_j,
        fn_ty(db_j.db(), None, &[jsink_t0], unit_j, false),
        holder_j,
        0,
    ));
    assert!(!builder_input_occurs(&ctx_j, jconsumer_sink, holder_j, 0));
}

#[test]
fn builder_lambda_args_for_filters_lambdas_by_param_index_and_handles_length_mismatch() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Sink<T>\n\
         class Owner<A, B>\n\
         fun accept(a: Any, b: Any, c: Any, d: Any) {}\n\
         fun caller(x: Int) {\n\
             accept(x, { }, { }, { })\n\
         }\n",
    );
    let sink = resolve_class(db.db(), "p", "Sink");
    let owner = resolve_class(db.db(), "p", "Owner");
    let unit = Type::new_unit(db.db());
    let ctx = context_for(db.db(), sf, 3, 0);
    let call_id = find_call_named(&ctx, "accept");
    let args = match &ctx.bwsm.body.exprs[call_id] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected Call"),
    };
    assert_eq!(args.len(), 4);

    let a_var = type_param_ty(db.db(), owner, 0);
    let b_var = type_param_ty(db.db(), owner, 1);
    let sink_a = applied_ty(
        db.db(),
        sink,
        &[TypeArg::Invariant(a_var)],
        Nullability::NotNull,
    );
    let sink_b = applied_ty(
        db.db(),
        sink,
        &[TypeArg::Invariant(b_var)],
        Nullability::NotNull,
    );

    let p0_builder_a = fn_ty(db.db(), Some(sink_a), &[], unit, false);
    let p1_builder_a = fn_ty(db.db(), None, &[sink_a], unit, false);
    let p2_bare_a = fn_ty(db.db(), None, &[a_var], unit, false);
    let p3_builder_b = fn_ty(db.db(), Some(sink_b), &[], unit, false);
    let param_types = [p0_builder_a, p1_builder_a, p2_bare_a, p3_builder_b];

    // arg[0] is not a lambda (skipped even though p0 is builder_a), arg[1] matches A,
    // arg[2] has bare A (skipped), arg[3] matches B.
    let for_a = builder_lambda_args_for(&ctx, 0, owner, &param_types, &args);
    assert_eq!(for_a, vec![args[1]]);

    let for_b = builder_lambda_args_for(&ctx, 1, owner, &param_types, &args);
    assert_eq!(for_b, vec![args[3]]);

    // Empty / truncated slices zip safely without panic.
    assert!(builder_lambda_args_for(&ctx, 0, owner, &[], &args).is_empty());
    assert!(builder_lambda_args_for(&ctx, 0, owner, &param_types, &[]).is_empty());
    assert!(builder_lambda_args_for(&ctx, 0, owner, &param_types, &args[..1]).is_empty());
}

#[test]
fn check_completed_call_method_refs_early_returns_on_non_call_no_refs_unresolved_or_uninstantiated()
{
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         public class R {\n\
             public static void onlyStr(String s) {}\n\
         }\n\
         public class Host {\n\
             public void plain(Consumer<Integer> c) {}\n\
             public <T> void gen(Consumer<T> c, T x) {}\n\
             public void noRefs(int x) {}\n\
             void use(Host h) {\n\
                 new Object();\n\
                 noRefs(1);\n\
                 plain(R::onlyStr);\n\
                 gen(R::onlyStr, 1);\n\
                 h.plain(R::onlyStr);\n\
             }\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let plain_idx = member_index_named(db.db(), host, "plain");
    let gen_idx = member_index_named(db.db(), host, "gen");
    let no_refs_idx = member_index_named(db.db(), host, "noRefs");
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, host, "use");

    let new_id = find_new_expr(&ctx);
    let no_refs_call = find_call_named(&ctx, "noRefs");
    let plain_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "plain"),
    );
    let gen_call = find_call_named(&ctx, "gen");
    assert_eq!(plain_calls.len(), 2);

    // 1. Non-call expression (`Expr::New`) -> early return.
    check_completed_call_method_refs(&mut ctx, new_id);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 2. Call with no method-ref args -> early return.
    ctx.in_progress
        .call_resolutions
        .insert(no_refs_call, Some((host, no_refs_idx)));
    check_completed_call_method_refs(&mut ctx, no_refs_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 3. Call without resolution in `call_resolutions` -> early return.
    check_completed_call_method_refs(&mut ctx, plain_calls[0]);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 4. Generic call resolved, but `method_type_args` missing -> early return.
    ctx.in_progress
        .call_resolutions
        .insert(gen_call, Some((host, gen_idx)));
    check_completed_call_method_refs(&mut ctx, gen_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 5. Explicit receiver whose type is unresolved `InferTy::Var` -> early return.
    let Expr::Call {
        receiver: Some(recv_expr),
        ..
    } = ctx.bwsm.body.exprs[plain_calls[1]]
    else {
        panic!("expected explicit receiver");
    };
    let fresh = ctx.table.fresh_var();
    ctx.in_progress.record_expr(recv_expr, fresh);
    ctx.in_progress
        .call_resolutions
        .insert(plain_calls[1], Some((host, plain_idx)));
    check_completed_call_method_refs(&mut ctx, plain_calls[1]);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

fn bind_mref_type_qualifiers<'db>(
    ctx: &mut vlie_inference_context::context::InferenceContext<'db>,
    bindings: &[(&str, vlie_salsa::TypeId<'db>)],
) {
    let mut to_bind = Vec::new();
    for (_, expr) in ctx.bwsm.body.exprs.iter() {
        if let Expr::MethodRef {
            receiver: Some(r), ..
        } = expr
            && let Expr::Path(p) = &ctx.bwsm.body.exprs[*r]
            && p.segments.len() == 1
            && let Some(&(_, tid)) = bindings.iter().find(|&&(n, _)| n == p.segments[0].as_str())
        {
            to_bind.push((*r, tid));
        }
    }
    for (r, tid) in to_bind {
        let ty = raw_ty(ctx.db, tid);
        ctx.in_progress.record_type_name(r, tid);
        ctx.in_progress.record_expr(r, InferTy::Resolved(ty));
    }
}

#[test]
fn check_completed_call_method_refs_reports_j08010_for_non_generic_and_j11003_for_generic() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         public class R {\n\
             public static void over(String s) {}\n\
             public static void over(CharSequence c) {}\n\
         }\n\
         public class Host {\n\
             public void plain(Consumer<Integer> c) {}\n\
             public <T> void each(Consumer<T> c, T x) {}\n\
             public void valid(Consumer<String> c) {}\n\
             void use() {\n\
                 plain(R::over);\n\
                 each(R::over, 1);\n\
                 valid(R::over);\n\
             }\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let int_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Integer"));
    let plain_idx = member_index_named(db.db(), host, "plain");
    let each_idx = member_index_named(db.db(), host, "each");
    let valid_idx = member_index_named(db.db(), host, "valid");
    let each_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), host, each_idx)
        .expect("each tp owner");

    let r_tid = resolve_class(db.db(), "p", "R");
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, host, "use");
    bind_mref_type_qualifiers(&mut ctx, &[("R", r_tid)]);
    let plain_call = find_call_named(&ctx, "plain");
    let each_call = find_call_named(&ctx, "each");
    let valid_call = find_call_named(&ctx, "valid");

    // 1. Valid method ref `valid(R::over)` for `Consumer<String>` -> no diagnostic.
    ctx.in_progress
        .call_resolutions
        .insert(valid_call, Some((host, valid_idx)));
    check_completed_call_method_refs(&mut ctx, valid_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 2. Non-generic invalid `plain(R::over)` for `Consumer<Integer>` -> J08010 at arg range.
    ctx.in_progress
        .call_resolutions
        .insert(plain_call, Some((host, plain_idx)));
    check_completed_call_method_refs(&mut ctx, plain_call);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let d0 = &ctx.in_progress.diagnostics[0];
    assert_eq!(d0.kind, DiagnosticKind::MethodReferenceNotApplicable);
    let plain_arg = match &ctx.bwsm.body.exprs[plain_call] {
        Expr::Call { args, .. } => args[0],
        _ => panic!("expected Call"),
    };
    assert_eq!(d0.range, ctx.expr_diagnostic_range(plain_arg));

    // 3. Generic invalid `each(R::over, 1)` with `T = Integer` -> J11003 at invocation range.
    ctx.in_progress
        .call_resolutions
        .insert(each_call, Some((host, each_idx)));
    ctx.in_progress
        .method_type_args
        .insert(each_call, (each_owner, vec![int_ty]));
    check_completed_call_method_refs(&mut ctx, each_call);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    let d1 = &ctx.in_progress.diagnostics[1];
    assert_eq!(d1.kind, DiagnosticKind::ArgumentTypeMismatch);
    assert_eq!(d1.range, ctx.invocation_range(each_call));
}

#[test]
fn check_completed_call_method_refs_handles_varargs_and_skips_raw_site_and_special_refs() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         public class R {\n\
             public R(String s) {}\n\
             public static void onlyStr(String s) {}\n\
             public static void varargOver(String... ss) {}\n\
             public static void amb(R r) {}\n\
             public void amb() {}\n\
         }\n\
         public class Box<T> {\n\
             public void take(Consumer<Integer> c) {}\n\
         }\n\
         public class Host {\n\
             public void varConsumers(Consumer<Integer>... cs) {}\n\
             public void nonSam(Object o) {}\n\
             public void oneParam(Consumer<Integer> c) {}\n\
             void use(Box rawBox) {\n\
                 varConsumers(R::onlyStr, R::onlyStr);\n\
                 rawBox.take(R::onlyStr);\n\
                 oneParam(R::new);\n\
                 oneParam(R::varargOver);\n\
                 nonSam(R::onlyStr);\n\
                 oneParam(R::doesNotExist);\n\
                 oneParam(R::onlyStr, R::onlyStr);\n\
             }\n\
         }\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let host = resolve_class(db.db(), "p", "Host");
    let take_idx = member_index_named(db.db(), box_tid, "take");
    let var_idx = member_index_named(db.db(), host, "varConsumers");
    let non_sam_idx = member_index_named(db.db(), host, "nonSam");
    let one_idx = member_index_named(db.db(), host, "oneParam");

    let r_tid = resolve_class(db.db(), "p", "R");
    let mut ctx = ctx_for_member_named(db.db(), sf, 2, host, "use");
    bind_mref_type_qualifiers(&mut ctx, &[("R", r_tid)]);
    let var_call = find_call_named(&ctx, "varConsumers");
    let raw_call = find_call_named(&ctx, "take");
    let non_sam_call = find_call_named(&ctx, "nonSam");
    let one_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "oneParam"),
    );
    assert_eq!(one_calls.len(), 4);

    // 1. Raw site `rawBox.take(R::onlyStr)`: `selected_parameter_targets` returns None -> no diagnostic!
    let Expr::Call {
        receiver: Some(raw_recv),
        ..
    } = ctx.bwsm.body.exprs[raw_call]
    else {
        panic!("expected raw receiver");
    };
    ctx.in_progress
        .record_expr(raw_recv, InferTy::Resolved(raw_ty(db.db(), box_tid)));
    ctx.in_progress
        .call_resolutions
        .insert(raw_call, Some((box_tid, take_idx)));
    check_completed_call_method_refs(&mut ctx, raw_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 2. Constructor ref (`R::new`), vararg referenced method (`R::varargOver`),
    //    non-SAM formal (`Object`), and empty candidates (`R::doesNotExist`) -> all skipped!
    let find_one_call = |want_args: usize, want_ref: &str| {
        one_calls
            .iter()
            .copied()
            .find(|&c| {
                if let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[c]
                    && args.len() == want_args
                    && let Expr::MethodRef { method_name, .. } = &ctx.bwsm.body.exprs[args[0]]
                {
                    method_name.as_str() == want_ref
                } else {
                    false
                }
            })
            .expect("expected matching oneParam call")
    };
    let one_new = find_one_call(1, "new");
    let one_vararg = find_one_call(1, "varargOver");
    let one_missing = find_one_call(1, "doesNotExist");
    let one_extra = find_one_call(2, "onlyStr");
    for &c in &[one_new, one_vararg, one_missing] {
        ctx.in_progress
            .call_resolutions
            .insert(c, Some((host, one_idx)));
        check_completed_call_method_refs(&mut ctx, c);
    }
    ctx.in_progress
        .call_resolutions
        .insert(non_sam_call, Some((host, non_sam_idx)));
    check_completed_call_method_refs(&mut ctx, non_sam_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 3. Varargs parameter `Consumer<Integer>...`: BOTH element positions (at last and past last) checked!
    ctx.in_progress
        .call_resolutions
        .insert(var_call, Some((host, var_idx)));
    check_completed_call_method_refs(&mut ctx, var_call);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert!(
        ctx.in_progress
            .diagnostics
            .iter()
            .all(|d| d.kind == DiagnosticKind::MethodReferenceNotApplicable)
    );

    // 4. Non-varargs call with extra out-of-bounds arg (`oneParam(R::onlyStr, R::onlyStr)`):
    //    index 0 is checked (+1 diagnostic), index 1 returns None from `selected_parameter_targets`.
    ctx.in_progress
        .call_resolutions
        .insert(one_extra, Some((host, one_idx)));
    check_completed_call_method_refs(&mut ctx, one_extra);
    assert_eq!(ctx.in_progress.diagnostics.len(), 3);
}

#[test]
fn check_completed_call_method_refs_skips_ambiguous_error_open_target_and_deduplicates() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         public class R {\n\
             public static void amb(R r) {}\n\
             public void amb() {}\n\
             public static void onlyStr(String s) {}\n\
         }\n\
         public class Host<C> {\n\
             public void takeAmb(Consumer<R> c) {}\n\
             public <T> void gen(Consumer<T> c) {}\n\
             public void takeOwn(Consumer<C> c) {}\n\
             public void plain(Consumer<Integer> c) {}\n\
             void use() {\n\
                 takeAmb(R::amb);\n\
                 gen(R::onlyStr);\n\
                 takeOwn(R::onlyStr);\n\
                 plain(R::onlyStr);\n\
             }\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let amb_idx = member_index_named(db.db(), host, "takeAmb");
    let gen_idx = member_index_named(db.db(), host, "gen");
    let own_idx = member_index_named(db.db(), host, "takeOwn");
    let plain_idx = member_index_named(db.db(), host, "plain");
    let gen_owner =
        method_type_param_owner(db.db(), sf.file_id(db.db()), host, gen_idx).expect("gen tp owner");

    let r_tid = resolve_class(db.db(), "p", "R");
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, host, "use");
    bind_mref_type_qualifiers(&mut ctx, &[("R", r_tid)]);
    let amb_call = find_call_named(&ctx, "takeAmb");
    let gen_call = find_call_named(&ctx, "gen");
    let own_call = find_call_named(&ctx, "takeOwn");
    let plain_call = find_call_named(&ctx, "plain");

    // 1. Ambiguous reference `R::amb` for `Consumer<R>` -> Declaration::Ambiguous -> skipped!
    ctx.in_progress
        .call_resolutions
        .insert(amb_call, Some((host, amb_idx)));
    check_completed_call_method_refs(&mut ctx, amb_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 2. Generic call instantiated with `Error` -> `target.has_error` skips diagnostic!
    ctx.in_progress
        .call_resolutions
        .insert(gen_call, Some((host, gen_idx)));
    ctx.in_progress
        .method_type_args
        .insert(gen_call, (gen_owner, vec![Type::new_error(db.db())]));
    check_completed_call_method_refs(&mut ctx, gen_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 3. Generic call with mismatched `instantiation` owner leaves `T` open -> skipped!
    ctx.in_progress.method_type_args.insert(
        gen_call,
        (
            host,
            vec![raw_ty(
                db.db(),
                resolve_class(db.db(), "java.lang", "Integer"),
            )],
        ),
    );
    check_completed_call_method_refs(&mut ctx, gen_call);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 4. Implicit-self call `takeOwn(R::onlyStr)` inside `Host<C>`: `C` is rigid -> checked and emits J08010!
    ctx.in_progress
        .call_resolutions
        .insert(own_call, Some((host, own_idx)));
    check_completed_call_method_refs(&mut ctx, own_call);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::MethodReferenceNotApplicable
    );

    // 5. Deduplication: an existing diagnostic overlapping `plain_call`'s arg suppresses J08010.
    let plain_arg = match &ctx.bwsm.body.exprs[plain_call] {
        Expr::Call { args, .. } => args[0],
        _ => panic!("expected Call"),
    };
    let existing_range = ctx.expr_diagnostic_range(plain_arg);
    ctx.in_progress.diagnostics.push(Diagnostic::new(
        DiagnosticKind::MethodReferenceNotApplicable,
        existing_range,
    ));
    let count_before = ctx.in_progress.diagnostics.len();
    ctx.in_progress
        .call_resolutions
        .insert(plain_call, Some((host, plain_idx)));
    check_completed_call_method_refs(&mut ctx, plain_call);
    assert_eq!(ctx.in_progress.diagnostics.len(), count_before);
}
