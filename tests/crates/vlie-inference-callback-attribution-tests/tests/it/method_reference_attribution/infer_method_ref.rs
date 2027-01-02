// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core unit tests for `infer_method_ref_combine`: `MISSING_NAME`, Kotlin delegation,
//! array constructors, constructor references, and bound/unbound/static SAM attribution.

use vlie_hir_queries::{Expr, MISSING_NAME, TypeRefSource};
use vlie_inference_callback_attribution::method_reference_attribution::infer_method_ref_combine;
use vlie_inference_context::context::Expected;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for,
    find_all_exprs_sorted, find_expr, prim_ty, resolve_class, top_level_context,
};
use crate::method_reference_attribution::{
    KotlinRefCall, MockWalk, applied_args, applied_base, bind_error_receiver, bind_type_qualifier,
    bind_value_receiver, expect_fn_sig, expect_resolved, invoke_combine, reset_kotlin_ref_calls,
    take_kotlin_ref_calls, unsolved_var,
};

// ── MISSING_NAME & Kotlin delegation ───────────────────────────────────────

#[test]
fn infer_method_ref_combine_returns_error_on_missing_name_in_java_and_kotlin() {
    let (mut db_java, sf_java) = TestDb::single_java(
        "class C {\n\
             void m() { Object r = String::length; }\n\
         }",
    );
    add_java_lang_stubs(&mut db_java);
    db_java.seal_workspace();
    let mut ctx_java = context_for(db_java.db(), sf_java, 0, 0);
    let java_ref = find_expr(&ctx_java, |e| matches!(e, Expr::MethodRef { .. }));

    reset_kotlin_ref_calls();
    let java_ty =
        infer_method_ref_combine::<MockWalk>(&mut ctx_java, java_ref, None, None, MISSING_NAME);
    assert!(matches!(
        expect_resolved(&java_ty).kind(ctx_java.db),
        TypeKind::Error
    ));
    assert!(take_kotlin_ref_calls().is_empty());

    // In Kotlin, MISSING_NAME must also short-circuit before calling Walk::infer_kotlin_callable_ref.
    let (mut db_kt, sf_kt) = TestDb::single_kotlin(
        "fun demo() {\n\
             val r = String::length\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db_kt);
    db_kt.seal_workspace();
    let mut ctx_kt = top_level_context(db_kt.db(), sf_kt, 0);
    let kt_ref = find_expr(&ctx_kt, |e| matches!(e, Expr::MethodRef { .. }));

    reset_kotlin_ref_calls();
    let kt_ty = infer_method_ref_combine::<MockWalk>(&mut ctx_kt, kt_ref, None, None, MISSING_NAME);
    assert!(matches!(
        expect_resolved(&kt_ty).kind(ctx_kt.db),
        TypeKind::Error
    ));
    assert!(take_kotlin_ref_calls().is_empty());
}

#[test]
fn infer_method_ref_combine_delegates_kotlin_callable_refs_to_walk() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun topFn(x: Int): Int = x\n\
         fun demo(s: String) {\n\
             val a = ::topFn\n\
             val b = String::length\n\
             val c = s::length\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = top_level_context(db.db(), sf, 1);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 3);
    let expected_sentinel = prim_ty(ctx.db, PrimitiveType::Double);

    reset_kotlin_ref_calls();
    for &mref in &refs {
        let ty = invoke_combine(&mut ctx, mref);
        assert_eq!(expect_resolved(&ty), expected_sentinel);
    }

    let calls = take_kotlin_ref_calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[0],
        KotlinRefCall {
            method_name: "topFn".to_owned(),
            has_receiver: false,
            has_type_ref: false,
        }
    );
    assert_eq!(calls[1].method_name, "length");
    assert_eq!(calls[2].method_name, "length");
    assert!(calls[2].has_receiver);
}

// ── Array constructor references & lowering facts ──────────────────────────

