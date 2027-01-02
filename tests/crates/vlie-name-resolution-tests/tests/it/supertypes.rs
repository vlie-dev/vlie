// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The supertypes a class's written clauses name, by the scoping rules of
//! Java and Kotlin (REQ-6216).

use std::sync::Arc;

use crate::common::ty;
use vlie_declaration_index::{type_decl, workspace_type_index};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_name_resolution::{resolved_interfaces, resolved_superclass};
use vlie_salsa::{Db, TypeId};
use vlie_test_mocks::TestDb;

#[test]
fn java_superclass_resolves_to_supertype_index() {
    let mut db = TestDb::new();
    db.add_java("class Animal {}");
    db.add_java("class Dog extends Animal {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let animal_id = index.lookup("", "Animal").first().copied().unwrap();

    let dog = ty(db.db(), "", "Dog");
    let superclass = resolved_superclass(db.db(), dog);
    assert_eq!(superclass, Some(animal_id));
}

#[test]
fn java_explicit_extends_of_bare_unimported_java_lang_name_resolves() {
    // JLS 7.5.3: every compilation unit implicitly on-demand imports
    // `java.lang.*`. Regression test: `extends RuntimeException` (no
    // explicit import — how essentially every user-defined exception in
    // real code is written) used to resolve to no superclass at all,
    // since the same-package guess and the explicit-imports scan both
    // miss a bare java.lang name, and (unlike the no-`extends`-clause
    // case) that failure short-circuited before ever reaching the
    // implicit-`Object` fallback.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class RuntimeException {}");
    db.add_java("class MyException extends RuntimeException {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let runtime_ex_id = index
        .lookup("java.lang", "RuntimeException")
        .first()
        .copied()
        .unwrap();

    let my_ex = ty(db.db(), "", "MyException");
    assert_eq!(resolved_superclass(db.db(), my_ex), Some(runtime_ex_id));
}

#[test]
fn kotlin_superclass_resolves_to_supertype_index() {
    let mut db = TestDb::new();
    db.add_kotlin("open class Animal");
    db.add_kotlin("class Dog : Animal()");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let animal_id = index.lookup("", "Animal").first().copied().unwrap();

    let dog = ty(db.db(), "", "Dog");
    let superclass = resolved_superclass(db.db(), dog);
    assert_eq!(superclass, Some(animal_id));
}

#[test]
fn interfaces_resolve_to_multiple_indices() {
    let mut db = TestDb::new();
    db.add_java("interface A {}");
    db.add_java("interface B {}");
    db.add_java("class Foo implements A, B {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let a_id = index.lookup("", "A").first().copied().unwrap();
    let b_id = index.lookup("", "B").first().copied().unwrap();

    let foo = ty(db.db(), "", "Foo");
    let interfaces = resolved_interfaces(db.db(), foo);
    assert_eq!(interfaces.len(), 2);
    assert!(interfaces.contains(&a_id));
    assert!(interfaces.contains(&b_id));
}

#[test]
fn interface_imported_from_another_package_resolves() {
    // `resolve_type_ref_to_id`'s same-package guess can never see a
    // supertype named through an explicit import rather than declared in
    // this file's own package — regression test for the bug where every
    // cross-package `implements`/`extends` silently dropped the
    // supertype, making every inherited member (fields *and* methods)
    // unreachable by its unqualified name.
    let mut db = TestDb::new();
    db.add_java("package util; public interface IEntry {}");
    db.add_java("package pool; import util.IEntry; class Impl implements IEntry {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let entry_id = index.lookup("util", "IEntry").first().copied().unwrap();

    let impl_decl = ty(db.db(), "pool", "Impl");
    assert_eq!(resolved_interfaces(db.db(), impl_decl).as_ref(), [entry_id]);
}

#[test]
fn nested_interface_imported_from_another_package_resolves() {
    // Same gap as `interface_imported_from_another_package_resolves`, but
    // through a nested-type import (`import a.b.Outer.Inner`) — the
    // shape that broke HikariCP's `PoolEntry implements
    // ConcurrentBag.IConcurrentBagEntry` (via a plain import of the
    // nested interface).
    let mut db = TestDb::new();
    db.add_java("package util; public class Outer { public interface Inner {} }");
    db.add_java("package pool; import util.Outer.Inner; class Impl implements Inner {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let outer_id = index.lookup("util", "Outer").first().copied().unwrap();
    let inner_id = vlie_declaration_index::declared_nested_type_id(db.db(), outer_id, "Inner")
        .expect("Outer.Inner should resolve");

    let impl_decl = ty(db.db(), "pool", "Impl");
    assert_eq!(resolved_interfaces(db.db(), impl_decl).as_ref(), [inner_id]);
}

#[test]
fn qualified_superclass_via_import_of_enclosing_type_resolves() {
    // `extends Outer.Nested` where `Outer` is
    // reached only through an explicit single-type import of `Outer`
    // itself (not a literal package prefix, and not an import of
    // `Nested` directly) previously resolved to no superclass at all —
    // the qualified branch of `resolve_type_ref_to_id` only tried the
    // dotted qualifier as a literal package, with no fallback through
    // this file's own imports the way the unqualified branch already
    // has. This silently severed the whole superclass chain, hiding
    // every member declared on `Nested` (and its own ancestors) from
    // member lookup.
    let mut db = TestDb::new();
    db.add_java(
        "package util; public class Outer { public static class Nested { protected int out; } }",
    );
    db.add_java("package app; import util.Outer; class Impl extends Outer.Nested {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let outer_id = index.lookup("util", "Outer").first().copied().unwrap();
    let nested_id = vlie_declaration_index::declared_nested_type_id(db.db(), outer_id, "Nested")
        .expect("Outer.Nested should resolve");

    let impl_decl = ty(db.db(), "app", "Impl");
    assert_eq!(resolved_superclass(db.db(), impl_decl), Some(nested_id));
}

/// A workspace with `f.Flow`, a class holding the member interfaces
/// `Publisher<T>` and `Subscription`, and `app.Consumer<T>`, plus `app`
/// source.
fn flow_workspace(app: &str) -> TestDb {
    let mut db = TestDb::new();
    db.add_java(
        "package f; public class Flow { public interface Publisher<T> {} public interface Subscription {} }",
    );
    db.add_java("package app; public interface Consumer<T> {}");
    db.add_java(app);
    db.seal_workspace();
    db
}

/// The member type `name` of the `f.Flow` that [`flow_workspace`] declares.
fn flow_member<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    let flow = workspace_type_index(db)
        .lookup("f", "Flow")
        .first()
        .copied()
        .expect("f.Flow");
    vlie_declaration_index::declared_nested_type_id(db, flow, name)
        .expect("a member type of f.Flow")
}

#[test]
fn supertype_through_type_import_on_demand_resolves() {
    // JLS 7.5.2: `import f.Flow.*;` names a class, so it imports
    // `Flow`'s member types, not a package's top-level types.
    let db = flow_workspace(
        "package app; import f.Flow.*; abstract class P implements Publisher<String> {}",
    );
    let p = ty(db.db(), "app", "P");
    assert_eq!(
        resolved_interfaces(db.db(), p).as_ref(),
        [flow_member(db.db(), "Publisher")]
    );
}

#[test]
fn package_qualified_nested_supertype_resolves() {
    // JLS 6.5.5.2: `f.Flow.Publisher` is the package `f`, the class
    // `Flow`, then its member type `Publisher`.
    let db = flow_workspace("package app; abstract class P implements f.Flow.Publisher<String> {}");
    let p = ty(db.db(), "app", "P");
    assert_eq!(
        resolved_interfaces(db.db(), p).as_ref(),
        [flow_member(db.db(), "Publisher")]
    );
}

#[test]
fn a_header_naming_its_own_member_type_is_a_cycle_not_an_overflow() {
    // Each superclass name asks for a member type of the class being
    // declared, whose supertypes are the clause being resolved (JLS 8.1.4).
    for source in [
        "package p; import p.A.*; public class A extends Missing {}",
        "package p; import static p.A.*; public class A extends Missing {}",
        "package p; public class A extends A.Missing {}",
    ] {
        let mut db = TestDb::new();
        db.add_java(source);
        db.seal_workspace();
        assert_eq!(resolved_superclass(db.db(), ty(db.db(), "p", "A")), None);
    }
}

#[test]
fn supertype_through_type_import_on_demand_of_its_own_class_resolves() {
    // The import of a class's own member types still serves its other
    // classes' headers.
    let mut db = TestDb::new();
    db.add_java(
        "package p; import p.A.*; public class A { public static class Base {} } class B extends Base {}",
    );
    db.seal_workspace();
    let a = workspace_type_index(db.db())
        .lookup("p", "A")
        .first()
        .copied()
        .unwrap();
    let base = vlie_declaration_index::declared_nested_type_id(db.db(), a, "Base").unwrap();
    assert_eq!(
        resolved_superclass(db.db(), ty(db.db(), "p", "B")),
        Some(base)
    );
}

#[test]
fn supertype_argument_through_type_import_on_demand_resolves() {
    let db = flow_workspace(
        "package app; import f.Flow.*; class RM implements Consumer<Subscription> {}",
    );
    let subscription = flow_member(db.db(), "Subscription");
    let rm = ty(db.db(), "app", "RM");
    let consumer = resolved_interfaces(db.db(), rm)[0];
    assert_eq!(
        type_decl(db.db(), rm)
            .supertype_type_args(db.db(), consumer)
            .as_ref(),
        [SupertypeTypeArg::Concrete(
            subscription,
            Arc::from([]),
            None
        )]
    );
}

#[test]
fn supertype_argument_tells_a_wildcard_from_an_unresolved_name() {
    let mut db = TestDb::new();
    db.add_java("interface C<T> {}");
    db.add_java("class Wild implements C<C<?>> {}");
    db.add_java("class Named implements C<Missing> {}");
    db.seal_workspace();
    let c = workspace_type_index(db.db())
        .lookup("", "C")
        .first()
        .copied()
        .unwrap();
    assert_eq!(
        type_decl(db.db(), ty(db.db(), "", "Wild"))
            .supertype_type_args(db.db(), c)
            .as_ref(),
        [SupertypeTypeArg::Concrete(
            c,
            Arc::from([SupertypeTypeArg::Wildcard]),
            None
        )]
    );
    assert_eq!(
        type_decl(db.db(), ty(db.db(), "", "Named"))
            .supertype_type_args(db.db(), c)
            .as_ref(),
        [SupertypeTypeArg::Unresolved]
    );
}

#[test]
fn package_qualified_nested_supertype_argument_resolves() {
    let db = flow_workspace("package app; class RM implements Consumer<f.Flow.Subscription> {}");
    let subscription = flow_member(db.db(), "Subscription");
    let rm = ty(db.db(), "app", "RM");
    let consumer = resolved_interfaces(db.db(), rm)[0];
    assert_eq!(
        type_decl(db.db(), rm)
            .supertype_type_args(db.db(), consumer)
            .as_ref(),
        [SupertypeTypeArg::Concrete(
            subscription,
            Arc::from([]),
            None
        )]
    );
}

/// The member type at `path` below the top-level type `package.top`.
fn member_at<'db>(db: &'db dyn Db, package: &str, top: &str, path: &[&str]) -> TypeId<'db> {
    let top = workspace_type_index(db)
        .lookup(package, top)
        .first()
        .copied()
        .expect("the top-level type");
    path.iter().fold(top, |owner, name| {
        vlie_declaration_index::declared_nested_type_id(db, owner, name).expect("the member type")
    })
}

#[test]
fn a_type_in_scope_obscures_a_package_of_its_name() {
    // JLS 6.4.2: `lib` names the class `app.lib`, not the package `lib`.
    let mut db = TestDb::new();
    db.add_java("package lib; public class Outer { public interface Inner {} }");
    db.add_java(
        "package app; public class lib { public static class Outer { public interface Inner {} } }",
    );
    db.add_java("package app; class C implements lib.Outer.Inner {}");
    db.add_java(
        "package app; class Use { static class lib { static class Outer { interface Inner {} } } \
         static class D implements lib.Outer.Inner {} }",
    );
    db.add_java("package app; class Missing implements lib.Absent {}");
    db.seal_workspace();
    let db = db.db();
    assert_eq!(
        resolved_interfaces(db, ty(db, "app", "C")).as_ref(),
        [member_at(db, "app", "lib", &["Outer", "Inner"])]
    );
    let d = vlie_declaration_index::declared_nested_type_id(
        db,
        workspace_type_index(db).lookup("app", "Use")[0],
        "D",
    )
    .unwrap();
    assert_eq!(
        resolved_interfaces(db, d).as_ref(),
        [member_at(db, "app", "Use", &["lib", "Outer", "Inner"])]
    );
    // The type found first leaves no package to fall back to.
    assert!(resolved_interfaces(db, ty(db, "app", "Missing")).is_empty());
}

#[test]
fn a_named_package_never_sees_the_unnamed_package() {
    // JLS 7.4.2: `Outer` is no package, and the unnamed package's
    // `Outer` is out of scope in `app`.
    let mut db = TestDb::new();
    db.add_java("public class Outer { public static class Inner {} }");
    db.add_java("package app; class C extends Outer.Inner {}");
    db.add_java("class D extends Outer.Inner {}");
    db.seal_workspace();
    let db = db.db();
    assert_eq!(resolved_superclass(db, ty(db, "app", "C")), None);
    assert_eq!(
        resolved_superclass(db, ty(db, "", "D")),
        Some(member_at(db, "", "Outer", &["Inner"]))
    );
}

#[test]
fn type_import_on_demand_brings_in_only_declared_accessible_member_types() {
    // JLS 7.5.2: `import lib.Sub.*;` brings in the accessible member types
    // `Sub` declares, not the one it inherits, a private one or, from
    // another package, a package-private one.
    let mut db = TestDb::new();
    db.add_java("package lib; public class Base { public interface Inherited {} }");
    db.add_java(
        "package lib; public class Sub extends Base { public interface Own {} \
         private interface Hidden {} interface PackageOnly {} }",
    );
    for (name, iface) in [
        ("A", "Own"),
        ("B", "Inherited"),
        ("C", "Hidden"),
        ("D", "PackageOnly"),
    ] {
        db.add_java(&format!(
            "package app; import lib.Sub.*; class {name} implements {iface} {{}}"
        ));
    }
    db.seal_workspace();
    let db = db.db();
    assert_eq!(
        resolved_interfaces(db, ty(db, "app", "A")).as_ref(),
        [member_at(db, "lib", "Sub", &["Own"])]
    );
    for name in ["B", "C", "D"] {
        assert!(
            resolved_interfaces(db, ty(db, "app", name)).is_empty(),
            "{name}"
        );
    }
}

#[test]
fn two_on_demand_imports_of_one_name_leave_it_unresolved() {
    // JLS 6.4.1: no on-demand import shadows another, so `Item` is
    // ambiguous, while a name only one of them supplies resolves.
    let mut db = TestDb::new();
    db.add_java("package a; public class A { public interface Item {} public interface Only {} }");
    db.add_java("package b; public class B { public interface Item {} }");
    db.add_java("package app; import a.A.*; import b.B.*; class C implements Item {}");
    db.add_java("package app; import a.A.*; import b.B.*; class D implements Only {}");
    db.seal_workspace();
    let db = db.db();
    assert!(resolved_interfaces(db, ty(db, "app", "C")).is_empty());
    assert_eq!(
        resolved_interfaces(db, ty(db, "app", "D")).as_ref(),
        [member_at(db, "a", "A", &["Only"])]
    );
}

#[test]
fn unresolvable_superclass_returns_none() {
    // `extends Missing` where `Missing` is not declared anywhere in the
    // workspace — must not panic, and must not be confused with "no
    // explicit superclass".
    let mut db = TestDb::new();
    db.add_java("class Orphan extends Missing {}");
    db.seal_workspace();

    let decl = ty(db.db(), "", "Orphan");
    assert_eq!(resolved_superclass(db.db(), decl), None);
}

/// a qualified supertype reference (`implements Outer.Inner`) can
/// name a nested type reached through a same-package enclosing class,
/// not a fully-qualified package path. `Outer` is not a package, so the
/// plain `resolve_type_id(db, "Outer", "Inner")` lookup must fail and
/// fall back to resolving `Outer` unqualified, then `Inner` as its
/// nested member — without that fallback the whole interface silently
/// dropped out of `Impl`'s hierarchy.
#[test]
fn qualified_supertype_reference_resolves_through_enclosing_type() {
    let mut db = TestDb::new();
    db.add_java("class Outer { interface Inner {} }");
    db.add_java("class Impl implements Outer.Inner {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let outer_id = index.lookup("", "Outer").first().copied().unwrap();
    let inner_id = vlie_declaration_index::declared_nested_type_id(db.db(), outer_id, "Inner")
        .expect("Outer.Inner must resolve as a nested type");

    let impl_decl = ty(db.db(), "", "Impl");
    let interfaces = resolved_interfaces(db.db(), impl_decl);
    assert!(
        interfaces.contains(&inner_id),
        "Impl implements Outer.Inner must resolve through the enclosing type"
    );
}
