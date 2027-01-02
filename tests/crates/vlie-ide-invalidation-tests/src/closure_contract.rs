// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_invalidation::dependencies::{closure_fingerprint, has_untracked_dependency};
use vlie_salsa::{Language, TestDb};

#[test]
fn a_transitive_declaration_changes_the_closure_but_an_unrelated_one_does_not() {
    let mut db = TestDb::new();
    let (a, _) = db.add_java("package p; class A { B b; }");
    let (b, _) = db.add_java("package p; class B extends C {}");
    let (c, _) = db.add_java("package p; class C { int f() { return 1; } }");
    let (unrelated, _) = db.add_java("package p; class Other {}");
    db.seal_workspace();
    let before = closure_fingerprint(db.db(), a);
    db.set_file_text(c, "package p; class C { int f() { return 2; } }");
    assert_eq!(closure_fingerprint(db.db(), a), before);
    db.set_file_text(unrelated, "package p; class Other { long x; }");
    assert_eq!(closure_fingerprint(db.db(), a), before);
    db.set_file_text(c, "package p; class C { long f() { return 2; } }");
    let changed = closure_fingerprint(db.db(), a);
    assert_ne!(changed, before);
    db.set_file_text(b, "package p; class B {}");
    let detached = closure_fingerprint(db.db(), a);
    assert_ne!(detached, changed);
    db.set_file_text(c, "package p; class C { short f() { return 2; } }");
    assert_eq!(closure_fingerprint(db.db(), a), detached);
}

#[test]
fn declaring_a_previously_unknown_name_invalidates_its_reader() {
    let mut db = TestDb::new();
    let (a, _) = db.add_java("package p; class A { Missing member; }");
    db.seal_workspace();
    let before = closure_fingerprint(db.db(), a);
    db.add_java("package p; class Other {}");
    db.seal_workspace();
    assert_eq!(closure_fingerprint(db.db(), a), before);
    db.add_java("package p; class Missing {}");
    db.seal_workspace();
    assert_ne!(closure_fingerprint(db.db(), a), before);
}

#[test]
fn kotlin_top_level_callables_are_dependencies_of_kotlin_readers() {
    let mut db = TestDb::new();
    let (producer, _) = db.add_kotlin("package p\nfun produce() = 1");
    let (kotlin, _) = db.add_kotlin("package p\nfun read() = produce()");
    let (java, _) = db.add_java("package p; class Java { int produce; }");
    db.seal_workspace();
    let kotlin_before = closure_fingerprint(db.db(), kotlin);
    let java_before = closure_fingerprint(db.db(), java);
    db.set_file_text(producer, "package p\nfun produce() = 1L");
    assert_ne!(closure_fingerprint(db.db(), kotlin), kotlin_before);
    assert_eq!(closure_fingerprint(db.db(), java), java_before);
}

#[test]
fn an_implicit_package_descriptor_invalidates_unrelated_readers() {
    let mut db = TestDb::new();
    let (reader, _) = db.add_java("package reader; class Reader {}");
    let (descriptor, _) = db.add_file_at("p/package-info.java", "package p;", Language::Java);
    db.seal_workspace();
    let before = closure_fingerprint(db.db(), reader);
    db.set_file_text(descriptor, "@Deprecated package p;");
    assert_ne!(closure_fingerprint(db.db(), reader), before);
}

#[test]
fn a_workspace_static_import_requires_the_workspace_fingerprint() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p/Statics.java",
        "package p; class Statics { static int value; }",
        Language::Java,
    );
    let (named, _) = db.add_file_at(
        "p/Named.java",
        "package p; import static p.Statics.value; class Named {}",
        Language::Java,
    );
    let (star, _) = db.add_file_at(
        "p/Star.java",
        "package p; import static p.Statics.*; class Star {}",
        Language::Java,
    );
    let (unrelated, _) = db.add_file_at(
        "q/Other.java",
        "package q; import static nonexistent.Type.*; class Other {}",
        Language::Java,
    );
    db.seal_workspace();
    assert!(has_untracked_dependency(db.db(), named));
    assert!(has_untracked_dependency(db.db(), star));
    assert!(!has_untracked_dependency(db.db(), unrelated));
}

#[test]
fn an_alias_expansion_uses_the_declaring_files_import_map() {
    let mut db = TestDb::new();
    let (target, _) = db.add_file_at("real/A.kt", "package real\nclass A", Language::Kotlin);
    db.add_file_at(
        "alias/Alias.kt",
        "package alias\nimport real.A\ntypealias Alias = A",
        Language::Kotlin,
    );
    db.add_file_at("usage/A.kt", "package usage\nclass A", Language::Kotlin);
    let (reader, _) = db.add_file_at(
        "usage/Reader.kt",
        "package usage\nimport alias.Alias\nfun read(): Alias = Alias()",
        Language::Kotlin,
    );
    db.seal_workspace();
    assert!(!has_untracked_dependency(db.db(), reader));
    let before = closure_fingerprint(db.db(), reader);
    db.set_file_text(target, "package real\nclass A(val value: Int = 0)");
    assert_ne!(closure_fingerprint(db.db(), reader), before);
}

