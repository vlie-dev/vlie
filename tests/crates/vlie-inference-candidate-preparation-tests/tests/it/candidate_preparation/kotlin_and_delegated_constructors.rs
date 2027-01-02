// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `kotlin_constructor_candidates`, `kotlin_constructors`,
//! `delegated_constructor_candidates`, and `declared_methods_named`.

use vlie_hir_queries::{Expr, local_class_type_id};
use vlie_inference_candidate_preparation::candidate_preparation::{
    declared_methods_named, delegated_constructor_candidates, kotlin_constructor_candidates,
    kotlin_constructors,
};
use vlie_item_tree::Visibility;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, TypeArg, TypeKind};

use super::{
    applied_ty, ctx_for_class_init, ctx_for_member_named, error_type_id, find_call_named, java_db,
    kotlin_db, raw_ty, resolve_nested,
};
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, find_expr, member_indices_named,
    resolve_class,
};

#[test]
fn kotlin_constructors_empty_for_interface_and_object() {
    let (db, sf) = kotlin_db(
        "package p\n\
         interface Api\n\
         object Singleton\n\
         fun caller() {}\n",
    );
    let api = resolve_class(db.db(), "p", "Api");
    let singleton = resolve_class(db.db(), "p", "Singleton");
    let ctx = context_for(db.db(), sf, 2, 0);

    let api_res = kotlin_constructor_candidates(&ctx, api, None);
    assert!(api_res.available.is_empty());
    assert!(api_res.rejected.is_empty());
    assert!(api_res.reference_hidden.is_empty());
    assert!(kotlin_constructors(&ctx, api, None).is_empty());

    let obj_res = kotlin_constructor_candidates(&ctx, singleton, None);
    assert!(obj_res.available.is_empty());
    assert!(obj_res.rejected.is_empty());
    assert!(obj_res.reference_hidden.is_empty());
    assert!(kotlin_constructors(&ctx, singleton, None).is_empty());
}

#[test]
fn kotlin_constructors_handles_default_only_and_explicit_non_generic_classes() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Implicit\n\
         class Explicit(val x: Int) {\n\
             constructor(s: String) : this(0)\n\
             private constructor() : this(0)\n\
         }\n\
         fun caller() {}\n",
    );
    let implicit = resolve_class(db.db(), "p", "Implicit");
    let explicit = resolve_class(db.db(), "p", "Explicit");
    let ctx = context_for(db.db(), sf, 2, 0);

    let imp_res = kotlin_constructor_candidates(&ctx, implicit, None);
    assert_eq!(imp_res.available.len(), 1);
    assert!(imp_res.rejected.is_empty());
    assert!(imp_res.reference_hidden.is_empty());
    assert!(imp_res.available[0].params.is_empty());
    assert_eq!(kotlin_constructors(&ctx, implicit, None).len(), 1);

    let exp_res = kotlin_constructor_candidates(&ctx, explicit, None);
    assert_eq!(exp_res.available.len(), 2);
    assert_eq!(exp_res.rejected.len(), 1);
    assert_eq!(exp_res.reference_hidden.len(), 1);
    assert_eq!(exp_res.reference_hidden[0].1, Visibility::Private);
    assert_eq!(kotlin_constructors(&ctx, explicit, None).len(), 2);
}

#[test]
fn kotlin_constructors_handles_generic_class_with_public_and_private_ctors() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Box<T>(val value: T) {\n\
             private constructor(a: T, b: T) : this(a)\n\
         }\n\
         fun caller() {}\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let ctx = context_for(db.db(), sf, 1, 0);

    let res = kotlin_constructor_candidates(&ctx, box_tid, None);
    assert_eq!(res.available.len(), 1);
    assert_eq!(res.rejected.len(), 1);
    assert_eq!(res.reference_hidden.len(), 1);
    assert_eq!(res.reference_hidden[0].1, Visibility::Private);
    assert!(res.available[0].type_params.is_some());
    assert_eq!(res.available[0].params.len(), 1);
    assert_eq!(res.rejected[0].params.len(), 2);
    assert_eq!(kotlin_constructors(&ctx, box_tid, None).len(), 1);
}

