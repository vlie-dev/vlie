// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Locations of classes, members and functions in an item tree.

use std::sync::Arc;

use vlie_core::FileId;
use vlie_declaration_types::ItemLoc;
use vlie_declaration_types::item_nav::{
    ClassWalkEvent, class_member, compute_fqn, function_item, navigate_class_item,
    navigate_class_item_arc, walk_class,
};
use vlie_item_tree::{
    ClassItem, ClassKind, ConstructorItem, FieldItem, FileAstId, Item, ItemTree, MemberItem,
    Modifiers, Name, PrimitiveType, PropertyItem, TypeRef, Visibility,
};
use vlie_salsa::FqName;

use super::{declared_class, function, tree};

/// Members of `Outer`: 0 `first`, 1 `Mid`, 2 `second`, 3 `Last`. Members of
/// `Mid`: 0 `inMid`, 1 `Inner`.
fn java_tree() -> ItemTree {
    let mut last = declared_class("Last", vec![]);
    Arc::make_mut(&mut last).kind = ClassKind::Interface;
    let field = MemberItem::Field(FieldItem {
        ast_id: FileAstId(0),
        name: Name::new("inMid"),
        visibility: Visibility::PackagePrivate,
        modifiers: Modifiers::EMPTY,
        type_ref: TypeRef::Primitive(PrimitiveType::Int),
        annotations: Box::default(),
        has_initializer: false,
    });
    let inner = declared_class("Inner", vec![MemberItem::Method(function("deep"))]);
    let mid = declared_class("Mid", vec![field, MemberItem::Nested(inner)]);
    let outer = declared_class(
        "Outer",
        vec![
            MemberItem::Method(function("first")),
            MemberItem::Nested(mid),
            MemberItem::Method(function("second")),
            MemberItem::Nested(last),
        ],
    );
    let mut other = declared_class("Other", vec![]);
    Arc::make_mut(&mut other).kind = ClassKind::Enum;
    tree(&["p", "q"], vec![Item::Class(outer), Item::Class(other)])
}

fn property(name: &str) -> PropertyItem {
    PropertyItem {
        ast_id: FileAstId(0),
        name: Name::new(name),
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        type_ref: None,
        is_var: false,
        has_getter: false,
        has_setter: false,
        accessors: Box::default(),
        type_params: Box::default(),
        setter_visibility: None,
        has_delegate: false,
        has_initializer: true,
        explicit_field: None,
        annotations: Box::default(),
        receiver_type: None,
        context_params: Box::default(),
    }
}

fn loc(top_level: u32, nesting: &[u32]) -> ItemLoc {
    nesting
        .iter()
        .fold(ItemLoc::top_level(top_level), |loc, &index| {
            loc.nested(index)
        })
}

fn class_name(class: &ClassItem) -> &str {
    class.name.as_ref().map_or("<none>", Name::as_str)
}

fn member_name(member: &MemberItem) -> &str {
    match member {
        MemberItem::Method(m) => m.name.as_str(),
        MemberItem::Field(f) => f.name.as_str(),
        MemberItem::Nested(c) => class_name(c),
        _ => "<other>",
    }
}

#[test]
fn a_location_leads_to_its_class_through_the_raw_member_indices() {
    let tree = java_tree();
    for (loc, name) in [
        (loc(0, &[]), "Outer"),
        (loc(0, &[1]), "Mid"),
        (loc(0, &[1, 1]), "Inner"),
        (loc(0, &[3]), "Last"),
        (loc(1, &[]), "Other"),
    ] {
        let class = navigate_class_item(&tree, &loc).expect("a class");
        assert_eq!(class_name(class), name, "{loc:?}");
        let shared = navigate_class_item_arc(&tree, &loc).expect("a class");
        assert!(
            std::ptr::eq(class, Arc::as_ptr(shared)),
            "the item of the tree itself"
        );
    }
    for loc in [
        loc(2, &[]),
        loc(0, &[0]),
        loc(0, &[4]),
        loc(0, &[1, 0]),
        loc(0, &[1, 1, 0]),
        loc(0, &[3, 0]),
        loc(u32::MAX, &[]),
    ] {
        assert!(navigate_class_item(&tree, &loc).is_none(), "{loc:?}");
        assert!(navigate_class_item_arc(&tree, &loc).is_none(), "{loc:?}");
        assert!(class_member(&tree, &loc, 0).is_none(), "{loc:?}");
        assert!(function_item(&tree, &loc, 0).is_none(), "{loc:?}");
        assert_eq!(
            compute_fqn(FileId::new(0), &tree, &loc),
            FqName::empty(),
            "{loc:?}"
        );
    }
}