#[test]
fn a_cycle_shares_dependency_changes_and_breaking_the_cycle_narrows_the_stamp() {
    let mut db = TestDb::new();
    let (a, _) = db.add_file_at("p/A.java", "package p; class A { B b; }", Language::Java);
    let (b, _) = db.add_file_at(
        "p/B.kt",
        "package p\nclass B(val a: A) { val c: C? = null }",
        Language::Kotlin,
    );
    let (c, _) = db.add_file_at("p/C.java", "package p; class C {}", Language::Java);
    let (outside, _) = db.add_file_at("q/Outside.kt", "package q\nclass Outside", Language::Kotlin);
    db.seal_workspace();
    let fingerprints = |db: &TestDb| [a, b, outside].map(|file| closure_fingerprint(db.db(), file));
    let before = fingerprints(&db);
    db.set_file_text(c, "package p; class C { int x; }");
    let expanded = fingerprints(&db);
    assert_ne!(expanded[0], before[0]);
    assert_ne!(expanded[1], before[1]);
    assert_eq!(expanded[2], before[2]);
    db.set_file_text(a, "package p; class A {}");
    let broken = fingerprints(&db);
    db.set_file_text(c, "package p; class C { long x; }");
    let changed = fingerprints(&db);
    assert_eq!(changed[0], broken[0]);
    assert_ne!(changed[1], broken[1]);
    assert_eq!(changed[2], broken[2]);
}

#[test]
fn declaration_graph_reexecutes_for_signature_edits_but_reuses_after_body_edits() {
    use vlie_ide_invalidation::dependencies::graph::work_probe;
    let mut db = TestDb::new();
    let (callee, _) = db.add_java("package p; class A { int f() { return 1; } }");
    let (java, _) = db.add_java("package p; class B { int g(A a) { return a.f(); } }");
    let (kotlin, _) = db.add_kotlin("package p\nfun read(a: A) = a.f()");
    db.seal_workspace();
    work_probe::take();
    let fingerprints = |db: &TestDb| [java, kotlin].map(|file| closure_fingerprint(db.db(), file));
    let before = fingerprints(&db);
    assert_eq!(work_probe::take().builds, 1);
    db.set_file_text(callee, "package p; class A { int f() { return 2; } }");
    assert_eq!(fingerprints(&db), before);
    assert_eq!(work_probe::take().builds, 0);
    db.set_file_text(callee, "package p; class A { long f() { return 2; } }");
    let after = fingerprints(&db);
    assert_ne!(after[0], before[0]);
    assert_ne!(after[1], before[1]);
    assert_eq!(work_probe::take().builds, 1);
}

#[test]
fn duplicate_declaration_names_contribute_both_files_and_lookup_precedence() {
    let fingerprint = |reverse: bool, second_member: &str| {
        let mut db = TestDb::new();
        let entries = [
            (
                "one/p/Target.java",
                "package p; class Target { int first; }".to_owned(),
            ),
            (
                "two/p/Target.java",
                format!("package p; class Target {{ {second_member} second; }}"),
            ),
        ];
        let order = if reverse { [1, 0] } else { [0, 1] };
        for at in order {
            db.add_file_at(entries[at].0, &entries[at].1, Language::Java);
        }
        let (reader, _) = db.add_file_at(
            "use/Reader.kt",
            "package use\nimport p.Target\nfun read(x: Target) = x",
            Language::Kotlin,
        );
        db.seal_workspace();
        closure_fingerprint(db.db(), reader)
    };
    let before = fingerprint(false, "long");
    assert_ne!(fingerprint(false, "short"), before);
    assert_ne!(fingerprint(true, "long"), before);
}

#[test]
fn implicit_language_packages_invalidate_both_languages_without_a_spelling() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java("package users; class Reader {}");
    let (kotlin, _) = db.add_kotlin("package users\nclass ReaderKt");
    let (java_default, _) = db.add_file_at(
        "java/lang/Shared.java",
        "package java.lang; class Shared {}",
        Language::Java,
    );
    let (kotlin_default, _) = db.add_file_at(
        "kotlin/Sample.kt",
        "package kotlin\nclass Sample",
        Language::Kotlin,
    );
    let (ordinary, _) = db.add_file_at(
        "other/Ordinary.kt",
        "package other\nclass Ordinary",
        Language::Kotlin,
    );
    db.seal_workspace();
    let fingerprints = |db: &TestDb| [java, kotlin].map(|file| closure_fingerprint(db.db(), file));
    let before = fingerprints(&db);
    db.set_file_text(java_default, "package java.lang; class Shared { int x; }");
    let java_changed = fingerprints(&db);
    assert_ne!(java_changed[0], before[0]);
    assert_ne!(java_changed[1], before[1]);
    db.set_file_text(kotlin_default, "package kotlin\nclass Sample(val x: Int)");
    let kotlin_changed = fingerprints(&db);
    assert_ne!(kotlin_changed[0], java_changed[0]);
    assert_ne!(kotlin_changed[1], java_changed[1]);
    db.set_file_text(ordinary, "package other\nclass Ordinary(val x: Int)");
    assert_eq!(fingerprints(&db), kotlin_changed);
}