#[test]
fn kotlin_constructors_rejects_enum_and_sealed_class_constructors() {
    let (db, sf) = kotlin_db(
        "package p\n\
         enum class Color(val code: Int) {\n\
             RED(1);\n\
         }\n\
         sealed class Expr {\n\
             class Lit : Expr()\n\
         }\n\
         sealed class PrivateSealed private constructor(val x: Int)\n\
         fun caller() {}\n",
    );
    let color = resolve_class(db.db(), "p", "Color");
    let expr = resolve_class(db.db(), "p", "Expr");
    let priv_sealed = resolve_class(db.db(), "p", "PrivateSealed");
    let ctx = context_for(db.db(), sf, 3, 0);

    let enum_res = kotlin_constructor_candidates(&ctx, color, None);
    assert!(enum_res.available.is_empty());
    assert!(!enum_res.rejected.is_empty());

    let sealed_res = kotlin_constructor_candidates(&ctx, expr, None);
    assert!(sealed_res.available.is_empty());
    assert_eq!(sealed_res.rejected.len(), 1);
    assert_eq!(sealed_res.reference_hidden.len(), 1);
    assert_eq!(sealed_res.reference_hidden[0].1, Visibility::Protected);

    let priv_res = kotlin_constructor_candidates(&ctx, priv_sealed, None);
    assert!(priv_res.available.is_empty());
    assert_eq!(priv_res.rejected.len(), 1);
    assert_eq!(priv_res.reference_hidden.len(), 1);
    assert_eq!(priv_res.reference_hidden[0].1, Visibility::Private);
}

#[test]
fn kotlin_constructors_handles_protected_constructor_outside_vs_inside_subclass() {
    let (db, sf) = kotlin_db(
        "package p\n\
         open class Base protected constructor(val x: Int)\n\
         class Sub : Base(1) {\n\
             fun insideSub() {}\n\
         }\n\
         fun outside() {}\n",
    );
    let base = resolve_class(db.db(), "p", "Base");
    let sub = resolve_class(db.db(), "p", "Sub");

    let outside_ctx = context_for(db.db(), sf, 2, 0);
    let out_res = kotlin_constructor_candidates(&outside_ctx, base, None);
    assert!(out_res.available.is_empty());
    assert_eq!(out_res.rejected.len(), 1);
    assert_eq!(out_res.reference_hidden.len(), 1);
    assert_eq!(out_res.reference_hidden[0].1, Visibility::Protected);

    // Inside subclass `Sub`, a reference can reach the protected constructor (`reference_hidden` empty).
    let sub_ctx = ctx_for_member_named(db.db(), sf, 1, sub, "insideSub");
    let sub_res = kotlin_constructor_candidates(&sub_ctx, base, None);
    assert!(sub_res.reference_hidden.is_empty());
}

#[test]
fn kotlin_constructors_substitutes_enclosing_outer_in_params_and_bounds() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Outer<A> {\n\
             inner class Inner<B : A>(val a: A, val b: B)\n\
         }\n\
         fun caller() {}\n",
    );
    let outer_tid = resolve_class(db.db(), "p", "Outer");
    let inner_tid = resolve_nested(db.db(), outer_tid, "Inner");
    let string_tid = resolve_class(db.db(), "kotlin", "String");
    let string_ty = raw_ty(db.db(), string_tid);
    let outer_ty = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );
    let ctx = context_for(db.db(), sf, 1, 0);

    let res = kotlin_constructor_candidates(&ctx, inner_tid, Some(outer_ty));
    assert_eq!(res.available.len(), 1);
    let ctor = &res.available[0];
    assert_eq!(ctor.params.len(), 2);
    // First parameter `a: A` must be substituted with `kotlin.String`.
    assert!(matches!(
        ctor.params[0].kind(db.db()),
        TypeKind::Applied { base, .. } if *base == string_tid
    ));
    // Type parameter bound `B : A` must also be substituted with `kotlin.String`.
    let own = ctor.type_params.as_ref().expect("Inner<B> own type params");
    assert_eq!(own.bounds.len(), 1);
    assert_eq!(own.bounds[0].len(), 1);
    assert!(matches!(
        own.bounds[0][0].kind(db.db()),
        TypeKind::Applied { base, .. } if *base == string_tid
    ));
}

