// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked hierarchy resolution (REQ-6216).

use vlie_resolve::{resolved_interfaces, resolved_nested_type, resolved_superclass};
use vlie_salsa::{Db, Language, TestDb, TypeId};

fn ty<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    vlie_def::resolve_type_id(db, package, name)
        .unwrap_or_else(|| panic!("missing test declaration {package}.{name}"))
}

fn nested<'db>(db: &'db dyn Db, owner: TypeId<'db>, name: &str) -> Option<TypeId<'db>> {
    resolved_nested_type(
        db,
        owner,
        vlie_salsa::Name::new(db, smol_str::SmolStr::new(name)),
    )
}

#[test]
fn java_module_import_resolves_superclass() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/lib/module-info.java",
        "module lib { exports api; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/lib/api/Base.java",
        "package api; public class Base { public static class Member {} }",
        Language::Java,
    );
    db.add_file_at(
        "/w/app/module-info.java",
        "module app { requires lib; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/app/Use.java",
        "import module lib; class Use extends Base { class Child extends Member {} }",
        Language::Java,
    );
    db.seal_workspace();
    let db = db.db();
    let owner = ty(db, "", "Use");
    let base = ty(db, "api", "Base");
    assert_eq!(resolved_superclass(db, owner), Some(base));
    let member = nested(db, base, "Member").unwrap();
    assert_eq!(nested(db, owner, "Member"), Some(member));
    let child = nested(db, owner, "Child").unwrap();
    assert_eq!(resolved_superclass(db, child), Some(member));
}

#[test]
fn kotlin_default_import_resolves_superclass_and_interface() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin.collections\nopen class Base\ninterface Marker");
    db.add_kotlin("class Use : Marker, Base()");
    db.seal_workspace();
    let db = db.db();
    let owner = ty(db, "", "Use");
    assert_eq!(
        resolved_superclass(db, owner),
        Some(ty(db, "kotlin.collections", "Base"))
    );
    assert_eq!(
        resolved_interfaces(db, owner).as_ref(),
        [ty(db, "kotlin.collections", "Marker")]
    );
}

#[test]
fn qualified_supertype_cycle_recovers_and_revalidates() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let cycles = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&cycles);
    let mut db = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::DidFinalizeCycle { .. }) {
            observed.fetch_add(1, Ordering::Relaxed);
        }
    });
    let (a_file, _) = db.add_java("class A extends B.Missing {}");
    db.add_java("class B extends A.Missing {}");
    db.seal_workspace();
    {
        let db = db.db();
        let a = ty(db, "", "A");
        let b = ty(db, "", "B");
        assert_eq!(resolved_superclass(db, a), None);
        assert_eq!(resolved_superclass(db, b), None);
        assert_eq!(nested(db, a, "Missing"), None);
    }
    assert!(
        cycles.load(Ordering::Relaxed) > 0,
        "Salsa must recover a query cycle"
    );
    db.set_file_text(a_file, "class A { static class Missing {} }");
    let db = db.db();
    let a = ty(db, "", "A");
    assert_eq!(
        resolved_superclass(db, ty(db, "", "B")),
        nested(db, a, "Missing")
    );
    assert!(nested(db, a, "Missing").is_some());
}

#[test]
fn inherited_nested_types_handle_diamonds_hiding_and_ambiguity() {
    let mut db = TestDb::new();
    db.add_java("interface Root { class N {} } interface Left extends Root {} interface Right extends Root {} class Diamond implements Left, Right {} interface Other { class N {} } class Ambiguous implements Root, Other {} class Hidden extends Diamond { private static class N {} } class Child extends Hidden {}");
    db.seal_workspace();
    let db = db.db();
    let n = nested(db, ty(db, "", "Root"), "N").unwrap();
    assert_eq!(nested(db, ty(db, "", "Diamond"), "N"), Some(n));
    assert_eq!(nested(db, ty(db, "", "Ambiguous"), "N"), None);
    assert_eq!(nested(db, ty(db, "", "Child"), "N"), None);
}