#[test]
fn infer_method_ref_combine_handles_array_constructors_and_lowering_facts() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 Object a = String[]::new;\n\
                 Object b = int[][]::new;\n\
                 Object c = UnknownType::foo;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 3);
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);

    // Without lowering facts: returns `int -> String[]` and records no intrinsic signature.
    ctx.record_lowering_facts = false;
    let res_no_facts = invoke_combine(&mut ctx, refs[0]);
    let ty_no_facts = expect_resolved(&res_no_facts);
    assert_eq!(ty_no_facts.nullability(ctx.db), Nullability::NotNull);
    let (recv, params, ret, suspend) = expect_fn_sig(ctx.db, ty_no_facts);
    assert!(recv.is_none());
    assert!(!suspend);
    assert_eq!(params, vec![int_ty]);
    assert!(matches!(
        ret.kind(ctx.db),
        TypeKind::Array(elem) if applied_base(ctx.db, *elem) == applied_base(ctx.db, str_ty)
    ));
    assert!(!ctx.intrinsic_signatures.contains_key(&refs[0]));

    // With lowering facts: records `int -> String[]` (Unknown nullability) in intrinsic_signatures.
    ctx.record_lowering_facts = true;
    let res_with_facts = invoke_combine(&mut ctx, refs[0]);
    assert_eq!(expect_resolved(&res_with_facts), ty_no_facts);
    let intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[0])
        .expect("array constructor must record intrinsic signature");
    assert_eq!(intrinsic.nullability(ctx.db), Nullability::Unknown);
    let (_, i_params, i_ret, _) = expect_fn_sig(ctx.db, intrinsic);
    assert_eq!(i_params, vec![int_ty]);
    assert_eq!(i_ret, ret);

    // 2D primitive array constructor `int[][]::new` -> `int -> int[][]`.
    let res_2d = invoke_combine(&mut ctx, refs[1]);
    let (_, params_2d, ret_2d, _) = expect_fn_sig(ctx.db, expect_resolved(&res_2d));
    assert_eq!(params_2d, vec![int_ty]);
    assert!(matches!(
        ret_2d.kind(ctx.db),
        TypeKind::Array(outer) if matches!(
            outer.kind(ctx.db),
            TypeKind::Array(inner) if *inner == int_ty
        )
    ));
    assert!(ctx.intrinsic_signatures.contains_key(&refs[1]));

    // Stale intrinsic signature is cleared when `record_lowering_facts` is true and lookup fails.
    bind_error_receiver(&mut ctx, refs[2]);
    ctx.intrinsic_signatures.insert(refs[2], intrinsic);
    let err_res = invoke_combine(&mut ctx, refs[2]);
    assert!(matches!(
        expect_resolved(&err_res).kind(ctx.db),
        TypeKind::Error
    ));
    assert!(!ctx.intrinsic_signatures.contains_key(&refs[2]));
}

// ── Constructor references ─────────────────────────────────────────────────

#[test]
fn infer_method_ref_combine_parameterized_constructor_ref_uses_qualifier_args_on_unsolved_sam() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {\n\
             Box(T value) {}\n\
         }\n\
         class Use {\n\
             void m() {\n\
                 Object a = Box<String>::new;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let box_id = resolve_class(ctx.db, "", "Box");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let box_str_ty = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );

    // Unsolved SAM return `Function<String, R>` -> shortcut returns `(String) -> Box<String>`.
    let unsolved_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_sam)));
    let res = invoke_combine(&mut ctx, mref);
    ctx.pop_expected();

    let (recv, params, ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res));
    assert!(recv.is_none());
    assert_eq!(params.len(), 1);
    assert_eq!(applied_base(ctx.db, params[0]), Some(str_id));
    assert_eq!(applied_base(ctx.db, ret), Some(box_id));
    let ret_args = applied_args(ctx.db, ret).expect("Box<String> args");
    assert_eq!(ret_args.len(), 1);
    assert!(matches!(
        ret_args[0],
        TypeArg::Invariant(arg) if applied_base(ctx.db, arg) == Some(str_id)
    ));
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(mref),
        Some(&Some((box_id, 0)))
    );
    assert!(
        ctx.in_progress
            .type_ref_resolutions
            .contains_key(&TypeRefSource::ConstructorReference { expr: mref })
    );

    // Solved SAM return `Function<String, Box<String>>` -> echoes SAM type instead of shortcut.
    let solved_sam = applied_ty(
        ctx.db,
        func_id,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(box_str_ty)],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(solved_sam)));
    let res_solved = invoke_combine(&mut ctx, mref);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_solved), solved_sam);
}

