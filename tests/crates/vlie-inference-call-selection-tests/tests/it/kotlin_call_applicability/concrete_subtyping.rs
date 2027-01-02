// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for concrete parameter/argument subtype checks, nullability, rigid vs.
//! lenient type parameters, SAM & nominal function conversions, `type_args_fit`,
//! arity, and error recovery in `kotlin_call_applicability`.

use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::state::TypeArgFit;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, TypeArg};

use crate::common::{StubWalk, fn_ty, make_candidate, resolve_class};

use super::{
    class_method_context, error_ty, kotlin_db, kt_any, kt_applied, kt_boolean, kt_flexible, kt_int,
    kt_nothing, kt_null_ty, kt_nullable, kt_number, kt_string, kt_ty, kt_unit, member_candidates,
    top_level_candidates, top_level_fn_context, type_param_ty,
};

#[test]
fn concrete_exact_and_subtype_arguments_apply_while_supertype_is_rejected() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Base\n\
         open class Mid : Base()\n\
         class Leaf : Mid()\n\
         fun acceptMid(x: Mid) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let base = kt_ty(d, "app", "Base");
    let mid = kt_ty(d, "app", "Mid");
    let leaf = kt_ty(d, "app", "Leaf");

    let exact = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "acceptMid"),
        &[mid],
        &[],
    );
    assert_eq!(exact.applicable().len(), 1);
    assert!(exact.is_unique(&ctx));

    let sub = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "acceptMid"),
        &[leaf],
        &[],
    );
    assert_eq!(sub.applicable().len(), 1);

    let sup = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "acceptMid"),
        &[base],
        &[],
    );
    assert!(sup.applicable().is_empty());
}

#[test]
fn interface_implementation_nothing_and_any_subtyping() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         interface Named\n\
         class Person : Named\n\
         class Unrelated\n\
         fun takeNamed(n: Named) {}\n\
         fun takeAny(a: Any) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let person = kt_ty(d, "app", "Person");
    let unrelated = kt_ty(d, "app", "Unrelated");
    let nothing = kt_nothing(d);

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeNamed"),
            &[person],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeNamed"),
            &[unrelated],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeNamed"),
            &[nothing],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeAny"),
            &[person],
            &[],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn nullability_non_null_nullable_null_literal_and_platform_types() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun nonNull(s: String) {}\n\
         fun nullable(s: String?) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let s = kt_string(d);
    let s_null = kt_nullable(d, "kotlin", "String");
    let s_flex = kt_flexible(d, "kotlin", "String");
    let null_val = kt_null_ty(d);

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nonNull"),
            &[s],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nullable"),
            &[s],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nonNull"),
            &[s_null],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nonNull"),
            &[null_val],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nullable"),
            &[s_null],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nullable"),
            &[null_val],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nonNull"),
            &[s_flex],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "nullable"),
            &[s_flex],
            &[],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn rigid_type_params_in_invariant_containers_vs_bare_lenient_type_param() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Holder<T, S> {\n\
             fun takeT(x: T) {}\n\
             fun takeListT(xs: kotlin.collections.MutableList<T>) {}\n\
             fun caller(t: T, s: S, lt: kotlin.collections.MutableList<T>, ls: kotlin.collections.MutableList<S>) {}\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = class_method_context(d, sf, "app", "Holder", "caller");
    let holder_tid = resolve_class(d, "app", "Holder");
    let t_ty = type_param_ty(d, holder_tid, 0, Nullability::NotNull);
    let s_ty = type_param_ty(d, holder_tid, 1, Nullability::NotNull);
    let list_t = kt_applied(
        d,
        "kotlin.collections",
        "MutableList",
        &[TypeArg::Invariant(t_ty)],
    );
    let list_s = kt_applied(
        d,
        "kotlin.collections",
        "MutableList",
        &[TypeArg::Invariant(s_ty)],
    );

    let str_ty = kt_string(d);
    let list_str = kt_applied(
        d,
        "kotlin.collections",
        "MutableList",
        &[TypeArg::Invariant(str_ty)],
    );

    // Invariant container holding a concrete type `String` is rejected for rigid `MutableList<T>`.
    let sel_mismatch = KotlinSelection::among::<StubWalk>(
        &ctx,
        member_candidates(&ctx, holder_tid, "takeListT", None),
        &[list_str],
        &[],
    );
    assert!(sel_mismatch.applicable().is_empty());
    let _ = list_s;

    // Matching MutableList<T> is accepted.
    let sel_match = KotlinSelection::among::<StubWalk>(
        &ctx,
        member_candidates(&ctx, holder_tid, "takeListT", None),
        &[list_t],
        &[],
    );
    assert_eq!(sel_match.applicable().len(), 1);

    // Direct TypeKind::TypeParam argument routes through the lenient checker.
    let sel_bare = KotlinSelection::among::<StubWalk>(
        &ctx,
        member_candidates(&ctx, holder_tid, "takeT", None),
        &[s_ty],
        &[],
    );
    assert_eq!(sel_bare.applicable().len(), 1);
}

#[test]
fn covariant_list_and_contravariant_function_parameter_subtyping() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         open class Animal\n\
         class Cat : Animal()\n\
         fun takeAnimals(xs: kotlin.collections.List<Animal>) {}\n\
         fun takeTransform(f: (Cat) -> Animal) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let animal = kt_ty(d, "app", "Animal");
    let cat = kt_ty(d, "app", "Cat");

    let list_cat = kt_applied(d, "kotlin.collections", "List", &[TypeArg::Invariant(cat)]);
    let list_animal = kt_applied(
        d,
        "kotlin.collections",
        "List",
        &[TypeArg::Invariant(animal)],
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeAnimals"),
            &[list_cat],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeAnimals"),
            &[list_animal],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    let more_general_fn = fn_ty(d, None, &[animal], cat, false);
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeTransform"),
            &[more_general_fn],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    let incompatible_fn = fn_ty(d, None, &[cat], kt_any(d), false);
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeTransform"),
            &[incompatible_fn],
            &[],
        )
        .applicable()
        .is_empty()
    );
}

