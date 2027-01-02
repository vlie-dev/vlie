// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`KotlinCandidate::new`], covering positional/named/default/vararg/spread
//! argument mapping, dispatch receivers, context parameters, modifiers, local classes,
//! and Java interoperability.

use vlie_hir_queries::{Expr, local_class_type_id};
use vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate;
use vlie_inference_candidate_preparation::kotlin_call_mapping::CandidateMapping;
use vlie_inference_context::state::KotlinArgumentMapping;
use vlie_item_tree::ArgumentMappingError;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, TypeArg};

use super::{
    KtCandidateOpts, applied1, call_args, kotlin_db, kt_ty, make_kt_candidate, mixed_db,
    top_level_fn_context,
};
use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, find_all_exprs_sorted, find_expr, member_index_named,
    resolve_class,
};

#[test]
fn new_without_call_expr_stays_unmapped_and_computes_positional_effective_params() {
    let (db, sf) = kotlin_db(
        "package p\n\
         fun target(a: Int, b: String): Unit {}\n\
         fun variadic(a: Int, vararg xs: String): Unit {}\n\
         fun caller(arr: Array<String>) {\n\
             variadic(1, *arr)\n\
         }",
    );
    let ctx = top_level_fn_context(db.db(), sf, 2);
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let file_id = sf.file_id(db.db());

    // Exact arity non-vararg with `call: None`.
    let sig_ok = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        },
        "target",
        vec![int_ty, str_ty],
        unit_ty,
        KtCandidateOpts::default(),
    );
    let cand_ok = KotlinCandidate::new(&ctx, sig_ok, None, &[], 2, &[]);
    assert!(matches!(cand_ok.mapping, CandidateMapping::Unmapped));
    assert_eq!(cand_ok.effective_params, Some(vec![int_ty, str_ty]));
    assert_eq!(cand_ok.dispatch_receiver, None);
    assert_eq!(cand_ok.extension_receiver, None);
    assert_eq!(cand_ok.vararg_index, None);

    // Mismatched arity with `call: None` yields `effective_params: None`.
    let sig_bad = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        },
        "target",
        vec![int_ty, str_ty],
        unit_ty,
        KtCandidateOpts::default(),
    );
    let cand_bad = KotlinCandidate::new(&ctx, sig_bad, None, &[], 1, &[]);
    assert!(matches!(cand_bad.mapping, CandidateMapping::Unmapped));
    assert_eq!(cand_bad.effective_params, None);

    // Varargs with `call: None` and `*spread` argument maps to `Array<out String>`.
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let args = call_args(&ctx, call);
    let sig_var_spread = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 1,
        },
        "variadic",
        vec![int_ty, str_ty],
        unit_ty,
        KtCandidateOpts {
            varargs: true,
            ..KtCandidateOpts::default()
        },
    );
    let cand_spread = KotlinCandidate::new(&ctx, sig_var_spread, None, &args, 2, &[]);
    assert!(matches!(cand_spread.mapping, CandidateMapping::Unmapped));
    assert_eq!(cand_spread.vararg_index, Some(1));
    let eff = cand_spread
        .effective_params
        .expect("expected effective params for spread vararg");
    assert_eq!(eff.len(), 2);
    assert_eq!(eff[0], int_ty);
    let expected_vararg_arr = applied1(
        db.db(),
        resolve_class(db.db(), "kotlin", "Array"),
        TypeArg::Covariant(str_ty),
        Nullability::NotNull,
    );
    assert_eq!(eff[1], expected_vararg_arr);
}

