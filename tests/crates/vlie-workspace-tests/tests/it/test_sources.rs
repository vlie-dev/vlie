// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Test-source membership follows the compilation selected by bootstrap.

use std::fs;
use std::path::Path;

use vlie_analysis::is_test_source;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, VlieDatabase};
use vlie_test_mocks::TestDb;
use vlie_vfs::Vfs;

fn write(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("fixture parent")).expect("fixture directory");
    fs::write(path, content).expect("fixture file");
}

fn assert_sources(root: &Path, files: &[(&str, bool)]) {
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root);
    assert!(report.model_warning.is_none(), "{:?}", report.model_warning);
    for &(path, expected) in files {
        let id = vfs.lookup(&root.join(path)).expect("indexed fixture file");
        let file = db.lookup_file(id).expect("fixture source file");
        assert_eq!(is_test_source(&db, file), expected, "{path}");
    }
}

#[test]
fn test_sources_from_maven_and_conventions() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    write(&root, "pom.xml", "<project/>");
    write(&root, "src/main/java/Main.java", "class Main {}");
    write(&root, "src/test/java/Check.java", "class Check {}");
    write(&root, "src/test/kotlin/CheckKt.kt", "class CheckKt");
    let files = [
        ("src/main/java/Main.java", false),
        ("src/test/java/Check.java", true),
        ("src/test/kotlin/CheckKt.kt", true),
    ];
    assert_sources(&root, &files);

    write(
        &root,
        ".vlie/project.json",
        r#"{"version":4,"build_system":"maven","modules":[{"id":"app",
        "source_roots":[
          {"path":"src/main/java","kind":"source","language":"java"},
          {"path":"src/test/java","kind":"test","language":"java"},
          {"path":"src/test/kotlin","kind":"test","language":"kotlin"}]}]}"#,
    );
    assert_sources(&root, &files);
}

#[test]
fn test_sources_from_gradle_and_kotlin_compilations() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    write(&root, "production/Main.java", "class Main {}");
    write(&root, "checks/Check.java", "class Check {}");
    write(&root, "jvm/CheckKt.kt", "class CheckKt");
    write(
        &root,
        "integration/Integration.java",
        "class Integration {}",
    );
    write(
        &root,
        ".vlie/project.json",
        r#"{"version":4,"build_system":"gradle","modules":[{"id":":app",
        "source_roots":[
          {"path":"production","kind":"source","language":"java"},
          {"path":"checks","kind":"test","language":"java"},
          {"path":"jvm","kind":"test","language":"kotlin"},
          {"path":"integration","kind":"source","language":"java"}],
        "compilations":[
          {"name":"main","source_roots":["production"],"scopes":["compile"]},
          {"name":"test","source_roots":["checks"],"scopes":[]},
          {"name":"jvmTest","source_roots":["jvm"],"scopes":[]},
          {"name":"integration","source_roots":["integration"],"scopes":["test"]}]}]}"#,
    );
    assert_sources(
        &root,
        &[
            ("production/Main.java", false),
            ("checks/Check.java", true),
            ("jvm/CheckKt.kt", true),
            ("integration/Integration.java", true),
        ],
    );
}

/// The Bazel Starlark aspect's java_test target is represented as a test
/// compilation in the synced model, even when it shares a package with main.
#[test]
fn test_sources_from_bazel_starlark_targets() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    write(&root, "MODULE.bazel", "module(name = \"fixture\")\n");
    write(&root, "pkg/Main.java", "class Main {}");
    write(&root, "pkg/Check.java", "class Check {}");
    write(
        &root,
        "pkg/BUILD.bazel",
        "java_library(name = 'main', srcs = ['Main.java'])\n\
         java_test(name = 'check', srcs = ['Check.java'])\n",
    );
    write(
        &root,
        ".vlie/project.json",
        r#"{"version":4,"build_system":"bazel","modules":[
        {"id":"//pkg:main","path":"pkg","source_roots":[
          {"path":"pkg","kind":"source","language":"java"}],"compilations":[
          {"name":"main","source_roots":["pkg"],"scopes":["compile"],
           "source_filter":{"includes":["Main.java"]}}]},
        {"id":"//pkg:check","path":"pkg","source_roots":[
          {"path":"pkg","kind":"test","language":"java"}],"compilations":[
          {"name":"test","source_roots":["pkg"],"scopes":["test"],
           "source_filter":{"includes":["Check.java"]}}]}]}"#,
    );
    assert_sources(&root, &[("pkg/Main.java", false), ("pkg/Check.java", true)]);
}

#[test]
fn test_sources_follow_input_changes_and_unknown_compilations() {
    use salsa::Setter;
    use std::collections::{BTreeMap, BTreeSet};

    let mut db = TestDb::new();
    let (file, id) = db.add_file_at(
        "src/test/java/Check.java",
        "class Check {}",
        vlie_salsa::Language::Java,
    );
    assert!(!is_test_source(db.db(), file));
    let compilation = CompilationId {
        module: "app".into(),
        name: "custom".into(),
    };
    let table = FileCompilations::builder(
        BTreeMap::new(),
        BTreeMap::from([(compilation.clone(), Compilation::default())]),
    )
    .tests(BTreeSet::from([compilation.clone()]))
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    assert!(!is_test_source(db.db(), file));
    table
        .set_by_file(db.db_mut())
        .to(BTreeMap::from([(id, compilation.clone())]));
    assert!(is_test_source(db.db(), file));
    table.set_tests(db.db_mut()).to(BTreeSet::new());
    assert!(!is_test_source(db.db(), file));
    table
        .set_tests(db.db_mut())
        .to(BTreeSet::from([compilation]));
    assert!(is_test_source(db.db(), file));
    table.set_by_file(db.db_mut()).to(BTreeMap::new());
    assert!(!is_test_source(db.db(), file));
}
