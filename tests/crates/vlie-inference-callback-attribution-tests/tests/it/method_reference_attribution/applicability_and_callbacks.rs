// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `potentially_applicable`.

use vlie_hir_queries::Expr;
use vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for,
    find_all_exprs_sorted, find_expr, fn_ty, make_candidate, prim_ty, resolve_class,
    top_level_context,
};
use crate::method_reference_attribution::{type_param_ty, unsolved_var};

#[test]
fn potentially_applicable_ignores_non_functional_args_and_rejects_primitives_arrays_and_classes() {
    let (mut db, sf) = TestDb::single_java(
        "class UserClass {}\n\
         class C {\n\
             void m() {\n\
                 int n = 1;\n\
                 Object a = (Runnable) (() -> {});\n\
                 Object b = String::length;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let c_id = resolve_class(ctx.db, "", "C");
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);
    let bool_ty = prim_ty(ctx.db, PrimitiveType::Boolean);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let user_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "UserClass"),
        &[],
        Nullability::Unknown,
    );
    let obj_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );
    let runnable_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Runnable"),
        &[],
        Nullability::Unknown,
    );
    let str_arr = array_ty(ctx.db, str_ty);
    let runnable_arr = array_ty(ctx.db, runnable_ty);
    let unit = Type::new_unit(ctx.db);

    let cand = |params| {
        make_candidate(
            ResolvedName::Member {
                owner: c_id,
                member_index: 0,
            },
            "f",
            params,
            unit,
        )
    };

    // Empty args and non-functional args always pass regardless of parameter type.
    assert!(potentially_applicable(&ctx, &cand(vec![int_ty]), &[]));
    assert!(potentially_applicable(&ctx, &cand(vec![int_ty]), &[lit]));
    assert!(potentially_applicable(&ctx, &cand(vec![str_arr]), &[lit]));
    assert!(potentially_applicable(&ctx, &cand(vec![str_ty]), &[lit]));

    // Primitive parameters reject both lambdas and method references.
    assert!(!potentially_applicable(&ctx, &cand(vec![int_ty]), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(vec![bool_ty]), &[mref]));

    // Non-vararg array parameters reject both lambdas and method references.
    assert!(!potentially_applicable(&ctx, &cand(vec![str_arr]), &[lam]));
    assert!(!potentially_applicable(
        &ctx,
        &cand(vec![runnable_arr]),
        &[lam]
    ));
    assert!(!potentially_applicable(
        &ctx,
        &cand(vec![runnable_arr]),
        &[mref]
    ));

    // Concrete non-Object classes (`String`, `UserClass`) reject both, while `Object` accepts both.
    assert!(!potentially_applicable(&ctx, &cand(vec![str_ty]), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(vec![str_ty]), &[mref]));
    assert!(!potentially_applicable(&ctx, &cand(vec![user_ty]), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(vec![user_ty]), &[mref]));
    assert!(potentially_applicable(&ctx, &cand(vec![obj_ty]), &[lam]));
    assert!(potentially_applicable(&ctx, &cand(vec![obj_ty]), &[mref]));

    // Extra functional argument past fixed parameter list (non-varargs) returns true.
    assert!(potentially_applicable(
        &ctx,
        &cand(vec![int_ty]),
        &[lit, lam]
    ));
}

