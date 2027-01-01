// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;

use std::sync::Arc;
use vlie_salsa::{Db, TypeId, DeclOrigin};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_index::declaration_resolver::DirectSupertypes;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::{MemberItem, Name, TypeRef, Visibility};
use vlie_declarations_kotlin::override_visibility::{Overriding, widest_overridden_with};

/// Lightweight supertype resolver for unit tests in `vlie-declarations-kotlin`, where
/// `vlie-name-resolution` is not linked.
fn test_supertypes<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> DirectSupertypes<'db> {
    let decl = vlie_declaration_index::type_decl_in(db, key, class);
    let index = vlie_declaration_index::workspace_type_index(db);
    let pkg = class.fqn(db).package;
    let resolve = |ty: &TypeRef| match ty.unannotated() {
        TypeRef::Named {
            qualifier, name, ..
        } => {
            let target_pkg = if qualifier.is_empty() {
                pkg.to_string()
            } else {
                qualifier
                    .iter()
                    .map(Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".")
            };
            index.lookup(&target_pkg, name.as_str()).first().copied()
        }
        _ => None,
    };
    let superclass = decl.superclass().and_then(|ty| resolve(&ty));
    let interfaces = decl
        .interfaces()
        .iter()
        .filter_map(resolve)
        .collect::<Arc<[_]>>();
    DirectSupertypes {
        superclass,
        interfaces,
        complete: true,
    }
}

#[test]
fn is_underscore_property_matches_java_getter_name() {
    let mut db = TestDb::new();
    db.add_java(
        "package p; public class Base { protected boolean is_open() { return true; } }",
    );
    let (kt_file, kt_id) = db
        .add_kotlin("package p\nclass Sub : Base() { override val is_open: Boolean = false }");
    db.seal_workspace();
    let tree = vlie_item_tree::queries::item_tree(db.db(), kt_file);
    let sub_loc = ItemLoc::top_level(0);
    let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
    let MemberItem::Property(prop) = &sub.members[0] else {
        panic!("expected property");
    };
    let owner = TypeId::new(
        db.db(),
        DeclOrigin::Source(kt_id),
        vlie_declaration_index::compute_fqn(kt_id, tree, &sub_loc),
    );
    let vis = widest_overridden_with(
        db.db(),
        kt_id,
        tree,
        owner,
        &Overriding::of_property(prop),
        &test_supertypes,
    );
    assert_eq!(vis.member, Visibility::Protected);
}

#[test]
fn three_level_val_to_internal_var_to_public_var_preserves_internal_setter() {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_kotlin(
        "package p\n\
         open class A { open val x: Int = 0 }\n\
         open class B : A() { internal override var x: Int = 1 }\n\
         class C : B() { public override var x: Int = 2 }\n",
    );
    db.seal_workspace();
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let c_loc = ItemLoc::top_level(2);
    let c = vlie_declaration_index::navigate_class_item(tree, &c_loc).unwrap();
    let MemberItem::Property(prop) = &c.members[0] else {
        panic!("expected property");
    };
    let owner = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_declaration_index::compute_fqn(file_id, tree, &c_loc),
    );
    let vis = widest_overridden_with(
        db.db(),
        file_id,
        tree,
        owner,
        &Overriding::of_property(prop),
        &test_supertypes,
    );
    assert_eq!(vis.setter, Some(Visibility::Internal));
}

#[test]
fn same_file_class_shadows_kotlin_default_import_in_override_signature() {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_kotlin(
        "package p\n\
         class String\n\
         open class Base {\n\
             open fun take(x: kotlin.String) {}\n\
             protected open fun take(x: String) {}\n\
         }\n\
         class Sub : Base() {\n\
             override fun take(x: String) {}\n\
         }\n",
    );
    db.seal_workspace();
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let sub_loc = ItemLoc::top_level(2);
    let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
    let MemberItem::Method(f) = &sub.members[0] else {
        panic!("expected method");
    };
    let owner = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_declaration_index::compute_fqn(file_id, tree, &sub_loc),
    );
    let vis = widest_overridden_with(
        db.db(),
        file_id,
        tree,
        owner,
        &Overriding::of_function(f),
        &test_supertypes,
    );
    assert_eq!(vis.member, Visibility::Protected);
}

#[test]
fn inner_class_override_inherits_enclosing_class_type_params() {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             open fun f(x: Int) {}\n\
             protected open fun f(x: CharSequence) {}\n\
         }\n\
         class Outer<T : CharSequence> {\n\
             inner class Sub : Base() {\n\
                 override fun f(x: T) {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let sub_loc = ItemLoc::top_level(1).nested(0);
    let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
    let MemberItem::Method(f) = &sub.members[0] else {
        panic!("expected method");
    };
    let owner = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_declaration_index::compute_fqn(file_id, tree, &sub_loc),
    );
    let vis = widest_overridden_with(
        db.db(),
        file_id,
        tree,
        owner,
        &Overriding::of_function(f),
        &test_supertypes,
    );
    assert_eq!(vis.member, Visibility::Protected);
}

#[test]
fn high_arity_function_erases_to_function_n() {
    let mut db = TestDb::new();
    let params_23 = (0..23).map(|_| "Int").collect::<Vec<_>>().join(", ");
    let source = format!(
        "package p\n\
         open class Base {{\n\
             open fun f(x: () -> Unit) {{}}\n\
             protected open fun f(x: ({params_23}) -> Unit) {{}}\n\
         }}\n\
         class Sub : Base() {{\n\
             override fun f(x: ({params_23}) -> Unit) {{}}\n\
         }}\n"
    );
    let (file, file_id) = db.add_kotlin(&source);
    db.seal_workspace();
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let sub_loc = ItemLoc::top_level(1);
    let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
    let MemberItem::Method(f) = &sub.members[0] else {
        panic!("expected method");
    };
    let owner = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_declaration_index::compute_fqn(file_id, tree, &sub_loc),
    );
    let vis = widest_overridden_with(
        db.db(),
        file_id,
        tree,
        owner,
        &Overriding::of_function(f),
        &test_supertypes,
    );
    assert_eq!(vis.member, Visibility::Protected);
}
