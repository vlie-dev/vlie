// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_overload_applicability::receiver_applicability`].

use vlie_declaration_index::{source_facade, source_method_type_param_owner};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::Expr;
use vlie_inference_constraints::{Bound, BoundKind, BoundSource};
use vlie_inference_overload_applicability::receiver_applicability::takes_receiver;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{SourceFile, TestDb};
use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named, resolve_class,
};

struct Fixture {
    db: TestDb,
    sf: SourceFile,
}

fn fixture() -> Fixture {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         interface Named\n\
         open class Animal\n\
         class Dog : Animal(), Named\n\
         class Cat : Animal()\n\
         open class Box<T>\n\
         class IntBox : Box<Int>()\n\
         class StrBox : Box<String>()\n\
         class Scope<E> {\n\
             fun Box<E>.consume() {}\n\
             fun plainMember() {}\n\
             val prop: Int = 1\n\
         }\n\
         fun plainTop() {}\n\
         fun Dog.bark() {}\n\
         fun Animal.speak() {}\n\
         fun Named.greet() {}\n\
         fun Any.describe() {}\n\
         fun <T> T.echo() {}\n\
         fun <T : Animal> T.feed() {}\n\
         fun Box<Int>.sumInts() {}\n\
         fun <T> Box<T>.unwrap() {}\n\
         fun <T : Animal> Box<T>.adopt() {}\n\
         fun ((Int) -> String).invokeTwice() {}\n\
         fun host() { val x = 1 }\n\
         fun <U : Animal> genericAnimalHost(u: U) {}\n\
         fun <U : Box<Int>> genericIntBoxHost(u: U) {}\n\
         fun <U> genericUnboundedHost(u: U) {}\n",
    );
    db.seal_workspace();
    Fixture { db, sf }
}

fn top_level_fn<'db>(db: &'db TestDb, sf: SourceFile, name: &str) -> Reached<'db> {
    let tree = vlie_declaration_index::source_declarations(db.db(), sf);
    let idx = tree
        .items
        .iter()
        .position(
            |item| matches!(item, vlie_item_tree::Item::Function(f) if f.name.as_str() == name),
        )
        .unwrap_or_else(|| panic!("expected top-level function `{name}`")) as u32;
    Reached::declared(ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: idx,
    })
}

fn top_level_index(db: &TestDb, sf: SourceFile, name: &str) -> u32 {
    let tree = vlie_declaration_index::source_declarations(db.db(), sf);
    tree.items
        .iter()
        .position(
            |item| matches!(item, vlie_item_tree::Item::Function(f) if f.name.as_str() == name),
        )
        .unwrap_or_else(|| panic!("expected top-level function `{name}`")) as u32
}

#[test]
fn non_function_candidates_always_accept_any_or_no_receiver() {
    let fx = fixture();
    let db = fx.db.db();
    let host_idx = top_level_index(&fx.db, fx.sf, "host");
    let ctx = context_for(db, fx.sf, host_idx, 0);

    let dog_id = resolve_class(db, "demo", "Dog");
    let scope_id = resolve_class(db, "demo", "Scope");
    let prop_idx = member_index_named(db, scope_id, "prop");
    let dog_ty = applied_ty(db, dog_id, &[], Nullability::NotNull);

    let err_cand = Reached::declared(ResolvedName::Error);
    let type_cand = Reached::declared(ResolvedName::Type(dog_id));
    let prop_cand = Reached::declared(ResolvedName::Member {
        owner: scope_id,
        member_index: prop_idx,
    });

    for cand in [&err_cand, &type_cand, &prop_cand] {
        assert!(takes_receiver(&ctx, cand, None));
        assert!(takes_receiver(&ctx, cand, Some(dog_ty)));
    }
}

