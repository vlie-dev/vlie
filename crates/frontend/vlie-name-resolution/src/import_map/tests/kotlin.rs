// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

use super::super::*;
use super::{CORRUPT_CLASS, jar_with_class, minimal_class_bytes, set_classpath_jars};

#[test]
fn named_import_empty_kotlin_path() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("import\nfun f() = 1");
    db.seal_workspace();
    let index = vlie_declaration_index::ScopedTypeIndex::new(db.db(), file);
    let mut explicit = FxHashMap::default();
    let mut diagnostics = Vec::new();
    resolve_kotlin_named_import(
        db.db(),
        &[],
        &SmolStr::default(),
        ImportAt {
            spans: None,
            position: 0,
        },
        &index,
        &mut explicit,
        &mut diagnostics,
    );
    assert!(explicit.is_empty());
    assert!(diagnostics.is_empty());
}

#[test]
fn a_kotlin_named_import_of_an_overloaded_static_brings_every_overload() {
    let mut db = TestDb::new();
    db.add_java(
        "package m; public class Mockito { \
             public static <T> T mock(T... reified) { return null; } \
             public static <T> T mock(Class<T> c) { return null; } \
             public Object mock() { return null; } \
         }",
    );
    db.add_kotlin("package u\nimport m.Mockito.mock\nfun f() { }\n");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);
    let targets = map.explicit.get("mock").expect("mock must be imported");
    assert_eq!(
        targets.len(),
        2,
        "both overloads must be in scope, got {targets:?}"
    );
    assert!(
        targets
            .iter()
            .all(|t| matches!(t, ImportTarget::Member { .. })),
        "each overload is a member target, got {targets:?}"
    );
}

#[test]
fn kotlin_implicit_imports_include_kotlin_collections() {
    let mut db = TestDb::new();
    db.add_kotlin("package a; class B");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    let has_kt_collections = map.on_demand.iter().any(|s| {
        if let StarImportSource::Package(pkg) = &s.source {
            let segs: Vec<_> = pkg.segments().iter().map(|n| n.as_str()).collect();
            segs == ["kotlin", "collections"]
        } else {
            false
        }
    });
    assert!(has_kt_collections);
    assert!(map.on_demand.iter().any(|star| {
        matches!(
            &star.source,
            StarImportSource::Package(pkg)
                if pkg.segments().iter().map(Name::as_str).eq(["kotlin", "annotation"])
        )
    }));
}

#[test]
fn kotlin_import_with_alias() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    db.add_kotlin("package other; import com.example.Foo as F; class G");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        map.explicit.contains_key("F"),
        "alias F should be registered"
    );
    assert!(
        !map.explicit.contains_key("Foo"),
        "original name Foo should not be registered when aliased"
    );
}

#[test]
fn kotlin_static_member_import_from_a_java_class_is_not_cannot_be_imported() {
    let mut db = TestDb::new();
    db.add_java(
        "package org.junit; public class Assert { \
         public static void assertEquals(Object a, Object b) {} \
         public String instanceMethod() { return null; } }",
    );
    db.add_kotlin(
        "package other; import org.junit.Assert.assertEquals; \
         import org.junit.Assert.instanceMethod; class G",
    );
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    assert!(
        map.explicit.contains_key("assertEquals"),
        "a static Java member must import successfully, got {:?}",
        map.diagnostics
    );
    assert!(
        !map.diagnostics.iter().any(|d| {
            d.kind == DiagnosticKind::KCannotBeImported
                && d.args.first().is_some_and(|a| a.as_str() == "assertEquals")
        }),
        "a static Java member must not report KCannotBeImported, got {:?}",
        map.diagnostics
    );
    assert!(
        map.diagnostics.iter().any(|d| {
            d.kind == DiagnosticKind::KCannotBeImported
                && d.args
                    .first()
                    .is_some_and(|a| a.as_str() == "instanceMethod")
        }),
        "an *instance* member of a Java class must still report KCannotBeImported, got {:?}",
        map.diagnostics
    );
}

