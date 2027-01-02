// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `applies` and member-based `lookup_operator` paths.

use vlie_inference_call_selection::delegate_operator_selection::{applies, lookup_operator};
use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::common::{
    StubWalk, applied_ty, make_candidate, make_own_type_params, member_index_named, resolve_class,
};

use super::{any_call_expr, base_db, class_ctx, kprop_star, kt_ty};

fn member_fixture() -> (vlie_salsa::TestDb, vlie_salsa::SourceFile) {
    let mut db = base_db();
    db.add_java(
        "package j;\n\
         public class JavaDelegate {\n\
             public String getValue(Object thisRef, Object prop) { return \"\"; }\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package del\n\
         import kotlin.reflect.KProperty\n\
         open class Base\n\
         class Sub : Base()\n\
         class MarkedDelegate {\n\
             operator fun getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
             operator fun setValue(thisRef: Any?, prop: KProperty<*>, value: String) {}\n\
         }\n\
         class UnmarkedDelegate {\n\
             fun getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         }\n\
         class MixedMemberDelegate {\n\
             fun getValue(thisRef: Any?, prop: KProperty<*>): Int = 0\n\
             operator fun getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         }\n\
         open class SuperOp {\n\
             open operator fun getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         }\n\
         class SubOverride : SuperOp() {\n\
             override fun getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         }\n\
         class WrongArityDelegate {\n\
             operator fun getValue(thisRef: Any?): String = \"\"\n\
         }\n\
         class EmptyDelegate\n\
         class PrivateDelegate {\n\
             private operator fun getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         }\n\
         class GenericMemberDelegate {\n\
             operator fun <T> getValue(thisRef: Any?, prop: KProperty<*>): String = \"\"\n\
         }\n\
         class StrictParamDelegate {\n\
             operator fun invoke(x: Sub): String = \"\"\n\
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
fn applies_checks_exact_subtype_arity_nullability_varargs_and_generics() {
    let (db, sf) = member_fixture();
    let ctx = class_ctx(&db, sf, "del", "Host", "test");
    let host_tid = resolve_class(db.db(), "del", "Host");
    let base_ty = kt_ty(&db, "del", "Base", Nullability::NotNull);
    let base_q = kt_ty(&db, "del", "Base", Nullability::Nullable);
    let sub_ty = kt_ty(&db, "del", "Sub", Nullability::NotNull);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let int_ty = kt_ty(&db, "kotlin", "Int", Nullability::NotNull);

    let cand = make_candidate(
        ResolvedName::Member {
            owner: host_tid,
            member_index: 0,
        },
        "f",
        vec![base_ty],
        str_ty,
    );
    assert!(applies::<StubWalk>(&ctx, &cand, &[base_ty]));
    assert!(applies::<StubWalk>(&ctx, &cand, &[sub_ty]));
    assert!(!applies::<StubWalk>(&ctx, &cand, &[str_ty]));
    assert!(!applies::<StubWalk>(&ctx, &cand, &[base_q]));
    assert!(!applies::<StubWalk>(&ctx, &cand, &[]));
    assert!(!applies::<StubWalk>(&ctx, &cand, &[base_ty, base_ty]));

    // Nullable parameter accepts both non-null and nullable subtypes.
    let cand_nullable = make_candidate(
        ResolvedName::Member {
            owner: host_tid,
            member_index: 0,
        },
        "f",
        vec![base_q],
        str_ty,
    );
    assert!(applies::<StubWalk>(&ctx, &cand_nullable, &[sub_ty]));
    assert!(applies::<StubWalk>(&ctx, &cand_nullable, &[base_q]));
    assert!(!applies::<StubWalk>(&ctx, &cand_nullable, &[int_ty]));

    // Varargs candidate takes 0, 1, or many matching elements.
    let mut cand_vararg = make_candidate(
        ResolvedName::Member {
            owner: host_tid,
            member_index: 0,
        },
        "v",
        vec![int_ty, base_ty],
        str_ty,
    );
    cand_vararg.varargs = true;
    assert!(applies::<StubWalk>(&ctx, &cand_vararg, &[int_ty]));
    assert!(applies::<StubWalk>(&ctx, &cand_vararg, &[int_ty, sub_ty]));
    assert!(applies::<StubWalk>(
        &ctx,
        &cand_vararg,
        &[int_ty, base_ty, sub_ty]
    ));
    assert!(!applies::<StubWalk>(&ctx, &cand_vararg, &[]));
    assert!(!applies::<StubWalk>(&ctx, &cand_vararg, &[int_ty, str_ty]));

    // Generic candidate `<T : Base> f(x: T)` accepts Sub, rejects String.
    let tp_owner = TypeId::new(
        db.db(),
        DeclOrigin::Source(sf.file_id(db.db())),
        FqName::from_segments("del", &["Host", "gen"]),
    );
    let t_var = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let mut cand_gen = make_candidate(
        ResolvedName::Member {
            owner: host_tid,
            member_index: 0,
        },
        "gen",
        vec![t_var],
        t_var,
    );
    cand_gen.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![base_ty]]));
    assert!(applies::<StubWalk>(&ctx, &cand_gen, &[sub_ty]));
    assert!(applies::<StubWalk>(&ctx, &cand_gen, &[base_ty]));
    assert!(!applies::<StubWalk>(&ctx, &cand_gen, &[str_ty]));
}

