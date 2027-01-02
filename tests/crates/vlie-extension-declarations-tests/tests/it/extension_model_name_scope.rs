// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a name written in a file means by the file's own declarations and
//! imports, which is how a plugin and the body checks know an annotation.

use vlie_declaration_index::ClassViewKey;
use vlie_extension_declarations::class_declaration;
use vlie_extension_declarations::extensions::WrittenNames;
use vlie_salsa::{Language, SourceFile, TestDb};

use crate::support::*;

/// Java classes for the files of the tests to import, by path.
const LIBRARY: [(&str, &str); 7] = [
    ("/w/a/Ann.java", "package a; public @interface Ann {}"),
    (
        "/w/a/Outer.java",
        concat!(
            "package a; public class Outer { public @interface In {} ",
            "public static class Deep { public @interface Down {} } ",
            "public static int value; public static void call() {} }"
        ),
    ),
    (
        "/w/a/Sub.java",
        "package a; public class Sub extends Outer { public static int In; }",
    ),
    ("/w/b/Ann.java", "package b; public @interface Ann {}"),
    ("/w/b/Only.java", "package b; public @interface Only {}"),
    (
        "/w/mod/module-info.java",
        "module the.mod { exports m.open; }",
    ),
    (
        "/w/mod/m/open/Modular.java",
        "package m.open; public @interface Modular {}",
    ),
];

/// A file at `path` beside the library.
fn beside_library(path: &str, source: &str, language: Language) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for (path, source) in LIBRARY {
        db.add_file_at(path, source, Language::Java);
    }
    db.add_file_at(
        "/w/mod/m/hidden/Hidden.java",
        "package m.hidden; public @interface Hidden {}",
        Language::Java,
    );
    db.add_file_at("/w/Top.java", "public @interface Top {}", Language::Java);
    let (file, _) = db.add_file_at(path, source, language);
    db.seal_workspace();
    (db, file)
}

fn meaning(db: &TestDb, file: SourceFile, written: &str) -> Option<String> {
    let segments: Vec<&str> = written.split('.').collect();
    WrittenNames::new(db.db(), file)
        .meaning(&segments)
        .map(|name| name.to_string())
}

/// Each import binds the names JLS 7.5 says it does.
#[test]
fn a_java_import_gives_a_name_its_meaning() {
    for (imports, written, expected) in [
        ("import a.Ann;", "Ann", Some("a.Ann")),
        ("import a.Ann;", "Only", None),
        // A single-type import binds its name whether or not it resolves.
        ("import gone.Lost;", "Lost", Some("gone.Lost")),
        ("import a.Outer;", "Outer.In", Some("a.Outer.In")),
        ("import a.Outer.In;", "In", Some("a.Outer.In")),
        (
            "import a.Outer.Deep;",
            "Deep.Down",
            Some("a.Outer.Deep.Down"),
        ),
        // On demand, from a package or a class (JLS 7.5.2).
        ("import a.*;", "Ann", Some("a.Ann")),
        ("import a.*;", "Only", None),
        ("import a.*;", "Outer.In", Some("a.Outer.In")),
        ("import a.Outer.*;", "In", Some("a.Outer.In")),
        ("import a.Outer.*;", "Ann", None),
        ("import a.Outer.Deep.*;", "Down", Some("a.Outer.Deep.Down")),
        ("import a.Outer.*;", "value", None),
        // A static import binds member classes too (JLS 7.5.3, 7.5.4).
        ("import static a.Outer.In;", "In", Some("a.Outer.In")),
        ("import static a.Sub.In;", "In", Some("a.Outer.In")),
        ("import static a.Sub.*;", "In", Some("a.Outer.In")),
        ("import static a.Sub.value;", "value", None),
        ("import static a.Outer.*;", "In", Some("a.Outer.In")),
        (
            "import static a.Outer.Deep.Down;",
            "Down",
            Some("a.Outer.Deep.Down"),
        ),
        ("import static a.Outer.value;", "value", None),
        ("import static a.Outer.call;", "call", None),
        ("import static a.Outer.value;", "In", None),
        // A module's exported packages, and no other (JLS 7.5.5).
        ("import module the.mod;", "Modular", Some("m.open.Modular")),
        ("import module the.mod;", "Hidden", None),
        ("import module no.mod;", "Modular", None),
        // Nothing binds the name.
        ("", "Ann", None),
        ("", "a.Ann", Some("a.Ann")),
        ("import a.Ann;", "b.Ann", Some("b.Ann")),
        ("", "Top", None),
    ] {
        let (db, file) = beside_library(
            "/w/u/Use.java",
            &format!("package u; {imports} class Use {{}}"),
            Language::Java,
        );
        assert_eq!(
            meaning(&db, file, written).as_deref(),
            expected,
            "`{imports}` and {written}"
        );
    }
}