#[test]
fn type_args_fit_wrong_count_and_outside_bounds_reject_immediately() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun takeInt(x: Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);

    let mut wrong_count = top_level_candidates(&ctx, sf, "takeInt")
        .pop()
        .expect("takeInt candidate");
    wrong_count.type_arg_fit = TypeArgFit::WrongCount;
    assert!(
        KotlinSelection::among::<StubWalk>(&ctx, vec![wrong_count], &[int_ty], &[])
            .applicable()
            .is_empty()
    );

    let mut outside_bounds = top_level_candidates(&ctx, sf, "takeInt")
        .pop()
        .expect("takeInt candidate");
    outside_bounds.type_arg_fit = TypeArgFit::OutsideBounds;
    assert!(
        KotlinSelection::among::<StubWalk>(&ctx, vec![outside_bounds], &[int_ty], &[])
            .applicable()
            .is_empty()
    );
}

#[test]
fn arity_mismatch_and_error_recovery_on_argument_or_parameter() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun pair(a: Int, b: String) {}\n\
         fun takeString(s: String) {}\n\
         fun takeNum(n: Number) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let num_ty = kt_number(d);
    let err = error_ty(d);

    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "pair"),
            &[int_ty],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "pair"),
            &[int_ty, str_ty, int_ty],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeString"),
            &[err],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    let err_param_cand = make_candidate(ResolvedName::Error, "errParam", vec![err], kt_unit(d));
    assert_eq!(
        KotlinSelection::among::<StubWalk>(&ctx, vec![err_param_cand], &[int_ty], &[])
            .applicable()
            .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeNum"),
            &[num_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeNum"),
            &[int_ty],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeNum"),
            &[str_ty],
            &[],
        )
        .applicable()
        .is_empty()
    );
}

#[test]
fn sam_conversion_for_java_runnable_function_and_kotlin_fun_interface() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun interface IntCheck { fun test(x: Int): Boolean }\n\
         interface PlainCheck { fun test(x: Int): Boolean }\n\
         fun runTask(r: java.lang.Runnable) {}\n\
         fun mapStr(f: java.util.function.Function<String, Int>) {}\n\
         fun checkFun(c: IntCheck) {}\n\
         fun checkPlain(c: PlainCheck) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let unit = kt_unit(d);
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let bool_ty = kt_boolean(d);

    let runnable_fn = fn_ty(d, None, &[], unit, false);
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "runTask"),
            &[runnable_fn],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    let str_to_int = fn_ty(d, None, &[str_ty], int_ty, false);
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "mapStr"),
            &[str_to_int],
            &[],
        )
        .applicable()
        .len(),
        1
    );

    let int_to_int = fn_ty(d, None, &[int_ty], int_ty, false);
    // Wrong arity (0 vs 1) and suspend-to-non-suspend SAM are rejected.
    let zero_to_int = fn_ty(d, None, &[], int_ty, false);
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "mapStr"),
            &[zero_to_int],
            &[],
        )
        .applicable()
        .is_empty()
    );
    let suspend_str_to_int = fn_ty(d, None, &[str_ty], int_ty, true);
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "mapStr"),
            &[suspend_str_to_int],
            &[],
        )
        .applicable()
        .is_empty()
    );
    let _ = int_to_int;

    let int_to_bool = fn_ty(d, None, &[int_ty], bool_ty, false);
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "checkFun"),
            &[int_to_bool],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "checkPlain"),
            &[int_to_bool],
            &[],
        )
        .applicable()
        .is_empty()
    );
}

#[test]
fn nominal_function_class_converts_to_sam_and_suspend_sam_targets() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class StrLenFn : kotlin.Function1<String, Int> {\n\
             override fun invoke(p1: String): Int = 0\n\
         }\n\
         class IntToStrFn : kotlin.Function1<Int, String> {\n\
             override fun invoke(p1: Int): String = \"\"\n\
         }\n\
         fun interface StrMapper { fun map(s: String): Int }\n\
         fun interface SuspendStrMapper { suspend fun map(s: String): Int }\n\
         class DirectMapper : StrMapper {\n\
             override fun map(s: String): Int = 0\n\
         }\n\
         fun takeSync(m: StrMapper) {}\n\
         fun takeSuspend(m: SuspendStrMapper) {}\n\
         fun takePlainFn(f: () -> Int) {}\n\
         fun takeSuspendFn(f: suspend () -> Int) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let str_len_fn = kt_ty(d, "app", "StrLenFn");
    let int_to_str_fn = kt_ty(d, "app", "IntToStrFn");
    let direct_mapper = kt_ty(d, "app", "DirectMapper");
    let int_ty = kt_int(d);
    let plain_fn = fn_ty(d, None, &[], int_ty, false);
    let suspend_fn = fn_ty(d, None, &[], int_ty, true);

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeSync"),
            &[str_len_fn],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeSuspend"),
            &[str_len_fn],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeSync"),
            &[direct_mapper],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeSync"),
            &[int_to_str_fn],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeSuspend"),
            &[int_to_str_fn],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takePlainFn"),
            &[suspend_fn],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeSuspendFn"),
            &[plain_fn],
            &[],
        )
        .applicable()
        .is_empty()
    );
}