#[test]
fn java_body_classes_and_their_member_types() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class Host { void f() { class Base { class N {} } class Local extends Base {} Object value = new Base() {}; } }");
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir::file_functions(db, file)[0];
    let body = &vlie_hir::function_body(db, func).body;
    let local = |name| {
        let index = body
            .local_classes
            .iter()
            .position(|info| info.name == name)
            .unwrap();
        vlie_hir::local_class_type_id(db, body, func, index as u32).unwrap()
    };
    let base = local("Base");
    let child = local("Local");
    let anon = vlie_hir::anonymous_class_type_id(db, func, 0);
    for owner in [child, anon] {
        assert_eq!(resolved_superclass(db, owner), Some(base));
        assert_eq!(nested(db, owner, "N"), Some(local("N")));
    }
}

#[test]
fn kotlin_object_and_local_classes_use_written_supertypes() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin("open class Base\ninterface Marker\nfun f() { class Local : Base(), Marker; val obj = object : Base(), Marker {} }");
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir::file_functions(db, file)[0];
    let body = &vlie_hir::function_body(db, func).body;
    let local = vlie_hir::local_class_type_id(db, body, func, 0).unwrap();
    let anon = vlie_hir::anonymous_class_type_id(db, func, 0);
    for owner in [local, anon] {
        assert_eq!(resolved_superclass(db, owner), Some(ty(db, "", "Base")));
        assert_eq!(
            resolved_interfaces(db, owner).as_ref(),
            [ty(db, "", "Marker")]
        );
    }
}

#[test]
fn nested_clause_uses_inherited_type_from_enclosing_class() {
    let mut db = TestDb::new();
    db.add_java("class Root { static class Member {} } class Outer extends Root { class Inner extends Member {} }");
    db.seal_workspace();
    let db = db.db();
    let root = ty(db, "", "Root");
    let outer = ty(db, "", "Outer");
    let inner = nested(db, outer, "Inner").unwrap();
    assert_eq!(resolved_superclass(db, inner), nested(db, root, "Member"));
    assert!(resolved_superclass(db, inner).is_some());
}

#[test]
fn nested_body_classes_resolve_captured_local_types() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class Host { void f() { class Base {} class Outer { void g() { class Inner extends Base {} } } } }");
    db.seal_workspace();
    let db = db.db();
    let funcs = vlie_hir::file_functions(db, file);
    let outer = funcs
        .iter()
        .copied()
        .find(|&func| {
            vlie_hir::function_body(db, func)
                .body
                .local_classes
                .iter()
                .any(|info| info.name == "Base")
        })
        .unwrap();
    let inner = funcs
        .iter()
        .copied()
        .find(|&func| {
            vlie_hir::function_body(db, func)
                .body
                .local_classes
                .iter()
                .any(|info| info.name == "Inner")
        })
        .unwrap();
    let base =
        vlie_hir::local_class_type_id(db, &vlie_hir::function_body(db, outer).body, outer, 0)
            .unwrap();
    let child =
        vlie_hir::local_class_type_id(db, &vlie_hir::function_body(db, inner).body, inner, 0)
            .unwrap();
    assert_eq!(resolved_superclass(db, child), Some(base));
}

#[test]
fn editing_imports_revalidates_resolved_superclass() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Base {}");
    db.add_java("package q; public class Base {}");
    let (file, _) = db.add_java("import p.Base; class Use extends Base {}");
    db.seal_workspace();
    {
        let db = db.db();
        assert_eq!(
            resolved_superclass(db, ty(db, "", "Use")),
            Some(ty(db, "p", "Base"))
        );
    }
    db.set_file_text(file, "import q.Base; class Use extends Base {}");
    let db = db.db();
    assert_eq!(
        resolved_superclass(db, ty(db, "", "Use")),
        Some(ty(db, "q", "Base"))
    );
}

