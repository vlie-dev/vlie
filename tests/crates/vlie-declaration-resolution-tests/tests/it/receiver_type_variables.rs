// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Java type variable offers through its bounds: member types
//! (JLS 6.5.5.2) and members (JLS 4.4, 4.9, 15.11).

use crate::common::{class, named_in_class, shown};
use smol_str::SmolStr;
use vlie_declaration_resolution::{
    MemberUse, bound_offers_member, file_import_map, type_var_member_type, type_var_offers_member,
};
use vlie_item_tree::{Item, MemberItem, Name, TypeParam};
use vlie_salsa::{Db, SourceFile, TestDb};

const TYPES: &str = "
class A { static class K {} class Inner {} interface Face {} enum E {} @interface Ann {}
  static class Deep { static class Down {} } private static class Hid {} }
interface B { class K {} class L {} }
class SubA extends A {}";

fn java(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(&format!("{source} {TYPES}"));
    db.seal_workspace();
    (db, file)
}

#[test]
fn a_class_type_variable_selects_a_static_member_type_of_its_first_bound_with_one() {
    for (source, ty, expected) in [
        ("class C<T extends A> {}", "T.K", "A.K"),
        ("class C<T extends A> {}", "T.Face", "A.Face"),
        ("class C<T extends A> {}", "T.E", "A.E"),
        ("class C<T extends A> {}", "T.Ann", "A.Ann"),
        ("class C<T extends A> {}", "T.Deep.Down", "A.Deep.Down"),
        ("class C<T extends A> {}", "T.Deep.Missing", "-"),
        ("class C<T extends SubA> {}", "T.K", "A.K"),
        // An inner class needs an instance, which a type variable doesn't give.
        ("class C<T extends A> {}", "T.Inner", "-"),
        ("class C<T extends A> {}", "T.Missing", "-"),
        ("class C<T> {}", "T.K", "-"),
        ("class C<T extends Missing> {}", "T.K", "-"),
        // Each bound in its order.
        ("class C<T extends A & B> {}", "T.K", "A.K"),
        ("class C<T extends A & B> {}", "T.L", "B.L"),
        // Through other variables.
        ("class C<T extends U, U extends A> {}", "T.K", "A.K"),
        ("class C<U extends A, T extends U> {}", "T.K", "A.K"),
        ("class C<T extends U, U extends T> {}", "T.K", "-"),
        ("class C<T extends T> {}", "T.K", "-"),
        (
            "class C<T extends V, U extends V, V extends T> {}",
            "U.K",
            "-",
        ),
        // Through a member type of another variable.
        (
            "class C<T extends U.Deep, U extends A> {}",
            "T.Down",
            "A.Deep.Down",
        ),
        ("class C<T extends U.X, U extends T.Y> {}", "T.K", "-"),
    ] {
        let (db, file) = java(source);
        assert_eq!(
            named_in_class(db.db(), file, &["C"], ty),
            expected,
            "{ty} in {source}"
        );
    }
}

#[test]
fn a_bound_is_written_outside_the_class_that_declares_the_variable() {
    // JLS 6.3, 8.1.2: a class's own member types are in scope in its body.
    for (source, at, ty, expected) in [
        (
            "class N { static class K {} } class C<T extends N> { static class N {} }",
            &["C"][..],
            "T.K",
            "N.K",
        ),
        (
            "class C<T extends N> { static class N { static class K {} } }",
            &["C"],
            "T.K",
            "-",
        ),
        (
            "class O { static class N { static class K {} } static class C<T extends N> {} }",
            &["O", "C"],
            "T.K",
            "O.N.K",
        ),
        // The variable of an outer class, read from an inner one that has a
        // class of the bound's name.
        (
            "class N { static class K {} } class O<T extends N> { class C { class N {} } }",
            &["O", "C"],
            "T.K",
            "N.K",
        ),
        (
            "class O<U extends A> { class C<T extends U> {} }",
            &["O", "C"],
            "T.K",
            "A.K",
        ),
        // A variable of the inner class hides the outer one of its name.
        (
            "class O<T extends A> { class C<T extends B> {} }",
            &["O", "C"],
            "T.L",
            "B.L",
        ),
        (
            "class O<T extends B> { class C<T> {} }",
            &["O", "C"],
            "T.L",
            "-",
        ),
    ] {
        let (db, file) = java(source);
        assert_eq!(
            named_in_class(db.db(), file, at, ty),
            expected,
            "{ty} in {at:?} of {source}"
        );
    }
}

/// The type parameters of the first member of the first class of `file`.
fn method_params(db: &dyn Db, file: SourceFile) -> Vec<TypeParam> {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let Item::Class(class) = &tree.items[0] else {
        panic!("the file starts with a class");
    };
    match &class.members[0] {
        MemberItem::Method(method) => method.type_params.to_vec(),
        MemberItem::Constructor(constructor) => constructor.type_params.to_vec(),
        _ => panic!("the class starts with a method"),
    }
}

