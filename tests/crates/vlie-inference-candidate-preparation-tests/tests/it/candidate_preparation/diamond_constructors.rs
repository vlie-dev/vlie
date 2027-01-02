// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `diamond_constructor_candidates`.

use vlie_hir_queries::{local_class_type_id, method_type_param_owner};
use vlie_inference_candidate_preparation::candidate_preparation::diamond_constructor_candidates;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TestDb};
use vlie_type_model::{Nullability, TypeArg, TypeKind};

use super::{applied_ty, ctx_for_member_named, error_type_id, java_db, raw_ty, resolve_nested};
use crate::common::{add_java_lang_stubs, member_indices_named, resolve_class};

#[test]
fn diamond_candidates_returns_none_for_non_generic_class() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Plain {\n\
             public Plain() {}\n\
             public Plain(String s) {}\n\
             void use() {}\n\
         }\n",
    );
    let plain = resolve_class(db.db(), "p", "Plain");
    let ctx = ctx_for_member_named(db.db(), sf, 0, plain, "use");
    assert!(diamond_constructor_candidates(&ctx, plain, true, None).is_none());
    assert!(diamond_constructor_candidates(&ctx, plain, false, None).is_none());
}

#[test]
fn diamond_candidates_returns_none_for_error_origin_type() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Host {\n\
             void use() {}\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let ctx = ctx_for_member_named(db.db(), sf, 0, host, "use");
    let bad = error_type_id(db.db(), "p", "Missing");
    assert!(diamond_constructor_candidates(&ctx, bad, true, None).is_none());
}

#[test]
fn diamond_candidates_synthesizes_default_constructor_only_when_allowed() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Box<T> {\n\
             void use() {}\n\
         }\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let ctx = ctx_for_member_named(db.db(), sf, 0, box_tid, "use");

    let (count_no_default, list_no_default) =
        diamond_constructor_candidates(&ctx, box_tid, false, None)
            .expect("generic class should yield candidate tuple");
    assert_eq!(count_no_default, 1);
    assert!(list_no_default.is_empty());

    let (count_with_default, list_with_default) =
        diamond_constructor_candidates(&ctx, box_tid, true, None)
            .expect("generic class should yield default constructor");
    assert_eq!(count_with_default, 1);
    assert_eq!(list_with_default.len(), 1);
    let ctor = &list_with_default[0];
    assert_eq!(ctor.name, ResolvedName::Type(box_tid));
    assert!(ctor.params.is_empty());
    assert!(!ctor.varargs);
    assert!(ctor.accessible);
    let own = ctor.type_params.as_ref().expect("synthetic type params");
    assert_eq!(own.names.len(), 1);
    assert_eq!(own.names[0].as_str(), "T");
    assert_eq!(own.owner.fqn(db.db()).package.as_str(), "<ctor-subst>.p");
    assert_eq!(own.owner.origin(db.db()), DeclOrigin::Error);
    let rigid = own.rigid_params.as_ref().expect("rigid class params");
    assert_eq!(rigid.len(), 1);
    assert!(matches!(
        rigid[0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid
    ));
}

#[test]
fn diamond_candidates_handles_default_package_synthetic_owner() {
    let (db, sf) = java_db(
        "public class RootBox<T> {\n\
             public RootBox(T v) {}\n\
             void use() {}\n\
         }\n",
    );
    let root_box = resolve_class(db.db(), "", "RootBox");
    let ctx = ctx_for_member_named(db.db(), sf, 0, root_box, "use");

    let (cls_count, ctors) = diamond_constructor_candidates(&ctx, root_box, true, None)
        .expect("default package generic class");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    let own = ctors[0].type_params.as_ref().expect("own params");
    assert_eq!(own.owner.fqn(db.db()).package.as_str(), "<ctor-subst>");
}