#[test]
fn potentially_applicable_kotlin_non_fun_interface_vs_reflective_callable_interfaces() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface PlainHandler { fun handle(x: String): Int }\n\
         fun interface FunHandler { fun handle(x: String): Int }\n\
         interface Marker\n\
         interface MultiMethod { fun a(); fun b() }\n\
         fun demo() {\n\
             val lam = { s: String -> 1 }\n\
             val ref = String::length\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 4);

    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let owner = resolve_class(ctx.db, "", "PlainHandler");
    let unit = Type::new_unit(ctx.db);

    let plain_ty = applied_ty(ctx.db, owner, &[], Nullability::NotNull);
    let fun_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "FunHandler"),
        &[],
        Nullability::NotNull,
    );
    let marker_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Marker"),
        &[],
        Nullability::NotNull,
    );
    let multi_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "MultiMethod"),
        &[],
        Nullability::NotNull,
    );
    let any_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let arr_str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Array"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let kfn1_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.reflect", "KFunction1"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let kprop0_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.reflect", "KProperty0"),
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let kcallable_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.reflect", "KCallable"),
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    let cand = |param| {
        make_candidate(
            ResolvedName::Member {
                owner,
                member_index: 0,
            },
            "f",
            vec![param],
            unit,
        )
    };

    // Plain Kotlin interface without `fun` rejects BOTH lambda and callable ref.
    assert!(!potentially_applicable(&ctx, &cand(plain_ty), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(plain_ty), &[mref]));

    // `fun interface` accepts BOTH matching lambda and callable ref.
    assert!(potentially_applicable(&ctx, &cand(fun_ty), &[lam]));
    assert!(potentially_applicable(&ctx, &cand(fun_ty), &[mref]));

    // Marker (0 abstracts) and multi-method interfaces reject both.
    assert!(!potentially_applicable(&ctx, &cand(marker_ty), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(marker_ty), &[mref]));
    assert!(!potentially_applicable(&ctx, &cand(multi_ty), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(multi_ty), &[mref]));

    // Reflective `KFunction1`, `KProperty0`, `KCallable` reject lambdas but ACCEPT callable refs.
    for reflect_ty in [kfn1_ty, kprop0_ty, kcallable_ty] {
        assert!(!potentially_applicable(&ctx, &cand(reflect_ty), &[lam]));
        assert!(potentially_applicable(&ctx, &cand(reflect_ty), &[mref]));
    }

    // Kotlin `Int` (primitive class), `Array<String>`, `String` reject; `Any` accepts.
    assert!(!potentially_applicable(&ctx, &cand(int_ty), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(arr_str_ty), &[lam]));
    assert!(!potentially_applicable(&ctx, &cand(str_ty), &[lam]));
    assert!(potentially_applicable(&ctx, &cand(any_ty), &[lam]));
    assert!(potentially_applicable(&ctx, &cand(any_ty), &[mref]));
}

#[test]
fn potentially_applicable_aligns_trailing_lambda_to_last_param_with_omitted_defaults() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Api\n\
         fun demo() {\n\
             val n = 1\n\
             val lam = { it }\n\
             val ref = String::length\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 1);

    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let owner = resolve_class(ctx.db, "", "Api");
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let fn1 = fn_ty(ctx.db, None, &[int_ty], int_ty, false);
    let unit = Type::new_unit(ctx.db);

    // Trailing lambda at index 1 aligns to last param (index 2, `(Int) -> Int`), skipping defaulted String.
    let cand_trailing_fn = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 0,
        },
        "call",
        vec![int_ty, str_ty, fn1],
        unit,
    );
    assert!(potentially_applicable(&ctx, &cand_trailing_fn, &[lit, lam]));

    // Method reference at index 1 does NOT align to last param — it checks slot 1 (`String`) -> false.
    assert!(!potentially_applicable(
        &ctx,
        &cand_trailing_fn,
        &[lit, mref]
    ));

    // When last param is `String`, trailing lambda aligns to `String` -> rejected.
    let cand_trailing_str = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 1,
        },
        "call",
        vec![int_ty, fn1, str_ty],
        unit,
    );
    assert!(!potentially_applicable(
        &ctx,
        &cand_trailing_str,
        &[lit, lam]
    ));

    // Non-trailing lambda at index 0 stays at slot 0 (`String`) -> rejected even if last is fn1.
    let cand_first_str = make_candidate(
        ResolvedName::Member {
            owner,
            member_index: 2,
        },
        "call",
        vec![str_ty, int_ty, fn1],
        unit,
    );
    assert!(!potentially_applicable(&ctx, &cand_first_str, &[lam, lit]));
}

