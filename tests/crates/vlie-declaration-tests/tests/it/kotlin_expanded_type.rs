// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declarations_kotlin::{ExpandedType, expand_kotlin_type, item_loc_class_path};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::{Item, MemberItem, Name, TypeRef, queries::item_tree};
use vlie_salsa::TestDb;

/// The expansion of function `name`'s return type in the last file of
/// `files`, which sit in one workspace.
fn expansion(files: &[&str], name: &str) -> ExpandedType {
    let mut db = TestDb::new();
    let mut last = None;
    for text in files {
        last = Some(db.add_kotlin(text));
    }
    db.seal_workspace();
    let (source, file) = last.expect("a file");
    let tree = item_tree(db.db(), source);
    let ret = tree
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(f) if f.name.as_str() == name => f.return_type.clone(),
            _ => None,
        })
        .expect("a function with a return type");
    assert!(matches!(ret, TypeRef::Named { .. }));
    expand_kotlin_type(db.db(), file, &[], &ret)
}

/// A type parameter of a class around the type hides its name where it is
/// the whole name, and not the package of its name before a dot.
#[test]
fn a_type_parameter_hides_no_package_before_a_dot() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("class C<kotlin, Unit>");
    db.seal_workspace();
    let expansion = |qualifier: &[&str]| {
        let qualifier: Vec<_> = qualifier.iter().copied().map(Name::new).collect();
        let written = TypeRef::named(qualifier, Name::new("Unit"));
        expand_kotlin_type(db.db(), file, &[Name::new("C")], &written)
    };
    assert_eq!(expansion(&["kotlin"]), ExpandedType::Unit);
    assert_eq!(expansion(&[]), ExpandedType::Other);
}

#[test]
fn an_invalid_nothing_return_alias_expands_for_recovery() {
    let aliases = "package p\ntypealias Gone = Nothing\n";
    let user = "package p\nfun g(): Gone { while (true) {} }\n";
    assert_eq!(expansion(&[aliases, user], "g"), ExpandedType::Nothing);
}

#[test]
fn invalid_parameter_alias_expands_and_a_cycle_terminates() {
    let source = "typealias Param<T> = T\ntypealias Loop = Cycle\ntypealias Cycle = Loop\n\
                      fun c(): Param<Unit> {}\nfun d(): Loop {}\n";
    assert_eq!(expansion(&[source], "c"), ExpandedType::Unit);
    assert_eq!(expansion(&[source], "d"), ExpandedType::Other);
}

#[test]
fn unnamed_outer_class_stops_item_loc_class_path() {
    let mut db = TestDb::new();
    let (source, _) = db.add_kotlin("class Outer { class Mid { class Inner } }");
    db.seal_workspace();

    let base = item_tree(db.db(), source).as_ref().clone();
    let Item::Class(outer) = &base.items[0] else {
        panic!("expected top-level class");
    };
    let mid_idx = outer
        .members
        .iter()
        .position(|m| matches!(m, MemberItem::Nested(_)))
        .expect("nested Mid") as u32;
    let MemberItem::Nested(mid) = &outer.members[mid_idx as usize] else {
        panic!("expected Mid");
    };
    let inner_idx = mid
        .members
        .iter()
        .position(|m| matches!(m, MemberItem::Nested(_)))
        .expect("nested Inner") as u32;

    // Unnamed outermost class returns empty instead of treating Mid as top-level.
    let mut unnamed_top = base.clone();
    let Item::Class(top) = &mut unnamed_top.items[0] else {
        panic!("expected top-level class");
    };
    std::sync::Arc::make_mut(top).name = None;
    assert!(
        item_loc_class_path(&unnamed_top, &ItemLoc::top_level(0).nested(mid_idx)).is_empty()
    );

    // Unnamed intermediate class stops at Outer instead of skipping to Outer.Inner.
    let mut unnamed_mid = base;
    let Item::Class(outer_mut) = &mut unnamed_mid.items[0] else {
        panic!("expected top-level class");
    };
    let MemberItem::Nested(mid_mut) =
        &mut std::sync::Arc::make_mut(outer_mut).members[mid_idx as usize]
    else {
        panic!("expected Mid");
    };
    std::sync::Arc::make_mut(mid_mut).name = None;
    let loc = ItemLoc::top_level(0).nested(mid_idx).nested(inner_idx);
    assert_eq!(
        item_loc_class_path(&unnamed_mid, &loc),
        vec![Name::new("Outer")]
    );
}