#[test]
fn diamond_candidates_synthesizes_default_constructor_for_generic_interface() {
    let (db, sf) = java_db(
        "package p;\n\
         public interface Producer<T> {\n\
             T produce();\n\
         }\n\
         public class Caller {\n\
             void use() {}\n\
         }\n",
    );
    let producer = resolve_class(db.db(), "p", "Producer");
    let caller = resolve_class(db.db(), "p", "Caller");
    let ctx = ctx_for_member_named(db.db(), sf, 1, caller, "use");

    let (count_disallowed, list_disallowed) =
        diamond_constructor_candidates(&ctx, producer, false, None).expect("generic interface");
    assert_eq!(count_disallowed, 1);
    assert!(list_disallowed.is_empty());

    let (count_allowed, list_allowed) =
        diamond_constructor_candidates(&ctx, producer, true, None).expect("generic interface");
    assert_eq!(count_allowed, 1);
    assert_eq!(list_allowed.len(), 1);
    assert_eq!(list_allowed[0].name, ResolvedName::Type(producer));
    assert!(list_allowed[0].params.is_empty());
    let own = list_allowed[0].type_params.as_ref().expect("own params");
    assert_eq!(own.names.as_ref(), &["T"]);
}

#[test]
fn diamond_candidates_gives_each_overloaded_constructor_a_distinct_synthetic_owner() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Pair<A, B> {\n\
             public Pair() {}\n\
             public Pair(A a) {}\n\
             public Pair(A a, B b) {}\n\
             void use() {}\n\
         }\n",
    );
    let pair = resolve_class(db.db(), "p", "Pair");
    let ctx = ctx_for_member_named(db.db(), sf, 0, pair, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, pair, true, None).expect("generic Pair");
    assert_eq!(cls_count, 2);
    assert_eq!(ctors.len(), 3);

    let owner0 = ctors[0].type_params.as_ref().expect("tp0").owner;
    let owner1 = ctors[1].type_params.as_ref().expect("tp1").owner;
    let owner2 = ctors[2].type_params.as_ref().expect("tp2").owner;
    assert_ne!(owner0, owner1);
    assert_ne!(owner1, owner2);
    assert_ne!(owner0, owner2);

    assert_eq!(ctors[0].params.len(), 0);
    assert_eq!(ctors[1].params.len(), 1);
    assert_eq!(ctors[2].params.len(), 2);

    assert!(matches!(
        ctors[1].params[0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == owner1
    ));
    assert!(matches!(
        ctors[2].params[0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == owner2
    ));
    assert!(matches!(
        ctors[2].params[1].kind(db.db()),
        TypeKind::TypeParam { owner, index: 1 } if *owner == owner2
    ));

    let res2 = ctors[2].result.probe();
    match res2.kind(db.db()) {
        TypeKind::Applied { base, args, outer } => {
            assert_eq!(*base, pair);
            assert!(outer.is_none());
            assert_eq!(args.len(), 2);
            assert!(matches!(
                args[0],
                TypeArg::Invariant(t) if matches!(
                    t.kind(db.db()),
                    TypeKind::TypeParam { owner, index: 0 } if *owner == owner2
                )
            ));
            assert!(matches!(
                args[1],
                TypeArg::Invariant(t) if matches!(
                    t.kind(db.db()),
                    TypeKind::TypeParam { owner, index: 1 } if *owner == owner2
                )
            ));
        }
        other => panic!("expected Applied result, got {other:?}"),
    }
}

#[test]
fn diamond_candidates_combines_class_and_generic_constructor_type_params() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Holder<T extends Number> {\n\
             public <U extends CharSequence> Holder(T first, U second) {}\n\
             void use() {}\n\
         }\n",
    );
    let holder = resolve_class(db.db(), "p", "Holder");
    let number = resolve_class(db.db(), "java.lang", "Number");
    let char_seq = resolve_class(db.db(), "java.lang", "CharSequence");
    let ctx = ctx_for_member_named(db.db(), sf, 0, holder, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, holder, false, None).expect("generic Holder");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    let ctor = &ctors[0];
    let own = ctor.type_params.as_ref().expect("combined type params");
    assert_eq!(own.names.len(), 2);
    assert_eq!(own.names[0].as_str(), "T");
    assert_eq!(own.names[1].as_str(), "U");
    assert_eq!(own.bounds.len(), 2);
    assert_eq!(own.bounds[0].len(), 1);
    assert!(matches!(
        own.bounds[0][0].kind(db.db()),
        TypeKind::Applied { base, .. } if *base == number
    ));
    assert_eq!(own.bounds[1].len(), 1);
    assert!(matches!(
        own.bounds[1][0].kind(db.db()),
        TypeKind::Applied { base, .. } if *base == char_seq
    ));

    let ctor_idx = match ctor.name {
        ResolvedName::Member { member_index, .. } => member_index,
        ref other => panic!("expected member ctor, got {other:?}"),
    };
    let real_ctor_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), holder, ctor_idx)
        .expect("real ctor type param owner");
    let rigid = own.rigid_params.as_ref().expect("rigid params");
    assert_eq!(rigid.len(), 2);
    assert!(matches!(
        rigid[0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == holder
    ));
    assert!(matches!(
        rigid[1].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == real_ctor_owner
    ));

    assert!(matches!(
        ctor.params[0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner
    ));
    assert!(matches!(
        ctor.params[1].kind(db.db()),
        TypeKind::TypeParam { owner, index: 1 } if *owner == own.owner
    ));
}

#[test]
fn diamond_candidates_shadows_class_type_param_with_same_named_constructor_param() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Shadow<T> {\n\
             public <T extends Number> Shadow(T value) {}\n\
             void use() {}\n\
         }\n",
    );
    let shadow = resolve_class(db.db(), "p", "Shadow");
    let number = resolve_class(db.db(), "java.lang", "Number");
    let ctx = ctx_for_member_named(db.db(), sf, 0, shadow, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, shadow, false, None).expect("shadow class");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    let ctor = &ctors[0];
    let own = ctor.type_params.as_ref().expect("own type params");
    assert_eq!(own.names.len(), 2);
    assert_eq!(own.names[0].as_str(), "T");
    assert_eq!(own.names[1].as_str(), "T");
    assert!(own.bounds[0].is_empty());
    assert_eq!(own.bounds[1].len(), 1);
    assert!(matches!(
        own.bounds[1][0].kind(db.db()),
        TypeKind::Applied { base, .. } if *base == number
    ));

    // Constructor parameter uses shadowed constructor index 1, while result keeps class index 0.
    assert!(matches!(
        ctor.params[0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 1 } if *owner == own.owner
    ));
    match ctor.result.probe().kind(db.db()) {
        TypeKind::Applied { args, .. } => {
            assert_eq!(args.len(), 1);
            assert!(matches!(
                args[0],
                TypeArg::Invariant(t) if matches!(
                    t.kind(db.db()),
                    TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner
                )
            ));
        }
        other => panic!("expected Applied result, got {other:?}"),
    }
}