#[test]
fn a_member_is_found_by_its_index_in_its_own_class() {
    let tree = java_tree();
    let name_at = |loc: &ItemLoc, index| class_member(&tree, loc, index).map(member_name);
    for (index, name) in ["first", "Mid", "second", "Last"].into_iter().enumerate() {
        assert_eq!(name_at(&loc(0, &[]), index as u32), Some(name));
    }
    assert_eq!(name_at(&loc(0, &[1]), 0), Some("inMid"));
    assert_eq!(name_at(&loc(0, &[1, 1]), 0), Some("deep"));
    assert_eq!(name_at(&loc(0, &[]), 4), None);
    assert_eq!(name_at(&loc(0, &[3]), 0), None);
}

#[test]
fn a_function_is_a_top_level_one_or_a_method_of_the_class() {
    let constructor = ConstructorItem {
        ast_id: FileAstId(0),
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        type_params: Box::default(),
        params: Box::default(),
        annotations: Box::default(),
        throws: Box::default(),
    };
    let b = declared_class("B", vec![MemberItem::Method(function("inB"))]);
    let a = declared_class(
        "A",
        vec![
            MemberItem::Property(property("p")),
            MemberItem::Method(function("inA")),
            MemberItem::Nested(b),
            MemberItem::Constructor(constructor),
        ],
    );
    let tree = tree(
        &[],
        vec![
            Item::Function(function("top")),
            Item::Class(a),
            Item::Property(property("q")),
        ],
    );
    let at = |top_level, nesting: &[u32], index| {
        function_item(&tree, &loc(top_level, nesting), index).map(|f| f.name.as_str())
    };
    // A top-level function has no members, so its index isn't read.
    assert_eq!(at(0, &[], 0), Some("top"));
    assert_eq!(at(0, &[], 9), Some("top"));
    assert_eq!(at(0, &[0], 0), None);

    let Item::Class(a) = &tree.items[1] else {
        panic!("class A: {:?}", tree.items[1]);
    };
    let index_of = |wanted: fn(&MemberItem) -> bool| {
        a.members.iter().position(wanted).expect("a member") as u32
    };
    let method = index_of(|m| matches!(m, MemberItem::Method(_)));
    let nested = index_of(|m| matches!(m, MemberItem::Nested(_)));
    assert_eq!(at(1, &[], method), Some("inA"));
    assert_eq!(at(1, &[nested], 0), Some("inB"));
    for other in [
        nested,
        index_of(|m| matches!(m, MemberItem::Property(_))),
        index_of(|m| matches!(m, MemberItem::Constructor(_))),
        a.members.len() as u32,
    ] {
        assert_eq!(at(1, &[], other), None, "member {other}");
    }
    assert_eq!(at(2, &[], 0), None, "a top-level property");
}

/// One line per event: what, where, and for a member its index and name.
fn trace(class: &ClassItem, start: ItemLoc) -> Vec<String> {
    walk_class(class, start)
        .map(|event| match event {
            ClassWalkEvent::EnterClass(class, loc) => {
                format!(
                    "enter {} {}{:?}",
                    class_name(class),
                    loc.top_level,
                    loc.nesting
                )
            }
            ClassWalkEvent::Member {
                class,
                loc,
                index,
                member,
            } => format!(
                "{}.{} {index} {}{:?}",
                class_name(class),
                member_name(member),
                loc.top_level,
                loc.nesting
            ),
            ClassWalkEvent::LeaveClass(class, loc) => {
                format!(
                    "leave {} {}{:?}",
                    class_name(class),
                    loc.top_level,
                    loc.nesting
                )
            }
        })
        .collect()
}

