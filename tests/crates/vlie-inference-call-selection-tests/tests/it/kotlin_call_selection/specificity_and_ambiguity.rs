// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `KotlinSelection` specificity ranking, tie-breaking, generic
//! discrimination (with rollback), dispatch & extension receiver specificity,
//! rank ordering (`varargs`, `omitted_defaults`, `is_generic`, `expect`),
//! equivalent generics, and ambiguity.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_type_model::{InferTy, TypeArg};

use crate::common::{StubWalk, find_all_exprs_sorted, fn_ty, resolve_class};

use super::{
    extension_candidates, kotlin_db, kt_any, kt_applied, kt_flexible, kt_int, kt_long, kt_nullable,
    kt_string, kt_ty, member_candidates, top_level_candidates, top_level_fn_context,
};

#[test]
fn subtype_chain_specificity_is_order_independent() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Base\n\
         open class Mid : Base()\n\
         class Leaf : Mid()\n\
         fun f(x: Any) {}\n\
         fun f(x: Base) {}\n\
         fun f(x: Mid) {}\n\
         fun f(x: Leaf) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let leaf = kt_ty(d, "app", "Leaf");

    let cands = top_level_candidates(&ctx, sf, "f");
    assert_eq!(cands.len(), 4);
    let leaf_name = cands[3].name.clone();

    // Forward order: Leaf is last in candidate list.
    let sel_fwd = KotlinSelection::among::<StubWalk>(&ctx, cands.clone(), &[leaf], &[]);
    assert_eq!(sel_fwd.applicable().len(), 4);
    assert_eq!(
        sel_fwd.applicable_candidate().expect("leaf").name,
        leaf_name
    );
    assert!(sel_fwd.is_unique(&ctx));
    assert!(!sel_fwd.settles_on_first(&ctx));

    // Reversed order: Leaf is first in candidate list.
    let mut rev = cands;
    rev.reverse();
    let sel_rev = KotlinSelection::among::<StubWalk>(&ctx, rev, &[leaf], &[]);
    assert_eq!(
        sel_rev.applicable_candidate().expect("leaf").name,
        leaf_name
    );
    assert!(sel_rev.is_unique(&ctx));
    assert!(sel_rev.settles_on_first(&ctx));
}

#[test]
fn non_null_beats_nullable_and_rigid_primitive_beats_flexible_platform_primitive() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun opt(s: String?) {}\n\
         fun opt(s: String) {}\n\
         fun num(n: Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);
    let flex_int = kt_flexible(d, "kotlin", "Int");

    // Non-null String beats nullable String?.
    let opt_cands = top_level_candidates(&ctx, sf, "opt");
    let non_null_name = opt_cands[1].name.clone();
    let sel_opt = KotlinSelection::among::<StubWalk>(&ctx, opt_cands, &[str_ty], &[]);
    assert_eq!(sel_opt.applicable().len(), 2);
    assert_eq!(
        sel_opt.applicable_candidate().expect("non-null").name,
        non_null_name
    );
    assert!(sel_opt.is_unique(&ctx));

    // Rigid non-null Int beats flexible Int! (platform primitive specificity rule).
    let int_cand = top_level_candidates(&ctx, sf, "num").pop().expect("num");
    let int_name = int_cand.name.clone();
    let mut flex_cand = int_cand.clone();
    flex_cand.name = vlie_name_resolution::ResolvedName::Error;
    flex_cand.params = vec![flex_int];

    let sel_prim =
        KotlinSelection::among::<StubWalk>(&ctx, vec![flex_cand, int_cand], &[int_ty], &[]);
    assert_eq!(sel_prim.applicable().len(), 2);
    assert_eq!(sel_prim.applicable_candidate().expect("int").name, int_name);
    assert!(sel_prim.is_unique(&ctx));
}