#[test]
fn source_non_extension_rejects_explicit_receiver_but_allows_none() {
    let fx = fixture();
    let db = fx.db.db();
    let host_idx = top_level_index(&fx.db, fx.sf, "host");
    let ctx = context_for(db, fx.sf, host_idx, 0);

    let dog_ty = applied_ty(
        db,
        resolve_class(db, "demo", "Dog"),
        &[],
        Nullability::NotNull,
    );
    let scope_id = resolve_class(db, "demo", "Scope");
    let plain_member = Reached::declared(ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "plainMember"),
    });
    let plain_top = top_level_fn(&fx.db, fx.sf, "plainTop");
    let facade = source_facade(db, fx.sf).expect("facade");
    let plain_facade = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: top_level_index(&fx.db, fx.sf, "plainTop"),
    });

    for cand in [&plain_top, &plain_member, &plain_facade] {
        assert!(takes_receiver(&ctx, cand, None));
        assert!(!takes_receiver(&ctx, cand, Some(dog_ty)));
    }
}

#[test]
fn extension_matches_exact_subtype_interface_any_and_rejects_mismatch() {
    let fx = fixture();
    let db = fx.db.db();
    let host_idx = top_level_index(&fx.db, fx.sf, "host");
    let ctx = context_for(db, fx.sf, host_idx, 0);

    let dog = applied_ty(
        db,
        resolve_class(db, "demo", "Dog"),
        &[],
        Nullability::NotNull,
    );
    let cat = applied_ty(
        db,
        resolve_class(db, "demo", "Cat"),
        &[],
        Nullability::NotNull,
    );
    let string_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let bark = top_level_fn(&fx.db, fx.sf, "bark");
    let speak = top_level_fn(&fx.db, fx.sf, "speak");
    let greet = top_level_fn(&fx.db, fx.sf, "greet");
    let describe = top_level_fn(&fx.db, fx.sf, "describe");
    let echo = top_level_fn(&fx.db, fx.sf, "echo");
    let feed = top_level_fn(&fx.db, fx.sf, "feed");

    // Source extensions with None receiver are always allowed (implicit receiver).
    assert!(takes_receiver(&ctx, &bark, None));
    assert!(takes_receiver(&ctx, &speak, None));

    // Exact class, superclass, and interface matching.
    assert!(takes_receiver(&ctx, &bark, Some(dog)));
    assert!(!takes_receiver(&ctx, &bark, Some(cat)));
    assert!(takes_receiver(&ctx, &speak, Some(dog)));
    assert!(takes_receiver(&ctx, &speak, Some(cat)));
    assert!(!takes_receiver(&ctx, &speak, Some(string_ty)));
    assert!(takes_receiver(&ctx, &greet, Some(dog)));
    assert!(!takes_receiver(&ctx, &greet, Some(cat)));

    // Kotlin Any top bound and unbounded generic receiver `<T> T.echo()`.
    assert!(takes_receiver(&ctx, &describe, Some(dog)));
    assert!(takes_receiver(&ctx, &describe, Some(string_ty)));
    assert!(takes_receiver(&ctx, &echo, Some(dog)));
    assert!(takes_receiver(&ctx, &echo, Some(string_ty)));

    // Bounded generic receiver `<T : Animal> T.feed()`.
    assert!(takes_receiver(&ctx, &feed, Some(dog)));
    assert!(!takes_receiver(&ctx, &feed, Some(string_ty)));
}