#[test]
fn kotlin_import_of_an_inherited_static_method_from_a_class_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let matchers = tmp.path().join("Matchers.java");
    let mock = tmp.path().join("Mock.java");
    std::fs::write(
        &matchers,
        "package p; public class Matchers { \
         public static String eq(String v) { return v; } \
         public static int eq(int v) { return v; } }",
    )
    .unwrap();
    std::fs::write(&mock, "package p; public class Mock extends Matchers {}").unwrap();
    let javac = std::process::Command::new("javac")
        .arg("-d")
        .arg(tmp.path())
        .args([&matchers, &mock])
        .status()
        .expect("javac compiles the class path classes");
    assert!(javac.success());
    let class = |name: &str| std::fs::read(tmp.path().join("p").join(name)).unwrap();
    let (_matchers_tmp, matchers_jar) =
        jar_with_class("p/Matchers.class", &class("Matchers.class"));
    let (_mock_tmp, mock_jar) = jar_with_class("p/Mock.class", &class("Mock.class"));

    let mut db = TestDb::new();
    set_classpath_jars(&mut db, &[&mock_jar, &matchers_jar]);
    db.add_kotlin("package q\nimport p.Mock.eq\nimport p.Mock.missing\n");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);

    let unresolved: Vec<&str> = map
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KUnresolvedImport)
        .filter_map(|d| d.args.first().map(|a| a.as_str()))
        .collect();
    assert_eq!(unresolved, ["p.Mock.missing"]);
    assert_eq!(map.explicit.get("eq").map(|targets| targets.len()), Some(2));
}

#[test]
fn a_kotlin_import_map_follows_an_edit_to_an_inherited_static() {
    let mut db = TestDb::new();
    let (base, _) = db.add_java("package p; public class Base {}");
    db.add_java("package p; public class Sub extends Base {}");
    let (_, kotlin) = db.add_kotlin("package q\nimport p.Sub.added\n");
    db.seal_workspace();
    let imported = |db: &TestDb| {
        let file = db.lookup_file(kotlin).unwrap();
        let map = file_import_map(db.db(), file);
        map.explicit.get("added").map_or(0, |targets| targets.len())
    };
    assert_eq!(imported(&db), 0);

    db.set_file_text(
        base,
        "package p; public class Base { public static void added() {} }",
    );
    assert_eq!(imported(&db), 1);

    db.set_file_text(base, "package p; public class Base {}");
    assert_eq!(imported(&db), 0);
}

#[test]
fn kotlin_plain_star_import_of_a_non_object_class_resolves_as_a_type_import() {
    let mut db = TestDb::new();
    db.add_java(
        "package p; public class Owner { \
         public static int m() { return 1; } }",
    );
    db.add_kotlin("package q; import p.Owner.*; class Use");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    assert!(
        map.on_demand
            .iter()
            .any(|si| matches!(si.source, StarImportSource::Type(_))),
        "a Kotlin star import of a non-object class must resolve to a \
         type-scoped star import, not fall back to Package, got {:?}",
        map.on_demand
            .iter()
            .map(|si| match &si.source {
                StarImportSource::Package(p) => format!("Package({p:?})"),
                StarImportSource::Type(t) => format!("Type({t:?})"),
                StarImportSource::Static(t) => format!("Static({t:?})"),
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn kotlin_ambiguous_explicit_import_emits_kambiguousimport() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nclass Foo");
    db.add_kotlin("package com.example\nclass Foo");
    db.add_kotlin("package other\nimport com.example.Foo\nclass Bar");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(2)).unwrap();
    let map = file_import_map(db.db(), sf);
    let targets = map
        .explicit
        .get("Foo")
        .expect("Foo should be in explicit map");
    assert!(matches!(targets[0], ImportTarget::Type(_)));
    assert_eq!(map.diagnostics.len(), 1);
    assert_eq!(map.diagnostics[0].kind, DiagnosticKind::KAmbiguousImport);
}

#[test]
fn kotlin_unambiguous_explicit_import_does_not_emit_kambiguousimport() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nclass Foo");
    db.add_kotlin("package other\nimport com.example.Foo\nclass Bar");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        map.diagnostics.is_empty(),
        "a single-match import should not be flagged as ambiguous"
    );
}

#[test]
fn kotlin_cross_package_java_package_private_import_emits_invisible_reference() {
    let mut db = TestDb::new();
    db.add_java("package p; class PkgPrivate {}");
    let (other_pkg, _) = db.add_kotlin("package q\nimport p.PkgPrivate\nclass Use");
    let (same_pkg, _) = db.add_kotlin("package p\nimport p.PkgPrivate\nclass SameUse");
    db.seal_workspace();

    let other_map = file_import_map(db.db(), other_pkg);
    assert!(
        other_map
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInvisibleReference),
        "cross-package Java package-private class import must emit K04002, got {:?}",
        other_map.diagnostics
    );

    let same_map = file_import_map(db.db(), same_pkg);
    assert!(
        same_map.diagnostics.is_empty(),
        "same-package Java package-private class import must be clean, got {:?}",
        same_map.diagnostics
    );
}