#[test]
fn a_walk_meets_each_member_then_what_is_nested_in_it() {
    let tree = java_tree();
    let outer = navigate_class_item(&tree, &loc(0, &[])).expect("Outer");
    assert_eq!(
        trace(outer, loc(0, &[])),
        [
            "enter Outer 0[]",
            "Outer.first 0 0[]",
            "Outer.Mid 1 0[]",
            "enter Mid 0[1]",
            "Mid.inMid 0 0[1]",
            "Mid.Inner 1 0[1]",
            "enter Inner 0[1, 1]",
            "Inner.deep 0 0[1, 1]",
            "leave Inner 0[1, 1]",
            "leave Mid 0[1]",
            "Outer.second 2 0[]",
            "Outer.Last 3 0[]",
            "enter Last 0[3]",
            "leave Last 0[3]",
            "leave Outer 0[]",
        ]
    );
    // From a nested class the walk stays inside it and keeps its location.
    let inner = navigate_class_item(&tree, &loc(0, &[1, 1])).expect("Inner");
    assert_eq!(
        trace(inner, loc(0, &[1, 1])),
        [
            "enter Inner 0[1, 1]",
            "Inner.deep 0 0[1, 1]",
            "leave Inner 0[1, 1]",
        ]
    );
}

#[test]
fn each_location_of_a_walk_leads_back_to_its_class_and_member() {
    let tree = java_tree();
    let outer = navigate_class_item(&tree, &loc(0, &[])).expect("Outer");
    let mut members = 0;
    for event in walk_class(outer, loc(0, &[])) {
        match event {
            ClassWalkEvent::EnterClass(class, loc) | ClassWalkEvent::LeaveClass(class, loc) => {
                assert!(std::ptr::eq(
                    class,
                    navigate_class_item(&tree, &loc).expect("a class")
                ));
            }
            ClassWalkEvent::Member {
                loc, index, member, ..
            } => {
                members += 1;
                assert!(std::ptr::eq(
                    member,
                    class_member(&tree, &loc, index).expect("a member")
                ));
            }
        }
    }
    assert_eq!(members, 7);
}

/// A call per level would need more than this stack (REQ-9889).
#[test]
fn a_walk_of_deeply_nested_classes_needs_no_stack_per_level() {
    const DEPTH: usize = 1_000;
    const STACK: usize = 64 * 1024;
    let leaf = declared_class("A", vec![]);
    let mut class = Arc::clone(&leaf);
    for _ in 1..DEPTH {
        class = Arc::new(ClassItem {
            members: Box::new([MemberItem::Nested(class)]),
            ..ClassItem::clone(&leaf)
        });
    }
    let (entered, deepest) = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(scope, || {
                walk_class(&class, ItemLoc::top_level(0)).fold((0, 0), |(n, deep), event| {
                    match event {
                        ClassWalkEvent::EnterClass(_, loc) => (n + 1, deep.max(loc.nesting.len())),
                        _ => (n, deep),
                    }
                })
            })
            .expect("a thread")
            .join()
            .expect("the walk ends")
    });
    assert_eq!((entered, deepest), (DEPTH, DEPTH - 1));
}

fn fqn(tree: &ItemTree, top_level: u32, nesting: &[u32]) -> FqName {
    compute_fqn(FileId::new(0), tree, &loc(top_level, nesting))
}

#[test]
fn a_class_is_named_by_its_package_and_every_class_around_it() {
    let tree = java_tree();
    for (top_level, nesting, path) in [
        (0, &[][..], &["Outer"][..]),
        (0, &[1], &["Outer", "Mid"]),
        (0, &[1, 1], &["Outer", "Mid", "Inner"]),
        (1, &[], &["Other"]),
    ] {
        assert_eq!(
            fqn(&tree, top_level, nesting),
            FqName::from_segments("p.q", path)
        );
    }
    let unnamed = super::tree(
        &[],
        vec![
            Item::Class(declared_class(
                "A",
                vec![MemberItem::Nested(declared_class("B", vec![]))],
            )),
            Item::Function(function("f")),
        ],
    );
    assert_eq!(
        fqn(&unnamed, 0, &[0]),
        FqName::from_segments("", &["A", "B"])
    );
    assert_eq!(fqn(&unnamed, 1, &[]), FqName::empty(), "a function");
}

/// A class that the source leaves without a name adds no segment.
#[test]
fn a_class_without_a_name_adds_nothing_to_the_path() {
    let mut tree = tree(
        &["p"],
        vec![Item::Class(declared_class(
            "A",
            vec![MemberItem::Nested(declared_class("B", vec![]))],
        ))],
    );
    let Item::Class(named) = &tree.items[0] else {
        panic!("class A");
    };
    let nameless = ClassItem {
        name: None,
        ..ClassItem::clone(named)
    };
    tree.items[0] = Item::Class(Arc::new(nameless));
    assert_eq!(fqn(&tree, 0, &[]), FqName::from_segments("p", &[]));
    assert_eq!(fqn(&tree, 0, &[0]), FqName::from_segments("p", &["B"]));
}
