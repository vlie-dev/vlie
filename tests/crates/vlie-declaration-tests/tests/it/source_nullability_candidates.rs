// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability::{self, Nullable, Unknown};

use vlie_declaration_index::{normalized_java_declarations, source_declarations};
use vlie_item_tree::{Item, MemberItem, TypeRef};

fn nullability(ty: &TypeRef) -> Nullability {
    let TypeRef::Named { nullable, .. } = ty.unannotated() else {
        panic!("expected a named type: {ty:?}");
    };
    *nullable
}

#[test]
fn enum_constant_bodies_normalize_types_in_their_own_scope() {
    let mut db = TestDb::new();
    db.add_java("package androidx.annotation; public @interface Nullable {}");
    let (file, _) = db.add_java(
        "import androidx.annotation.Nullable; enum E { \
           FIRST { @Nullable String field; class Nested { @Nullable String field; } }, \
           SECOND { @Nullable String field; @interface Nullable {} \
                    class Nested { @Nullable String field; } }; \
         }",
    );
    db.seal_workspace();
    let raw = vlie_item_tree::queries::item_tree(db.db(), file);
    let Item::Class(raw_class) = &raw.items[0] else {
        panic!()
    };
    assert!(vlie_declaration_index::source_nullability::candidates::contains_candidate(raw_class));
    let tree = source_declarations(db.db(), file);
    let Item::Class(class) = &tree.items[0] else {
        panic!()
    };
    for (name, expected) in [("FIRST", Nullable), ("SECOND", Unknown)] {
        let constant = class
            .members
            .iter()
            .find_map(|member| match member {
                MemberItem::EnumConstant(constant) if constant.name.as_str() == name => {
                    Some(constant)
                }
                _ => None,
            })
            .unwrap();
        let MemberItem::Field(field) = &constant.body_members[0] else {
            panic!()
        };
        assert_eq!(nullability(&field.type_ref), expected);
        let nested = constant
            .body_members
            .iter()
            .find_map(|member| match member {
                MemberItem::Nested(class)
                    if class.name.as_ref().is_some_and(|n| n.as_str() == "Nested") =>
                {
                    Some(class)
                }
                _ => None,
            })
            .unwrap();
        let MemberItem::Field(field) = &nested.members[0] else {
            panic!()
        };
        assert_eq!(nullability(&field.type_ref), expected);
    }
}

#[test]
fn files_without_candidates_share_the_raw_tree() {
    let (mut db, file) = TestDb::single_java(
        "class C<T extends Box<@Other String>> { @Other String field; \
         enum E { VALUE { @Deprecated String field; } }; } class Box<T> {}",
    );
    db.seal_workspace();
    let raw = vlie_item_tree::queries::item_tree(db.db(), file);
    let Item::Class(class) = &raw.items[0] else {
        panic!()
    };
    assert!(!vlie_declaration_index::source_nullability::candidates::contains_candidate(class));
    assert!(std::sync::Arc::ptr_eq(
        raw,
        normalized_java_declarations(db.db(), file)
    ));
}
