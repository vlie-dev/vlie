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
