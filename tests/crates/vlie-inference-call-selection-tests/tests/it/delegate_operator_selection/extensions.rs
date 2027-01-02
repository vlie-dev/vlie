// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for extension-based `lookup_operator` paths (top-level, member, and local).

use vlie_inference_call_selection::delegate_operator_selection::lookup_operator;
use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;
use vlie_type_model::{InferTy, Nullability, TypeArg};

use crate::common::{StubWalk, applied_ty, fn_ty, member_index_named, resolve_class};

use super::{any_call_expr, base_db, class_ctx, kprop_star, kt_ty};

fn ext_fixture() -> (vlie_salsa::TestDb, vlie_salsa::SourceFile) {
    let mut db = base_db();
    let (sf, _) = db.add_kotlin(
        "package dext\n\
         import kotlin.reflect.KProperty\n\
         class MarkedExtTarget\n\
         operator fun MarkedExtTarget.getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         class UnmarkedExtTarget\n\
         fun UnmarkedExtTarget.getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         class BothExtTarget\n\
         fun BothExtTarget.getValue(thisRef: Any?, prop: KProperty<*>): Int = 0\n\
         operator fun BothExtTarget.getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         class MemberVsOpExt {\n\
             fun getValue(thisRef: Any?, prop: KProperty<*>): Int = 0\n\
         }\n\
         operator fun MemberVsOpExt.getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         class MemberVsPlainExt {\n\
             fun getValue(thisRef: Any?, prop: KProperty<*>): Int = 0\n\
         }\n\
         fun MemberVsPlainExt.getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         class NullableOkTarget\n\
         operator fun NullableOkTarget?.getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         class WrongArityExtTarget\n\
         operator fun WrongArityExtTarget.getValue(thisRef: Any?): String = \"\"\n\
         class LoneUnrelated\n\
         class Box<T>(val v: T)\n\
         operator fun <T> Box<T>.getValue(thisRef: Any?, prop: KProperty<*>): T = v\n\
         operator fun <T> Box<T>.setValue(thisRef: Any?, prop: KProperty<*>, value: T) {}\n\
         class LocalTarget\n\
         class Host {\n\
             fun test(a: Any) {\n\
                 a.toString()\n\
             }\n\
             fun testLocal(getValue: Any) {\n\
                 getValue.toString()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

#[test]
fn top_level_operator_and_unmarked_extensions_and_precedence() {
    let (db, sf) = ext_fixture();
    let ctx = class_ctx(&db, sf, "dext", "Host", "test");
    let at = any_call_expr(&ctx);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let int_ty = kt_ty(&db, "kotlin", "Int", Nullability::NotNull);
    let kprop = kprop_star(&db);

    // Top-level operator extension returns Found with facade function and receiver+arg pairs.
    let marked = kt_ty(&db, "dext", "MarkedExtTarget", Nullability::NotNull);
    let OperatorLookup::Found(ret, funcs, unmarked, pairs) =
        lookup_operator::<StubWalk>(&ctx, at, marked, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for MarkedExtTarget");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    assert_eq!(funcs.len(), 1);
    assert!(!unmarked);
    assert_eq!(pairs.len(), 3);
    assert_eq!(pairs[0], (marked, marked));
    assert_eq!(pairs[1], (any_q, any_q));

    // Top-level non-operator source extension is ignored by `Candidate::operator_function`,
    // leaving no applicable operator extension (`NoneApplicable` because multiple `getValue` extensions exist).
    let plain = kt_ty(&db, "dext", "UnmarkedExtTarget", Nullability::NotNull);
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, plain, "getValue", &[any_q, kprop]),
        OperatorLookup::NoneApplicable | OperatorLookup::Missing
    ));

    // When both unmarked and operator extensions exist, operator extension wins.
    let both = kt_ty(&db, "dext", "BothExtTarget", Nullability::NotNull);
    let OperatorLookup::Found(ret_b, funcs_b, unmarked_b, pairs_b) =
        lookup_operator::<StubWalk>(&ctx, at, both, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for BothExtTarget");
    };
    assert_eq!(ret_b, InferTy::Resolved(str_ty));
    assert_eq!(funcs_b.len(), 1);
    assert!(!unmarked_b);
    assert_eq!(pairs_b.len(), 3);

    // Operator extension beats an unmarked member of the receiver class.
    let mem_vs_op = kt_ty(&db, "dext", "MemberVsOpExt", Nullability::NotNull);
    let OperatorLookup::Found(ret_m1, _, unmarked_m1, _) =
        lookup_operator::<StubWalk>(&ctx, at, mem_vs_op, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for MemberVsOpExt");
    };
    assert_eq!(ret_m1, InferTy::Resolved(str_ty));
    assert!(!unmarked_m1);

    // Unmarked member beats an unmarked extension.
    let mem_vs_plain = kt_ty(&db, "dext", "MemberVsPlainExt", Nullability::NotNull);
    let OperatorLookup::Found(ret_m2, funcs_m2, unmarked_m2, pairs_m2) =
        lookup_operator::<StubWalk>(&ctx, at, mem_vs_plain, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for MemberVsPlainExt");
    };
    assert_eq!(ret_m2, InferTy::Resolved(int_ty));
    assert!(funcs_m2.is_empty());
    assert!(unmarked_m2);
    assert!(pairs_m2.is_empty());
}