#[test]
fn kotlin_constructors_supports_value_class_annotation_and_local_class() {
    let (db, sf) = kotlin_db(
        "package p\n\
         value class Meter(val amount: Int)\n\
         annotation class Tag(val name: String)\n\
         fun host() {\n\
             class Local(val x: Int) {\n\
                 private constructor() : this(0)\n\
             }\n\
         }\n",
    );
    let meter = resolve_class(db.db(), "p", "Meter");
    let tag = resolve_class(db.db(), "p", "Tag");
    let ctx = context_for(db.db(), sf, 2, 0);
    let local_tid =
        local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0).expect("local Kotlin class");

    let meter_res = kotlin_constructor_candidates(&ctx, meter, None);
    assert_eq!(meter_res.available.len(), 1);
    assert_eq!(meter_res.available[0].params.len(), 1);

    let tag_res = kotlin_constructor_candidates(&ctx, tag, None);
    assert_eq!(tag_res.available.len(), 1);
    assert_eq!(tag_res.available[0].params.len(), 1);

    let local_res = kotlin_constructor_candidates(&ctx, local_tid, None);
    assert_eq!(local_res.available.len(), 1);
    assert_eq!(local_res.rejected.len(), 1);
    assert_eq!(local_res.reference_hidden.len(), 1);
    assert_eq!(local_res.reference_hidden[0].1, Visibility::Private);
}

#[test]
fn kotlin_constructors_queries_java_class_constructors_across_packages() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (_sf_java, _) = db.add_java(
        "package j;\n\
         public class JavaPeer {\n\
             public JavaPeer(String s) {}\n\
             protected JavaPeer(int x) {}\n\
             private JavaPeer() {}\n\
         }\n",
    );
    let (sf_kt, _) = db.add_kotlin(
        "package k\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let java_peer = resolve_class(db.db(), "j", "JavaPeer");
    let ctx = context_for(db.db(), sf_kt, 0, 0);

    let res = kotlin_constructor_candidates(&ctx, java_peer, None);
    assert_eq!(res.available.len(), 1);
    assert_eq!(res.rejected.len(), 2);
    assert_eq!(res.reference_hidden.len(), 2);
    assert_eq!(kotlin_constructors(&ctx, java_peer, None).len(), 1);
}

#[test]
fn delegated_constructor_candidates_returns_none_for_non_delegation_expr() {
    let (db, sf) = kotlin_db(
        "package p\n\
         fun helper() {}\n\
         fun caller() {\n\
             helper()\n\
         }\n",
    );
    let ctx = context_for(db.db(), sf, 1, 0);
    let call_id = find_call_named(&ctx, "helper");
    assert!(delegated_constructor_candidates(&ctx, call_id).is_none());
}

#[test]
fn delegated_constructor_candidates_resolves_this_delegation_on_generic_class() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Box<T>(val first: T, val second: T) {\n\
             constructor(single: T) : this(single, single)\n\
         }\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let ctor_indices = member_indices_named(db.db(), box_tid, vlie_item_tree::CONSTRUCTOR_NAME);
    assert_eq!(ctor_indices.len(), 2);
    let ctx = context_for(db.db(), sf, 0, ctor_indices[1]);
    assert!(!ctx.bwsm.body.constructor_delegations.is_empty());
    let deleg_expr = ctx.bwsm.body.constructor_delegations[0].0;

    let candidates =
        delegated_constructor_candidates(&ctx, deleg_expr).expect("delegated candidates");
    assert_eq!(candidates.len(), 2);
    // Primary constructor has 2 params typed as `Box`'s own type param `T`.
    let primary = candidates
        .iter()
        .find(|c| c.params.len() == 2)
        .expect("primary 2-arg ctor");
    assert!(matches!(
        primary.params[0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid
    ));
}

