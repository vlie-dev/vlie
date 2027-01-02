// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{FileId, Language};
use vlie_item_tree::{Item, MemberItem, TypeRef, extract_item_tree};
use vlie_parse_queries::{AstNode, ParseMode};

#[test]
fn java_type_annotations_belong_to_the_nested_type() {
    let source = "class C { List<@NonNull String> items; }";
    let parsed = vlie_parse_queries::parse_java(source, ParseMode::Diet).tree();
    let tree = extract_item_tree(FileId::new(0), parsed.syntax(), Language::Java);
    let [Item::Class(class)] = &tree.items[..] else {
        panic!("one class: {tree:?}");
    };
    let [MemberItem::Field(field)] = &class.members[..] else {
        panic!("one field: {class:?}");
    };
    assert!(field.annotations.is_empty(), "{field:?}");
    let TypeRef::Named {
        name, type_args, ..
    } = &field.type_ref
    else {
        panic!("`List` has no annotation: {field:?}");
    };
    assert_eq!(name.as_str(), "List");
    let [
        TypeRef::Annotated {
            annotations,
            outward: 0,
            inner,
        },
    ] = &type_args[..]
    else {
        panic!("one annotated argument: {type_args:?}");
    };
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].name.as_str(), "NonNull");
    assert!(matches!(&**inner, TypeRef::Named { name, .. } if name.as_str() == "String"));
}
