// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for varargs, spread validation, named/default parameter mapping,
//! trailing lambdas, and Java named-argument rejection during Kotlin
//! applicability checks.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::common::{StubWalk, find_all_exprs_sorted, find_expr, resolve_class};

use super::{
    find_call, kotlin_db, kt_applied, kt_boolean, kt_int, kt_string, member_candidates,
    top_level_candidates, top_level_fn_context,
};

#[test]
fn vararg_positional_elements_and_type_mismatch_via_of_candidates() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun logNums(prefix: String, vararg nums: Number) {}\n\
         fun caller() {\n\
             logNums(\"a\")\n\
             logNums(\"a\", 1, 2)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);

    let calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "logNums"),
    );
    assert_eq!(calls.len(), 2);

    let Expr::Call { args: args0, .. } = &ctx.bwsm.body.exprs[calls[0]] else {
        unreachable!();
    };
    let sel0 = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "logNums"),
        calls[0],
        &[InferTy::Resolved(str_ty)],
        args0,
        &[],
    );
    assert_eq!(sel0.applicable().len(), 1);

    let Expr::Call { args: args2, .. } = &ctx.bwsm.body.exprs[calls[1]] else {
        unreachable!();
    };
    let sel2 = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "logNums"),
        calls[1],
        &[
            InferTy::Resolved(str_ty),
            InferTy::Resolved(int_ty),
            InferTy::Resolved(int_ty),
        ],
        args2,
        &[],
    );
    assert_eq!(sel2.applicable().len(), 1);

    let sel_bad = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "logNums"),
        calls[1],
        &[
            InferTy::Resolved(str_ty),
            InferTy::Resolved(int_ty),
            InferTy::Resolved(str_ty),
        ],
        args2,
        &[],
    );
    assert!(sel_bad.applicable().is_empty());
    assert!(sel_bad.has_mapped_candidate());
}

#[test]
fn vararg_spread_valid_nullable_non_array_and_non_vararg_cases() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun takeVar(vararg xs: String) {}\n\
         fun takeFixed(x: String) {}\n\
         fun caller(arr: Array<String>, nullArr: Array<String>?, s: String) {\n\
             takeVar(*arr)\n\
             takeVar(*nullArr)\n\
             takeVar(*s)\n\
             takeFixed(*arr)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let arr_str = kt_applied(d, "kotlin", "Array", &[TypeArg::Invariant(str_ty)]);
    let arr_nullable = Type::new(
        d,
        TypeKind::Applied {
            base: resolve_class(d, "kotlin", "Array"),
            args: [TypeArg::Invariant(str_ty)].into(),
            outer: None,
        },
        Nullability::Nullable,
    );

    let var_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "takeVar"),
    );
    assert_eq!(var_calls.len(), 3);
    let (fixed_call, fixed_args) = find_call(&ctx, "takeFixed");

    let mut record_spread_inner = |call_id, ty| {
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call_id] else {
            unreachable!();
        };
        let Expr::Spread(inner) = ctx.bwsm.body.exprs[args[0]] else {
            unreachable!();
        };
        ctx.in_progress.record_expr(inner, InferTy::Resolved(ty));
        args.to_vec()
    };
    let args_ok = record_spread_inner(var_calls[0], arr_str);
    let args_null = record_spread_inner(var_calls[1], arr_nullable);
    let args_non_arr = record_spread_inner(var_calls[2], str_ty);
    let Expr::Spread(fixed_inner) = ctx.bwsm.body.exprs[fixed_args[0]] else {
        unreachable!();
    };
    ctx.in_progress
        .record_expr(fixed_inner, InferTy::Resolved(arr_str));

    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeVar"),
        var_calls[0],
        &[InferTy::Resolved(arr_str)],
        &args_ok,
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    let sel_null = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeVar"),
        var_calls[1],
        &[InferTy::Resolved(arr_nullable)],
        &args_null,
        &[],
    );
    assert!(sel_null.applicable().is_empty());
    assert!(!sel_null.has_mapped_candidate());

    let sel_non_arr = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeVar"),
        var_calls[2],
        &[InferTy::Resolved(str_ty)],
        &args_non_arr,
        &[],
    );
    assert!(sel_non_arr.applicable().is_empty());
    assert!(!sel_non_arr.has_mapped_candidate());

    let sel_fixed = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeFixed"),
        fixed_call,
        &[InferTy::Resolved(arr_str)],
        &fixed_args,
        &[],
    );
    assert!(sel_fixed.applicable().is_empty());
    assert!(!sel_fixed.has_mapped_candidate());
}