#[test]
fn diamond_candidates_resolves_f_bounded_and_mutual_class_bounds() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Node<T extends Node<T>> {\n\
             public Node(T self) {}\n\
             void use() {}\n\
         }\n",
    );
    let node = resolve_class(db.db(), "p", "Node");
    let ctx = ctx_for_member_named(db.db(), sf, 0, node, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, node, false, None).expect("F-bounded Node");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    let own = ctors[0].type_params.as_ref().expect("own type params");
    assert_eq!(own.bounds.len(), 1);
    assert_eq!(own.bounds[0].len(), 1);
    match own.bounds[0][0].kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, node);
            assert_eq!(args.len(), 1);
            assert!(matches!(
                args[0],
                TypeArg::Invariant(t) if matches!(
                    t.kind(db.db()),
                    TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner
                )
            ));
        }
        other => panic!("expected self-referential Applied bound, got {other:?}"),
    }
}

#[test]
fn diamond_candidates_marks_varargs_constructor_and_preserves_array_param() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Bag<T> {\n\
             public Bag(String label, T... items) {}\n\
             void use() {}\n\
         }\n",
    );
    let bag = resolve_class(db.db(), "p", "Bag");
    let ctx = ctx_for_member_named(db.db(), sf, 0, bag, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, bag, false, None).expect("varargs Bag");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    let ctor = &ctors[0];
    assert!(ctor.varargs);
    assert_eq!(ctor.params.len(), 2);
    let own = ctor.type_params.as_ref().expect("own params");
    match ctor.params[1].kind(db.db()) {
        TypeKind::Array(elem) => {
            assert!(matches!(
                elem.kind(db.db()),
                TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner
            ));
        }
        other => panic!("expected varargs array param, got {other:?}"),
    }
}

