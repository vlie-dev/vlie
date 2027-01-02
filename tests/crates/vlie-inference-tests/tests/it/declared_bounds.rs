// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::TypeRef;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_hierarchy::declared_bounds::{
    bound_is_cyclic, bound_is_erroneous, declared_bounds_as_written, function_type_params,
};
use vlie_type_model::{Nullability, Type, TypeKind};

#[test]
fn java_source_bounds_preserve_resolved_nullability() {
    let mut fixture = TestDb::new();
    fixture.add_java("package androidx.annotation; public @interface Nullable {}");
    let (source, file) = fixture.add_java(
        "package p; import androidx.annotation.Nullable; \
             class C<T extends @Nullable Base, U extends Box<@Nullable Base>> { \
                 <V extends @Nullable Base, W extends Box<@Nullable Base>> void f() {} \
             } class Base {} class Box<X> {}",
    );
    let (_, reader) = fixture.add_kotlin("package p; fun read() {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, reader);
    let class = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["C"]),
    );
    let method = FunctionLoc::of_member(db, source.file_id(db), ItemLoc::top_level(0), 0);
    let (params, method_owner) = function_type_params(db, method).unwrap();
    assert!(matches!(
        params[0].bounds[0].unannotated(),
        TypeRef::Named {
            nullable: Nullability::Nullable,
            ..
        }
    ));
    for owner in [class, method_owner] {
        let direct = declared_bounds_as_written(db, view, owner, 0).unwrap()[0];
        assert_eq!(direct.nullability(db), Nullability::Nullable);
        let variable = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        assert!(vlie_type_hierarchy::kotlin_nullability::holds_null(
            db, view, variable
        ));
        let parameterized = declared_bounds_as_written(db, view, owner, 1).unwrap()[0];
        let TypeKind::Applied { args, .. } = parameterized.kind(db) else {
            panic!("expected a parameterized bound")
        };
        assert_eq!(
            args[0].inner().unwrap().nullability(db),
            Nullability::Nullable
        );
    }
}

#[test]
fn declared_bounds_missing_method_returns_none_and_detects_cycles() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "package p; class C<A extends B, B extends A, D extends E, E extends Number> { \
             <T extends A & D> void f() {} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let class = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["C"]),
    );
    assert!(bound_is_cyclic(db, view, class, 0));
    assert!(bound_is_cyclic(db, view, class, 1));
    assert!(!bound_is_cyclic(db, view, class, 2));
    let missing_method = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file,
            top_level: 0,
            nesting: Box::new([]),
            member_index: 99,
        },
        FqName::from_segments("p", &["C", "missing"]),
    );
    assert!(declared_bounds_as_written(db, view, missing_method, 0).is_none());
}

#[test]
fn doubly_nested_class_bound_resolves_grandparent_type_param() {
    let mut fixture = TestDb::new();
    let (_, file) =
        fixture.add_java("package p; class A<T> { class B { class C<U extends T> {} } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let a_tid = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["A"]),
    );
    let c_tid = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["A", "B", "C"]),
    );
    let bounds = declared_bounds_as_written(db, view, c_tid, 0).unwrap();
    assert_eq!(bounds.len(), 1);
    assert!(
        matches!(
            bounds[0].kind(db),
            TypeKind::TypeParam { owner, index: 0 } if *owner == a_tid
        ),
        "expected U's bound to resolve to A's T, got {:?}",
        bounds[0].kind(db)
    );
}

#[test]
fn java_type_param_as_additional_intersection_bound_is_erroneous() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public interface Runnable { void run(); }");
    let (_, file) = fixture.add_java("package p; class C<T, U extends Runnable & T> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let c_tid = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["C"]),
    );
    let bounds = declared_bounds_as_written(db, view, c_tid, 1).unwrap();
    assert!(
        bound_is_erroneous(db, view, c_tid, &bounds),
        "JLS 4.4 forbids a type parameter as an additional bound after &: {:?}",
        bounds
    );
}