#[test]
fn lookup_operator_finds_marked_member_with_functions_and_constraint_pairs() {
    let (db, sf) = member_fixture();
    let ctx = class_ctx(&db, sf, "del", "Host", "test");
    let at = any_call_expr(&ctx);
    let del_tid = resolve_class(db.db(), "del", "MarkedDelegate");
    let del_ty = applied_ty(db.db(), del_tid, &[], Nullability::NotNull);
    let get_idx = member_index_named(db.db(), del_tid, "getValue");
    let set_idx = member_index_named(db.db(), del_tid, "setValue");
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let unit_ty = kt_ty(&db, "kotlin", "Unit", Nullability::NotNull);
    let kprop = kprop_star(&db);

    let res = lookup_operator::<StubWalk>(&ctx, at, del_ty, "getValue", &[any_q, kprop]);
    let OperatorLookup::Found(ret, funcs, unmarked, pairs) = res else {
        panic!("expected Found for MarkedDelegate.getValue");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    assert_eq!(funcs, vec![(del_tid, get_idx)]);
    assert!(!unmarked);
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[0], (any_q, any_q));
    assert_eq!(pairs[1].0, kprop);

    let res_set =
        lookup_operator::<StubWalk>(&ctx, at, del_ty, "setValue", &[any_q, kprop, str_ty]);
    let OperatorLookup::Found(ret_s, funcs_s, unmarked_s, pairs_s) = res_set else {
        panic!("expected Found for MarkedDelegate.setValue");
    };
    assert_eq!(ret_s, InferTy::Resolved(unit_ty));
    assert_eq!(funcs_s, vec![(del_tid, set_idx)]);
    assert!(!unmarked_s);
    assert_eq!(pairs_s.len(), 3);
    assert_eq!(pairs_s[2], (str_ty, str_ty));
}

#[test]
fn lookup_operator_unmarked_member_sets_flag_and_emits_no_functions_or_pairs() {
    let (db, sf) = member_fixture();
    let ctx = class_ctx(&db, sf, "del", "Host", "test");
    let at = any_call_expr(&ctx);
    let del_ty = kt_ty(&db, "del", "UnmarkedDelegate", Nullability::NotNull);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let kprop = kprop_star(&db);

    let res = lookup_operator::<StubWalk>(&ctx, at, del_ty, "getValue", &[any_q, kprop]);
    let OperatorLookup::Found(ret, funcs, unmarked, pairs) = res else {
        panic!("expected Found for UnmarkedDelegate.getValue");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    assert!(funcs.is_empty());
    assert!(unmarked);
    assert!(pairs.is_empty());
}

#[test]
fn lookup_operator_prefers_operator_member_over_unmarked_member_of_same_arity() {
    let (db, sf) = member_fixture();
    let ctx = class_ctx(&db, sf, "del", "Host", "test");
    let at = any_call_expr(&ctx);
    let del_ty = kt_ty(&db, "del", "MixedMemberDelegate", Nullability::NotNull);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let kprop = kprop_star(&db);

    let res = lookup_operator::<StubWalk>(&ctx, at, del_ty, "getValue", &[any_q, kprop]);
    let OperatorLookup::Found(ret, funcs, unmarked, pairs) = res else {
        panic!("expected Found for MixedMemberDelegate.getValue");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    assert_eq!(funcs.len(), 1);
    assert!(!unmarked);
    assert_eq!(pairs.len(), 2);
}

#[test]
fn lookup_operator_recognizes_inherited_override_operator_and_java_member() {
    let (db, sf) = member_fixture();
    let ctx = class_ctx(&db, sf, "del", "Host", "test");
    let at = any_call_expr(&ctx);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let kprop = kprop_star(&db);

    // Override without repeating `operator` inherits it from `SuperOp`.
    let sub_tid = resolve_class(db.db(), "del", "SubOverride");
    let sub_idx = member_index_named(db.db(), sub_tid, "getValue");
    let sub_ty = applied_ty(db.db(), sub_tid, &[], Nullability::NotNull);
    let res = lookup_operator::<StubWalk>(&ctx, at, sub_ty, "getValue", &[any_q, kprop]);
    let OperatorLookup::Found(ret, funcs, unmarked, pairs) = res else {
        panic!("expected Found for SubOverride.getValue");
    };
    assert_eq!(ret, InferTy::Resolved(str_ty));
    assert_eq!(funcs, vec![(sub_tid, sub_idx)]);
    assert!(!unmarked);
    assert_eq!(pairs.len(), 2);

    // Java class method needs no `operator` modifier.
    let java_tid = resolve_class(db.db(), "j", "JavaDelegate");
    let java_idx = member_index_named(db.db(), java_tid, "getValue");
    let java_ty = applied_ty(db.db(), java_tid, &[], Nullability::NotNull);
    let res_j = lookup_operator::<StubWalk>(&ctx, at, java_ty, "getValue", &[any_q, kprop]);
    let OperatorLookup::Found(_, funcs_j, unmarked_j, pairs_j) = res_j else {
        panic!("expected Found for JavaDelegate.getValue");
    };
    assert_eq!(funcs_j, vec![(java_tid, java_idx)]);
    assert!(!unmarked_j);
    assert_eq!(pairs_j.len(), 2);
}

#[test]
fn lookup_operator_missing_and_wrong_arity_member_outcomes() {
    let (db, sf) = member_fixture();
    let ctx = class_ctx(&db, sf, "del", "Host", "test");
    let at = any_call_expr(&ctx);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let kprop = kprop_star(&db);

    // Empty class with no extensions -> Missing.
    let empty_ty = kt_ty(&db, "del", "EmptyDelegate", Nullability::NotNull);
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, empty_ty, "getValue", &[any_q, kprop]),
        OperatorLookup::Missing
    ));

    // Member exists by name with wrong arity (1 vs 2) -> NoneApplicable.
    let wrong_ty = kt_ty(&db, "del", "WrongArityDelegate", Nullability::NotNull);
    assert!(matches!(
        lookup_operator::<StubWalk>(&ctx, at, wrong_ty, "getValue", &[any_q, kprop]),
        OperatorLookup::NoneApplicable
    ));
}