#[test]
fn kotlin_compiled_java_package_private_import_emits_invisible_reference() {
    let mut pkg_private_bytes = minimal_class_bytes("p/PkgPrivate", "java/lang/Object");
    let flags_offset = pkg_private_bytes.len() - 14;
    assert_eq!(
        &pkg_private_bytes[flags_offset..flags_offset + 2],
        &0x0021u16.to_be_bytes()
    );
    // Clear ACC_PUBLIC, leaving package-private ACC_SUPER (0x0020).
    pkg_private_bytes[flags_offset..flags_offset + 2].copy_from_slice(&0x0020u16.to_be_bytes());
    let (_tmp, jar) = jar_with_class("p/PkgPrivate.class", &pkg_private_bytes);
    let (_corrupt_tmp, corrupt_jar) = jar_with_class("p/Broken.class", CORRUPT_CLASS);

    let mut db = TestDb::new();
    set_classpath_jars(&mut db, &[&jar, &corrupt_jar]);
    db.add_java("package java.lang; public class Object {}");
    let (other_pkg, _) = db.add_kotlin("package q\nimport p.PkgPrivate\nclass Use");
    let (same_pkg, _) = db.add_kotlin("package p\nimport p.PkgPrivate\nclass SameUse");
    let (broken_pkg, _) = db.add_kotlin("package q\nimport p.Broken\nclass BrokenUse");
    db.seal_workspace();

    let other_map = file_import_map(db.db(), other_pkg);
    assert!(
        other_map.diagnostics.iter().any(|d| {
            d.kind == DiagnosticKind::KInvisibleReference
                && d.args
                    .get(1)
                    .is_some_and(|w| w.as_str() == "package-private")
        }),
        "cross-package bytecode Java package-private import must emit K04002, got {:?}",
        other_map.diagnostics
    );

    let same_map = file_import_map(db.db(), same_pkg);
    assert!(
        same_map.diagnostics.is_empty(),
        "same-package bytecode Java package-private import must be clean, got {:?}",
        same_map.diagnostics
    );

    let broken_map = file_import_map(db.db(), broken_pkg);
    assert!(
        broken_map
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KDeserializationError),
        "unloadable bytecode class must emit KDeserializationError, got {:?}",
        broken_map.diagnostics
    );
    assert!(
        !broken_map
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInvisibleReference),
        "unloadable bytecode class must not emit spurious K04002, got {:?}",
        broken_map.diagnostics
    );
}

