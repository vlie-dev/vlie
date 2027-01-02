// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for `vlie_inference_interface::body_inference_hooks` when no
//! `BodyInferenceProvider` is linked into the test binary.
//!
//! Link-time `inventory` registration is process-wide, so the unregistered
//! fallback path must run in its own binary without any `inventory::submit!`.

use vlie_test_support as _;

use vlie_declaration_index::{ClassViewKey, declared_member_loc, resolve_type_id_from};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_interface::body_inference_hooks::{
    anonymous_supertype, as_viewed, completed_lexical_ancestor, declared_member_function,
    first_stage_inference, fn_inferred_return_type, implicit_return_is_acyclic, inference_cyclic,
    inferred_member_return_type, omitted_member_type, property_type_from_body,
};
use vlie_item_tree::TypeRef;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

fn sample_java_db() -> (TestDb, vlie_salsa::SourceFile) {
    let (mut db, file) = TestDb::single_java(
        "package demo;\n\
         class Sample {\n\
             int first() { return 1; }\n\
             String second() { return \"a\"; }\n\
             class Nested {\n\
                 void inner() {}\n\
             }\n\
         }",
    );
    db.seal_workspace();
    (db, file)
}

#[test]
fn unregistered_hooks_return_defaults_and_fallback_member_loc() {
    let (db, file) = sample_java_db();
    let db = db.db();
    let file_id = file.file_id(db);
    let view = ClassViewKey::of_file(db, file_id);
    let owner = resolve_type_id_from(db, file_id, "demo", "Sample").expect("Sample resolved");
    let loc = ItemLoc::top_level(0);
    let func = FunctionLoc::of_member(db, file_id, loc.clone(), 0);
    let written = TypeRef::Primitive(vlie_item_tree::PrimitiveType::Int);

    assert_eq!(anonymous_supertype(db, func, 0), None);
    assert_eq!(anonymous_supertype(db, func, u32::MAX), None);
    assert_eq!(omitted_member_type(db, view, owner, 0, &written), None);
    assert_eq!(inferred_member_return_type(db, view, file, &loc, 0), None);
    assert_eq!(fn_inferred_return_type(db, func), None);
    assert_eq!(property_type_from_body(db, func), None);
    assert!(!implicit_return_is_acyclic(db, func));

    let (expected_loc, expected_idx) = declared_member_loc(db, view, file, &loc, 1);
    let expected_fn = FunctionLoc::of_member(db, file_id, expected_loc, expected_idx);
    assert_eq!(
        declared_member_function(db, view, file, &loc, 1),
        expected_fn
    );
}

#[test]
fn unregistered_as_viewed_preserves_every_type_kind_unchanged() {
    let (db, file) = sample_java_db();
    let db = db.db();
    let file_id = file.file_id(db);
    let view = ClassViewKey::of_file(db, file_id);
    let sample_id = resolve_type_id_from(db, file_id, "demo", "Sample").expect("Sample");
    let err_id = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p", &["Missing"]),
    );

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let applied_ty = Type::new(
        db,
        TypeKind::Applied {
            base: sample_id,
            args: Box::new([TypeArg::Invariant(int_ty)]),
            outer: None,
        },
        Nullability::Nullable,
    );
    let array_ty = Type::new(db, TypeKind::Array(applied_ty), Nullability::Unknown);
    let flex_ty = Type::new(
        db,
        TypeKind::Flexible {
            lower: applied_ty,
            upper: applied_ty.or_null(db),
        },
        Nullability::Unknown,
    );
    let err_applied = Type::new(
        db,
        TypeKind::Applied {
            base: err_id,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );

    for ty in [
        int_ty,
        Type::new_unit(db),
        Type::new_error(db),
        Type::null_type(db),
        applied_ty,
        array_ty,
        flex_ty,
        err_applied,
    ] {
        assert_eq!(as_viewed(db, view, file, ty), ty);
        assert_eq!(as_viewed(db, ClassViewKey::POOL, file, ty), ty);
    }
}

#[test]
fn unregistered_inference_result_hooks_return_empty_results() {
    let (db, file) = sample_java_db();
    let db = db.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);

    for result in [
        inference_cyclic(db, func),
        first_stage_inference(db, func),
        completed_lexical_ancestor(db, func),
    ] {
        assert!(result.expr_types.is_empty());
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.anonymous_supertype(0), None);
    }
}

#[test]
fn unregistered_declared_member_function_handles_nested_and_pool_views() {
    let (db, file) = sample_java_db();
    let db = db.db();
    let file_id = file.file_id(db);
    let nested_loc = ItemLoc::top_level(0).nested(0);

    for view in [ClassViewKey::of_file(db, file_id), ClassViewKey::POOL] {
        for member_index in [0, 1, 99] {
            let (loc, idx) = declared_member_loc(db, view, file, &nested_loc, member_index);
            let expected = FunctionLoc::of_member(db, file_id, loc, idx);
            assert_eq!(
                declared_member_function(db, view, file, &nested_loc, member_index),
                expected,
                "view={view:?} member_index={member_index}"
            );
        }
    }
}

#[test]
fn unregistered_hooks_are_consistent_across_threads() {
    let handles: Vec<_> = (0..4)
        .map(|i| {
            std::thread::spawn(move || {
                let (db, file) = sample_java_db();
                let db = db.db();
                let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
                assert_eq!(anonymous_supertype(db, func, i), None);
                assert!(!implicit_return_is_acyclic(db, func));
                assert!(inference_cyclic(db, func).expr_types.is_empty());
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("worker thread completed");
    }
}