#[test]
fn kotlin_nested_class_resolves_inherited_classifier() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "interface Marker\nopen class Root { open class Member }\n\
         class Outer : Root() { class Inner : Member(), Marker }",
    );
    db.seal_workspace();
    let db = db.db();
    let root = ty(db, "", "Root");
    let outer = ty(db, "", "Outer");
    let member = nested(db, root, "Member").unwrap();
    let inner = nested(db, outer, "Inner").unwrap();
    assert_eq!(nested(db, outer, "Member"), Some(member));
    assert_eq!(resolved_superclass(db, inner), Some(member));
    assert_eq!(
        resolved_interfaces(db, inner).as_ref(),
        [ty(db, "", "Marker")]
    );
}

#[test]
fn kotlin_nested_class_expands_enclosing_typealias() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "open class Base\ninterface Marker\nopen class Outer {\n\
         typealias B = Base\n typealias M = Marker\n class Inner : B(), M\n}\n\
         class Derived : Outer() { class Inner : B(), M }",
    );
    db.seal_workspace();
    let db = db.db();
    for owner in ["Outer", "Derived"] {
        let inner = nested(db, ty(db, "", owner), "Inner").unwrap();
        assert_eq!(resolved_superclass(db, inner), Some(ty(db, "", "Base")));
        assert_eq!(
            resolved_interfaces(db, inner).as_ref(),
            [ty(db, "", "Marker")]
        );
    }
}

#[test]
fn java_implicit_roots_follow_declaration_kind() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Enum<E> {}");
    db.add_java("package java.lang; public class Record {}");
    db.add_java("package java.lang.annotation; public interface Annotation {}");
    db.add_java("class Plain {} enum Choice { FIRST } record Pair(int value) {} interface Bare {} interface Extended extends Bare {} @interface Tag {}");
    db.seal_workspace();
    let db = db.db();
    let object = ty(db, "java.lang", "Object");
    let enum_root = ty(db, "java.lang", "Enum");
    let record = ty(db, "java.lang", "Record");
    let annotation = ty(db, "java.lang.annotation", "Annotation");
    let bare = ty(db, "", "Bare");
    for (owner, superclass, interfaces) in [
        (object, None, vec![]),
        (ty(db, "", "Plain"), Some(object), vec![]),
        (ty(db, "", "Choice"), Some(enum_root), vec![]),
        (ty(db, "", "Pair"), Some(record), vec![]),
        (bare, Some(object), vec![]),
        (ty(db, "", "Extended"), None, vec![bare]),
        (ty(db, "", "Tag"), None, vec![annotation]),
    ] {
        assert_eq!(
            resolved_superclass(db, owner),
            superclass,
            "{:?}",
            owner.fqn(db)
        );
        assert_eq!(
            resolved_interfaces(db, owner).as_ref(),
            interfaces,
            "{:?}",
            owner.fqn(db)
        );
    }
}

#[test]
fn kotlin_implicit_roots_follow_declaration_kind() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nopen class Any\nopen class Enum<E>\ninterface Annotation");
    db.add_kotlin(
        "class Plain\nobject Singleton\nenum class Choice { FIRST }\n\
         annotation class Tag\ninterface Marker\nclass Implementer : Marker",
    );
    db.seal_workspace();
    let db = db.db();
    let any = ty(db, "kotlin", "Any");
    let enum_root = ty(db, "kotlin", "Enum");
    let annotation = ty(db, "kotlin", "Annotation");
    let marker = ty(db, "", "Marker");
    for (owner, superclass, interfaces) in [
        (any, None, vec![]),
        (ty(db, "", "Plain"), Some(any), vec![]),
        (ty(db, "", "Singleton"), Some(any), vec![]),
        (ty(db, "", "Choice"), Some(enum_root), vec![]),
        (marker, None, vec![]),
        (ty(db, "", "Implementer"), Some(any), vec![marker]),
        (ty(db, "", "Tag"), None, vec![annotation]),
    ] {
        assert_eq!(
            resolved_superclass(db, owner),
            superclass,
            "{:?}",
            owner.fqn(db)
        );
        assert_eq!(
            resolved_interfaces(db, owner).as_ref(),
            interfaces,
            "{:?}",
            owner.fqn(db)
        );
    }
}