#[test]
fn lookup_operator_lone_member_skips_pairs_for_inaccessible_generic_or_mismatched_args() {
    let (db, sf) = member_fixture();
    let ctx = class_ctx(&db, sf, "del", "Host", "test");
    let at = any_call_expr(&ctx);
    let any_q = kt_ty(&db, "kotlin", "Any", Nullability::Nullable);
    let str_ty = kt_ty(&db, "kotlin", "String", Nullability::NotNull);
    let base_ty = kt_ty(&db, "del", "Base", Nullability::NotNull);
    let kprop = kprop_star(&db);

    // Private member: still found as lone candidate, but `candidate.accessible == false` => empty pairs.
    let priv_ty = kt_ty(&db, "del", "PrivateDelegate", Nullability::NotNull);
    let OperatorLookup::Found(ret_p, _, unmarked_p, pairs_p) =
        lookup_operator::<StubWalk>(&ctx, at, priv_ty, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for PrivateDelegate");
    };
    assert_eq!(ret_p, InferTy::Resolved(str_ty));
    assert!(!unmarked_p);
    assert!(pairs_p.is_empty());

    // Generic member: `candidate.type_params.is_some()` => empty pairs in `member_outcome`.
    let gen_ty = kt_ty(&db, "del", "GenericMemberDelegate", Nullability::NotNull);
    let OperatorLookup::Found(ret_g, funcs_g, unmarked_g, pairs_g) =
        lookup_operator::<StubWalk>(&ctx, at, gen_ty, "getValue", &[any_q, kprop])
    else {
        panic!("expected Found for GenericMemberDelegate");
    };
    assert_eq!(ret_g, InferTy::Resolved(str_ty));
    assert_eq!(funcs_g.len(), 1);
    assert!(!unmarked_g);
    assert!(pairs_g.is_empty());

    // Lone member whose parameter type (`Sub`) does not take `Base`: still answers Found, but pairs empty.
    let strict_ty = kt_ty(&db, "del", "StrictParamDelegate", Nullability::NotNull);
    let OperatorLookup::Found(ret_s, funcs_s, unmarked_s, pairs_s) =
        lookup_operator::<StubWalk>(&ctx, at, strict_ty, "invoke", &[base_ty])
    else {
        panic!("expected Found recovery for StrictParamDelegate");
    };
    assert_eq!(ret_s, InferTy::Resolved(str_ty));
    assert_eq!(funcs_s.len(), 1);
    assert!(!unmarked_s);
    assert!(pairs_s.is_empty());
}