#[test]
fn parameterized_and_generic_extension_receivers_check_type_arguments() {
    let fx = fixture();
    let db = fx.db.db();
    let host_idx = top_level_index(&fx.db, fx.sf, "host");
    let ctx = context_for(db, fx.sf, host_idx, 0);

    let box_id = resolve_class(db, "demo", "Box");
    let int_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let dog_ty = applied_ty(
        db,
        resolve_class(db, "demo", "Dog"),
        &[],
        Nullability::NotNull,
    );

    let box_int = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let box_str = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let box_dog = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(dog_ty)],
        Nullability::NotNull,
    );
    let int_box = applied_ty(
        db,
        resolve_class(db, "demo", "IntBox"),
        &[],
        Nullability::NotNull,
    );
    let str_box = applied_ty(
        db,
        resolve_class(db, "demo", "StrBox"),
        &[],
        Nullability::NotNull,
    );

    let sum_ints = top_level_fn(&fx.db, fx.sf, "sumInts");
    let unwrap = top_level_fn(&fx.db, fx.sf, "unwrap");
    let adopt = top_level_fn(&fx.db, fx.sf, "adopt");

    assert!(takes_receiver(&ctx, &sum_ints, Some(box_int)));
    assert!(!takes_receiver(&ctx, &sum_ints, Some(box_str)));
    assert!(takes_receiver(&ctx, &sum_ints, Some(int_box)));
    assert!(!takes_receiver(&ctx, &sum_ints, Some(str_box)));

    assert!(takes_receiver(&ctx, &unwrap, Some(box_int)));
    assert!(takes_receiver(&ctx, &unwrap, Some(box_str)));

    assert!(takes_receiver(&ctx, &adopt, Some(box_dog)));
    assert!(!takes_receiver(&ctx, &adopt, Some(box_str)));
}

#[test]
fn nullable_error_and_bottom_receivers_pass_applicability_for_call_checks_and_recovery() {
    let fx = fixture();
    let db = fx.db.db();
    let host_idx = top_level_index(&fx.db, fx.sf, "host");
    let ctx = context_for(db, fx.sf, host_idx, 0);

    let box_id = resolve_class(db, "demo", "Box");
    let int_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let dog_nullable = applied_ty(
        db,
        resolve_class(db, "demo", "Dog"),
        &[],
        Nullability::Nullable,
    );
    let box_int_nullable = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::Nullable,
    );
    let box_err = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(Type::new_error(db))],
        Nullability::NotNull,
    );
    let err_ty = Type::new_error(db);
    let never_ty = Type::new(db, TypeKind::Never, Nullability::NotNull);

    let bark = top_level_fn(&fx.db, fx.sf, "bark");
    let sum_ints = top_level_fn(&fx.db, fx.sf, "sumInts");

    // Nullable receiver passes class/type-arg check so the call reports K12004.
    assert!(takes_receiver(&ctx, &bark, Some(dog_nullable)));
    assert!(takes_receiver(&ctx, &sum_ints, Some(box_int_nullable)));

    // Error and Nothing receivers recover as applicable.
    assert!(takes_receiver(&ctx, &bark, Some(err_ty)));
    assert!(takes_receiver(&ctx, &bark, Some(never_ty)));
    assert!(takes_receiver(&ctx, &sum_ints, Some(err_ty)));
    assert!(takes_receiver(&ctx, &sum_ints, Some(box_err)));
}

