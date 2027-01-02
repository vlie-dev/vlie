// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind, WarningEnhancementOrigin};
use vlie_type_views::platform_reading::{
    canonicalize_identities_in_view, canonicalize_type_in_view,
};

#[test]
fn canonicalize_type_in_view_projects_java_types_and_preserves_warning_enhancement() {
    let (mut db, sf) = TestDb::single_kotlin("class Box");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let box_ty = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let java_int = Type::new_primitive(db, PrimitiveType::Int);
    let java_int_array = Type::new(db, TypeKind::Array(java_int), Nullability::NotNull);

    let kotlin_int = canonicalize_type_in_view(db, view, java_int);
    assert_eq!(
        vlie_type_views::kotlin_view::primitive_of(db, kotlin_int),
        Some(PrimitiveType::Int)
    );
    assert!(matches!(kotlin_int.kind(db), TypeKind::Applied { .. }));

    // Unchanged base type carrying a Java-typed WarningEnhancement must
    // project the enhancement's type while preserving the base type.
    let enhanced = box_ty.with_warning_enhancement(
        db,
        java_int_array,
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let canonical = canonicalize_type_in_view(db, view, enhanced);
    let ew = canonical
        .warning_enhancement(db)
        .expect("warning enhancement preserved");
    assert_eq!(ew.origin, WarningEnhancementOrigin::JavaAnnotation);
    assert_eq!(
        vlie_type_views::kotlin_view::array_element(db, view, ew.ty)
            .and_then(|e| vlie_type_views::kotlin_view::primitive_of(db, e)),
        Some(PrimitiveType::Int)
    );
}

#[test]
fn canonicalize_identities_in_view_survives_deep_nesting_without_projecting_primitives() {
    let (mut db, sf) = TestDb::single_kotlin("class Box");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let java_int = Type::new_primitive(db, PrimitiveType::Int);

    assert_eq!(
        canonicalize_identities_in_view(db, view, java_int),
        java_int
    );

    let mut deep = java_int;
    for _ in 0..200 {
        deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
    }
    let projected = canonicalize_type_in_view(db, view, deep);
    assert!(matches!(projected.kind(db), TypeKind::Flexible { .. }));
    assert!(!projected.has_java_type(db));
}
