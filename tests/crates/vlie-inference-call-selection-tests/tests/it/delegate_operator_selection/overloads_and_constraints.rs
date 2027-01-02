// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for overload selection, ambiguity, specificity, and convention calls in
//! `delegate_operator_selection`.

use vlie_inference_call_selection::delegate_operator_selection::lookup_operator;
use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::common::{StubWalk, applied_ty, member_indices_named, resolve_class};

use super::{any_call_expr, base_db, class_ctx, kt_ty};

fn overload_fixture() -> (vlie_salsa::TestDb, vlie_salsa::SourceFile) {
    let mut db = base_db();
    let (sf, _) = db.add_kotlin(
        "package ovl\n\
         open class Animal\n\
         class Dog : Animal()\n\
         interface Left\n\
         interface Right\n\
         class BothSides : Left, Right\n\
         class SameClassOverloads {\n\
             operator fun invoke(x: Animal): Int = 0\n\
             operator fun invoke(x: Dog): String = \"\"\n\
         }\n\
         class SameClassAmbiguous {\n\
             operator fun invoke(x: Left): Int = 0\n\
             operator fun invoke(x: Right): String = \"\"\n\
         }\n\
         interface OpA {\n\
             operator fun invoke(x: Int): String\n\
         }\n\
         interface OpB {\n\
             operator fun invoke(x: Int): Int\n\
         }\n\
         interface OpLeft {\n\
             operator fun invoke(x: Left): String\n\
         }\n\
         interface OpRight {\n\
             operator fun invoke(x: Right): Int\n\
         }\n\
         class Iter {\n\
             operator fun hasNext(): Boolean = false\n\
             operator fun next(): String = \"\"\n\
         }\n\
         class Range {\n\
             operator fun iterator(): Iter = Iter()\n\
         }\n\
         class PairData {\n\
             operator fun component1(): Int = 1\n\
             operator fun component2(): String = \"\"\n\
         }\n\
         class Host {\n\
             fun test(a: Any) {\n\
                 a.toString()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

#[test]
fn member_overload_selection_picks_most_specific_and_handles_same_class_ties() {
    let (db, sf) = overload_fixture();
    let ctx = class_ctx(&db, sf, "ovl", "Host", "test");
    let at = any_call_expr(&ctx);
    let animal = kt_ty(&db, "ovl", "Animal", Nullability::NotNull);
    let dog = kt_ty(&db, "ovl", "Dog", Nullability::NotNull);
    let int_ty = kt_ty(&db, "kotlin", "Int", Nullability::NotNull);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let bool_ty = kt_ty(&db, "kotlin", "Boolean", Nullability::NotNull);

    let same_tid = resolve_class(db.db(), "ovl", "SameClassOverloads");
    let same_ty = applied_ty(db.db(), same_tid, &[], Nullability::NotNull);

    // Passing `Dog` prefers `invoke(Dog): String` over `invoke(Animal): Int`.
    let OperatorLookup::Found(ret_dog, funcs_dog, unmarked_dog, pairs_dog) =
        lookup_operator::<StubWalk>(&ctx, at, same_ty, "invoke", &[dog])
    else {
        panic!("expected Found for invoke(Dog)");
    };
    assert_eq!(ret_dog, InferTy::Resolved(str_ty));
    assert_eq!(funcs_dog.len(), 1);
    assert!(!unmarked_dog);
    assert_eq!(pairs_dog, vec![(dog, dog)]);

    // Passing `Animal` matches only `invoke(Animal): Int`.
    let OperatorLookup::Found(ret_an, funcs_an, _, pairs_an) =
        lookup_operator::<StubWalk>(&ctx, at, same_ty, "invoke", &[animal])
    else {
        panic!("expected Found for invoke(Animal)");
    };
    assert_eq!(ret_an, InferTy::Resolved(int_ty));
    assert_eq!(funcs_an.len(), 1);
    assert_eq!(pairs_an, vec![(animal, animal)]);

    // Passing `Boolean` matches NEITHER overload (`selected` empty -> falls back to `candidates`).
    let OperatorLookup::Found(_, funcs_none, unmarked_none, pairs_none) =
        lookup_operator::<StubWalk>(&ctx, at, same_ty, "invoke", &[bool_ty])
    else {
        panic!("expected recovery Found when neither same-class overload applies");
    };
    assert!(funcs_none.is_empty());
    assert!(!unmarked_none);
    assert!(pairs_none.is_empty());

    // Two equally specific overloads on the SAME declaring class are NOT Ambiguous:
    // returns Found with both functions and empty pairs (`selected.len() == 2`).
    let amb_tid = resolve_class(db.db(), "ovl", "SameClassAmbiguous");
    let amb_ty = applied_ty(db.db(), amb_tid, &[], Nullability::NotNull);
    let both_sides = kt_ty(&db, "ovl", "BothSides", Nullability::NotNull);
    let OperatorLookup::Found(_, funcs_tie, unmarked_tie, pairs_tie) =
        lookup_operator::<StubWalk>(&ctx, at, amb_ty, "invoke", &[both_sides])
    else {
        panic!("expected Found for same-class tie");
    };
    assert_eq!(
        funcs_tie.len(),
        member_indices_named(db.db(), amb_tid, "invoke").len()
    );
    assert_eq!(funcs_tie.len(), 2);
    assert!(!unmarked_tie);
    assert!(pairs_tie.is_empty());
}

#[test]
fn member_overloads_across_different_declaring_types_report_ambiguous() {
    let (db, sf) = overload_fixture();
    let ctx = class_ctx(&db, sf, "ovl", "Host", "test");
    let at = any_call_expr(&ctx);
    let int_ty = kt_ty(&db, "kotlin", "Int", Nullability::NotNull);
    let bool_ty = kt_ty(&db, "kotlin", "Boolean", Nullability::NotNull);
    let both_sides = kt_ty(&db, "ovl", "BothSides", Nullability::NotNull);

    // Intersection `OpLeft & OpRight` with non-matching `Boolean`: fallback pool spans `OpLeft` and `OpRight` -> Ambiguous.
    let op_l = kt_ty(&db, "ovl", "OpLeft", Nullability::NotNull);
    let op_r = kt_ty(&db, "ovl", "OpRight", Nullability::NotNull);
    let inter_lr = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([op_l, op_r])),
        Nullability::NotNull,
    );
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, inter_lr, "invoke", &[bool_ty]),
        OperatorLookup::Ambiguous
    ));
    let _ = int_ty;

    // Intersection `OpLeft & OpRight` with `BothSides` -> both apply, different declaring types -> Ambiguous.
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, inter_lr, "invoke", &[both_sides]),
        OperatorLookup::Ambiguous
    ));

    // Intersection `OpLeft & OpRight` with `Left` -> only `OpLeft` applies -> Found!
    let left_ty = kt_ty(&db, "ovl", "Left", Nullability::NotNull);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let OperatorLookup::Found(ret_l, funcs_l, unmarked_l, pairs_l) =
        lookup_operator::<StubWalk>(&ctx, at, inter_lr, "invoke", &[left_ty])
    else {
        panic!("expected Found when only OpLeft applies");
    };
    assert_eq!(ret_l, InferTy::Resolved(str_ty));
    assert_eq!(funcs_l.len(), 1);
    assert!(!unmarked_l);
    assert_eq!(pairs_l, vec![(left_ty, left_ty)]);
}