#[test]
fn infer_method_ref_combine_raw_generic_constructor_ref_infers_class_args_from_sam_params() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {\n\
             Box(T value) {}\n\
         }\n\
         class EmptyBox<T> {\n\
             EmptyBox() {}\n\
         }\n\
         class Use {\n\
             void m() {\n\
                 Object a = Box::new;\n\
                 Object b = EmptyBox::new;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);

    let box_id = resolve_class(ctx.db, "", "Box");
    let empty_box_id = resolve_class(ctx.db, "", "EmptyBox");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let supplier_id = resolve_class(ctx.db, "java.util.function", "Supplier");
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let raw_box = applied_ty(ctx.db, box_id, &[], Nullability::Unknown);
    let raw_empty_box = applied_ty(ctx.db, empty_box_id, &[], Nullability::Unknown);

    bind_type_qualifier(&mut ctx, refs[0], box_id, raw_box);
    bind_type_qualifier(&mut ctx, refs[1], empty_box_id, raw_empty_box);

    // Raw `Box::new` against `Function<String, R>` infers `T = String` -> `(String) -> Box<String>`.
    ctx.record_lowering_facts = true;
    let fn_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 1)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_sam)));
    let res_box = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();

    let (_, params, ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_box));
    assert_eq!(params.len(), 1);
    assert_eq!(applied_base(ctx.db, params[0]), Some(str_id));
    assert_eq!(applied_base(ctx.db, ret), Some(box_id));
    let box_args = applied_args(ctx.db, ret).expect("inferred Box<String> args");
    assert_eq!(box_args.len(), 1);
    assert!(matches!(
        box_args[0],
        TypeArg::Invariant(arg) if applied_base(ctx.db, arg) == Some(str_id)
    ));
    let intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[0])
        .expect("selected raw constructor ref must record intrinsic signature");
    let (_, i_params, i_ret, _) = expect_fn_sig(ctx.db, intrinsic);
    assert_eq!(i_params.len(), 1);
    assert_eq!(applied_base(ctx.db, i_ret), Some(box_id));

    // Raw `EmptyBox::new` (no-arg ctor) leaves `T` uninformed -> ret has Error -> echoes SAM!
    let sup_sam = applied_ty(
        ctx.db,
        supplier_id,
        &[TypeArg::Invariant(unsolved_var(ctx.db, 2))],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(sup_sam)));
    let res_empty = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_empty), sup_sam);
}

