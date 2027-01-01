// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_item_tree::{Item, Name};
use vlie_item_tree::collector::fill_implicit_permits;
use vlie_salsa::TestDb;

fn permit_names(class: &vlie_item_tree::ClassItem) -> Vec<String> {
    class
        .permits
        .iter()
        .map(|ty| match ty {
            vlie_item_tree::TypeRef::Named {
                qualifier, name, ..
            } => {
                if qualifier.is_empty() {
                    name.as_str().to_owned()
                } else {
                    let prefix = qualifier
                        .iter()
                        .map(Name::as_str)
                        .collect::<Vec<_>>()
                        .join(".");
                    format!("{prefix}.{name}")
                }
            }
            other => panic!("expected named permit, got {other:?}"),
        })
        .collect()
}

#[test]
fn fill_implicit_permits_handles_sealed_and_enum_and_skips_plain_classes() {
    let mut db = TestDb::new();
    let (plain_sf, _) =
        db.add_java("class Base {} class Child extends Base {} enum Plain { A }");
    let (sealed_sf, _) = db.add_java(
        "sealed interface Shape {} \
         final class Circle implements Shape {} \
         class Outer { sealed class Inner {} final class Sub extends Outer.Inner {} } \
         enum WithBody { A { void f() {} }; } \
         class EnumSub extends WithBody {}",
    );
    db.seal_workspace();

    // Plain classes are skipped without cloning their Arc<ClassItem>.
    let plain_tree = vlie_item_tree::queries::item_tree(db.db(), plain_sf);
    let mut plain_items = plain_tree.items.clone();
    let Item::Class(before_ptr) = &plain_items[0] else {
        panic!("expected Base");
    };
    let saved = Arc::clone(before_ptr);
    fill_implicit_permits(
        plain_tree.package.as_ref(),
        &plain_tree.imports,
        &mut plain_items,
    );
    let Item::Class(after_ptr) = &plain_items[0] else {
        panic!("expected Base");
    };
    assert!(Arc::ptr_eq(&saved, after_ptr));

    // Sealed interface, nested sealed class, and enum with constant body all
    // receive their direct subtypes in declaration order.
    let sealed_tree = vlie_item_tree::queries::item_tree(db.db(), sealed_sf);
    let Item::Class(shape) = &sealed_tree.items[0] else {
        panic!("expected Shape");
    };
    assert_eq!(permit_names(shape), vec!["Circle"]);

    let Item::Class(outer) = &sealed_tree.items[2] else {
        panic!("expected Outer");
    };
    let vlie_item_tree::MemberItem::Nested(inner) = &outer.members[0] else {
        panic!("expected Inner");
    };
    assert_eq!(permit_names(inner), vec!["Outer.Sub"]);

    let Item::Class(with_body) = &sealed_tree.items[3] else {
        panic!("expected WithBody");
    };
    assert_eq!(permit_names(with_body), vec!["EnumSub"]);
}
