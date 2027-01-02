// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_item_tree::{Item, Name, implied_permits};
use vlie_test_mocks::TestDb;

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
fn implicit_permits_respects_package_lexical_scope_and_imports() {
    let mut db = TestDb::new();
    let (pkg_qualified_sf, _) = db.add_java(
        "package p;\n\
         sealed interface Shape {}\n\
         final class Circle implements p.Shape {}\n\
         class Outer { sealed interface Inner {} }\n\
         final class Sub implements p.Outer.Inner {}\n",
    );
    let (siblings_sf, _) = db.add_java(
        "package p;\n\
         class A {\n\
             sealed interface Node {}\n\
             final class SubA implements Node {}\n\
         }\n\
         class B {\n\
             sealed interface Node {}\n\
             final class SubB implements Node {}\n\
         }\n\
         class C { final class SubC implements Node {} }\n\
         class D { final class SubD implements A.Node {} }\n\
         class Shadow {\n\
             class A {}\n\
             final class SubShadow implements A.Node {}\n\
         }\n",
    );
    let (external_import_sf, _) = db.add_java(
        "package p;\n\
         import other.Node;\n\
         import p.A.*;\n\
         class A { sealed interface Node {} }\n\
         final class Sub implements Node {}\n",
    );
    let (explicit_import_sf, _) = db.add_java(
        "package p;\n\
         import p.Outer.Inner;\n\
         class Outer { sealed interface Inner {} }\n\
         final class Sub implements Inner {}\n",
    );
    let (wildcard_import_sf, _) = db.add_java(
        "package p;\n\
         import p.Outer.*;\n\
         class Outer { sealed interface Inner {} }\n\
         final class Sub implements Inner {}\n",
    );
    db.seal_workspace();

    // 1. Package-qualified `p.Shape` and `p.Outer.Inner`.
    let pkg_tree = vlie_item_tree::queries::item_tree(db.db(), pkg_qualified_sf);
    let Item::Class(shape) = &pkg_tree.items[0] else {
        panic!("expected Shape");
    };
    assert_eq!(permit_names(shape), vec!["Circle"]);
    let Item::Class(outer) = &pkg_tree.items[2] else {
        panic!("expected Outer");
    };
    let vlie_item_tree::MemberItem::Nested(inner) = &outer.members[0] else {
        panic!("expected Inner");
    };
    assert_eq!(permit_names(inner), vec!["Sub"]);
    assert_eq!(
        implied_permits(pkg_tree, &[SmolStr::new("Outer"), SmolStr::new("Inner")]).len(),
        1
    );

    // 2. Sibling nested sealed interfaces with the same simple name + lexical shadowing.
    let sib_tree = vlie_item_tree::queries::item_tree(db.db(), siblings_sf);
    let Item::Class(a) = &sib_tree.items[0] else {
        panic!("expected A");
    };
    let vlie_item_tree::MemberItem::Nested(a_node) = &a.members[0] else {
        panic!("expected A.Node");
    };
    assert_eq!(permit_names(a_node), vec!["A.SubA", "D.SubD"]);

    let Item::Class(b) = &sib_tree.items[1] else {
        panic!("expected B");
    };
    let vlie_item_tree::MemberItem::Nested(b_node) = &b.members[0] else {
        panic!("expected B.Node");
    };
    assert_eq!(permit_names(b_node), vec!["B.SubB"]);

    // 3. Explicit external import `import other.Node` shadows `import p.A.*`.
    let ext_tree = vlie_item_tree::queries::item_tree(db.db(), external_import_sf);
    let Item::Class(ext_a) = &ext_tree.items[0] else {
        panic!("expected A");
    };
    let vlie_item_tree::MemberItem::Nested(ext_node) = &ext_a.members[0] else {
        panic!("expected A.Node");
    };
    assert!(permit_names(ext_node).is_empty());

    // 4. Explicit `import p.Outer.Inner` and wildcard `import p.Outer.*`.
    for sf in [explicit_import_sf, wildcard_import_sf] {
        let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
        let Item::Class(outer) = &tree.items[0] else {
            panic!("expected Outer");
        };
        let vlie_item_tree::MemberItem::Nested(inner) = &outer.members[0] else {
            panic!("expected Inner");
        };
        assert_eq!(permit_names(inner), vec!["Sub"]);
    }
}