#[test]
fn kotlin_unresolved_written_supertype_does_not_imply_any() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "interface Marker\nopen class Base\nclass Unknown : Missing()\n\
         class Partial : Marker, Missing()\nclass Known : Base(), Missing",
    );
    db.seal_workspace();
    let db = db.db();
    let unknown = ty(db, "", "Unknown");
    let partial = ty(db, "", "Partial");
    let known = ty(db, "", "Known");
    assert_eq!(resolved_superclass(db, unknown), None);
    assert!(resolved_interfaces(db, unknown).is_empty());
    assert_eq!(resolved_superclass(db, partial), None);
    assert_eq!(
        resolved_interfaces(db, partial).as_ref(),
        [ty(db, "", "Marker")]
    );
    assert_eq!(resolved_superclass(db, known), Some(ty(db, "", "Base")));
    assert!(resolved_interfaces(db, known).is_empty());
}

#[test]
fn java_anonymous_edges_respect_creation_kind() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (qualified_file, _) = db.add_java(
        "class Outer { class Inner {} } class Inner {} class Host { void f(Outer outer) { Object value = outer.new Inner() {}; } }",
    );
    let (interface_file, _) =
        db.add_java("interface Face {} class Factory { void f() { Face value = new Face() {}; } }");
    let (enum_file, _) = db.add_java("enum Choice { FIRST { void f() {} } }");
    db.seal_workspace();
    let db = db.db();

    let anon = |file, predicate: fn(&vlie_hir::AnonymousClassInfo) -> bool| {
        let (func, index) = vlie_hir::file_functions(db, file)
            .into_iter()
            .chain(vlie_hir::file_field_initializers(db, file))
            .find_map(|func| {
                let body = &vlie_hir::function_body(db, func).body;
                let index = body.anonymous_classes.iter().position(predicate)?;
                Some((func, index))
            })
            .unwrap_or_else(|| panic!("missing anonymous declaration in {}", file.path(db)));
        vlie_hir::anonymous_class_type_id(db, func, index as u32)
    };

    let qualified = anon(qualified_file, |info| info.qualified);
    assert_eq!(resolved_superclass(db, qualified), None);
    assert!(resolved_interfaces(db, qualified).is_empty());

    let interface = anon(interface_file, |info| {
        !info.qualified && !info.is_enum_constant_body()
    });
    assert_eq!(
        resolved_superclass(db, interface),
        Some(ty(db, "java.lang", "Object"))
    );
    assert_eq!(
        resolved_interfaces(db, interface).as_ref(),
        [ty(db, "", "Face")]
    );

    let constant = anon(
        enum_file,
        vlie_hir::AnonymousClassInfo::is_enum_constant_body,
    );
    assert_eq!(
        resolved_superclass(db, constant),
        Some(ty(db, "", "Choice"))
    );
    assert!(resolved_interfaces(db, constant).is_empty());
}

#[test]
fn inherited_nested_lookup_terminates_on_plain_supertype_cycle() {
    let mut db = TestDb::new();
    db.add_java("class A extends B {} class B extends A {}");
    db.seal_workspace();
    let db = db.db();
    let a = ty(db, "", "A");
    let b = ty(db, "", "B");
    assert_eq!(resolved_superclass(db, a), Some(b));
    assert_eq!(resolved_superclass(db, b), Some(a));
    assert_eq!(nested(db, a, "Missing"), None);
    assert_eq!(nested(db, b, "Missing"), None);
}
