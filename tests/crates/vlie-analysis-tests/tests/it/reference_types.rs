// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::reference_types::class_of;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

#[test]
fn class_of_unwraps_flexible_types() {
    let db = vlie_salsa::TestDb::new();
    let db_ref = db.db();
    let target = TypeId::new(
        db_ref,
        vlie_salsa::DeclOrigin::Bytecode,
        vlie_salsa::FqName::new(
            smol_str::SmolStr::new("p"),
            vec![smol_str::SmolStr::new("Target")].into_boxed_slice(),
        ),
    );
    let applied = Type::new(
        db_ref,
        TypeKind::Applied {
            base: target,
            args: Box::new([]),
            outer: None,
        },
        vlie_type_model::Nullability::NotNull,
    );
    let flexible = Type::new(
        db_ref,
        TypeKind::Flexible {
            lower: applied,
            upper: applied,
        },
        vlie_type_model::Nullability::NotNull,
    );
    assert_eq!(class_of(db_ref, flexible), Some(target));
}