#[test]
fn a_method_type_variable_reads_its_bounds_beside_its_siblings_in_its_class() {
    for (source, ty, expected) in [
        ("class C { <T extends A> void f() {} }", "T.K", "A.K"),
        ("class C { <T extends A> C() {} }", "T.K", "A.K"),
        (
            "class C { <T extends A> void f() {} }",
            "T.Deep.Down",
            "A.Deep.Down",
        ),
        ("class C { <T extends A> void f() {} }", "T.Inner", "-"),
        (
            "class C { <T extends U, U extends A> void f() {} }",
            "T.K",
            "A.K",
        ),
        (
            "class C { <T extends U, U extends T> void f() {} }",
            "T.K",
            "-",
        ),
        (
            "class C<V extends A> { <T extends V> void f() {} }",
            "T.K",
            "A.K",
        ),
        // The sibling hides the class's variable of its name.
        (
            "class C<U extends A> { <T extends U, U extends B> void f() {} }",
            "T.K",
            "B.K",
        ),
        // The class's members are in scope in a method's signature.
        (
            "class C { <T extends N> void f() {} static class N { static class K {} } }",
            "T.K",
            "C.N.K",
        ),
        ("class C { <T extends A & B> void f() {} }", "T.L", "B.L"),
        ("class C { <T> void f() {} }", "T.K", "-"),
    ] {
        let (db, file) = java(source);
        let db = db.db();
        let imports = file_import_map(db, file);
        let params = method_params(db, file);
        let mut segments = ty.split('.').skip(1).map(Name::new).collect::<Vec<_>>();
        let name = segments.pop().expect("a member");
        let found = type_var_member_type(
            db,
            &imports,
            &[SmolStr::new("C")],
            &params,
            &params[0].bounds,
            &segments,
            &name,
        );
        assert_eq!(shown(db, found), expected, "{ty} in {source}");
    }
}

#[test]
fn a_type_variable_has_the_members_its_bounds_declare_or_inherit() {
    use MemberUse::{Access, Invocation};
    let types = "
      class Base { int field; void method() {} private int hidden; private void shut() {}
        static int shared; static void statics() {} class In {} private class Shut {} }
      class Sub extends Base {}
      interface Face { void face(); static void only() {} int CONSTANT = 1; }
      interface SubFace extends Face {}";
    for (bounds, name, member_use, expected) in [
        ("Base", "method", Invocation, true),
        ("Base", "method", Access, false),
        ("Base", "field", Access, true),
        ("Base", "field", Invocation, false),
        ("Base", "shared", Access, true),
        ("Base", "statics", Invocation, true),
        ("Base", "In", Access, true),
        ("Base", "In", Invocation, false),
        // A private member is no member of a type variable.
        ("Base", "hidden", Access, false),
        ("Base", "shut", Invocation, false),
        ("Base", "Shut", Access, false),
        ("Base", "missing", Access, false),
        ("Sub", "method", Invocation, true),
        ("Sub", "In", Access, true),
        ("Base & Face", "face", Invocation, true),
        ("Base & Face", "method", Invocation, true),
        ("Base & Face", "CONSTANT", Access, true),
        ("SubFace", "face", Invocation, true),
        // A static method of an interface belongs to that interface alone, so
        // the intersection doesn't have it, and the sole bound does.
        ("Face", "only", Invocation, true),
        ("SubFace", "only", Invocation, false),
        ("Base & Face", "only", Invocation, false),
        ("Base & Face", "statics", Invocation, true),
        ("Missing", "method", Invocation, false),
    ] {
        let source = format!("class C {{ <T extends {bounds}> void f() {{}} }} {types}");
        let (mut db, file) = TestDb::single_java(&source);
        db.seal_workspace();
        let db = db.db();
        let params = method_params(db, file);
        let offers = type_var_offers_member(
            db,
            &file_import_map(db, file),
            &[SmolStr::new("C")],
            &params,
            &params[0].bounds,
            name,
            member_use,
        );
        assert_eq!(offers, expected, "{member_use:?} of {name} in {bounds}");
    }
}

#[test]
fn a_bound_alone_offers_the_static_methods_of_its_interface() {
    let (mut db, file) = TestDb::single_java(
        "interface Face { static void only() {} void face(); } class Base { static void of() {} }",
    );
    db.seal_workspace();
    let db = db.db();
    for (bound, name, sole_bound, expected) in [
        ("Face", "only", true, true),
        ("Face", "only", false, false),
        ("Face", "face", false, true),
        ("Base", "of", false, true),
    ] {
        let offers = bound_offers_member(
            db,
            class(db, bound),
            name,
            MemberUse::Invocation,
            file.file_id(db),
            sole_bound,
        );
        assert_eq!(offers, expected, "{bound}.{name}, sole: {sole_bound}");
    }
}
