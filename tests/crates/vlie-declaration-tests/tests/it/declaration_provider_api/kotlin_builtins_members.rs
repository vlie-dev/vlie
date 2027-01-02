// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members of `kotlin.Any` and `kotlin.Unit`, and that no other modeled
//! builtin has one.

use std::sync::Arc;

use vlie_core::Language;
use vlie_declaration_index::{TypeDecl, kotlin_builtin_names, kotlin_builtin_type_id, type_decl};
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::item_tree::{Modifiers, Name, Visibility};
use vlie_salsa::{Db, TestDb};

use super::{show, shown};

fn builtin(db: &dyn Db, name: &str) -> Arc<TypeDecl> {
    type_decl(db, kotlin_builtin_type_id(db, name).expect("a builtin"))
}

#[test]
fn any_declares_three_open_methods() {
    let db = TestDb::new();
    let db = db.db();
    let decl = builtin(db, "Any");
    let shape: Vec<_> = decl
        .members(db)
        .iter()
        .map(|member| {
            let MemberDeclKind::Method {
                params,
                receiver_type_index: None,
                is_default: false,
            } = &member.kind
            else {
                panic!("{:?}", member.kind);
            };
            assert_eq!(member.visibility, Visibility::Public);
            assert!(member.modifiers.contains(Modifiers::OPEN));
            let index = member.member_index;
            assert_eq!(decl.member_param_count(db, index), Some(params.len()));
            format!(
                "{index} {}({}): {}",
                member.name,
                shown(&decl.member_param_type_refs(db, index)).join(", "),
                show(&decl.member_type_ref(db, index).expect("a result"))
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            "0 equals(kotlin.Any?): kotlin.Boolean!",
            "1 hashCode(): kotlin.Int!",
            "2 toString(): kotlin.String!",
        ]
    );
    // `equals` alone is called by an operator.
    let operators: Vec<_> = decl
        .members(db)
        .iter()
        .map(|m| m.modifiers.contains(Modifiers::OPERATOR))
        .collect();
    assert_eq!(operators, [true, false, false]);
    assert!(decl.member_param_names(1).is_empty());
    assert_eq!(decl.member_type_ref(db, 3), None);
    assert_eq!(decl.member_param_count(db, 3), None);
}

#[test]
fn the_instance_of_unit_is_a_field_java_alone_reads() {
    let db = TestDb::new();
    let db = db.db();
    let decl = builtin(db, "Unit");
    let instance = Name::new("INSTANCE");
    let found = decl.members_named_in(db, Language::Java, &instance);
    let field = found.first().expect("the field");
    assert!(matches!(
        field.kind,
        MemberDeclKind::Field { is_const: false }
    ));
    assert_eq!(field.modifiers, Modifiers::STATIC | Modifiers::FINAL);
    let ty = decl.member_type_ref(db, 0).expect("its type");
    assert_eq!(show(&ty), "kotlin.Unit!");
    // Kotlin writes `Unit` for the object.
    assert!(
        decl.members_named_in(db, Language::Kotlin, &instance)
            .is_empty()
    );
    assert_eq!(decl.member_type_ref(db, 1), None);
    assert_eq!(decl.member_param_count(db, 0), None);
    assert!(decl.member_param_type_refs(db, 0).is_empty());
    assert!(decl.member_param_names(0).is_empty());
}

#[test]
fn no_other_builtin_has_a_member() {
    let db = TestDb::new();
    let db = db.db();
    for name in kotlin_builtin_names().filter(|name| !matches!(*name, "Any" | "Unit")) {
        let decl = builtin(db, name);
        assert!(decl.members(db).is_empty(), "{name}");
        assert_eq!(decl.member_type_ref(db, 0), None, "{name}");
        assert_eq!(decl.member_param_count(db, 0), None, "{name}");
    }
}