#[test]
fn diamond_candidates_resolves_nested_member_type_in_class_scope() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Outer<K, V> {\n\
             public static class Entry<A, B> {}\n\
             public Outer(Entry<K, V> delegate) {}\n\
             void use() {}\n\
         }\n",
    );
    let outer = resolve_class(db.db(), "p", "Outer");
    let entry = resolve_nested(db.db(), outer, "Entry");
    let ctx = ctx_for_member_named(db.db(), sf, 0, outer, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, outer, false, None).expect("Outer with member type");
    assert_eq!(cls_count, 2);
    assert_eq!(ctors.len(), 1);
    let own = ctors[0].type_params.as_ref().expect("own params");
    match ctors[0].params[0].kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, entry);
            assert_eq!(args.len(), 2);
            assert!(matches!(
                args[0],
                TypeArg::Invariant(t) if matches!(
                    t.kind(db.db()),
                    TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner
                )
            ));
            assert!(matches!(
                args[1],
                TypeArg::Invariant(t) if matches!(
                    t.kind(db.db()),
                    TypeKind::TypeParam { owner, index: 1 } if *owner == own.owner
                )
            ));
        }
        other => panic!("expected Entry<K, V>, got {other:?}"),
    }
}

#[test]
fn diamond_candidates_preserves_enclosing_outer_type_on_result() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Enclosing<A> {\n\
             public class Inner<B> {\n\
                 public Inner(B b) {}\n\
             }\n\
             void use() {}\n\
         }\n",
    );
    let enclosing = resolve_class(db.db(), "p", "Enclosing");
    let inner = resolve_nested(db.db(), enclosing, "Inner");
    let string_tid = resolve_class(db.db(), "java.lang", "String");
    let outer_ty = applied_ty(
        db.db(),
        enclosing,
        &[TypeArg::Invariant(raw_ty(db.db(), string_tid))],
        Nullability::NotNull,
    );
    let ctx = ctx_for_member_named(db.db(), sf, 0, enclosing, "use");

    let (cls_count, ctors) = diamond_constructor_candidates(&ctx, inner, false, Some(outer_ty))
        .expect("inner generic class");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    match ctors[0].result.probe().kind(db.db()) {
        TypeKind::Applied { base, outer, .. } => {
            assert_eq!(*base, inner);
            assert_eq!(*outer, Some(outer_ty));
        }
        other => panic!("expected Applied with outer, got {other:?}"),
    }
}

#[test]
fn diamond_candidates_supports_local_generic_class_with_explicit_and_default_ctors() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Host {\n\
             void run() {\n\
                 class LocalExplicit<T> {\n\
                     LocalExplicit(T v) {}\n\
                 }\n\
                 class LocalDefault<U> {}\n\
             }\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let ctx = ctx_for_member_named(db.db(), sf, 0, host, "run");
    let local_explicit = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0)
        .expect("local class LocalExplicit");
    let local_default = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 1)
        .expect("local class LocalDefault");

    let (exp_count, exp_ctors) =
        diamond_constructor_candidates(&ctx, local_explicit, true, None).expect("local explicit");
    assert_eq!(exp_count, 1);
    assert_eq!(exp_ctors.len(), 1);
    assert_eq!(exp_ctors[0].params.len(), 1);
    assert!(
        matches!(exp_ctors[0].name, ResolvedName::Member { owner, .. } if owner == local_explicit)
    );

    let (def_count, def_ctors) =
        diamond_constructor_candidates(&ctx, local_default, true, None).expect("local default");
    assert_eq!(def_count, 1);
    assert_eq!(def_ctors.len(), 1);
    assert_eq!(def_ctors[0].name, ResolvedName::Type(local_default));
    assert!(def_ctors[0].params.is_empty());

    let (_, def_no_default) =
        diamond_constructor_candidates(&ctx, local_default, false, None).expect("local no default");
    assert!(def_no_default.is_empty());
}