/// A declaration of the file and a single-type import shadow the imports on
/// demand, and those shadow a module's (JLS 6.4.1).
#[test]
fn a_nearer_meaning_shadows_a_farther_one() {
    for (source, written, expected) in [
        (
            "package u; import a.Ann; import b.*; class Use {}",
            "Ann",
            "a.Ann",
        ),
        (
            "package u; import b.*; import a.Ann; class Use {}",
            "Ann",
            "a.Ann",
        ),
        ("package u; import b.*; @interface Ann {}", "Ann", "u.Ann"),
        (
            "package u; import static a.Outer.In; import c.*; class Use {}",
            "In",
            "a.Outer.In",
        ),
        (
            "package u; import module the.mod; import c.*; class Use {}",
            "Modular",
            "c.Modular",
        ),
        // A first on-demand import without the class hides nothing.
        (
            "package u; import a.*; import b.*; class Use {}",
            "Only",
            "b.Only",
        ),
        // A field of the name is no class, so the package's class shows.
        (
            "package u; import static a.Outer.value; import c.*; class Use {}",
            "value",
            "c.value",
        ),
    ] {
        let mut db = TestDb::new();
        for (path, source) in LIBRARY {
            db.add_file_at(path, source, Language::Java);
        }
        for name in ["In", "Modular", "value"] {
            db.add_file_at(
                &format!("/w/c/{name}.java"),
                &format!("package c; public @interface {name} {{}}"),
                Language::Java,
            );
        }
        let (file, _) = db.add_file_at("/w/u/Use.java", source, Language::Java);
        db.seal_workspace();
        assert_eq!(
            meaning(&db, file, written).as_deref(),
            Some(expected),
            "{source}"
        );
    }
}

/// A Kotlin file reads its package's other files too, and its imports can
/// rename what they bind.
#[test]
fn a_kotlin_name_means_its_package_or_its_import() {
    for (source, written, expected) in [
        ("package a\nclass Use", "Ann", Some("a.Ann")),
        ("package a\nclass Use", "Only", None),
        ("package a\nclass Use", "Outer.In", Some("a.Outer.In")),
        ("package u\nimport a.Ann as Other", "Other", Some("a.Ann")),
        ("package u\nimport a.Ann as Other", "Ann", None),
        (
            "package u\nimport a.Outer as Other",
            "Other.In",
            Some("a.Outer.In"),
        ),
        ("package u\nimport b.*", "Only", Some("b.Only")),
        ("package u\nimport a.Outer.*", "In", Some("a.Outer.In")),
        ("package a\nimport b.Ann", "Ann", Some("b.Ann")),
        ("package a\nimport b.*", "Ann", Some("a.Ann")),
        ("package u\nannotation class Mine", "Mine", Some("u.Mine")),
        ("package u\nclass Use", "a.Ann", Some("a.Ann")),
        ("annotation class Mine", "Mine", Some("Mine")),
        ("class Use", "Top", Some("Top")),
        ("class Use", "Gone", None),
    ] {
        let (db, file) = beside_library("/w/u/Use.kt", source, Language::Kotlin);
        assert_eq!(
            meaning(&db, file, written).as_deref(),
            expected,
            "`{source}` and {written}"
        );
    }
}

/// The classes of a library are found as the workspace's are.
#[test]
fn an_import_finds_library_classes() {
    for (imports, written, expected) in [
        ("import lib.java.*;", "Named", Some("lib.java.Named")),
        ("import lib.java.*;", "Gone", None),
        (
            "import lib.java.Kinds.*;",
            "Shape",
            Some("lib.java.Kinds.Shape"),
        ),
        (
            "import static lib.java.Kinds.*;",
            "Shape",
            Some("lib.java.Kinds.Shape"),
        ),
        (
            "import static lib.java.Kinds.Shape;",
            "Shape",
            Some("lib.java.Kinds.Shape"),
        ),
        ("import static lib.java.Kinds.LIMIT;", "LIMIT", None),
        ("import lib.java.Kinds.*;", "Gone", None),
        ("import lib.java.Kinds.*;", "Mark", None),
        ("import static lib.java.Kinds.*;", "Mark", None),
        ("import static lib.java.Kinds.Mark;", "Mark", None),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_java(&format!("package u; {imports} class Use {{}}"));
        set_classpath(&mut db, vec![library_kinds()]);
        db.seal_workspace();
        assert_eq!(
            meaning(&db, file, written).as_deref(),
            expected,
            "`{imports}` and {written}"
        );
    }
}

