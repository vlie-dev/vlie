// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Companion projection traversal work.

use vlie_item_tree::item_tree::{ClassItem, Item, ItemTree, MemberItem, Modifiers};
use vlie_test_mocks::TestDb;

fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
            _ => None,
        })
        .unwrap()
}

#[test]
fn companion_statics_scans_only_companion_appended_members() {
    use std::fmt::Write;

    let mut source = String::new();
    // Many earlier classes with appended members (overloads and getters/setters).
    for i in 0..30 {
        writeln!(
            source,
            "class Earlier{i} {{\n\
                 @JvmOverloads fun f(a: Int = 1, b: Int = 2, c: Int = 3): Int = a + b + c\n\
                 var prop: Int = 0\n\
             }}"
        )
        .unwrap();
    }
    source.push_str("class Target {\n    companion object {\n");
    for i in 0..40 {
        writeln!(
            source,
            "        @JvmStatic @JvmOverloads fun m{i}(a: Int, b: Int = 1, c: Int = 2): Int = a + b + c"
        )
        .unwrap();
    }
    source.push_str("    }\n}\n");

    let (mut db, file) = TestDb::single_kotlin(&source);
    db.seal_workspace();
    vlie_declarations_kotlin::jvm_projection::reset_companion_appended_scans();
    let p = vlie_declarations_kotlin::jvm_projection::jvm_projection(db.db(), file);
    let scans = vlie_declarations_kotlin::jvm_projection::companion_appended_scans();

    // 40 methods * 2 generated overloads each = 80 appended members in the companion.
    assert_eq!(scans, 80);

    let target = class(&p.tree, "Target");
    let static_m_count = target
        .members
        .iter()
        .filter(|m| {
            matches!(
                m,
                MemberItem::Method(f)
                    if f.name.as_str().starts_with('m') && f.modifiers.contains(Modifiers::STATIC)
            )
        })
        .count();
    // 40 base static methods + 80 static overloads = 120.
    assert_eq!(static_m_count, 120);
}