#[test]
fn potentially_applicable_extracts_vararg_element_for_lambdas_and_method_refs() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 int n = 1;\n\
                 Object a = (java.util.function.Function<String, Integer>) (s -> 1);\n\
                 Object b = (java.util.function.BiFunction<String, String, Integer>) ((x, y) -> 1);\n\
                 Object c = String::length;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let lam1 = lambdas[0];
    let lam2 = lambdas[1];
    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let c_id = resolve_class(ctx.db, "", "C");
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let integer_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let func_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.util.function", "Function"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(integer_ty)],
        Nullability::Unknown,
    );
    let unit = Type::new_unit(ctx.db);

    // Vararg `f(int, Function<String, Integer>...)`:
    let mut vararg_fn = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: 0,
        },
        "f",
        vec![int_ty, array_ty(ctx.db, func_ty)],
        unit,
    );
    vararg_fn.varargs = true;

    // 1-param lambda matches element `Function<String, Integer>` at last slot and beyond.
    assert!(potentially_applicable(&ctx, &vararg_fn, &[lit, lam1]));
    assert!(potentially_applicable(&ctx, &vararg_fn, &[lit, lam1, lam1]));
    // 2-param lambda fails arity check against extracted `Function` element.
    assert!(!potentially_applicable(&ctx, &vararg_fn, &[lit, lam2]));
    assert!(!potentially_applicable(
        &ctx,
        &vararg_fn,
        &[lit, lam1, lam2]
    ));
    // Method ref matches extracted `Function` element.
    assert!(potentially_applicable(&ctx, &vararg_fn, &[lit, mref, mref]));

    // Vararg `g(String...)` extracts element `String` -> rejects both lambda and method ref.
    let mut vararg_str = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: 1,
        },
        "g",
        vec![array_ty(ctx.db, str_ty)],
        unit,
    );
    vararg_str.varargs = true;
    assert!(!potentially_applicable(&ctx, &vararg_str, &[lam1]));
    assert!(!potentially_applicable(&ctx, &vararg_str, &[lit, lam1]));
    assert!(!potentially_applicable(&ctx, &vararg_str, &[mref]));

    // Vararg `h(int...)` extracts primitive `int` -> rejects both lambda and method ref.
    let mut vararg_int = make_candidate(
        ResolvedName::Member {
            owner: c_id,
            member_index: 2,
        },
        "h",
        vec![array_ty(ctx.db, int_ty)],
        unit,
    );
    vararg_int.varargs = true;
    assert!(!potentially_applicable(&ctx, &vararg_int, &[lam1]));
    assert!(!potentially_applicable(&ctx, &vararg_int, &[mref]));
}

#[test]
fn potentially_applicable_checks_lambda_arity_and_accepts_unresolved_parameter_types() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Recv\n\
         fun demo() {\n\
             val implicitIt = { it }\n\
             val emptyExplicit = { -> 1 }\n\
             val oneParam = { x: Int -> x }\n\
             val twoParam = { x: Int, y: Int -> x }\n\
             val anonRecv = fun Recv.(x: Int) = x\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = top_level_context(db.db(), sf, 1);

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 5);
    let implicit_it = lambdas[0];
    let empty_explicit = lambdas[1];
    let one_param = lambdas[2];
    let two_param = lambdas[3];
    let anon_recv = lambdas[4];

    let owner = resolve_class(ctx.db, "", "Recv");
    let recv_ty = applied_ty(ctx.db, owner, &[], Nullability::NotNull);
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let fn0 = fn_ty(ctx.db, None, &[], int_ty, false);
    let fn1 = fn_ty(ctx.db, None, &[int_ty], int_ty, false);
    let fn2 = fn_ty(ctx.db, None, &[int_ty, int_ty], int_ty, false);
    let recv_fn1 = fn_ty(ctx.db, Some(recv_ty), &[int_ty], int_ty, false);
    let unit = Type::new_unit(ctx.db);

    let cand = |param| {
        make_candidate(
            ResolvedName::Member {
                owner,
                member_index: 0,
            },
            "f",
            vec![param],
            unit,
        )
    };

    // Parameterless `{ it }` fits 0-param and 1-param, rejects 2-param.
    assert!(potentially_applicable(&ctx, &cand(fn0), &[implicit_it]));
    assert!(potentially_applicable(&ctx, &cand(fn1), &[implicit_it]));
    assert!(!potentially_applicable(&ctx, &cand(fn2), &[implicit_it]));

    // Explicit empty `{ -> 1 }` fits 0-param ONLY, rejects 1-param and 2-param.
    assert!(potentially_applicable(&ctx, &cand(fn0), &[empty_explicit]));
    assert!(!potentially_applicable(&ctx, &cand(fn1), &[empty_explicit]));
    assert!(!potentially_applicable(&ctx, &cand(fn2), &[empty_explicit]));

    // 1-param and 2-param lambdas match only their declared arity.
    assert!(!potentially_applicable(&ctx, &cand(fn0), &[one_param]));
    assert!(potentially_applicable(&ctx, &cand(fn1), &[one_param]));
    assert!(!potentially_applicable(&ctx, &cand(fn2), &[one_param]));
    assert!(!potentially_applicable(&ctx, &cand(fn1), &[two_param]));
    assert!(potentially_applicable(&ctx, &cand(fn2), &[two_param]));

    // Extension anonymous function `fun Recv.(x: Int)` matches `Recv.(Int) -> Int` and rejects `() -> Int`.
    assert!(potentially_applicable(&ctx, &cand(recv_fn1), &[anon_recv]));
    assert!(!potentially_applicable(&ctx, &cand(fn0), &[anon_recv]));

    // Unresolved parameter types (Error, InferVar, TypeParam) decide nothing and return true.
    let err_ty = Type::new_error(ctx.db);
    let ivar = unsolved_var(ctx.db, 3);
    let tp = type_param_ty(ctx.db, owner, 0);
    for unresolved in [err_ty, ivar, tp] {
        assert!(potentially_applicable(
            &ctx,
            &cand(unresolved),
            &[two_param]
        ));
        assert!(potentially_applicable(
            &ctx,
            &cand(unresolved),
            &[implicit_it]
        ));
    }
}