#[test]
fn new_with_call_maps_named_defaults_middle_vararg_spread_and_errors() {
    let (db, sf) = kotlin_db(
        "package p\n\
         fun withDefaults(a: Int, b: String = \"x\", c: Boolean = true) {}\n\
         fun midVararg(a: Int, vararg xs: String, tail: Boolean) {}\n\
         fun caller(arr: Array<String>, nullableArr: Array<String>?, notArr: Int) {\n\
             withDefaults(c = false, a = 1)\n\
             midVararg(1, \"a\", \"b\", tail = true)\n\
             midVararg(1, *arr, tail = true)\n\
             midVararg(1, *nullableArr, tail = true)\n\
             midVararg(1, *notArr, tail = true)\n\
             withDefaults(*arr)\n\
             withDefaults(1, \"a\", true, 99)\n\
         }",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, 2);
    let file_id = sf.file_id(db.db());
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let bool_ty = kt_ty(db.db(), "Boolean", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let arr_tid = resolve_class(db.db(), "kotlin", "Array");
    let str_arr = applied1(
        db.db(),
        arr_tid,
        TypeArg::Invariant(str_ty),
        Nullability::NotNull,
    );
    let nullable_str_arr = applied1(
        db.db(),
        arr_tid,
        TypeArg::Invariant(str_ty),
        Nullability::Nullable,
    );

    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 7);

    // Record inner spread operand expression types for calls[2..=5].
    for (call_idx, ty) in [
        (2usize, str_arr),
        (3, nullable_str_arr),
        (4, int_ty),
        (5, str_arr),
    ] {
        for arg in call_args(&ctx, calls[call_idx]) {
            if let Expr::Spread(inner) = ctx.bwsm.body.exprs[arg] {
                ctx.in_progress.record_expr(inner, InferTy::Resolved(ty));
            }
        }
    }

    let make_defaults = || {
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 0,
            },
            "withDefaults",
            vec![int_ty, str_ty, bool_ty],
            unit_ty,
            KtCandidateOpts::default(),
        )
    };
    let make_mid = || {
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 1,
            },
            "midVararg",
            vec![int_ty, str_ty, bool_ty],
            unit_ty,
            KtCandidateOpts::default(),
        )
    };

    // 0: Reordered named args with 1 omitted default (`b`).
    let a0 = call_args(&ctx, calls[0]);
    let c0 = KotlinCandidate::new(&ctx, make_defaults(), Some(calls[0]), &a0, a0.len(), &[]);
    assert!(matches!(c0.mapping, CandidateMapping::Mapped));
    assert_eq!(c0.effective_params, Some(vec![bool_ty, int_ty]));
    assert_eq!(
        c0.signature
            .kotlin_mapping
            .as_ref()
            .map(|m| m.omitted_defaults),
        Some(1)
    );

    // 1: Middle vararg `vararg_index == Some(1)` with 2 vararg elements + named `tail`.
    let a1 = call_args(&ctx, calls[1]);
    let c1 = KotlinCandidate::new(&ctx, make_mid(), Some(calls[1]), &a1, a1.len(), &[]);
    assert!(matches!(c1.mapping, CandidateMapping::Mapped));
    assert_eq!(c1.vararg_index, Some(1));
    assert_eq!(
        c1.effective_params,
        Some(vec![int_ty, str_ty, str_ty, bool_ty])
    );

    // 2: Valid spread `*arr` targeting middle vararg.
    let a2 = call_args(&ctx, calls[2]);
    let c2 = KotlinCandidate::new(&ctx, make_mid(), Some(calls[2]), &a2, a2.len(), &[]);
    assert!(matches!(c2.mapping, CandidateMapping::Mapped));

    // 3: Nullable array spread -> `SpreadOfNullableArray { arg_index: 1 }`.
    let a3 = call_args(&ctx, calls[3]);
    let c3 = KotlinCandidate::new(&ctx, make_mid(), Some(calls[3]), &a3, a3.len(), &[]);
    assert!(matches!(
        c3.mapping,
        CandidateMapping::SpreadOfNullableArray { arg_index: 1 }
    ));
    assert_eq!(c3.effective_params, None);

    // 4: Non-array spread -> `SpreadOfNonArray`.
    let a4 = call_args(&ctx, calls[4]);
    let c4 = KotlinCandidate::new(&ctx, make_mid(), Some(calls[4]), &a4, a4.len(), &[]);
    assert!(matches!(c4.mapping, CandidateMapping::SpreadOfNonArray));

    // 5: Spread on non-vararg parameter -> `NonVarargSpread { arg_index: 0 }`.
    let a5 = call_args(&ctx, calls[5]);
    let c5 = KotlinCandidate::new(&ctx, make_defaults(), Some(calls[5]), &a5, a5.len(), &[]);
    assert!(matches!(
        c5.mapping,
        CandidateMapping::NonVarargSpread { arg_index: 0 }
    ));

    // 6: Too many arguments -> `ShapeError(TooManyArguments { arg_index: 3 })`.
    let a6 = call_args(&ctx, calls[6]);
    let c6 = KotlinCandidate::new(&ctx, make_defaults(), Some(calls[6]), &a6, a6.len(), &[]);
    assert!(matches!(
        c6.mapping,
        CandidateMapping::ShapeError(ArgumentMappingError::TooManyArguments { arg_index: 3 })
    ));

    // Pre-mapped signature short-circuits straight to `CandidateMapping::Mapped`.
    let pre_mapped = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        },
        "withDefaults",
        vec![int_ty, str_ty],
        unit_ty,
        KtCandidateOpts {
            kotlin_mapping: Some(KotlinArgumentMapping {
                omitted_defaults: 1,
                varargs: false,
                vararg_element: None,
                declaration_params: None,
            }),
            ..KtCandidateOpts::default()
        },
    );
    let c_pre = KotlinCandidate::new(&ctx, pre_mapped, Some(calls[0]), &a0, 2, &[]);
    assert!(matches!(c_pre.mapping, CandidateMapping::Mapped));
    assert_eq!(c_pre.effective_params, Some(vec![int_ty, str_ty]));
}