#[test]
fn named_and_default_arguments_reorder_omit_and_reject_invalid_shapes() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun configure(host: String, port: Int = 80, tls: Boolean = false) {}\n\
         fun caller() {\n\
             configure(tls = true, host = \"a\")\n\
             configure(port = 443)\n\
             configure(unknown = 1, host = \"a\")\n\
             configure(host = \"a\", host = \"b\")\n\
             configure(port = 80, \"a\")\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);
    let bool_ty = kt_boolean(d);

    let calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "configure"),
    );
    assert_eq!(calls.len(), 5);

    let call_args = |call_id| {
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call_id] else {
            unreachable!();
        };
        args.to_vec()
    };

    // 1. Reordered named args omitting defaulted `port`: applicable!
    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "configure"),
        calls[0],
        &[InferTy::Resolved(bool_ty), InferTy::Resolved(str_ty)],
        &call_args(calls[0]),
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    // 1b. Same call shape with swapped arg types: mapped, but inapplicable!
    let sel_type_err = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "configure"),
        calls[0],
        &[InferTy::Resolved(str_ty), InferTy::Resolved(bool_ty)],
        &call_args(calls[0]),
        &[],
    );
    assert!(sel_type_err.applicable().is_empty());
    assert!(sel_type_err.has_mapped_candidate());

    // 2. Missing required `host`.
    let sel_missing = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "configure"),
        calls[1],
        &[InferTy::Resolved(int_ty)],
        &call_args(calls[1]),
        &[],
    );
    assert!(sel_missing.applicable().is_empty());
    assert!(!sel_missing.has_mapped_candidate());

    // 3. Unknown named argument.
    let sel_unknown = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "configure"),
        calls[2],
        &[InferTy::Resolved(int_ty), InferTy::Resolved(str_ty)],
        &call_args(calls[2]),
        &[],
    );
    assert!(sel_unknown.applicable().is_empty());
    assert!(!sel_unknown.has_mapped_candidate());

    // 4. Duplicate named argument.
    let sel_dup = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "configure"),
        calls[3],
        &[InferTy::Resolved(str_ty), InferTy::Resolved(str_ty)],
        &call_args(calls[3]),
        &[],
    );
    assert!(sel_dup.applicable().is_empty());
    assert!(!sel_dup.has_mapped_candidate());

    // 5. Positional argument after reordered named argument.
    let sel_mix = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "configure"),
        calls[4],
        &[InferTy::Resolved(int_ty), InferTy::Resolved(str_ty)],
        &call_args(calls[4]),
        &[],
    );
    assert!(sel_mix.applicable().is_empty());
    assert!(!sel_mix.has_mapped_candidate());
}

#[test]
fn named_arguments_to_java_callee_and_inherited_kotlin_default_parameters() {
    let mut db = kotlin_db();
    db.add_java(
        "package jpkg;\n\
         public class JService {\n\
             public void send(String msg) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class BaseSvc {\n\
             open fun ping(host: String, retries: Int = 3) {}\n\
         }\n\
         class SubSvc : BaseSvc() {\n\
             override fun ping(host: String, retries: Int) {}\n\
         }\n\
         fun caller(s: jpkg.JService, sub: SubSvc) {\n\
             s.send(msg = \"hi\")\n\
             s.send(\"hi\")\n\
             sub.ping(\"localhost\")\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let jservice = resolve_class(d, "jpkg", "JService");
    let sub_svc = resolve_class(d, "app", "SubSvc");
    let str_ty = kt_string(d);

    let send_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "send"),
    );
    assert_eq!(send_calls.len(), 2);

    let Expr::Call {
        args: named_args, ..
    } = &ctx.bwsm.body.exprs[send_calls[0]]
    else {
        unreachable!();
    };
    let sel_named = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        member_candidates(&ctx, jservice, "send", None),
        send_calls[0],
        &[InferTy::Resolved(str_ty)],
        named_args,
        &[],
    );
    assert!(sel_named.applicable().is_empty());
    assert!(!sel_named.has_mapped_candidate());

    let Expr::Call { args: pos_args, .. } = &ctx.bwsm.body.exprs[send_calls[1]] else {
        unreachable!();
    };
    let sel_pos = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        member_candidates(&ctx, jservice, "send", None),
        send_calls[1],
        &[InferTy::Resolved(str_ty)],
        pos_args,
        &[],
    );
    assert_eq!(sel_pos.applicable().len(), 1);

    // SubSvc.ping inherits default value for `retries` from BaseSvc.ping.
    let (ping_call, ping_args) = find_call(&ctx, "ping");
    let sel_inherited_default = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        member_candidates(&ctx, sub_svc, "ping", None),
        ping_call,
        &[InferTy::Resolved(str_ty)],
        &ping_args,
        &[],
    );
    assert_eq!(sel_inherited_default.applicable().len(), 1);
}

#[test]
fn zero_arg_call_and_named_vararg_array_passing() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun noop() {}\n\
         fun takeVar(vararg xs: String) {}\n\
         fun caller(arr: Array<String>) {\n\
             noop()\n\
             takeVar(xs = arr)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let arr_str = kt_applied(d, "kotlin", "Array", &[TypeArg::Invariant(str_ty)]);

    let noop_call = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "noop"),
    );
    let sel_noop = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "noop"),
        noop_call,
        &[],
        &[],
        &[],
    );
    assert_eq!(sel_noop.applicable().len(), 1);
    assert!(sel_noop.settles_on_first(&ctx));

    // Passing Array<String> via named argument `xs = arr` binds to vararg parameter as array!
    let (var_call, var_args) = find_call(&ctx, "takeVar");
    let sel_named_vararg = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeVar"),
        var_call,
        &[InferTy::Resolved(arr_str)],
        &var_args,
        &[],
    );
    assert_eq!(sel_named_vararg.applicable().len(), 1);
}
