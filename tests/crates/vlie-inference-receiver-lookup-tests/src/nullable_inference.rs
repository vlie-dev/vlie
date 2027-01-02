// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_context::{context::InferenceContext, state::OwnTypeParams};
use vlie_inference_receiver_lookup::nullable_inference::*;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_hierarchy::kotlin_nullability::definitely_non_null;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

#[test]
fn widens_through_outer_and_intersection_and_handles_deep_types() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"
            class Holder<T>
            class Outer<T> { inner class Inner }
            interface Serializable
            class MutableList<T>
            class ReadList<out T>
            fun f() {}
            "#,
    );
    db.seal_workspace();
    let db = db.db();
    let file_id = sf.file_id(db);
    let func = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(5),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db, func);
    let fim = file_import_map(db, sf);
    let ctx = InferenceContext::new(db, func, bwsm, fim);

    let holder =
        vlie_declaration_index::resolve_type_id(db, "", "Holder").expect("Holder resolves");
    let outer_id =
        vlie_declaration_index::resolve_type_id(db, "", "Outer").expect("Outer resolves");
    let inner_id = TypeId::new(
        db,
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["Outer", "Inner"]),
    );
    let serializable = vlie_declaration_index::resolve_type_id(db, "", "Serializable")
        .expect("Serializable resolves");
    let mutable_list = vlie_declaration_index::resolve_type_id(db, "", "MutableList")
        .expect("MutableList resolves");
    let read_list =
        vlie_declaration_index::resolve_type_id(db, "", "ReadList").expect("ReadList resolves");

    let callee_owner = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("", &["Callee"]),
    );
    let variable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder,
            index: 0,
        },
        Nullability::NotNull,
    );
    let dnn = definitely_non_null(db, ctx.view, variable);
    let param_a = Type::new(
        db,
        TypeKind::TypeParam {
            owner: callee_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let own = OwnTypeParams {
        owner: callee_owner,
        names: Box::new([SmolStr::new_static("A")]),
        bounds: vec![vec![]],
        rigid_params: None,
    };

    // `Outer<A>.Inner` requires exact `A` via `Applied::outer`, so `T & Any` widens to `T`.
    let outer_a = Type::new(
        db,
        TypeKind::Applied {
            base: outer_id,
            args: Box::new([TypeArg::Invariant(param_a)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let outer_a_inner = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([]),
            outer: Some(outer_a),
        },
        Nullability::NotNull,
    );
    let mut solved = [dnn];
    widen_to_type_variables(&ctx, &own, outer_a_inner, &[], &mut solved);
    assert_eq!(
        solved[0], variable,
        "Outer<A>.Inner must widen T & Any to T"
    );

    // `given` containing `Outer<T & Any>.Inner` suppresses widening via `mentions` on `outer`.
    let outer_dnn = Type::new(
        db,
        TypeKind::Applied {
            base: outer_id,
            args: Box::new([TypeArg::Invariant(dnn)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let outer_dnn_inner = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([]),
            outer: Some(outer_dnn),
        },
        Nullability::NotNull,
    );
    let mut solved = [dnn];
    widen_to_type_variables(&ctx, &own, outer_a_inner, &[outer_dnn_inner], &mut solved);
    assert_eq!(
        solved[0], dnn,
        "given Outer<T & Any>.Inner must keep T & Any"
    );

    // `MutableList<A> & Serializable` requires exact `A` via `Intersection`.
    let ml_a = Type::new(
        db,
        TypeKind::Applied {
            base: mutable_list,
            args: Box::new([TypeArg::Invariant(param_a)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let ser_ty = Type::new(
        db,
        TypeKind::Applied {
            base: serializable,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let intersection_res = Type::new(
        db,
        TypeKind::Intersection(Box::new([ml_a, ser_ty])),
        Nullability::NotNull,
    );
    let mut solved = [dnn];
    widen_to_type_variables(&ctx, &own, intersection_res, &[], &mut solved);
    assert_eq!(
        solved[0], variable,
        "MutableList<A> & Serializable must widen T & Any to T"
    );

    // Deeply nested types stay stack-safe, report unknown at the visit cap,
    // and cause `widen_to_type_variables` to stay conservative.
    let mut deep_covariant = ml_a;
    let mut deep_array = dnn;
    let mut deep_no_match = ser_ty;
    for _ in 0..700 {
        deep_covariant = Type::new(
            db,
            TypeKind::Applied {
                base: read_list,
                args: Box::new([TypeArg::Invariant(deep_covariant)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        deep_array = Type::new(db, TypeKind::Array(deep_array), Nullability::NotNull);
        deep_no_match = Type::new(db, TypeKind::Array(deep_no_match), Nullability::NotNull);
    }
    let mut solved = [dnn];
    widen_to_type_variables(&ctx, &own, deep_covariant, &[], &mut solved);
    assert_eq!(solved[0], dnn, "capped exactness must keep T & Any");
    let mut solved = [dnn];
    widen_to_type_variables(&ctx, &own, outer_a_inner, &[deep_no_match], &mut solved);
    assert_eq!(solved[0], dnn, "unvisited parts may mention T & Any");
    let mut solved = [dnn];
    widen_to_type_variables(&ctx, &own, outer_a_inner, &[deep_array], &mut solved);
    assert_eq!(
        solved[0], dnn,
        "capped `mentions` must conservatively keep T & Any"
    );
}

#[test]
fn exactness_is_invariant_or_contravariant_and_covariance_recurses() {
    use crate::fixture::{applied, array, context, kotlin, nominal};
    let (fixture, file) =
        kotlin("class Holder<T>\nclass Invariant<T>\nclass Out<out T>\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let holder = vlie_declaration_index::resolve_type_id(db, "", "Holder").unwrap();
    let source_variable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder,
            index: 0,
        },
        Nullability::NotNull,
    );
    let dnn = definitely_non_null(db, ctx.view, source_variable);
    let owner = nominal(db, "p", "Method");
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let other_variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 1 },
        Nullability::NotNull,
    );
    let invariant = vlie_declaration_index::resolve_type_id(db, "", "Invariant").unwrap();
    let out = vlie_declaration_index::resolve_type_id(db, "", "Out").unwrap();
    let own = OwnTypeParams {
        owner,
        names: Box::new(["A".into()]),
        bounds: vec![vec![]],
        rigid_params: None,
    };
    for (result, expected) in [
        (variable, dnn),
        (
            applied(db, invariant, &[TypeArg::Invariant(variable)]),
            source_variable,
        ),
        (applied(db, invariant, &[TypeArg::Covariant(variable)]), dnn),
        (
            applied(db, invariant, &[TypeArg::Contravariant(variable)]),
            source_variable,
        ),
        (applied(db, out, &[TypeArg::Invariant(variable)]), dnn),
        (
            applied(db, out, &[TypeArg::Invariant(array(db, variable))]),
            source_variable,
        ),
        (array(db, other_variable), dnn),
    ] {
        let mut solved = [dnn];
        widen_to_type_variables(&ctx, &own, result, &[], &mut solved);
        assert_eq!(solved[0], expected);
    }
}