#[test]
fn extension_overloads_prefer_more_specific_receiver_and_report_ambiguity() {
    let mut db = base_db();
    let (sf, _) = db.add_kotlin(
        "package exovl\n\
         open class Base\n\
         class Sub : Base()\n\
         interface I1\n\
         interface I2\n\
         class Both : I1, I2\n\
         operator fun Base.component1(): Int = 0\n\
         operator fun Sub.component1(): String = \"\"\n\
         operator fun I1.component2(): Int = 0\n\
         operator fun I2.component2(): String = \"\"\n\
         class Host {\n\
             fun test(a: Any) {\n\
                 a.toString()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let ctx = class_ctx(&db, sf, "exovl", "Host", "test");
    let at = any_call_expr(&ctx);
    let sub_ty = kt_ty(&db, "exovl", "Sub", Nullability::NotNull);
    let both_ty = kt_ty(&db, "exovl", "Both", Nullability::NotNull);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);

    // `Sub.component1` is strictly more specific than `Base.component1`.
    let OperatorLookup::Found(ret_sub, funcs_sub, unmarked_sub, pairs_sub) =
        lookup_operator::<StubWalk>(&ctx, at, sub_ty, "component1", &[])
    else {
        panic!("expected Sub.component1 to win over Base.component1");
    };
    assert_eq!(ret_sub, InferTy::Resolved(str_ty));
    assert_eq!(funcs_sub.len(), 1);
    assert!(!unmarked_sub);
    assert_eq!(pairs_sub, vec![(sub_ty, sub_ty)]);

    // `I1.component2` and `I2.component2` on `Both`: neither receiver is a subtype of the other -> Ambiguous.
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, both_ty, "component2", &[]),
        OperatorLookup::Ambiguous
    ));
}