#[test]
fn delegated_constructor_candidates_substitutes_generic_superclass_args() {
    let (db, sf) = kotlin_db(
        "package p\n\
         open class Base<T>(val item: T) {\n\
             constructor(a: T, b: T) : this(a)\n\
         }\n\
         class Sub : Base<String> {\n\
             constructor(s: String) : super(s)\n\
         }\n",
    );
    let sub_tid = resolve_class(db.db(), "p", "Sub");
    let string_tid = resolve_class(db.db(), "kotlin", "String");
    let ctor_indices = member_indices_named(db.db(), sub_tid, vlie_item_tree::CONSTRUCTOR_NAME);
    assert_eq!(ctor_indices.len(), 1);
    let ctx = context_for(db.db(), sf, 1, ctor_indices[0]);
    let deleg_expr = ctx.bwsm.body.constructor_delegations[0].0;

    let candidates =
        delegated_constructor_candidates(&ctx, deleg_expr).expect("super delegated candidates");
    assert_eq!(candidates.len(), 2);
    for cand in &candidates {
        for param in &cand.params {
            assert!(matches!(
                param.kind(db.db()),
                TypeKind::Applied { base, .. } if *base == string_tid
            ));
        }
    }
}

#[test]
fn delegated_constructor_candidates_works_on_class_header_super_call() {
    let (db, sf) = kotlin_db(
        "package p\n\
         open class Parent<T>(val v: T)\n\
         class Child(x: Int) : Parent<Int>(x)\n",
    );
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let ctx = ctx_for_class_init(db.db(), sf, 1);
    assert!(!ctx.bwsm.body.constructor_delegations.is_empty());
    let deleg_expr = ctx.bwsm.body.constructor_delegations[0].0;

    let candidates =
        delegated_constructor_candidates(&ctx, deleg_expr).expect("header delegation candidates");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].params.len(), 1);
    assert!(matches!(
        candidates[0].params[0].kind(db.db()),
        TypeKind::Applied { base, .. } if *base == int_tid
    ));
}

#[test]
fn delegated_constructor_candidates_returns_empty_for_unresolved_superclass() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Broken : DoesNotExist {\n\
             constructor() : super()\n\
         }\n",
    );
    let broken = resolve_class(db.db(), "p", "Broken");
    let ctor_indices = member_indices_named(db.db(), broken, vlie_item_tree::CONSTRUCTOR_NAME);
    let ctx = context_for(db.db(), sf, 0, ctor_indices[0]);
    let deleg_expr = ctx.bwsm.body.constructor_delegations[0].0;

    let candidates = delegated_constructor_candidates(&ctx, deleg_expr)
        .expect("delegation to unresolved class returns Some(empty)");
    assert!(candidates.is_empty());
}

#[test]
fn declared_methods_named_lists_own_overloads_and_excludes_inherited_fields_and_hidden() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Base {\n\
             public void work() {}\n\
         }\n\
         public class Sub extends Base {\n\
             public int work;\n\
             public Sub() {}\n\
             public void work(int a) {}\n\
             public void work(String a, int b) {}\n\
             public void other() {}\n\
         }\n",
    );
    let sub = resolve_class(db.db(), "p", "Sub");
    let mut ctx = ctx_for_member_named(db.db(), sf, 1, sub, "other");

    let all = declared_methods_named(&ctx, sub, "work");
    assert_eq!(all.len(), 2);
    assert!(declared_methods_named(&ctx, sub, "missing").is_empty());
    assert!(declared_methods_named(&ctx, sub, vlie_item_tree::CONSTRUCTOR_NAME).is_empty());

    // Hide the first overload via `ctx.hidden_members`.
    ctx.hidden_members.insert((sub, all[0]));
    let visible = declared_methods_named(&ctx, sub, "work");
    assert_eq!(visible, vec![all[1]]);
}