#[test]
fn implicit_permits_resolves_inherited_cu_member_types() {
    let mut db = TestDb::new();
    let (inherited_sf, _) = db.add_java(
        "class Base { sealed interface S {} }\n\
         class Derived extends Base {\n\
             final class Sub1 implements S {}\n\
             final class Sub2 implements Derived.S {}\n\
         }\n\
         final class Top implements Derived.S {}\n\
         final class OwnSuper extends Base implements S {}\n\
         final class OwnQualified extends Base implements OwnQualified.S {}\n",
    );
    let (forward_and_multilevel_sf, _) = db.add_java(
        "package p;\n\
         final class Top implements C.S {}\n\
         final class PkgQualified implements p.C.S {}\n\
         class C extends B {\n\
             final class Sub implements S {}\n\
         }\n\
         class B extends A {}\n\
         class A { sealed interface S {} }\n",
    );
    let (cyclic_sf, _) = db.add_java(
        "class A extends B { sealed interface S {} }\n\
         class B extends A { final class Sub implements S {} }\n\
         class Cyc1 extends Cyc2 {}\n\
         class Cyc2 extends Cyc1 { final class Sub implements Missing {} }\n",
    );
    let (shadow_sf, _) = db.add_java(
        "class Base { sealed interface S {} }\n\
         class Derived extends Base {\n\
             sealed interface S {}\n\
             final class Sub implements S {}\n\
         }\n\
         class Outer {\n\
             sealed interface T {}\n\
             class Parent { sealed interface T {} }\n\
             class Child extends Parent {\n\
                 final class Sub implements T {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    // 1. Direct inherited member type (unqualified in Derived, qualified in Derived and top-level),
    //    while excluding Sub's own supertypes.
    let inh_tree = vlie_item_tree::queries::item_tree(db.db(), inherited_sf);
    let Item::Class(base) = &inh_tree.items[0] else {
        panic!("expected Base");
    };
    let vlie_item_tree::MemberItem::Nested(base_s) = &base.members[0] else {
        panic!("expected Base.S");
    };
    assert_eq!(
        permit_names(base_s),
        vec!["Derived.Sub1", "Derived.Sub2", "Top"]
    );

    // 2. Forward declarations and multi-level inheritance (including package-qualified).
    let fwd_tree = vlie_item_tree::queries::item_tree(db.db(), forward_and_multilevel_sf);
    let Item::Class(a_cls) = &fwd_tree.items[4] else {
        panic!("expected A");
    };
    let vlie_item_tree::MemberItem::Nested(a_s) = &a_cls.members[0] else {
        panic!("expected A.S");
    };
    assert_eq!(permit_names(a_s), vec!["Top", "PkgQualified", "C.Sub"]);

    // 3. Cyclic classes terminate cleanly and resolve inherited member types.
    let cyc_tree = vlie_item_tree::queries::item_tree(db.db(), cyclic_sf);
    let Item::Class(cyc_a) = &cyc_tree.items[0] else {
        panic!("expected A");
    };
    let vlie_item_tree::MemberItem::Nested(cyc_s) = &cyc_a.members[0] else {
        panic!("expected A.S");
    };
    assert_eq!(permit_names(cyc_s), vec!["B.Sub"]);

    // 4. Lexical shadowing: direct member beats inherited; inherited member of
    //    inner enclosing class beats member of outer enclosing class.
    let sh_tree = vlie_item_tree::queries::item_tree(db.db(), shadow_sf);
    let Item::Class(sh_base) = &sh_tree.items[0] else {
        panic!("expected Base");
    };
    let vlie_item_tree::MemberItem::Nested(sh_base_s) = &sh_base.members[0] else {
        panic!("expected Base.S");
    };
    assert!(permit_names(sh_base_s).is_empty());

    let Item::Class(sh_derived) = &sh_tree.items[1] else {
        panic!("expected Derived");
    };
    let vlie_item_tree::MemberItem::Nested(sh_derived_s) = &sh_derived.members[0] else {
        panic!("expected Derived.S");
    };
    assert_eq!(permit_names(sh_derived_s), vec!["Derived.Sub"]);

    let Item::Class(outer) = &sh_tree.items[2] else {
        panic!("expected Outer");
    };
    let vlie_item_tree::MemberItem::Nested(outer_t) = &outer.members[0] else {
        panic!("expected Outer.T");
    };
    assert!(permit_names(outer_t).is_empty());

    let vlie_item_tree::MemberItem::Nested(parent) = &outer.members[1] else {
        panic!("expected Outer.Parent");
    };
    let vlie_item_tree::MemberItem::Nested(parent_t) = &parent.members[0] else {
        panic!("expected Outer.Parent.T");
    };
    assert_eq!(permit_names(parent_t), vec!["Outer.Child.Sub"]);
}