#[test]
fn kotlin_compiled_kotlin_internal_and_private_class_imports_respect_metadata_visibility() {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    let tmp = tempfile::TempDir::new().unwrap();
    let kt_src = tmp.path().join("Lib.kt");
    std::fs::write(
        &kt_src,
        "package lib\n\
         internal class InternalClass\n\
         private class PrivateClass\n",
    )
    .unwrap();
    let lib_jar = tmp.path().join("lib.jar");
    let kotlinc = match std::process::Command::new("kotlinc")
        .arg(&kt_src)
        .arg("-d")
        .arg(&lib_jar)
        .status()
    {
        Ok(status) => status,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            vlie_fixtures::testing::lacks("kotlinc", false);
            return;
        }
        Err(err) => panic!("failed to run kotlinc: {err}"),
    };
    assert!(kotlinc.success(), "kotlinc failed");

    let mut db = TestDb::new();
    set_classpath_jars(&mut db, &[&lib_jar]);
    db.add_java("package java.lang; public class Object {}");
    let (non_friend_internal, non_friend_internal_id) =
        db.add_kotlin("package app\nimport lib.InternalClass\nclass Use1\n");
    let (friend_internal, friend_internal_id) =
        db.add_kotlin("package app\nimport lib.InternalClass\nclass Use2\n");
    let (cross_pkg_private, cross_pkg_private_id) =
        db.add_kotlin("package app\nimport lib.PrivateClass\nclass Use3\n");
    let (same_pkg_private, same_pkg_private_id) =
        db.add_kotlin("package lib\nimport lib.PrivateClass\nclass Use4\n");
    let (_, java_cross_id) = db.add_java("package app;\nimport lib.*;\npublic class JUse1 {}\n");
    let (_, java_same_id) = db.add_java("package lib;\npublic class JUse2 {}\n");
    db.seal_workspace();

    let comp_id = |module: &str| vlie_salsa::CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let archives: Option<Arc<[std::path::PathBuf]>> = Some(Arc::from([lib_jar.clone()]));
    let compilations = BTreeMap::from([
        (
            comp_id(":app"),
            vlie_salsa::Compilation {
                archives: archives.clone(),
                ..Default::default()
            },
        ),
        (
            comp_id(":friend"),
            vlie_salsa::Compilation {
                archives,
                kotlinc: Some(Arc::new(vlie_salsa::KotlincOptions {
                    friend_paths: vec![lib_jar],
                    ..Default::default()
                })),
                ..Default::default()
            },
        ),
    ]);
    let by_file = BTreeMap::from([
        (non_friend_internal_id, comp_id(":app")),
        (friend_internal_id, comp_id(":friend")),
        (cross_pkg_private_id, comp_id(":app")),
        (same_pkg_private_id, comp_id(":app")),
        (java_cross_id, comp_id(":app")),
        (java_same_id, comp_id(":app")),
    ]);
    let table = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    vlie_salsa::Db::set_file_compilations(db.db_mut(), table);

    let non_friend_map = file_import_map(db.db(), non_friend_internal);
    assert!(
        non_friend_map.diagnostics.iter().any(|d| {
            d.kind == DiagnosticKind::KInvisibleReference
                && d.args.get(1).is_some_and(|w| w.as_str() == "internal")
        }),
        "non-friend import of compiled Kotlin internal class must emit K04002, got {:?}",
        non_friend_map.diagnostics
    );

    let friend_map = file_import_map(db.db(), friend_internal);
    assert!(
        friend_map.diagnostics.is_empty(),
        "friend import of compiled Kotlin internal class must be clean, got {:?}",
        friend_map.diagnostics
    );

    let cross_private_map = file_import_map(db.db(), cross_pkg_private);
    assert!(
        cross_private_map.diagnostics.iter().any(|d| {
            d.kind == DiagnosticKind::KInvisibleReference
                && d.args.get(1).is_some_and(|w| w.as_str() == "private")
        }),
        "cross-package import of compiled Kotlin top-level private class must emit K04002, got {:?}",
        cross_private_map.diagnostics
    );

    let same_private_map = file_import_map(db.db(), same_pkg_private);
    assert!(
        same_private_map.diagnostics.iter().any(|d| {
            d.kind == DiagnosticKind::KInvisibleReference
                && d.args.get(1).is_some_and(|w| w.as_str() == "private")
        }),
        "same-package import of compiled Kotlin top-level private class must emit K04002, got {:?}",
        same_private_map.diagnostics
    );

    // Java on-demand/module imports keep `SourceView::Jvm` for bytecode types:
    // compiled Kotlin `internal` is JVM `public`, and top-level `private` is
    // JVM package-private.
    let java_cross_view = vlie_declaration_index::ClassViewKey::of_file(db.db(), java_cross_id);
    let java_same_view = vlie_declaration_index::ClassViewKey::of_file(db.db(), java_same_id);
    let internal_tid =
        vlie_declaration_index::resolve_type_id_in_view(db.db(), java_cross_view, "lib", "InternalClass")
            .expect("lib.InternalClass on classpath");
    let private_tid =
        vlie_declaration_index::resolve_type_id_in_view(db.db(), java_cross_view, "lib", "PrivateClass")
            .expect("lib.PrivateClass on classpath");
    assert!(
        crate::type_imports::is_java_importable_type(db.db(), java_cross_view, internal_tid, "app"),
        "Java star import must still see compiled Kotlin internal class as JVM public"
    );
    assert!(
        !crate::type_imports::is_java_importable_type(db.db(), java_cross_view, private_tid, "app"),
        "cross-package Java star import must not see compiled Kotlin top-level private class"
    );
    assert!(
        crate::type_imports::is_java_importable_type(db.db(), java_same_view, private_tid, "lib"),
        "same-package Java star import must see compiled Kotlin top-level private class as JVM package-private"
    );
}

/// A Kotlin import of one segment names what the root package declares,
/// and reports a name it doesn't.
#[test]
fn a_kotlin_import_names_a_declaration_of_the_root_package() {
    let mut db = TestDb::new();
    db.add_kotlin("class Root\ntypealias Alias = Root\nfun act() {}\nval item = 1\n");
    let (user, _) = db.add_kotlin(
        "package q\nimport Root\nimport Alias\nimport act\nimport item\n\
         import act as run\nimport missing\n",
    );
    db.seal_workspace();
    let map = file_import_map(db.db(), user);
    for name in ["Root", "Alias", "act", "item", "run"] {
        assert_eq!(map.explicit.get(name).map(|t| t.len()), Some(1), "{name}");
    }
    let reported: Vec<_> = map
        .diagnostics
        .iter()
        .map(|d| (d.kind, d.args.first().map(|a| a.as_str())))
        .collect();
    assert_eq!(
        reported,
        [(DiagnosticKind::KUnresolvedImport, Some("missing"))]
    );
}