#[test]
fn declared_methods_named_handles_kotlin_class_and_error_origin() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Service {\n\
             val ping: Int = 1\n\
             fun ping() {}\n\
             fun ping(x: Int) {}\n\
             fun other() {}\n\
         }\n",
    );
    let service = resolve_class(db.db(), "p", "Service");
    let ctx = ctx_for_member_named(db.db(), sf, 0, service, "other");

    let pings = declared_methods_named(&ctx, service, "ping");
    assert_eq!(pings.len(), 2);
    assert!(declared_methods_named(&ctx, service, "none").is_empty());

    let missing = error_type_id(db.db(), "p", "NonExistent");
    assert!(declared_methods_named(&ctx, missing, "ping").is_empty());
}

#[test]
fn declared_methods_named_handles_local_and_anonymous_classes_in_java_and_kotlin() {
    let (db_j, sf_j) = java_db(
        "package p;\n\
         public class Host {\n\
             void run() {\n\
                 class Local {\n\
                     int f;\n\
                     void m() {}\n\
                     void m(int x) {}\n\
                     void other() {}\n\
                 }\n\
                 Object anon = new Object() {\n\
                     void hook() {}\n\
                     void extra() {}\n\
                 };\n\
             }\n\
         }\n",
    );
    let host_j = resolve_class(db_j.db(), "p", "Host");
    let ctx_j = ctx_for_member_named(db_j.db(), sf_j, 0, host_j, "run");
    let local_j =
        local_class_type_id(db_j.db(), &ctx_j.bwsm.body, ctx_j.func, 0).expect("Java local class");
    let anon_expr = find_expr(&ctx_j, |e| matches!(e, Expr::NewAnonymous { .. }));
    let Expr::NewAnonymous {
        anonymous_type_id: anon_j,
        ..
    } = ctx_j.bwsm.body.exprs[anon_expr]
    else {
        panic!("expected NewAnonymous");
    };

    assert_eq!(declared_methods_named(&ctx_j, local_j, "m").len(), 2);
    assert!(declared_methods_named(&ctx_j, local_j, "f").is_empty());
    assert_eq!(declared_methods_named(&ctx_j, anon_j, "hook").len(), 1);
    assert!(declared_methods_named(&ctx_j, anon_j, "absent").is_empty());

    let (db_k, sf_k) = kotlin_db(
        "package p\n\
         fun host() {\n\
             class KLocal {\n\
                 fun act() {}\n\
                 fun act(n: Int) {}\n\
             }\n\
             val o = object : Any() {\n\
                 fun fire() {}\n\
             }\n\
         }\n",
    );
    let ctx_k = context_for(db_k.db(), sf_k, 0, 0);
    let local_k = local_class_type_id(db_k.db(), &ctx_k.bwsm.body, ctx_k.func, 0)
        .expect("Kotlin local class");
    let anon_expr_k = find_expr(&ctx_k, |e| matches!(e, Expr::NewAnonymous { .. }));
    let Expr::NewAnonymous {
        anonymous_type_id: anon_k,
        ..
    } = ctx_k.bwsm.body.exprs[anon_expr_k]
    else {
        panic!("expected NewAnonymous");
    };

    assert_eq!(declared_methods_named(&ctx_k, local_k, "act").len(), 2);
    assert_eq!(declared_methods_named(&ctx_k, anon_k, "fire").len(), 1);
    assert!(declared_methods_named(&ctx_k, anon_k, "other").is_empty());
}
