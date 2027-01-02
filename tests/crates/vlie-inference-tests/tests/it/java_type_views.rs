// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};
use vlie_type_views::java_view::kotlin_type_for_java;

#[test]
fn flexible_java_reference_array_maps_to_jvm_array() {
    let db = TestDb::new();
    let db = db.db();
    let array_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["Array"]),
    );
    let string_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["String"]),
    );
    let elem = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::default(),
            outer: None,
        },
        Nullability::Unknown,
    );
    let lower = Type::new(
        db,
        TypeKind::Applied {
            base: array_id,
            args: Box::new([TypeArg::Invariant(elem)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let upper = Type::new(
        db,
        TypeKind::Applied {
            base: array_id,
            args: Box::new([TypeArg::Covariant(elem)]),
            outer: None,
        },
        Nullability::Nullable,
    );
    let flexible = Type::new(
        db,
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    );
    let jvm = kotlin_type_for_java(db, flexible);
    assert_eq!(jvm.nullability(db), Nullability::Unknown);
    assert!(matches!(jvm.kind(db), TypeKind::Array(_)));
}

#[test]
fn kotlin_star_and_contravariant_arrays_map_to_object_array() {
    let db = TestDb::new();
    let db = db.db();
    let array_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["Array"]),
    );
    let string_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["String"]),
    );
    let string_ty = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    for arg in [TypeArg::Star, TypeArg::Contravariant(string_ty)] {
        let kt_array = Type::new(
            db,
            TypeKind::Applied {
                base: array_id,
                args: Box::new([arg]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let jvm = kotlin_type_for_java(db, kt_array);
        let TypeKind::Array(elem) = jvm.kind(db) else {
            panic!("expected JVM array, got {:?}", jvm.kind(db));
        };
        assert!(matches!(
            elem.kind(db),
            TypeKind::Applied { base, args, .. }
                if args.is_empty()
                    && base.fqn_ref(db).package.as_str() == "java.lang"
                    && base.fqn_ref(db).class_path[..] == ["Object"]
        ));
    }
}

#[test]
fn deep_nested_conversion_is_stack_safe() {
    let db = TestDb::new();
    let db = db.db();
    let array_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["Array"]),
    );
    let mut ty = Type::new(
        db,
        TypeKind::Applied {
            base: TypeId::new(
                db,
                DeclOrigin::Bytecode,
                FqName::from_segments("kotlin", &["Int"]),
            ),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    const DEPTH: usize = 5_000;
    for _ in 0..DEPTH {
        ty = Type::new(
            db,
            TypeKind::Applied {
                base: array_id,
                args: Box::new([TypeArg::Invariant(ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
    }
    let mut jvm = kotlin_type_for_java(db, ty);
    let mut dims = 0usize;
    while let TypeKind::Array(inner) = jvm.kind(db) {
        dims += 1;
        jvm = *inner;
    }
    assert_eq!(dims, DEPTH);
}