#[test]
fn new_extracts_dispatch_receiver_context_parameters_modifiers_and_local_class_metadata() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (other_sf, _) = db.add_kotlin(
        "package other\n\
         class Logger\n\
         class Config\n\
         context(logger: Logger, cfg: Config) fun crossFileWork() {}\n",
    );
    let (main_sf, _) = db.add_kotlin(
        "package p\n\
         import other.Logger\n\
         class Service {\n\
             context(logger: Logger) fun serve(x: Int) {}\n\
         }\n\
         expect fun platformOp(x: Int): Int\n\
         fun host() {\n\
             class LocalWorker {\n\
                 fun work() {}\n\
             }\n\
             LocalWorker().work()\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = top_level_fn_context(db.db(), main_sf, 2);
    let service_tid = resolve_class(db.db(), "p", "Service");
    let logger_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "other", "Logger"),
        &[],
        Nullability::NotNull,
    );
    let cfg_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "other", "Config"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);

    // 1. Instance method on Kotlin class with `context(logger: Logger)`.
    let serve_idx = member_index_named(db.db(), service_tid, "serve");
    let sig_serve = make_kt_candidate(
        ResolvedName::Member {
            owner: service_tid,
            member_index: serve_idx,
        },
        "serve",
        vec![int_ty],
        unit_ty,
        KtCandidateOpts::default(),
    );
    let cand_serve = KotlinCandidate::new(&ctx, sig_serve, None, &[], 1, &[]);
    assert_eq!(
        cand_serve.dispatch_receiver,
        Some(applied_ty(db.db(), service_tid, &[], Nullability::NotNull))
    );
    assert_eq!(cand_serve.context_parameters, vec![logger_ty]);
    assert!(!cand_serve.rank().3);

    // 2. Cross-file top-level function with `context(logger: Logger, cfg: Config)` resolves
    // using the declaring file's imports even though `Config` is not imported in `main_sf`.
    let sig_cross = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: other_sf.file_id(db.db()),
            item_index: 2,
        },
        "crossFileWork",
        Vec::new(),
        unit_ty,
        KtCandidateOpts::default(),
    );
    let cand_cross = KotlinCandidate::new(&ctx, sig_cross, None, &[], 0, &[]);
    assert_eq!(cand_cross.dispatch_receiver, None);
    assert_eq!(cand_cross.context_parameters, vec![logger_ty, cfg_ty]);

    // 3. `expect fun platformOp` sets the `EXPECT` modifier in `rank().3`.
    let sig_expect = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: main_sf.file_id(db.db()),
            item_index: 1,
        },
        "platformOp",
        vec![int_ty],
        int_ty,
        KtCandidateOpts::default(),
    );
    let cand_expect = KotlinCandidate::new(&ctx, sig_expect, None, &[], 1, &[]);
    assert!(cand_expect.rank().3);

    // 4. Local class method gets `dispatch_receiver` from `local_or_anon_member_method`.
    let local_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0)
        .expect("expected local class LocalWorker");
    let local_methods = vlie_hir_queries::local_or_anon_methods(db.db(), local_tid)
        .expect("expected LocalWorker methods");
    let (work_idx, _) = local_methods
        .iter()
        .find(|(_, m)| m.name.as_str() == "work")
        .expect("expected work method");
    let sig_local = make_kt_candidate(
        ResolvedName::Member {
            owner: local_tid,
            member_index: *work_idx,
        },
        "work",
        Vec::new(),
        unit_ty,
        KtCandidateOpts::default(),
    );
    let cand_local = KotlinCandidate::new(&ctx, sig_local, None, &[], 0, &[]);
    assert_eq!(
        cand_local.dispatch_receiver,
        Some(applied_ty(db.db(), local_tid, &[], Nullability::NotNull))
    );
    assert!(cand_local.context_parameters.is_empty());
}

