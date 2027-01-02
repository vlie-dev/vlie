// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_display::TypePrinter;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

#[test]
fn defaults_follow_spec() {
    let db = TestDb::default();
    let db = db.db();
    let printer = TypePrinter::new(db);
    // Kotlin style and short primitive and class names are on by default.
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(printer.display_type(int), "Int");
    let base = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("p", &["Target"]),
    );
    let leaf = Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert_eq!(printer.display_type(leaf), "Target");
    let nested = (0..3).fold(leaf, |element, _| {
        Type::new(db, TypeKind::Array(element), Nullability::NotNull)
    });
    // Three nested nodes render, and the node at depth three truncates.
    assert_eq!(printer.display_type(nested), "Array<Array<Array<...>>>");
    let array = Type::new(db, TypeKind::Array(leaf), Nullability::NotNull);
    assert_eq!(printer.display_type(array), "Array<Target>");
    let deeper = TypePrinter::new(db).with_max_depth(4);
    assert_eq!(deeper.display_type(nested), "Array<Array<Array<Target>>>");
}
