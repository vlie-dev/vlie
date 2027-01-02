// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::resolve_type_id_in_view;
use vlie_test_mocks::TestDb;

use vlie_declaration_index::ClassViewKey;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_overrides::override_table::{override_table, resolved_supertype_members};

#[test]
fn uncertain_delegated_conflict_propagates_to_slot_and_subclass() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface A {\n\
             fun f(s: String)\n\
         }\n\
         interface B {\n\
             fun f(s: String)\n\
         }\n\
         open class C(a: A, b: B) : A by a, B by b {\n\
             fun f(s: Missing) {}\n\
         }\n\
         class Sub(a: A, b: B) : C(a, b)",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let c_id = resolve_type_id_in_view(db, view, "", "C").expect("C");
    let c_table = override_table(db, view, c_id);
    assert!(c_table.complete);
    let delegated_f = c_table
        .delegated
        .iter()
        .find(|d| d.member.name.as_str() == "f")
        .expect("delegated f on C");
    assert!(delegated_f.ambiguous);
    assert!(
        delegated_f.uncertain,
        "unresolved own overload must mark delegated conflict uncertain"
    );
    let c_f_slot = c_table
        .slots
        .iter()
        .find(|s| {
            s.members
                .iter()
                .any(|&p| c_table.inherited[p].name.as_str() == "f")
        })
        .expect("inherited f slot on C");
    assert!(
        c_f_slot.uncertain,
        "uncertain delegated member must mark the matching slot uncertain on C"
    );

    let c_type = Type::new(
        db,
        TypeKind::Applied {
            base: c_id,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let c_super = resolved_supertype_members(db, view, c_type);
    assert!(
        !c_super.uncertain_members().is_empty(),
        "supertype_members must preserve uncertain delegated members for subclasses"
    );

    let sub_id = resolve_type_id_in_view(db, view, "", "Sub").expect("Sub");
    let sub_table = override_table(db, view, sub_id);
    assert!(sub_table.complete);
    let sub_f_slot = sub_table
        .slots
        .iter()
        .find(|s| {
            s.members.iter().any(|&p| {
                let m = &sub_table.inherited[p];
                m.name.as_str() == "f"
                    && m.parameters.first().is_some_and(|param| param.ty.is_some())
            })
        })
        .expect("inherited f(String) slot on Sub");
    assert!(
        sub_f_slot.uncertain,
        "uncertain delegated member inherited from C must mark Sub's slot uncertain"
    );
}