#[test]
fn multi_parameter_dominance_vs_crossover_ambiguity() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun dom(a: Any, b: Any) {}\n\
         fun dom(a: String, b: String) {}\n\
         fun cross(a: String, b: Any) {}\n\
         fun cross(a: Any, b: String) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);

    let dom_cands = top_level_candidates(&ctx, sf, "dom");
    let specific_name = dom_cands[1].name.clone();
    let sel_dom = KotlinSelection::among::<StubWalk>(&ctx, dom_cands, &[str_ty, str_ty], &[]);
    assert_eq!(
        sel_dom.applicable_candidate().expect("dom").name,
        specific_name
    );
    assert!(sel_dom.is_unique(&ctx));

    // Crossover `(String, Any)` vs `(Any, String)` has no winner and is ambiguous.
    let cross_cands = top_level_candidates(&ctx, sf, "cross");
    let sel_cross = KotlinSelection::among::<StubWalk>(&ctx, cross_cands, &[str_ty, str_ty], &[]);
    assert_eq!(sel_cross.applicable().len(), 2);
    assert!(!sel_cross.is_unique(&ctx));
    assert!(!sel_cross.settles_on_first(&ctx));
}

#[test]
fn rank_tie_breakers_non_vararg_fewer_defaults_non_generic_and_non_expect() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun varTest(vararg xs: Int) {}\n\
         fun varTest(x: Int) {}\n\
         fun defTest(x: Int, y: Int = 1, z: Int = 2) {}\n\
         fun defTest(x: Int, y: Int = 1) {}\n\
         fun defTest(x: Int) {}\n\
         fun <T> genTest(x: T) {}\n\
         fun genTest(x: String) {}\n\
         expect fun expTest(x: Int)\n\
         fun expTest(x: Int) {}\n\
         fun caller() {\n\
             varTest(1)\n\
             defTest(1)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);

    // 1. Non-vararg beats vararg.
    let (var_call, var_args) = super::find_call(&ctx, "varTest");
    let var_cands = top_level_candidates(&ctx, sf, "varTest");
    let non_var_name = var_cands[1].name.clone();
    let sel_var = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        var_cands,
        var_call,
        &[InferTy::Resolved(int_ty)],
        &var_args,
        &[],
    );
    assert_eq!(sel_var.applicable().len(), 2);
    assert_eq!(
        sel_var.applicable_candidate().expect("non-vararg").name,
        non_var_name
    );
    assert!(sel_var.is_unique(&ctx));

    // 2. Fewer omitted defaults wins: 0 omitted beats 1 omitted beats 2 omitted!
    let (def_call, def_args) = super::find_call(&ctx, "defTest");
    let def_cands = top_level_candidates(&ctx, sf, "defTest");
    let zero_def_name = def_cands[2].name.clone();
    let one_def_name = def_cands[1].name.clone();
    let sel_def_all = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        def_cands.clone(),
        def_call,
        &[InferTy::Resolved(int_ty)],
        &def_args,
        &[],
    );
    assert_eq!(sel_def_all.applicable().len(), 3);
    assert_eq!(
        sel_def_all.applicable_candidate().expect("0 omitted").name,
        zero_def_name
    );
    assert!(sel_def_all.is_unique(&ctx));

    // Between 2 omitted and 1 omitted, 1 omitted wins!
    let sel_def_1_vs_2 = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        vec![def_cands[0].clone(), def_cands[1].clone()],
        def_call,
        &[InferTy::Resolved(int_ty)],
        &def_args,
        &[],
    );
    assert_eq!(sel_def_1_vs_2.applicable().len(), 2);
    assert_eq!(
        sel_def_1_vs_2
            .applicable_candidate()
            .expect("1 omitted")
            .name,
        one_def_name
    );
    assert!(sel_def_1_vs_2.is_unique(&ctx));

    // 3. Non-generic beats generic.
    let gen_cands = top_level_candidates(&ctx, sf, "genTest");
    let non_gen_name = gen_cands[1].name.clone();
    let sel_gen = KotlinSelection::among::<StubWalk>(&ctx, gen_cands, &[str_ty], &[]);
    assert_eq!(sel_gen.applicable().len(), 2);
    assert_eq!(
        sel_gen.applicable_candidate().expect("non-generic").name,
        non_gen_name
    );
    assert!(sel_gen.is_unique(&ctx));

    // 4. Non-expect beats expect on identical parameters!
    let exp_cands = top_level_candidates(&ctx, sf, "expTest");
    let non_exp_name = exp_cands[1].name.clone();
    let sel_exp = KotlinSelection::among::<StubWalk>(&ctx, exp_cands, &[int_ty], &[]);
    assert_eq!(sel_exp.applicable().len(), 2);
    assert_eq!(
        sel_exp.applicable_candidate().expect("non-expect").name,
        non_exp_name
    );
    assert!(sel_exp.is_unique(&ctx));
}