#[test]
fn infer_method_ref_combine_handles_non_generic_vararg_generic_ctor_and_default_ctor() {
    let (mut db, sf) = TestDb::single_java(
        "class Pair {\n\
             Pair(String a, int b) {}\n\
         }\n\
         class Bag {\n\
             Bag(String... items) {}\n\
         }\n\
         class GenCtor {\n\
             <U> GenCtor(U value) {}\n\
         }\n\
         class Plain {}\n\
         class Use {\n\
             void m() {\n\
                 Object a = Pair::new;\n\
                 Object b = Bag::new;\n\
                 Object c = GenCtor::new;\n\
                 Object d = Plain::new;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 4, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 4);

    let pair_id = resolve_class(ctx.db, "", "Pair");
    let bag_id = resolve_class(ctx.db, "", "Bag");
    let gen_id = resolve_class(ctx.db, "", "GenCtor");
    let plain_id = resolve_class(ctx.db, "", "Plain");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let integer_id = resolve_class(ctx.db, "java.lang", "Integer");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let bifunc_id = resolve_class(ctx.db, "java.util.function", "BiFunction");
    let supplier_id = resolve_class(ctx.db, "java.util.function", "Supplier");

    let pair_ty = applied_ty(ctx.db, pair_id, &[], Nullability::Unknown);
    let bag_ty = applied_ty(ctx.db, bag_id, &[], Nullability::Unknown);
    let gen_ty = applied_ty(ctx.db, gen_id, &[], Nullability::Unknown);
    let plain_ty = applied_ty(ctx.db, plain_id, &[], Nullability::Unknown);
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let integer_ty = applied_ty(ctx.db, integer_id, &[], Nullability::Unknown);
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);

    bind_type_qualifier(&mut ctx, refs[0], pair_id, pair_ty);
    bind_type_qualifier(&mut ctx, refs[1], bag_id, bag_ty);
    bind_type_qualifier(&mut ctx, refs[2], gen_id, gen_ty);
    bind_type_qualifier(&mut ctx, refs[3], plain_id, plain_ty);

    // 1. Non-generic constructor `Pair(String, int)` against unsolved `BiFunction<String, Integer, R>`.
    let pair_sam = applied_ty(
        ctx.db,
        bifunc_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(integer_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(pair_sam)));
    let res_pair = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    let (_, pair_params, pair_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_pair));
    assert_eq!(pair_params.len(), 2);
    assert_eq!(applied_base(ctx.db, pair_params[0]), Some(str_id));
    assert_eq!(pair_params[1], int_ty);
    assert_eq!(applied_base(ctx.db, pair_ret), Some(pair_id));

    // 2a. Vararg constructor `Bag(String...)` with 2 SAM args -> expands to `(String, String) -> Bag`.
    let bag_bi_sam = applied_ty(
        ctx.db,
        bifunc_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 1)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(bag_bi_sam)));
    let res_bag2 = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, bag2_params, bag2_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_bag2));
    assert_eq!(bag2_params, vec![str_ty, str_ty]);
    assert_eq!(applied_base(ctx.db, bag2_ret), Some(bag_id));

    // 2b. Vararg constructor `Bag(String...)` with 1 `String` arg (`vararg_takes_element == true`).
    let bag_elem_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 2)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(bag_elem_sam)));
    let res_bag_elem = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, elem_params, elem_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_bag_elem));
    assert_eq!(elem_params, vec![str_ty]);
    assert_eq!(applied_base(ctx.db, elem_ret), Some(bag_id));

    // 2c. Vararg constructor `Bag(String...)` with 1 `String[]` arg (fixed-arity array match).
    let str_arr = array_ty(ctx.db, str_ty);
    let bag_arr_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_arr),
            TypeArg::Invariant(unsolved_var(ctx.db, 3)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(bag_arr_sam)));
    let res_bag_arr = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, arr_params, arr_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_bag_arr));
    assert_eq!(arr_params.len(), 1);
    assert!(matches!(arr_params[0].kind(ctx.db), TypeKind::Array(_)));
    assert_eq!(applied_base(ctx.db, arr_ret), Some(bag_id));

    // 3. Constructor declaring its own `<U>` -> `constructor_ref_signature` returns None -> echoes SAM.
    let gen_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 4)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(gen_sam)));
    let res_gen = invoke_combine(&mut ctx, refs[2]);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_gen), gen_sam);

    // 4a. Default constructor (no explicit decl) against solved `Supplier<Plain>` echoes SAM.
    let plain_solved = applied_ty(
        ctx.db,
        supplier_id,
        &[TypeArg::Invariant(plain_ty)],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(plain_solved)));
    let res_plain_solved = invoke_combine(&mut ctx, refs[3]);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_plain_solved), plain_solved);
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(refs[3])
            .is_none()
    );

    // 4b. Default constructor against unsolved `Supplier<R>` falls through to `() -> Plain`.
    let plain_unsolved = applied_ty(
        ctx.db,
        supplier_id,
        &[TypeArg::Invariant(unsolved_var(ctx.db, 5))],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(plain_unsolved)));
    let res_plain_unsolved = invoke_combine(&mut ctx, refs[3]);
    ctx.pop_expected();
    let (_, plain_params, plain_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&res_plain_unsolved));
    assert!(plain_params.is_empty());
    assert_eq!(applied_base(ctx.db, plain_ret), Some(plain_id));
}

// ── Bound, unbound, and static method references against SAM targets ───────

