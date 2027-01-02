// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::reference_types::class_of;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

#[test]
fn class_of_unwraps_flexible_types() {
    let db = vlie_test_mocks::TestDb::new();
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

#[test]
fn closure_visits_supertypes_breadth_first_and_handles_cycles() {
    let (mut fixture, _) = vlie_test_mocks::TestDb::single_java(
        "package p; interface A extends B, C {} interface B extends D {} \
         interface C extends E, A {} interface D extends E {} interface E extends A {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let [a, b, c, d, e] = ["A", "B", "C", "D", "E"]
        .map(|name| vlie_declaration_index::resolve_type_id(db, "p", name).expect("type in graph"));
    // Diamond + cycle: A -> [B, C], B -> [D], C -> [E, A], D -> [E], E -> [A].
    let got = vlie_analysis_symbols::reference_types::all_supertypes(
        db,
        vlie_declaration_index::ClassViewKey::POOL,
        a,
    );
    assert_eq!(got, vec![b, c, d, e, a]);
}
