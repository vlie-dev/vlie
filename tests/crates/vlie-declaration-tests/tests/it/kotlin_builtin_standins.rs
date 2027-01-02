// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;

use smol_str::SmolStr;
use vlie_declaration_index::{is_kotlin_builtin, kotlin_builtin_names, kotlin_builtin_type_id};
use vlie_declaration_types::DeclKind;
use vlie_item_tree::{Modifiers, Name, TypeRef};
use vlie_type_model::Nullability;

fn kotlin_type_ref(name: &str, nullable: Nullability) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::new([Name::new("kotlin")]),
        name: Name::new(name),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable,
    }
}

#[test]
fn every_builtin_resolves_in_its_own_package_with_known_supertypes() {
    let db = TestDb::new();
    let db = db.db();
    let functions = (0..23).flat_map(|n| [format!("Function{n}"), format!("SuspendFunction{n}")]);
    let names = kotlin_builtin_names().map(str::to_owned).chain(functions);
    for name in names {
        let id = kotlin_builtin_type_id(db, &name).expect("a builtin resolves");
        assert!(is_kotlin_builtin(&id.fqn(db)), "{name}");
        let decl = vlie_declaration_index::type_decl(db, id);
        assert_eq!(decl.fqn(db), id.fqn(db), "{name}");
        assert_ne!(decl.kind(db), DeclKind::Error, "{name}");
        let supertypes = decl.binary_supertypes(db).unwrap();
        assert!(supertypes.complete, "{name}");
        assert_eq!(supertypes.superclass.is_none(), name == "Any");
        assert_eq!(
            supertypes.interfaces.len(),
            decl.interfaces().len(),
            "{name}"
        );
        for supertype in supertypes.interfaces.iter() {
            let expected = vlie_declaration_index::type_decl(db, *supertype)
                .type_params(db)
                .len();
            let given = decl.supertype_type_args(db, *supertype).len();
            assert_eq!(given, expected, "{name}");
        }
    }
}

#[test]
fn any_standin_models_its_three_methods_and_open_abstract_modalities() {
    let db = TestDb::new();
    let db = db.db();

    let any = kotlin_builtin_type_id(db, "Any").expect("Any resolves");
    let any_decl = vlie_declaration_index::type_decl(db, any);
    assert!(any_decl.modifiers(db).contains(Modifiers::OPEN));
    let members = any_decl.members(db);
    let names: Vec<_> = members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["equals", "hashCode", "toString"]);
    assert_eq!(any_decl.member_param_count(db, 0), Some(1));
    assert_eq!(any_decl.member_param_count(db, 1), Some(0));
    assert_eq!(any_decl.member_param_count(db, 2), Some(0));
    assert_eq!(
        any_decl.member_param_names(0),
        &[Some(SmolStr::new_static("other"))]
    );
    assert_eq!(
        any_decl.member_param_type_refs(db, 0).as_ref(),
        &[kotlin_type_ref("Any", Nullability::Nullable)]
    );
    assert_eq!(
        any_decl.member_type_ref(db, 0),
        Some(kotlin_type_ref("Boolean", Nullability::NotNull))
    );
    assert_eq!(
        any_decl.member_type_ref(db, 1),
        Some(kotlin_type_ref("Int", Nullability::NotNull))
    );
    assert_eq!(
        any_decl.member_type_ref(db, 2),
        Some(kotlin_type_ref("String", Nullability::NotNull))
    );

    let throwable = kotlin_builtin_type_id(db, "Throwable").unwrap();
    assert!(
        vlie_declaration_index::type_decl(db, throwable)
            .modifiers(db)
            .contains(Modifiers::OPEN)
    );
    let number = kotlin_builtin_type_id(db, "Number").unwrap();
    assert!(
        vlie_declaration_index::type_decl(db, number)
            .modifiers(db)
            .contains(Modifiers::ABSTRACT)
    );
    let enum_cls = kotlin_builtin_type_id(db, "Enum").unwrap();
    assert!(
        vlie_declaration_index::type_decl(db, enum_cls)
            .modifiers(db)
            .contains(Modifiers::ABSTRACT)
    );
    let string = kotlin_builtin_type_id(db, "String").unwrap();
    assert_eq!(
        vlie_declaration_index::type_decl(db, string).modifiers(db),
        Modifiers::EMPTY
    );
}
