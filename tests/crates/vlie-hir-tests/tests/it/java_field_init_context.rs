// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_lower_java::{FieldInit, FieldInitBody, JavaFieldInitLowering};
use vlie_hir_model::FunctionLoc;
use vlie_item_tree::MemberItem;
use vlie_test_mocks::TestDb;

#[test]
fn field_init_context_lowers_declared_and_local_classes_in_its_file() {
    let mut db = TestDb::new();
    let source = "
        class First {
            static final int s;
            static { s = 1; }
            final int a;
            First() { a = 1; }
            First(int n) { a = n; }
            void m() {
                class Local { final int x; Local() { x = 1; } }
            }
        }
        class Second { final int b; }
    ";
    let (file, id) = db.add_java(source);
    let (_, other_id) = db.add_java("class Other { final int b; }");
    db.seal_workspace();
    let db = db.db();
    let lowering = JavaFieldInitLowering::new(db, file).expect("Java file");
    let loc = |file_id, index| {
        FunctionLoc::of_member(
            db,
            file_id,
            vlie_declaration_types::ItemLoc::top_level(index),
            0,
        )
    };
    let first = loc(id, 0);
    let assert_field = |init: FieldInitBody<'_>, name: &str| {
        let [(_, range)] = init.fields.as_ref() else {
            panic!("expected exactly one blank final field");
        };
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            name
        );
    };
    assert_field(lowering.lower(first, FieldInit::Static).unwrap(), "s");
    let first_class =
        vlie_declaration_index::navigate_class_item(lowering.tree(), first.item_loc(db).unwrap())
            .expect("first class");
    let constructors: Vec<_> = first_class
        .members
        .iter()
        .enumerate()
        .filter_map(|(index, member)| {
            matches!(member, MemberItem::Constructor(_)).then_some(index as u32)
        })
        .collect();
    assert_eq!(constructors.len(), 2);
    for index in constructors {
        assert_field(
            lowering
                .lower(first, FieldInit::Constructor(index))
                .unwrap(),
            "a",
        );
    }
    assert_field(
        lowering
            .lower(loc(id, 1), FieldInit::DefaultConstructor)
            .unwrap(),
        "b",
    );
    let mut local = lowering.local_class_inits();
    assert_eq!(local.len(), 1);
    let (scope, kind, init) = local.pop().unwrap();
    assert_eq!(scope, first);
    assert!(matches!(kind, FieldInit::Constructor(0)));
    assert_field(init, "x");
    assert!(
        lowering
            .lower(loc(other_id, 0), FieldInit::DefaultConstructor)
            .is_none()
    );
}