#[test]
fn host_binary_references_make_java_and_kotlin_declarations_implicit_dependencies() {
    use std::path::PathBuf;
    use vlie_test_mocks::{MemoryBinaryArchiveReader, field_class};

    let mut db = TestDb::new();
    let (java, _) = db.add_file_at(
        "api/JavaTarget.java",
        "package api; public class JavaTarget { Dep value; }",
        Language::Java,
    );
    let (kotlin, _) = db.add_file_at(
        "api/KotlinTarget.kt",
        "package api\nclass KotlinTarget(val x: Dep? = null)",
        Language::Kotlin,
    );
    let (dep, _) = db.add_file_at(
        "api/Dep.java",
        "package api; public class Dep { int value; }",
        Language::Java,
    );
    let (ordinary, _) = db.add_file_at(
        "other/Ordinary.kt",
        "package other\nclass Ordinary",
        Language::Kotlin,
    );
    let (java_reader, _) = db.add_java("package reader; class Reader {}");
    let (kotlin_reader, _) = db.add_kotlin("package reader\nclass ReaderKt");
    db.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let j = field_class("lib/JavaRef", "Lapi/JavaTarget;");
    let k = field_class("lib/KotlinRef", "Lapi/KotlinTarget;");
    let archive = reader.insert_zip(
        PathBuf::from("/virtual/refs.jar"),
        &[("lib/JavaRef.class", &j), ("lib/KotlinRef.class", &k)],
    );
    reader.install(db.db_mut(), vec![archive]);
    let fingerprints =
        |db: &TestDb| [java_reader, kotlin_reader].map(|file| closure_fingerprint(db.db(), file));
    let before = fingerprints(&db);
    db.set_file_text(ordinary, "package other\nclass Ordinary(val x: Long)");
    assert_eq!(fingerprints(&db), before);
    for (file, edit) in [
        (
            java,
            "package api; public class JavaTarget { Dep value; long extra; }",
        ),
        (
            kotlin,
            "package api\nclass KotlinTarget(val x: Dep? = null, val extra: Long = 0)",
        ),
        (dep, "package api; public class Dep { long value; }"),
    ] {
        let old = fingerprints(&db);
        db.set_file_text(file, edit);
        let new = fingerprints(&db);
        assert_ne!(new[0], old[0]);
        assert_ne!(new[1], old[1]);
    }
    MemoryBinaryArchiveReader::default().install(db.db_mut(), vec![]);
    let detached = fingerprints(&db);
    db.set_file_text(dep, "package api; public class Dep { short value; }");
    assert_eq!(fingerprints(&db), detached);
}

#[test]
fn a_classpath_declaration_is_implicit_even_when_a_platform_archive_ignores_references() {
    use std::path::PathBuf;
    use vlie_test_mocks::{MemoryBinaryArchiveReader, class_file, field_class};

    let mut db = TestDb::new();
    let (duplicate, _) = db.add_file_at(
        "api/Duplicate.java",
        "package api; public class Duplicate {}",
        Language::Java,
    );
    let (reference, _) = db.add_file_at(
        "api/Referenced.kt",
        "package api\nclass Referenced",
        Language::Kotlin,
    );
    let (reader, _) = db.add_java("package reader; class Reader {}");
    db.seal_workspace();
    let mut view = MemoryBinaryArchiveReader::default();
    let declared = class_file("api/Duplicate", 52);
    let named = field_class("lib/Signature", "Lapi/Referenced;");
    let mut entry = view.insert_zip(
        PathBuf::from("/virtual/platform.jar"),
        &[
            ("api/Duplicate.class", &declared),
            ("lib/Signature.class", &named),
        ],
    );
    entry.jdk_platform = true;
    view.install(db.db_mut(), vec![entry]);
    let fingerprint = |db: &TestDb| closure_fingerprint(db.db(), reader);
    let before = fingerprint(&db);
    db.set_file_text(reference, "package api\nclass Referenced(val x: Int)");
    assert_eq!(fingerprint(&db), before);
    db.set_file_text(duplicate, "package api; public class Duplicate { int x; }");
    assert_ne!(fingerprint(&db), before);
}