#[test]
fn nullable_receiver_and_arity_and_multiple_unrelated_extensions() {
    let (db, sf) = ext_fixture();
    let ctx = class_ctx(&db, sf, "dext", "Host", "test");
    let at = any_call_expr(&ctx);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let kprop = kprop_star(&db);

    // Nullable receiver with non-null extension -> NoneApplicable (not Missing).
    let marked_q = kt_ty(&db, "dext", "MarkedExtTarget", Nullability::Nullable);
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, marked_q, "getValue", &[any_q, kprop]),
        OperatorLookup::NoneApplicable
    ));

    // Nullable receiver with nullable-receiver extension -> Found.
    let ok_q = kt_ty(&db, "dext", "NullableOkTarget", Nullability::Nullable);
    let OperatorLookup::Found(ret, _, unmarked, pairs) =
        lookup_operator::<StubWalk>(&ctx, at, ok_q, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for NullableOkTarget?");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    assert!(!unmarked);
    assert_eq!(pairs.len(), 3);

    // Extension with wrong arity (1 instead of 2) -> NoneApplicable.
    let wrong = kt_ty(&db, "dext", "WrongArityExtTarget", Nullability::NotNull);
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, wrong, "getValue", &[any_q, kprop]),
        OperatorLookup::NoneApplicable
    ));

    // Multiple unrelated `getValue` extensions exist in scope (`extensions_named > 1`)
    // -> NoneApplicable rather than Missing.
    let unrelated = kt_ty(&db, "dext", "LoneUnrelated", Nullability::NotNull);
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, unrelated, "getValue", &[any_q, kprop]),
        OperatorLookup::NoneApplicable
    ));
}

#[test]
fn single_unrelated_extension_in_scope_returns_missing() {
    let mut db = base_db();
    let (sf, _) = db.add_kotlin(
        "package singleext\n\
         class Other\n\
         class Target\n\
         operator fun Other.component1(): Int = 1\n\
         class Host {\n\
             fun test(a: Any) {\n\
                 a.toString()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let ctx = class_ctx(&db, sf, "singleext", "Host", "test");
    let at = any_call_expr(&ctx);
    let target = kt_ty(&db, "singleext", "Target", Nullability::NotNull);

    // Only one unrelated `component1` extension in scope -> Missing.
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, target, "component1", &[]),
        OperatorLookup::Missing
    ));
}