#[test]
fn infer_method_ref_combine_bound_method_refs_echo_solved_sam_and_solve_unsolved_sam() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {\n\
             T get() { return null; }\n\
         }\n\
         class Use {\n\
             void m(String s, Box<String> box) {\n\
                 Object a = s::length;\n\
                 Object b = box::get;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);

    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let integer_id = resolve_class(ctx.db, "java.lang", "Integer");
    let box_id = resolve_class(ctx.db, "", "Box");
    let supplier_id = resolve_class(ctx.db, "java.util.function", "Supplier");

    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let integer_ty = applied_ty(ctx.db, integer_id, &[], Nullability::Unknown);
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);
    let box_str = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );

    bind_value_receiver(&mut ctx, refs[0], str_ty);
    bind_value_receiver(&mut ctx, refs[1], box_str);
    ctx.record_lowering_facts = true;

    // Bound `s::length` against solved `Supplier<Integer>`: echoes SAM and records intrinsic `() -> int`.
    let solved_sup_int = applied_ty(
        ctx.db,
        supplier_id,
        &[TypeArg::Invariant(integer_ty)],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(solved_sup_int)));
    let res_s_solved = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_s_solved), solved_sup_int);
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(refs[0])
            .is_some()
    );
    assert!(
        !ctx.in_progress
            .raw_method_ref_qualifiers
            .contains_key(&refs[0])
    );
    let s_intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[0])
        .expect("bound s::length must record intrinsic signature");
    let (_, si_params, si_ret, _) = expect_fn_sig(ctx.db, s_intrinsic);
    assert!(si_params.is_empty());
    assert_eq!(si_ret, int_ty);

    // Bound `s::length` against unsolved `Supplier<R>`: builds real signature `() -> int`.
    let unsolved_sup = applied_ty(
        ctx.db,
        supplier_id,
        &[TypeArg::Invariant(unsolved_var(ctx.db, 0))],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_sup)));
    let res_s_unsolved = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    let (_, su_params, su_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_s_unsolved));
    assert!(su_params.is_empty());
    assert_eq!(su_ret, int_ty);

    // Bound generic `box::get` (`box: Box<String>`) against unsolved `Supplier<R>`: returns `() -> String`.
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_sup)));
    let res_box = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, box_params, box_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_box));
    assert!(box_params.is_empty());
    assert_eq!(applied_base(ctx.db, box_ret), Some(str_id));
    let box_intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[1])
        .expect("bound box::get must record intrinsic signature");
    let (_, bi_params, bi_ret, _) = expect_fn_sig(ctx.db, box_intrinsic);
    assert!(bi_params.is_empty());
    assert_eq!(applied_base(ctx.db, bi_ret), Some(str_id));
}

