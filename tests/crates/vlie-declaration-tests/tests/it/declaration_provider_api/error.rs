// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a class that can't be found answers, and the answers every kind of
//! declaration gives when it has nothing to say.

use vlie_core::{Language, TargetVersions};
use vlie_declaration_index::{ClassViewKey, TypeDecl, type_decl, type_decl_in};
use vlie_declaration_types::{CompanionFact, DeclKind, SYNTHETIC_ENUM_ENTRIES_INDEX};
use vlie_item_tree::item_tree::{Modifiers, Name, Visibility};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

use super::{Library, class_id};

#[test]
fn a_missing_class_is_an_error_without_members() {
    let library = Library::one(vec![super::stub("p.C")]);
    let db = library.db();
    let missing = [
        class_id(db, "p", &["Gone"]),
        class_id(db, "gone", &["C"]),
        class_id(db, "p", &["C", "In"]),
        TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["C"])),
    ];
    for id in missing {
        for decl in [
            type_decl(db, id),
            type_decl_in(db, ClassViewKey::of_file(db, library.kotlin), id),
        ] {
            assert_eq!(decl.kind(db), DeclKind::Error);
            assert_eq!(decl.origin(), DeclOrigin::Error);
            assert!(decl.fqn(db).class_path.is_empty());
            assert!(decl.members(db).is_empty());
        }
    }
    assert_eq!(library.decl("p", &["C"]).kind(db), DeclKind::Class);
}

#[test]
fn a_declaration_that_states_nothing_answers_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let decl = TypeDecl::error(0);
    assert_eq!(decl.visibility(db), Visibility::Public);
    assert_eq!(decl.modifiers(db), Modifiers::EMPTY);
    assert!(decl.type_params(db).is_empty());
    assert!(decl.type_param_bounds(db, 0).is_empty());
    assert!(decl.type_param_bound_vars(db, 0).is_empty());
    assert!(decl.nested_types(db).is_empty() && decl.annotations(db).is_empty());
    assert!(decl.source_location(db).is_none());
    assert!(decl.superclass().is_none() && decl.interfaces().is_empty());
    assert!(decl.permitted_subtypes(db).is_none());
    assert!(decl.record_component_type_refs(db).is_none());
    assert!(decl.class_copy().is_none());
    // Nothing is known about a companion, so its absence isn't a fact.
    assert!(matches!(decl.companion_fact(db), CompanionFact::Unknown));
    for index in [0, SYNTHETIC_ENUM_ENTRIES_INDEX] {
        assert_eq!(decl.member_type_ref(db, index), None);
        assert!(decl.member(db, index).is_none());
    }
    for language in [Language::Java, Language::Kotlin] {
        let found = decl.members_named_in(db, language, &Name::new("entries"));
        assert!(found.is_empty());
    }
    assert!(decl.member_param_type_refs(db, 0).is_empty());
    assert!(decl.member_param_names(0).is_empty());
    assert_eq!(decl.member_param_count(db, 0), None);
    assert!(!decl.member_declares_type_params(db, 0));
    assert!(decl.member_throws(db, 0).is_none() && decl.member_constant(db, 0).is_none());
    assert!(decl.member_generic_signature(db, 0).is_none());
    assert!(decl.member_kotlin_param_shape(db, 0).is_none());
    assert!(decl.member_kotlin_value_params(db, 0).is_none());
    assert!(decl.member_contract(db, 0).is_empty());
    assert!(decl.member_inline_param_kind(db, 0, 0).is_none());
    assert!(
        decl.member_param_allows_non_local_return(db, 0, 0)
            .is_none()
    );
    assert!(decl.java_member_nullability_info(db, 0).is_none());
    assert!(decl.rejected_at(db, &TargetVersions::default()).is_none());
    assert!(!decl.is_inner_class(db) && !decl.is_kotlin_class(db));
    assert!(!decl.is_kotlin_file_facade(db) && !decl.is_kotlin_multifile_facade(db));
}