#[test]
fn extension_overloads_select_by_argument_types_and_recover_when_none_takes() {
    let mut db = base_db();
    let (sf, _) = db.add_kotlin(
        "package exargs\n\
         class Recv\n\
         operator fun Recv.invoke(x: Int): String = \"\"\n\
         operator fun Recv.invoke(x: String): Int = 0\n\
         class Host {\n\
             fun test(a: Any) {\n\
                 a.toString()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let ctx = class_ctx(&db, sf, "exargs", "Host", "test");
    let at = any_call_expr(&ctx);
    let recv = kt_ty(&db, "exargs", "Recv", Nullability::NotNull);
    let int_ty = kt_ty(&db, "kotlin", "Int", Nullability::NotNull);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let bool_ty = kt_ty(&db, "kotlin", "Boolean", Nullability::NotNull);

    // Argument `Int` selects `Recv.invoke(Int): String`.
    let OperatorLookup::Found(ret_i, funcs_i, unmarked_i, pairs_i) =
        lookup_operator::<StubWalk>(&ctx, at, recv, "invoke", &[int_ty])
    else {
        panic!("expected Found for Recv.invoke(Int)");
    };
    assert_eq!(ret_i, InferTy::Resolved(str_ty));
    assert_eq!(funcs_i.len(), 1);
    assert!(!unmarked_i);
    assert_eq!(pairs_i, vec![(recv, recv), (int_ty, int_ty)]);

    // Argument `String` selects `Recv.invoke(String): Int`.
    let OperatorLookup::Found(ret_s, funcs_s, _, pairs_s) =
        lookup_operator::<StubWalk>(&ctx, at, recv, "invoke", &[str_ty])
    else {
        panic!("expected Found for Recv.invoke(String)");
    };
    assert_eq!(ret_s, InferTy::Resolved(int_ty));
    assert_eq!(funcs_s.len(), 1);
    assert_eq!(pairs_s, vec![(recv, recv), (str_ty, str_ty)]);

    // Argument `Boolean` fits neither extension -> `none_takes = true`, recovery Found with empty functions/pairs.
    let OperatorLookup::Found(_, funcs_b, unmarked_b, pairs_b) =
        lookup_operator::<StubWalk>(&ctx, at, recv, "invoke", &[bool_ty])
    else {
        panic!("expected recovery Found when no extension takes Boolean");
    };
    assert!(funcs_b.is_empty());
    assert!(!unmarked_b);
    assert!(pairs_b.is_empty());
}

#[test]
fn for_loop_and_destructuring_conventions_resolve_cleanly() {
    let (db, sf) = overload_fixture();
    let ctx = class_ctx(&db, sf, "ovl", "Host", "test");
    let at = any_call_expr(&ctx);
    let range_ty = kt_ty(&db, "ovl", "Range", Nullability::NotNull);
    let iter_ty = kt_ty(&db, "ovl", "Iter", Nullability::NotNull);
    let bool_ty = kt_ty(&db, "kotlin", "Boolean", Nullability::NotNull);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let int_ty = kt_ty(&db, "kotlin", "Int", Nullability::NotNull);
    let pair_ty = kt_ty(&db, "ovl", "PairData", Nullability::NotNull);

    let OperatorLookup::Found(ret_it, funcs_it, unmarked_it, pairs_it) =
        lookup_operator::<StubWalk>(&ctx, at, range_ty, "iterator", &[])
    else {
        panic!("expected iterator()");
    };
    assert_eq!(ret_it, InferTy::Resolved(iter_ty));
    assert_eq!(funcs_it.len(), 1);
    assert!(!unmarked_it);
    assert!(pairs_it.is_empty());

    let OperatorLookup::Found(ret_hn, _, unmarked_hn, _) =
        lookup_operator::<StubWalk>(&ctx, at, iter_ty, "hasNext", &[])
    else {
        panic!("expected hasNext()");
    };
    assert_eq!(ret_hn, InferTy::Resolved(bool_ty));
    assert!(!unmarked_hn);

    let OperatorLookup::Found(ret_nx, _, unmarked_nx, _) =
        lookup_operator::<StubWalk>(&ctx, at, iter_ty, "next", &[])
    else {
        panic!("expected next()");
    };
    assert_eq!(ret_nx, InferTy::Resolved(str_ty));
    assert!(!unmarked_nx);

    let OperatorLookup::Found(ret_c1, _, unmarked_c1, _) =
        lookup_operator::<StubWalk>(&ctx, at, pair_ty, "component1", &[])
    else {
        panic!("expected component1()");
    };
    assert_eq!(ret_c1, InferTy::Resolved(int_ty));
    assert!(!unmarked_c1);

    let OperatorLookup::Found(ret_c2, _, unmarked_c2, _) =
        lookup_operator::<StubWalk>(&ctx, at, pair_ty, "component2", &[])
    else {
        panic!("expected component2()");
    };
    assert_eq!(ret_c2, InferTy::Resolved(str_ty));
    assert!(!unmarked_c2);
}