#[test]
fn rank_lexicographic_order_non_vararg_with_default_beats_vararg_without_default() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun lex(vararg xs: Int) {}\n\
         fun lex(x: Int, y: Int = 0) {}\n\
         fun caller() { lex(1) }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let (call_id, args) = super::find_call(&ctx, "lex");

    let cands = top_level_candidates(&ctx, sf, "lex");
    let default_name = cands[1].name.clone();
    let sel = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        cands,
        call_id,
        &[InferTy::Resolved(int_ty)],
        &args,
        &[],
    );
    // rank tuple: (false, 1, false, false) < (true, 0, false, false).
    assert_eq!(sel.applicable().len(), 2);
    assert_eq!(
        sel.applicable_candidate().expect("non-vararg").name,
        default_name
    );
    assert!(sel.is_unique(&ctx));
}

#[test]
fn discriminate_generics_picks_unique_non_generic_and_rolls_back_when_non_generic_is_ambiguous() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun <T> disc(a: T, b: String) {}\n\
         fun <T> disc(a: String, b: T) {}\n\
         fun disc(a: Any, b: Any) {}\n\
         fun <T> rollback(a: T, b: T) {}\n\
         fun rollback(a: String, b: Any) {}\n\
         fun rollback(a: Any, b: String) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_ty = kt_string(d);

    // 1. Two incomparable generic overloads (`<T>(T, String)` vs `<T>(String, T)`) plus one
    // non-generic `disc(Any, Any)`: initially not unique; `discriminate_generics` narrows to
    // `[disc(Any, Any)]` which IS unique and returns it!
    let disc_cands = top_level_candidates(&ctx, sf, "disc");
    let non_gen_name = disc_cands[2].name.clone();
    let sel_disc = KotlinSelection::among::<StubWalk>(&ctx, disc_cands, &[str_ty, str_ty], &[]);
    assert_eq!(sel_disc.applicable().len(), 1);
    assert_eq!(
        sel_disc.applicable_candidate().expect("non-generic").name,
        non_gen_name
    );
    assert!(sel_disc.is_unique(&ctx));

    // 2. One generic overload plus TWO ambiguous non-generic overloads: restricting to non-generic
    // is STILL not unique, so `discriminate_generics` rolls back and restores all 3 applicable!
    let rb_cands = top_level_candidates(&ctx, sf, "rollback");
    let sel_rb = KotlinSelection::among::<StubWalk>(&ctx, rb_cands, &[str_ty, str_ty], &[]);
    assert_eq!(sel_rb.applicable().len(), 3);
    assert!(!sel_rb.is_unique(&ctx));
}