/// The model of a class gives its annotations the same meanings, and lists
/// the imports as they are written.
#[test]
fn a_class_is_read_with_the_imports_of_its_file() {
    let (db, file) = beside_library(
        "/w/u/Use.java",
        concat!(
            "package u; import a.Ann; import b.*; import static a.Outer.In; ",
            "import static a.Outer.Deep.*; import module the.mod; ",
            "@Ann @Only @In @Down @Modular @Lost @a.Gone class Use {}"
        ),
        Language::Java,
    );
    let id = file.file_id(db.db());
    let model = class_declaration(
        db.db(),
        ClassViewKey::of_file(db.db(), id),
        source_type(&db, id, "u", "Use"),
    )
    .expect("the class");
    let annotations: Vec<_> = model.annotations.iter().map(annotation_text).collect();
    assert_eq!(
        annotations,
        [
            "@Ann:a.Ann",
            "@Only:b.Only",
            "@In:a.Outer.In",
            "@Down:a.Outer.Deep.Down",
            "@Modular:m.open.Modular",
            "@Lost:?",
            "@a.Gone:a.Gone",
        ]
    );
    let imports: Vec<_> = model
        .imports
        .iter()
        .map(|import| (import.path.as_str(), import.is_static, import.star))
        .collect();
    assert_eq!(
        imports,
        [
            ("a.Ann", false, false),
            ("b", false, true),
            ("a.Outer.In", true, false),
            ("a.Outer.Deep", true, true),
        ]
    );
}

#[test]
fn a_plugin_matches_an_inherited_annotation_import_by_its_declaring_type() {
    use std::sync::Arc;
    use vlie_test_mocks::MockExtensionHost;
    let (mut db, file) = beside_library(
        "/w/u/C.java",
        "package u; import static a.Sub.In; @In class C {}",
        Language::Java,
    );
    let host = Arc::new(MockExtensionHost::new(vec![extension(
        "one",
        &["a.Outer.In"],
    )]));
    host.script(
        "one",
        "C",
        Ok(members([vlie_extension_abi::Member::Method(method(
            "made",
            &[],
        ))])),
    );
    install(&mut db, &host);
    let declarations = vlie_extension_declarations::extensions::java_declarations(db.db(), file);
    assert_eq!(declarations.synthetic_members().len(), 1);
}

#[test]
fn same_file_static_annotation_import_reads_unaugmented_inheritance() {
    use std::sync::Arc;
    use vlie_test_mocks::MockExtensionHost;
    let (mut db, file) = beside_library(
        "/w/u/C.java",
        "package u; import static u.Sub.In; @In class C {} class Sub extends a.Outer {}",
        Language::Java,
    );
    let host = Arc::new(MockExtensionHost::new(vec![extension(
        "one",
        &["a.Outer.In"],
    )]));
    host.script(
        "one",
        "C",
        Ok(members([vlie_extension_abi::Member::Method(method(
            "made",
            &[],
        ))])),
    );
    install(&mut db, &host);
    assert_eq!(
        vlie_extension_declarations::extensions::java_declarations(db.db(), file)
            .synthetic_members()
            .len(),
        1
    );
}

#[test]
fn raw_declaration_query_reuses_body_edits_and_invalidates_changed_members() {
    use std::sync::Arc;
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    use vlie_test_mocks::MockExtensionHost;

    let executed = Executed::default();
    let mut db = executed.database();
    let (file, id) =
        db.add_java("package p; @p.Gen class C { int before; void f() { int x = 1; } }");
    db.seal_workspace();
    let host = Arc::new(MockExtensionHost::new(vec![extension("one", &["p.Gen"])]));
    host.script(
        "one",
        "C",
        Ok(members([vlie_extension_abi::Member::Method(method(
            "made",
            &[],
        ))])),
    );
    install(&mut db, &host);
    let read = |db: &TestDb, expected: &str| {
        let db = db.db();
        let owner = TypeId::new(
            db,
            DeclOrigin::Source(id),
            FqName::new("p".into(), vec!["C".into()].into_boxed_slice()),
        );
        let raw = vlie_declaration_index::type_decl_in(
            db,
            ClassViewKey::of_file(db, id).unaugmented(),
            owner,
        );
        let names: Vec<_> = raw
            .members(db)
            .iter()
            .map(|member| member.name.to_string())
            .collect();
        assert_eq!(names, [expected, "f"]);
    };
    let queries = [
        "unaugmented_type_decl",
        "plugin_outputs",
        "java_declarations",
    ];
    assert_eq!(
        executed.during(&queries, || read(&db, "before")),
        [("unaugmented_type_decl", 1)]
    );
    db.set_file_text(
        file,
        "package p; @p.Gen class C { int before; void f() { int x = 2; } }",
    );
    assert_eq!(executed.during(&queries, || read(&db, "before")), []);
    db.set_file_text(
        file,
        "package p; @p.Gen class C { int after; void f() { int x = 2; } }",
    );
    assert_eq!(
        executed.during(&queries, || read(&db, "after")),
        [("unaugmented_type_decl", 1)]
    );
    assert!(host.recorded_calls().is_empty());
}