#[test]
fn infer_method_ref_combine_unbound_and_static_refs_handle_receiver_stripping_and_overload_selection()
 {
    let (mut db, sf) = TestDb::single_java(
        "class Tuple2<A, B> {}\n\
         class Tuple {\n\
             static <A> Tuple2<A, A> of(A a) { return null; }\n\
             static <A, B> Tuple2<A, B> of(A a, B b) { return null; }\n\
             static int doubleIt(int x) { return x; }\n\
         }\n\
         class Use {\n\
             void m() {\n\
                 Object a = String::length;\n\
                 Object b = String::compareTo;\n\
                 Object c = Tuple::doubleIt;\n\
                 Object d = Tuple::of;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 2, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 4);

    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let integer_id = resolve_class(ctx.db, "java.lang", "Integer");
    let tuple_id = resolve_class(ctx.db, "", "Tuple");
    let tuple2_id = resolve_class(ctx.db, "", "Tuple2");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let bifunc_id = resolve_class(ctx.db, "java.util.function", "BiFunction");

    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let integer_ty = applied_ty(ctx.db, integer_id, &[], Nullability::Unknown);
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);
    let tuple_ty = applied_ty(ctx.db, tuple_id, &[], Nullability::Unknown);

    bind_type_qualifier(&mut ctx, refs[0], str_id, str_ty);
    bind_type_qualifier(&mut ctx, refs[1], str_id, str_ty);
    bind_type_qualifier(&mut ctx, refs[2], tuple_id, tuple_ty);
    bind_type_qualifier(&mut ctx, refs[3], tuple_id, tuple_ty);
    ctx.record_lowering_facts = true;

    // 1a. Unbound `String::length` against solved `Function<String, Integer>`: echoes SAM,
    //     records `raw_method_ref_qualifiers = false`, strips unbound receiver from intrinsic sig.
    let solved_fn = applied_ty(
        ctx.db,
        func_id,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(integer_ty)],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(solved_fn)));
    let res_len_solved = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    assert_eq!(expect_resolved(&res_len_solved), solved_fn);
    assert_eq!(
        ctx.in_progress.raw_method_ref_qualifiers.get(&refs[0]),
        Some(&false)
    );
    let len_intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[0])
        .expect("String::length intrinsic signature");
    let (_, li_params, li_ret, _) = expect_fn_sig(ctx.db, len_intrinsic);
    assert!(
        li_params.is_empty(),
        "unbound receiver must be stripped from intrinsic signature"
    );
    assert_eq!(li_ret, int_ty);

    // 1b. Unbound exact `String::length` against `Function<F, Integer>` (unsolved first param,
    //     solved return): `searched.is_some()` triggers by-signature -> `(String) -> int`.
    let unsolved_first_fn = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
            TypeArg::Invariant(integer_ty),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_first_fn)));
    let res_len_unsolved_first = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    let (_, uf_params, uf_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_len_unsolved_first));
    assert_eq!(uf_params.len(), 1);
    assert_eq!(applied_base(ctx.db, uf_params[0]), Some(str_id));
    assert_eq!(uf_ret, int_ty);

    // 2. Unbound `String::compareTo` against unsolved `BiFunction<String, String, R>`:
    //    returns `(String, String) -> int`, while intrinsic strips receiver to `(String) -> int`.
    let cmp_sam = applied_ty(
        ctx.db,
        bifunc_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 1)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(cmp_sam)));
    let res_cmp = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, cmp_params, cmp_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_cmp));
    assert_eq!(cmp_params.len(), 2);
    assert_eq!(applied_base(ctx.db, cmp_params[0]), Some(str_id));
    assert_eq!(applied_base(ctx.db, cmp_params[1]), Some(str_id));
    assert_eq!(cmp_ret, int_ty);
    let cmp_intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[1])
        .expect("String::compareTo intrinsic signature");
    let (_, ci_params, ci_ret, _) = expect_fn_sig(ctx.db, cmp_intrinsic);
    assert_eq!(ci_params.len(), 1);
    assert_eq!(applied_base(ctx.db, ci_params[0]), Some(str_id));
    assert_eq!(ci_ret, int_ty);

    // 3. Static `Tuple::doubleIt` against unsolved `Function<Integer, R>`: keeps full `[int]` params.
    let dbl_sam = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(integer_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 2)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(dbl_sam)));
    let res_dbl = invoke_combine(&mut ctx, refs[2]);
    ctx.pop_expected();
    let (_, dbl_params, dbl_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_dbl));
    assert_eq!(dbl_params, vec![int_ty]);
    assert_eq!(dbl_ret, int_ty);
    let dbl_intrinsic = *ctx
        .intrinsic_signatures
        .get(&refs[2])
        .expect("static Tuple::doubleIt intrinsic signature");
    let (_, di_params, di_ret, _) = expect_fn_sig(ctx.db, dbl_intrinsic);
    assert_eq!(di_params, vec![int_ty]);
    assert_eq!(di_ret, int_ty);

    // 4. Static overloaded generic `Tuple::of` against `BiFunction<String, Integer, R>`:
    //    selects 2-param `of(A, B)` (member index 1) and instantiates `Tuple2<String, Integer>`.
    let of_sam = applied_ty(
        ctx.db,
        bifunc_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(integer_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 3)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(of_sam)));
    let res_of = invoke_combine(&mut ctx, refs[3]);
    ctx.pop_expected();
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(refs[3]),
        Some(&Some((tuple_id, 1)))
    );
    let (_, of_params, of_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_of));
    assert_eq!(of_params.len(), 2);
    assert_eq!(applied_base(ctx.db, of_ret), Some(tuple2_id));
    let of_args = applied_args(ctx.db, of_ret).expect("Tuple2<String, Integer> args");
    assert_eq!(of_args.len(), 2);
    assert!(matches!(
        of_args[0],
        TypeArg::Invariant(a) if applied_base(ctx.db, a) == Some(str_id)
    ));
    assert!(matches!(
        of_args[1],
        TypeArg::Invariant(b) if applied_base(ctx.db, b) == Some(integer_id)
    ));
}