#[test]
fn dispatch_receiver_specificity_and_duplicate_resolved_name_deduplication() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Parent {\n\
             open fun ping(x: Int) {}\n\
         }\n\
         class Child : Parent() {\n\
             override fun ping(x: Int) {}\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let parent_tid = resolve_class(d, "app", "Parent");
    let child_tid = resolve_class(d, "app", "Child");

    let parent_cand = member_candidates(&ctx, parent_tid, "ping", None)
        .pop()
        .expect("Parent.ping");
    let child_cand = member_candidates(&ctx, child_tid, "ping", None)
        .pop()
        .expect("Child.ping");
    let child_name = child_cand.name.clone();

    // Child.ping has subtype dispatch receiver Child <: Parent -> Child.ping wins!
    let sel = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![parent_cand, child_cand.clone()],
        &[int_ty],
        &[],
    );
    assert_eq!(sel.applicable().len(), 2);
    assert_eq!(sel.applicable_candidate().expect("child").name, child_name);
    assert!(sel.is_unique(&ctx));

    // Duplicate entries with the exact same ResolvedName are treated as unique in `is_unique`.
    let sel_dup = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![child_cand.clone(), child_cand],
        &[int_ty],
        &[],
    );
    assert_eq!(sel_dup.applicable().len(), 2);
    assert!(sel_dup.is_unique(&ctx));
    assert!(sel_dup.settles_on_first(&ctx));
}

#[test]
fn extension_receiver_specificity_nullability_crossover_and_member_vs_extension_in_same_pool() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Base\n\
         class Sub : Base()\n\
         fun Any.ext(x: Int) {}\n\
         fun Base.ext(x: Int) {}\n\
         fun Sub.ext(x: Int) {}\n\
         fun String?.optExt() {}\n\
         fun String.optExt() {}\n\
         fun Sub.crossExt(x: Any) {}\n\
         fun Base.crossExt(x: Sub) {}\n\
         fun plainFn(x: Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let sub = kt_ty(d, "app", "Sub");
    let str_ty = kt_string(d);
    let int_ty = kt_int(d);

    // 1. Sub.ext beats Base.ext beats Any.ext.
    let ext_cands = extension_candidates(&ctx, sf, "ext", sub);
    let sub_ext_name = ext_cands[2].name.clone();
    let sel_ext = KotlinSelection::among::<StubWalk>(&ctx, ext_cands, &[int_ty], &[]);
    assert_eq!(sel_ext.applicable().len(), 3);
    assert_eq!(
        sel_ext.applicable_candidate().expect("Sub.ext").name,
        sub_ext_name
    );
    assert!(sel_ext.is_unique(&ctx));

    // 2. Non-null String.optExt beats nullable String?.optExt.
    let opt_cands = extension_candidates(&ctx, sf, "optExt", str_ty);
    let nn_ext_name = opt_cands[1].name.clone();
    let sel_opt = KotlinSelection::among::<StubWalk>(&ctx, opt_cands, &[], &[]);
    assert_eq!(sel_opt.applicable().len(), 2);
    assert_eq!(
        sel_opt.applicable_candidate().expect("String.optExt").name,
        nn_ext_name
    );
    assert!(sel_opt.is_unique(&ctx));

    // 3. Crossover between extension receiver and value parameter is ambiguous!
    let cross_cands = extension_candidates(&ctx, sf, "crossExt", sub);
    let sel_cross = KotlinSelection::among::<StubWalk>(&ctx, cross_cands, &[sub], &[]);
    assert_eq!(sel_cross.applicable().len(), 2);
    assert!(!sel_cross.is_unique(&ctx));

    // 4. Extension candidate vs non-extension candidate in the same pool:
    // `(None, Some(_))` returns false in `at_least_as_specific`, so extension wins on equal params.
    let mut mixed = top_level_candidates(&ctx, sf, "plainFn");
    let mut ext_one = extension_candidates(&ctx, sf, "ext", sub);
    let chosen_ext = ext_one.remove(2);
    let chosen_ext_name = chosen_ext.name.clone();
    mixed.push(chosen_ext);
    let sel_mixed = KotlinSelection::among::<StubWalk>(&ctx, mixed, &[int_ty], &[]);
    assert_eq!(sel_mixed.applicable().len(), 2);
    assert_eq!(
        sel_mixed
            .applicable_candidate()
            .expect("ext in same pool")
            .name,
        chosen_ext_name
    );
    assert!(sel_mixed.is_unique(&ctx));
}

