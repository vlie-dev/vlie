// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class that stands for a row of a data frame.

use std::sync::Arc;

use vlie_core::Language;
use vlie_declaration_index::{TypeDecl, type_decl};
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_item_tree::item_tree::{Modifiers, Name, Variance};
use vlie_salsa::{BodyOwner, Db, DeclOrigin, FileId, FqName, SchemaLocation, TestDb, TypeId};

use super::show;

fn schema(db: &dyn Db, columns: &[&str]) -> (Arc<TypeDecl>, DeclOrigin) {
    let origin = DeclOrigin::Schema {
        location: SchemaLocation {
            file: FileId::new(1),
            top_level: None,
            nesting: Box::default(),
            owner: BodyOwner::Member(0),
            inner: Box::default(),
            call: 3,
        },
        columns: columns.iter().copied().map(Into::into).collect(),
    };
    let id = TypeId::new(db, origin.clone(), FqName::from_segments("p", &["Row"]));
    (type_decl(db, id), origin)
}

#[test]
fn a_column_is_a_value_of_the_row_and_a_column_of_the_frame() {
    let db = TestDb::new();
    let db = db.db();
    let (decl, origin) = schema(db, &["age", "full name"]);
    assert_eq!(decl.fqn(db).display(), "p.Row");
    assert_eq!(decl.origin(), origin);
    assert_eq!(decl.kind(db), DeclKind::Interface);
    assert!(decl.is_kotlin_class(db) && decl.modifiers(db).contains(Modifiers::ABSTRACT));
    assert!(decl.nested_types(db).is_empty() && decl.annotations(db).is_empty());
    assert!(decl.source_location(db).is_none());

    let parameters = decl.type_params(db);
    let names: Vec<_> = parameters.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["T0", "T1"], "one for each column");
    assert!(
        parameters
            .iter()
            .all(|p| p.variance == Variance::Invariant && p.bounds.is_empty())
    );

    let members = decl.members(db);
    let types: Vec<_> = members
        .iter()
        .map(|m| {
            assert!(matches!(
                m.kind,
                MemberDeclKind::Property { is_var: false, .. }
            ));
            let ty = decl.member_type_ref(db, m.member_index).expect("its type");
            (m.member_index, m.name.to_string(), show(&ty))
        })
        .collect();
    let column = |index: usize| format!("org.jetbrains.kotlinx.dataframe.DataColumn<'T{index}!>!");
    assert_eq!(
        types,
        [
            (0, "age".to_owned(), "'T0!".to_owned()),
            (1, "age".to_owned(), column(0)),
            (2, "full name".to_owned(), "'T1!".to_owned()),
            (3, "full name".to_owned(), column(1)),
        ]
    );
    for index in [4, 5, u32::MAX] {
        assert_eq!(decl.member_type_ref(db, index), None);
    }
    let named = decl.members_named_in(db, Language::Kotlin, &Name::new("age"));
    assert_eq!(named.len(), 2);
}

#[test]
fn a_schema_without_columns_has_no_members() {
    let db = TestDb::new();
    let db = db.db();
    let (decl, _) = schema(db, &[]);
    assert!(decl.members(db).is_empty() && decl.type_params(db).is_empty());
    assert_eq!(decl.member_type_ref(db, 0), None);
    assert_ne!(decl, schema(db, &["age"]).0);
    assert_eq!(decl, schema(db, &[]).0);
}