#[test]
fn potentially_applicable_checks_kotlin_source_element_typed_vararg_for_callbacks() {
    use vlie_hir_queries::{InnerClass, inner_class_bodies};
    use vlie_inference_context::state::{Candidate, Site};
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
    use vlie_name_resolution::import_map::file_import_map;

    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class JVar {\n\
             public static void jRun(Runnable... rs) {}\n\
             public static void jStr(String... ss) {}\n\
         }\n",
    );
    let (sf, file) = db.add_kotlin(
        "package p\n\
         class Holder\n\
         interface Box { fun run() }\n\
         fun kVarInt(vararg xs: Int) {}\n\
         fun kVarStr(vararg xs: String) {}\n\
         fun kVarFn(vararg xs: (Int) -> Int) {}\n\
         fun kVarArrFn(vararg xs: Array<(Int) -> Int>) {}\n\
         fun demo(): Box {\n\
             fun localInt(vararg xs: Int) {}\n\
             fun localStr(vararg xs: String) {}\n\
             fun localFn(vararg xs: (Int) -> Int) {}\n\
             fun localArrFn(vararg xs: Array<(Int) -> Int>) {}\n\
             val a = { x: Int -> x }\n\
             val b = { x: Int, y: Int -> x }\n\
             val c = { -> }\n\
             val r = Holder::toString\n\
             return object : Box {\n\
                 override fun run() {\n\
                     val ca = { x: Int -> x }\n\
                     val cb = { x: Int, y: Int -> x }\n\
                     val cr = Holder::toString\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_context(d, sf, 6);

    let lambdas = find_all_exprs_sorted(&ctx, |e| {
        matches!(
            e,
            Expr::Lambda {
                signature: None,
                ..
            }
        )
    });
    assert_eq!(lambdas.len(), 3);
    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));

    // Real Kotlin source declarations via `Candidate::of` (element-typed varargs):
    let k_int = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file,
            item_index: 2,
        },
        Site::Declared,
    )
    .expect("kVarInt");
    let k_str = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file,
            item_index: 3,
        },
        Site::Declared,
    )
    .expect("kVarStr");
    let k_fn = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file,
            item_index: 4,
        },
        Site::Declared,
    )
    .expect("kVarFn");
    let k_arr_fn = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file,
            item_index: 5,
        },
        Site::Declared,
    )
    .expect("kVarArrFn");

    assert!(!potentially_applicable(&ctx, &k_int, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &k_int, &[mref]));

    // Retained Kotlin source `String` vararg case: concrete non-Object class rejects callbacks.
    assert!(!potentially_applicable(&ctx, &k_str, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &k_str, &[mref]));

    assert!(potentially_applicable(&ctx, &k_fn, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &k_fn, &[lambdas[1]]));
    assert!(potentially_applicable(&ctx, &k_fn, &[mref]));

    // Kotlin source `vararg xs: Array<(Int) -> Int>` stores `Array<(Int) -> Int>` as the element
    // type already — `potentially_applicable` must NOT unwrap `Array` a second time to `(Int) -> Int`.
    assert!(!potentially_applicable(&ctx, &k_arr_fn, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &k_arr_fn, &[mref]));

    // Local Kotlin vararg functions (element-typed after `Candidate::function_value` / `local_candidate`):
    let binding_named = |name: &str| {
        ctx.bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name.as_str() == name)
            .unwrap_or_else(|| panic!("expected local binding {name}"))
            .0
    };
    let int_ty = applied_ty(
        d,
        resolve_class(d, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        d,
        resolve_class(d, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let unit_ty = applied_ty(
        d,
        resolve_class(d, "kotlin", "Unit"),
        &[],
        Nullability::NotNull,
    );
    let fn_int_int = fn_ty(d, None, &[int_ty], int_ty, false);
    let arr_fn = applied_ty(
        d,
        resolve_class(d, "kotlin", "Array"),
        &[TypeArg::Invariant(fn_int_int)],
        Nullability::NotNull,
    );

    let local_cand = |name: &str, elem_ty| {
        let mut c = make_candidate(
            ResolvedName::Local(binding_named(name)),
            name,
            vec![elem_ty],
            unit_ty,
        );
        c.varargs = true;
        c
    };
    let l_int = local_cand("localInt", int_ty);
    let l_str = local_cand("localStr", str_ty);
    let l_fn = local_cand("localFn", fn_int_int);
    let l_arr_fn = local_cand("localArrFn", arr_fn);

    assert!(!potentially_applicable(&ctx, &l_int, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &l_str, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &l_str, &[mref]));
    assert!(potentially_applicable(&ctx, &l_fn, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &l_fn, &[lambdas[1]]));
    assert!(potentially_applicable(&ctx, &l_fn, &[mref]));
    assert!(!potentially_applicable(&ctx, &l_arr_fn, &[lambdas[0]]));
    assert!(!potentially_applicable(&ctx, &l_arr_fn, &[mref]));

    // Captured Kotlin local vararg functions inside an anonymous object body:
    let run_loc = inner_class_bodies(d, ctx.func, InnerClass::Anonymous(0))
        .into_iter()
        .next()
        .expect("Box.run body");
    let inner_ctx = vlie_inference_context::context::InferenceContext::new(
        d,
        run_loc,
        vlie_hir_queries::function_body(d, run_loc),
        file_import_map(d, sf),
    );
    let inner_lambdas = find_all_exprs_sorted(&inner_ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(inner_lambdas.len(), 2);
    let inner_mref = find_expr(&inner_ctx, |e| matches!(e, Expr::MethodRef { .. }));

    let cap_cand = |name: &str, elem_ty| {
        let mut c = make_candidate(
            ResolvedName::Captured {
                owner: ctx.func,
                binding: binding_named(name),
            },
            name,
            vec![elem_ty],
            unit_ty,
        );
        c.varargs = true;
        c
    };
    let c_str = cap_cand("localStr", str_ty);
    let c_fn = cap_cand("localFn", fn_int_int);
    let c_arr_fn = cap_cand("localArrFn", arr_fn);
    assert!(!potentially_applicable(
        &inner_ctx,
        &c_str,
        &[inner_lambdas[0]]
    ));
    assert!(potentially_applicable(
        &inner_ctx,
        &c_fn,
        &[inner_lambdas[0]]
    ));
    assert!(!potentially_applicable(
        &inner_ctx,
        &c_fn,
        &[inner_lambdas[1]]
    ));
    assert!(potentially_applicable(&inner_ctx, &c_fn, &[inner_mref]));
    assert!(!potentially_applicable(
        &inner_ctx,
        &c_arr_fn,
        &[inner_lambdas[0]]
    ));
    assert!(!potentially_applicable(
        &inner_ctx,
        &c_arr_fn,
        &[inner_mref]
    ));

    // Java array-typed varargs (`Runnable...` vs `String...`) DO unwrap `Array<Element>`,
    // and non-source `kotlin.Array<Element>` varargs unwrap via `kotlin_view::array_element`.
    let jvar_tid = resolve_class(d, "p", "JVar");
    let find_jvar = |name: &str| {
        ctx.type_decl(jvar_tid)
            .members(d)
            .iter()
            .find(|m| m.name.as_str() == name)
            .expect("expected JVar method")
            .member_index
    };
    let j_run = Candidate::of(
        &ctx,
        &ResolvedName::Member {
            owner: jvar_tid,
            member_index: find_jvar("jRun"),
        },
        Site::Declared,
    )
    .expect("jRun");
    let j_str = Candidate::of(
        &ctx,
        &ResolvedName::Member {
            owner: jvar_tid,
            member_index: find_jvar("jStr"),
        },
        Site::Declared,
    )
    .expect("jStr");
    assert!(potentially_applicable(&ctx, &j_run, &[lambdas[2]]));
    assert!(!potentially_applicable(&ctx, &j_run, &[lambdas[1]]));
    assert!(!potentially_applicable(&ctx, &j_str, &[lambdas[2]]));
    assert!(!potentially_applicable(&ctx, &j_str, &[mref]));

    let mut kt_bytecode_vararg_str = make_candidate(
        ResolvedName::Error,
        "bcStr",
        vec![applied_ty(
            d,
            resolve_class(d, "kotlin", "Array"),
            &[TypeArg::Covariant(str_ty)],
            Nullability::NotNull,
        )],
        unit_ty,
    );
    kt_bytecode_vararg_str.varargs = true;
    assert!(!potentially_applicable(
        &ctx,
        &kt_bytecode_vararg_str,
        &[lambdas[0]]
    ));
    assert!(!potentially_applicable(
        &ctx,
        &kt_bytecode_vararg_str,
        &[mref]
    ));
}