#[test]
fn generic_extension_and_bounded_generic_specificity_plus_equivalent_generic_ambiguity() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box<T>\n\
         interface Ordered<T>\n\
         class Item : Ordered<Item>\n\
         fun <T> Box<T>.read() {}\n\
         fun <T : Number> Box<T>.read() {}\n\
         fun Box<Int>.readExact() {}\n\
         fun <T> Box<T>.readExact() {}\n\
         fun <T> pickNum(x: T) {}\n\
         fun <T : Number> pickNum(x: T) {}\n\
         fun <T : Ordered<T>> sameA(x: T) {}\n\
         fun <U : Ordered<U>> sameB(x: U) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let item_ty = kt_ty(d, "app", "Item");
    let box_int = kt_applied(d, "app", "Box", &[TypeArg::Invariant(int_ty)]);

    // 1. Bounded generic extension `Box<T : Number>.read()` beats unbounded `Box<T>.read()`.
    let read_cands = extension_candidates(&ctx, sf, "read", box_int);
    let bounded_read_name = read_cands[1].name.clone();
    let sel_read = KotlinSelection::among::<StubWalk>(&ctx, read_cands, &[], &[]);
    assert_eq!(sel_read.applicable().len(), 2);
    assert_eq!(
        sel_read.applicable_candidate().expect("bounded").name,
        bounded_read_name
    );
    assert!(sel_read.is_unique(&ctx));

    // 2. Concrete `Box<Int>.readExact()` beats generic `<T> Box<T>.readExact()`.
    let exact_cands = extension_candidates(&ctx, sf, "readExact", box_int);
    let concrete_name = exact_cands[0].name.clone();
    let sel_exact = KotlinSelection::among::<StubWalk>(&ctx, exact_cands, &[], &[]);
    assert_eq!(sel_exact.applicable().len(), 2);
    assert_eq!(
        sel_exact.applicable_candidate().expect("concrete").name,
        concrete_name
    );
    assert!(sel_exact.is_unique(&ctx));

    // 3. Bounded `<T : Number> pickNum(T)` beats unbounded `<T> pickNum(T)`.
    let num_cands = top_level_candidates(&ctx, sf, "pickNum");
    let bounded_num_name = num_cands[1].name.clone();
    let sel_num = KotlinSelection::among::<StubWalk>(&ctx, num_cands, &[int_ty], &[]);
    assert_eq!(sel_num.applicable().len(), 2);
    assert_eq!(
        sel_num.applicable_candidate().expect("bounded num").name,
        bounded_num_name
    );
    assert!(sel_num.is_unique(&ctx));

    // 4. Two distinct source declarations with equivalent recursive generic bounds
    // `<T : Ordered<T>>` vs `<U : Ordered<U>>`: `equivalent_generic_parameters` is true,
    // `duplicate_library_projection` is false (not bytecode), so selection is ambiguous!
    let mut eq_pool = top_level_candidates(&ctx, sf, "sameA");
    eq_pool.extend(top_level_candidates(&ctx, sf, "sameB"));
    let sel_eq = KotlinSelection::among::<StubWalk>(&ctx, eq_pool, &[item_ty], &[]);
    assert_eq!(sel_eq.applicable().len(), 2);
    assert!(!sel_eq.is_unique(&ctx));
}