#[test]
fn type_parameter_and_intersection_receivers_are_checked_via_upper_bounds() {
    let fx = fixture();
    let db = fx.db.db();

    let bark = top_level_fn(&fx.db, fx.sf, "bark");
    let speak = top_level_fn(&fx.db, fx.sf, "speak");
    let greet = top_level_fn(&fx.db, fx.sf, "greet");
    let describe = top_level_fn(&fx.db, fx.sf, "describe");
    let sum_ints = top_level_fn(&fx.db, fx.sf, "sumInts");

    // `<U : Animal>` matches Animal.speak(), not Dog.bark().
    let animal_host_idx = top_level_index(&fx.db, fx.sf, "genericAnimalHost");
    let ctx_animal = context_for(db, fx.sf, animal_host_idx, 0);
    let u_animal_owner = source_method_type_param_owner(
        db,
        fx.sf.file_id(db),
        &ItemLoc::top_level(animal_host_idx),
        0,
        "genericAnimalHost",
    );
    let u_animal = Type::new(
        db,
        TypeKind::TypeParam {
            owner: u_animal_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert!(takes_receiver(&ctx_animal, &speak, Some(u_animal)));
    assert!(!takes_receiver(&ctx_animal, &bark, Some(u_animal)));

    // `<U : Box<Int>>` checks parameterized upper bound type arguments.
    let box_host_idx = top_level_index(&fx.db, fx.sf, "genericIntBoxHost");
    let ctx_box = context_for(db, fx.sf, box_host_idx, 0);
    let u_box_owner = source_method_type_param_owner(
        db,
        fx.sf.file_id(db),
        &ItemLoc::top_level(box_host_idx),
        0,
        "genericIntBoxHost",
    );
    let u_box = Type::new(
        db,
        TypeKind::TypeParam {
            owner: u_box_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert!(takes_receiver(&ctx_box, &sum_ints, Some(u_box)));

    // Unbounded `<U>` has empty concrete bounds: fits Any.describe(), not Dog.bark().
    let unb_host_idx = top_level_index(&fx.db, fx.sf, "genericUnboundedHost");
    let ctx_unb = context_for(db, fx.sf, unb_host_idx, 0);
    let u_unb_owner = source_method_type_param_owner(
        db,
        fx.sf.file_id(db),
        &ItemLoc::top_level(unb_host_idx),
        0,
        "genericUnboundedHost",
    );
    let u_unb = Type::new(
        db,
        TypeKind::TypeParam {
            owner: u_unb_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert!(takes_receiver(&ctx_unb, &describe, Some(u_unb)));
    assert!(!takes_receiver(&ctx_unb, &bark, Some(u_unb)));

    // Intersection receiver exposes all component bounds.
    let animal_ty = applied_ty(
        db,
        resolve_class(db, "demo", "Animal"),
        &[],
        Nullability::NotNull,
    );
    let named_ty = applied_ty(
        db,
        resolve_class(db, "demo", "Named"),
        &[],
        Nullability::NotNull,
    );
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([animal_ty, named_ty])),
        Nullability::NotNull,
    );
    assert!(takes_receiver(&ctx_animal, &speak, Some(intersection)));
    assert!(takes_receiver(&ctx_animal, &greet, Some(intersection)));
    assert!(!takes_receiver(&ctx_animal, &bark, Some(intersection)));
}

#[test]
fn dispatched_member_extension_function_type_and_builder_receiver_checks() {
    let fx = fixture();
    let db = fx.db.db();
    let host_idx = top_level_index(&fx.db, fx.sf, "host");
    let mut ctx = context_for(db, fx.sf, host_idx, 0);

    let scope_id = resolve_class(db, "demo", "Scope");
    let box_id = resolve_class(db, "demo", "Box");
    let int_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let consume_name = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };
    let scope_str = applied_ty(
        db,
        scope_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let reached = Reached::through(&ctx, consume_name, scope_str);

    let box_str = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let box_int = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    assert!(takes_receiver(&ctx, &reached, Some(box_str)));
    assert!(!takes_receiver(&ctx, &reached, Some(box_int)));

    // Function type receiver checked through its parameterized FunctionN class.
    let invoke_twice = top_level_fn(&fx.db, fx.sf, "invokeTwice");
    let matching_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty]),
            ret: str_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let wrong_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([str_ty]),
            ret: str_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(takes_receiver(&ctx, &invoke_twice, Some(matching_fn)));
    assert!(!takes_receiver(&ctx, &invoke_twice, Some(wrong_fn)));

    // PCLA builder receiver variable checked via builder_receiver_fits.
    let literal_expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let var_id = ctx.pcla.variable(literal_expr, 0);
    let var_ty = Type::new(
        db,
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let box_var = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(var_ty)],
        Nullability::NotNull,
    );
    let sum_ints = top_level_fn(&fx.db, fx.sf, "sumInts");

    // Unconstrained builder variable fits Box<Int>.
    assert!(takes_receiver(&ctx, &sum_ints, Some(box_var)));

    // Pinning var_id to String makes Box<var_id> incompatible with Box<Int>.
    assert!(ctx.pcla.record(
        db,
        var_id,
        Bound {
            kind: BoundKind::Equal,
            ty: str_ty,
            source: BoundSource::Receiver,
        },
        literal_expr,
    ));
    assert!(!takes_receiver(&ctx, &sum_ints, Some(box_var)));
}