#[test]
fn new_handles_java_static_and_varargs_and_named_argument_rejection() {
    let (db, _java_sf, kt_sf) = mixed_db(
        "package p;\n\
         public class JUtil {\n\
             public static void stat(int a, String... rest) {}\n\
             public void inst(int a, String b) {}\n\
         }",
        "package p\n\
         fun caller(u: JUtil) {\n\
             u.inst(a = 1, b = \"hi\")\n\
             JUtil.stat(1, \"a\", \"b\")\n\
         }",
    );
    let ctx = top_level_fn_context(db.db(), kt_sf, 0);
    let jutil_tid = resolve_class(db.db(), "p", "JUtil");
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let str_arr = applied1(
        db.db(),
        resolve_class(db.db(), "kotlin", "Array"),
        TypeArg::Invariant(str_ty),
        Nullability::NotNull,
    );

    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 2);

    // 1. Named argument to Java instance method -> `NamedArgumentsNotAllowed { arg_index: 0 }`,
    // dispatch receiver is `Some(JUtil)`.
    let inst_idx = member_index_named(db.db(), jutil_tid, "inst");
    let sig_inst = make_kt_candidate(
        ResolvedName::Member {
            owner: jutil_tid,
            member_index: inst_idx,
        },
        "inst",
        vec![int_ty, str_ty],
        unit_ty,
        KtCandidateOpts::default(),
    );
    let a0 = call_args(&ctx, calls[0]);
    let c_inst = KotlinCandidate::new(&ctx, sig_inst, Some(calls[0]), &a0, a0.len(), &[]);
    assert!(matches!(
        c_inst.mapping,
        CandidateMapping::NamedArgumentsNotAllowed { arg_index: 0 }
    ));
    assert_eq!(
        c_inst.dispatch_receiver,
        Some(applied_ty(db.db(), jutil_tid, &[], Nullability::NotNull))
    );

    // 2. Static Java varargs method -> `dispatch_receiver == None`, `vararg_index == Some(1)`,
    // expands vararg array to element type `String`.
    let stat_idx = member_index_named(db.db(), jutil_tid, "stat");
    let sig_stat = make_kt_candidate(
        ResolvedName::Member {
            owner: jutil_tid,
            member_index: stat_idx,
        },
        "stat",
        vec![int_ty, str_arr],
        unit_ty,
        KtCandidateOpts {
            varargs: true,
            ..KtCandidateOpts::default()
        },
    );
    let a1 = call_args(&ctx, calls[1]);
    let c_stat = KotlinCandidate::new(&ctx, sig_stat, Some(calls[1]), &a1, a1.len(), &[]);
    assert_eq!(c_stat.dispatch_receiver, None);
    assert_eq!(c_stat.vararg_index, Some(1));
    assert!(matches!(c_stat.mapping, CandidateMapping::Mapped));
    assert_eq!(c_stat.effective_params, Some(vec![int_ty, str_ty, str_ty]));
}