#[test]
fn contravariant_function_type_and_covariant_list_specificity() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Base\n\
         class Sub : Base()\n\
         fun takeFn(f: (Sub) -> Any) {}\n\
         fun takeFn(f: (Any) -> Sub) {}\n\
         fun takeList(xs: kotlin.collections.List<Base>) {}\n\
         fun takeList(xs: kotlin.collections.List<Sub>) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let any_ty = kt_any(d);
    let sub = kt_ty(d, "app", "Sub");
    let specific_fn = fn_ty(d, None, &[any_ty], sub, false);
    let list_sub = kt_applied(d, "kotlin.collections", "List", &[TypeArg::Invariant(sub)]);

    // `(Any) -> Sub <: (Sub) -> Any`, so `takeFn((Any) -> Sub)` is more specific.
    let fn_cands = top_level_candidates(&ctx, sf, "takeFn");
    let specific_fn_name = fn_cands[1].name.clone();
    let sel_fn = KotlinSelection::among::<StubWalk>(&ctx, fn_cands, &[specific_fn], &[]);
    assert_eq!(sel_fn.applicable().len(), 2);
    assert_eq!(
        sel_fn.applicable_candidate().expect("fn").name,
        specific_fn_name
    );
    assert!(sel_fn.is_unique(&ctx));

    // `List<Sub> <: List<Base>` (covariant E), so `takeList(List<Sub>)` is more specific.
    let list_cands = top_level_candidates(&ctx, sf, "takeList");
    let list_sub_name = list_cands[1].name.clone();
    let sel_list = KotlinSelection::among::<StubWalk>(&ctx, list_cands, &[list_sub], &[]);
    assert_eq!(sel_list.applicable().len(), 2);
    assert_eq!(
        sel_list.applicable_candidate().expect("list sub").name,
        list_sub_name
    );
    assert!(sel_list.is_unique(&ctx));
}

#[test]
fn preferred_number_and_nullable_extension_receiver_with_of_candidates_calls() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun pickNum(x: Long) {}\n\
         fun pickNum(x: Int) {}\n\
         fun String?.greet(x: Int) {}\n\
         fun Any?.greet(x: Int) {}\n\
         fun caller(s: String?) {\n\
             pickNum(1)\n\
             s.greet(1)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_null = kt_nullable(d, "kotlin", "String");
    let int_ty = kt_int(d);
    let long_ty = kt_long(d);

    let pick_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "pickNum"),
    );
    let Expr::Call { args: p_args, .. } = &ctx.bwsm.body.exprs[pick_calls[0]] else {
        unreachable!();
    };
    let num_cands = top_level_candidates(&ctx, sf, "pickNum");
    let int_name = num_cands[1].name.clone();
    let long_name = num_cands[0].name.clone();

    // Passing Int selects pickNum(Int); passing Long selects pickNum(Long).
    let sel_int = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        num_cands.clone(),
        pick_calls[0],
        &[InferTy::Resolved(int_ty)],
        p_args,
        &[],
    );
    assert_eq!(sel_int.applicable_candidate().expect("int").name, int_name);
    assert!(sel_int.is_unique(&ctx));

    // Passing untyped IntegerLiteral(1) matches BOTH Int and Long; `is_preferred_number` picks Int!
    let int_lit = vlie_type_model::Type::new(
        d,
        vlie_type_model::TypeKind::IntegerLiteral(vlie_type_model::IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        vlie_type_model::Nullability::NotNull,
    );
    let sel_lit = KotlinSelection::among::<StubWalk>(&ctx, num_cands.clone(), &[int_lit], &[]);
    assert_eq!(sel_lit.applicable().len(), 2);
    assert_eq!(
        sel_lit.applicable_candidate().expect("preferred int").name,
        int_name
    );
    assert!(sel_lit.is_unique(&ctx));

    let sel_long = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        num_cands,
        pick_calls[0],
        &[InferTy::Resolved(long_ty)],
        p_args,
        &[],
    );
    assert_eq!(
        sel_long.applicable_candidate().expect("long").name,
        long_name
    );
    assert!(sel_long.is_unique(&ctx));

    // Nullable receiver hierarchy: String?.greet beats Any?.greet.
    let (greet_call, greet_args) = super::find_call(&ctx, "greet");
    let greet_cands = extension_candidates(&ctx, sf, "greet", str_null);
    let str_greet_name = greet_cands[0].name.clone();
    let sel_greet = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        greet_cands,
        greet_call,
        &[InferTy::Resolved(int_ty)],
        &greet_args,
        &[],
    );
    assert_eq!(sel_greet.applicable().len(), 2);
    assert_eq!(
        sel_greet.applicable_candidate().expect("String?").name,
        str_greet_name
    );
    assert!(sel_greet.is_unique(&ctx));
}