#[test]
fn diamond_candidates_marks_private_constructor_inaccessible_from_other_class() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (_sf_box, _) = db.add_java(
        "package a;\n\
         public class SecretBox<T> {\n\
             private SecretBox(T hidden) {}\n\
             public SecretBox(T first, T second) {}\n\
         }\n",
    );
    let (sf_caller, _) = db.add_java(
        "package b;\n\
         import a.SecretBox;\n\
         public class Outside {\n\
             void use() {}\n\
         }\n",
    );
    db.seal_workspace();

    let secret_box = resolve_class(db.db(), "a", "SecretBox");
    let outside = resolve_class(db.db(), "b", "Outside");
    let ctx = ctx_for_member_named(db.db(), sf_caller, 0, outside, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, secret_box, false, None).expect("SecretBox");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 2);
    let ctor_indices = member_indices_named(db.db(), secret_box, vlie_item_tree::CONSTRUCTOR_NAME);
    assert_eq!(ctor_indices.len(), 2);

    let one_arg = ctors
        .iter()
        .find(|c| c.params.len() == 1)
        .expect("private 1-arg ctor");
    let two_arg = ctors
        .iter()
        .find(|c| c.params.len() == 2)
        .expect("public 2-arg ctor");
    assert!(!one_arg.accessible);
    assert!(two_arg.accessible);
}

#[test]
fn diamond_candidates_reads_constructor_bounds_referencing_class_param() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Rel<T> {\n\
             public <U extends T> Rel(U value) {}\n\
             void use() {}\n\
         }\n",
    );
    let rel = resolve_class(db.db(), "p", "Rel");
    let ctx = ctx_for_member_named(db.db(), sf, 0, rel, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, rel, false, None).expect("Rel<T>");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    let own = ctors[0].type_params.as_ref().expect("own params");
    assert_eq!(own.names.as_ref(), &["T", "U"]);
    assert!(own.bounds[0].is_empty());
    assert_eq!(own.bounds[1].len(), 1);
    assert!(matches!(
        own.bounds[1][0].kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner
    ));
}

#[test]
fn diamond_candidates_does_not_add_default_constructor_when_explicit_exists() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Explicit<T> {\n\
             public Explicit(T v) {}\n\
             void use() {}\n\
         }\n",
    );
    let explicit = resolve_class(db.db(), "p", "Explicit");
    let ctx = ctx_for_member_named(db.db(), sf, 0, explicit, "use");

    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, explicit, true, None).expect("Explicit");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    assert!(matches!(
        ctors[0].name,
        ResolvedName::Member { owner, .. } if owner == explicit
    ));
}

#[test]
fn diamond_candidates_resolves_multi_file_imported_parameter_types() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (_sf_dep, _) = db.add_java(
        "package dep;\n\
         public class Token {}\n",
    );
    let (_sf_box, _) = db.add_java(
        "package lib;\n\
         import dep.Token;\n\
         public class Wrapper<T> {\n\
             public Wrapper(Token tok, T value) {}\n\
         }\n",
    );
    let (sf_caller, _) = db.add_java(
        "package app;\n\
         public class Main {\n\
             void use() {}\n\
         }\n",
    );
    db.seal_workspace();

    let token = resolve_class(db.db(), "dep", "Token");
    let wrapper = resolve_class(db.db(), "lib", "Wrapper");
    let main = resolve_class(db.db(), "app", "Main");
    let ctx = ctx_for_member_named(db.db(), sf_caller, 0, main, "use");

    // Wrapper's constructor references `Token` via `lib`'s import map, not `app`'s.
    let (cls_count, ctors) =
        diamond_constructor_candidates(&ctx, wrapper, false, None).expect("Wrapper");
    assert_eq!(cls_count, 1);
    assert_eq!(ctors.len(), 1);
    assert_eq!(ctors[0].params.len(), 2);
    assert!(matches!(
        ctors[0].params[0].kind(db.db()),
        TypeKind::Applied { base, .. } if *base == token
    ));
}