#[test]
fn generic_extension_substitutes_receiver_type_args_in_result_and_pairs() {
    let (db, sf) = ext_fixture();
    let ctx = class_ctx(&db, sf, "dext", "Host", "test");
    let at = any_call_expr(&ctx);
    let box_tid = resolve_class(db.db(), "dext", "Box");
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let kprop = kprop_star(&db);
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    // `Box<String>.getValue` solves T = String for the return type and pairs.
    let OperatorLookup::Found(ret_g, funcs_g, unmarked_g, pairs_g) =
        lookup_operator::<StubWalk>(&ctx, at, box_str, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for Box<String>.getValue");
    };
    assert_eq!(ret_g, InferTy::Resolved(str_ty));
    assert_eq!(funcs_g.len(), 1);
    assert!(!unmarked_g);
    assert_eq!(pairs_g.len(), 3);
    assert_eq!(pairs_g[0], (box_str, box_str));

    // `Box<String>.setValue` substitutes T = String into the third parameter's formal type.
    let OperatorLookup::Found(_, funcs_s, unmarked_s, pairs_s) =
        lookup_operator::<StubWalk>(&ctx, at, box_str, "setValue", &[any_q, kprop, str_ty])
    else {
        panic!("expected Found for Box<String>.setValue");
    };
    assert_eq!(funcs_s.len(), 1);
    assert!(!unmarked_s);
    assert_eq!(pairs_s.len(), 4);
    assert_eq!(pairs_s[3], (str_ty, str_ty));
}

#[test]
fn local_extension_function_value_handles_matching_and_wrong_arity() {
    let (db, sf) = ext_fixture();
    let mut ctx = class_ctx(&db, sf, "dext", "Host", "testLocal");
    let at = any_call_expr(&ctx);
    let target = kt_ty(&db, "dext", "LocalTarget", Nullability::NotNull);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let kprop = kprop_star(&db);

    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "getValue").then_some(id))
        .expect("getValue binding");

    // Bind `getValue: LocalTarget.(Any?, KProperty<*>) -> String`.
    let local_fn = fn_ty(db.db(), Some(target), &[any_q, kprop], str_ty, false);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(local_fn));

    // Matching arity (2 args) -> Found with candidate=None, functions=[], unmarked=false, pairs=3.
    let OperatorLookup::Found(ret, funcs, unmarked, pairs) =
        lookup_operator::<StubWalk>(&ctx, at, target, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for local extension value");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    assert!(funcs.is_empty());
    assert!(!unmarked);
    assert_eq!(
        pairs,
        vec![(target, target), (any_q, any_q), (kprop, kprop)]
    );

    // Wrong arity (1 arg) -> NoneApplicable.
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, target, "getValue", &[any_q]),
        OperatorLookup::NoneApplicable
    ));
}

#[test]
fn member_extension_records_declaring_class_and_ignores_unmarked_member_extension() {
    let mut db = base_db();
    let (sf, _) = db.add_kotlin(
        "package mext\n\
         class MarkedTarget\n\
         class UnmarkedTarget\n\
         class Holder {\n\
             operator fun MarkedTarget.component1(): String = \"\"\n\
             fun UnmarkedTarget.component1(): String = \"\"\n\
             fun test(a: Any) {\n\
                 a.toString()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let ctx = class_ctx(&db, sf, "mext", "Holder", "test");
    let at = any_call_expr(&ctx);
    let holder_tid = resolve_class(db.db(), "mext", "Holder");
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);

    let marked_target = kt_ty(&db, "mext", "MarkedTarget", Nullability::NotNull);
    let OperatorLookup::Found(ret, funcs, unmarked, pairs) =
        lookup_operator::<StubWalk>(&ctx, at, marked_target, "component1", &[])
    else {
        panic!("expected Found for member extension");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    let comp_idx = member_index_named(db.db(), holder_tid, "component1");
    assert_eq!(funcs, vec![(holder_tid, comp_idx)]);
    assert!(!unmarked);
    assert_eq!(pairs, vec![(marked_target, marked_target)]);

    // Dispatched non-operator member extension is filtered out by `operator_extension`.
    let unmarked_target = kt_ty(&db, "mext", "UnmarkedTarget", Nullability::NotNull);
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, unmarked_target, "component1", &[]),
        OperatorLookup::Missing | OperatorLookup::NoneApplicable
    ));
}
