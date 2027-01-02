// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use smol_str::SmolStr;
use vlie_declaration_index::decl_provider::{
    kotlin_builtins::{builtin_descriptors, kotlin_builtin_type_id},
    kotlin_builtins_members::kotlin_type_ref,
};
use vlie_item_tree::Modifiers;
use vlie_type_model::Nullability;

#[test]
fn every_builtin_resolves_in_its_own_package_with_known_supertypes() {
    let db = TestDb::new();
    let db = db.db();
    for (package, builtin) in builtin_descriptors() {
        let id = kotlin_builtin_type_id(db, builtin.name).expect("a builtin resolves");
        assert_eq!(id.fqn(db).package.as_str(), package, "{}", builtin.name);
        let decl = vlie_declaration_index::type_decl(db, id);
        assert_eq!(decl.kind(db), builtin.kind, "{}", builtin.name);
        let supertypes = decl.binary_supertypes(db).unwrap();
        assert!(supertypes.complete, "{}", builtin.name);
        assert_eq!(supertypes.superclass.is_none(), builtin.name == "Any");
        assert_eq!(supertypes.interfaces.len(), builtin.interface_count());
        for supertype in supertypes.interfaces.iter() {
            let expected = vlie_declaration_index::type_decl(db, *supertype)
                .type_params(db)
                .len();
            let given = decl.supertype_type_args(db, *supertype).len();
            assert_eq!(given, expected, "{}", builtin.name);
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
