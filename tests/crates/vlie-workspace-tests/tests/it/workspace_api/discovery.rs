// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::support::{java_module, project};
use rustc_hash::FxHashSet;
use std::path::PathBuf;
use vlie_salsa::Db;
use vlie_salsa::VlieDatabase;
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::bootstrap::walk_source_files;
use vlie_workspace::{bootstrap_workspace, discover_workspace, scan_workspace};

/// REQ-8540, issue #508: `Workspace.files` keeps the order the walk
/// discovered the files in, so when two files declare the same type the
/// one that wins is the same on every run.
#[test]
fn concurrent_discovery_preserves_primary_and_view_order() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::create_dir_all(root.join("shared")).unwrap();
    std::fs::write(root.join("shared/B.kt"), "class B").unwrap();
    std::fs::write(root.join("shared/A.java"), "class A {}").unwrap();
    std::fs::write(root.join(".vlie/project.json"), r#"{"version":2,"modules":[{"id":":app","path":".","source_roots":[{"path":"shared","kind":"source","language":"java"}],"compilations":[{"name":"one","source_roots":["shared"],"scopes":["compile"]},{"name":"two","source_roots":["shared"],"scopes":["compile"]}],"dependencies":[]}]}"#).unwrap();
    let scan = || {
        let scan = scan_workspace(root, &Vfs::new().disk_reader());
        assert!(scan.model_warning.is_none(), "{:?}", scan.model_warning);
        scan.read_files()
    };
    let expected = scan();
    assert_eq!(expected.len(), 4);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(scan)).collect();
        for worker in workers {
            assert_eq!(worker.join().unwrap(), expected);
        }
    });
}

#[test]
fn bootstrap_keeps_workspace_files_in_discovery_order() {
    let tmp = tempfile::TempDir::new().unwrap();
    let names: Vec<String> = (0..12).map(|i| format!("F{i:02}.java")).collect();
    for (i, name) in names.iter().enumerate().rev() {
        std::fs::write(tmp.path().join(name), format!("class F{i:02} {{}}")).unwrap();
    }

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let workspace = db.workspace().expect("workspace should be set");
    let found: Vec<String> = workspace
        .files(&db)
        .iter()
        .map(|&id| {
            vfs.file_path(id)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(found, names);
}

#[cfg(unix)]
#[test]
fn discovery_resolves_the_root_without_following_nested_links() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("real");
    let alias = tmp.path().join("alias");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    std::os::unix::fs::symlink(root.join("A.java"), root.join("B.java")).unwrap();
    let scan = discover_workspace(&alias, &Vfs::new().disk_reader());
    assert_eq!(
        scan.files,
        [(
            root.canonicalize().unwrap().join("A.java"),
            FileLanguage::Java
        )]
    );
}

/// Regression: a Gradle "precompiled script plugin" — an arbitrarily
/// named `*.gradle.kts` file under `buildSrc/src/main/kotlin/` — is a
/// build script, not application source, even when that directory is an
/// explicitly *synced* source root (as `buildSrc`'s own merged model
/// reports it, so its real hand-written sources get a classpath). The
/// generic `target/`/`build/` exclusion heuristic a synced root
/// deliberately overrides (see the comment above `walk_source_files`'s
/// call site) does not apply here — a `.gradle.kts` file is never
/// legitimate Kotlin application source, regardless of which root
/// reported it — so `walk_source_files` must filter it out directly.
#[test]
fn walk_source_files_excludes_build_scripts_even_under_a_trusted_root() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("src/main/kotlin")).unwrap();
    std::fs::write(
        tmp.path().join("src/main/kotlin/Common.kt"),
        "fun helper() {}",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("src/main/kotlin/my-plugin.gradle.kts"),
        "plugins { `kotlin-dsl` }",
    )
    .unwrap();

    let files = walk_source_files(tmp.path(), &mut Vec::new());
    let names: Vec<String> = files
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();

    assert!(names.contains(&"Common.kt".to_string()));
    assert!(
        !names.contains(&"my-plugin.gradle.kts".to_string()),
        "a precompiled script plugin must never be walked as source, got {names:?}"
    );
}

/// Regression test: a `.java` file sitting under `src/test/resources`
/// (or `src/main/resources`) is real-world fixture data — a sample file
/// another module's test suite parses as literal input, not code meant
/// to compile — but `detect_source_roots`'s convention list still
/// reports the resource directory itself (tagged `Resource`/
/// `TestResource`, no `language`) alongside the real Java/Kotlin roots.
/// Before this fix, `resolve_convention_modules` walked it unfiltered,
/// treating it as a genuine convention-detected module source root — so
/// the file was analyzed as real project code, with a full classpath
/// expectation, rather than falling only to the workspace-root catch-all
/// (and being marked classpath-incomplete there, same as any other
/// catch-all-only file).
#[test]
fn bootstrap_excludes_resource_directories_from_convention_source_roots() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    let src_main_java = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src_main_java).unwrap();
    std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
    let test_resources = tmp.path().join("src/test/resources");
    std::fs::create_dir_all(&test_resources).unwrap();
    std::fs::write(test_resources.join("Fixture.java"), "class Fixture {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let contents: FxHashSet<String> = report
        .files_indexed
        .iter()
        .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
        .collect();
    assert!(contents.contains("class Main {}"));
    assert!(
        !contents.contains("class Fixture {}"),
        "a .java file under a resource directory must not be indexed at all — no \
         build tool ever compiles anything found there"
    );
}

/// Regression test: same outcome as the resource-directory test above,
/// for a non-standard sibling directory under
/// `src/main`/`src/test` — javaparser's own `src/test/test_sourcecode/`,
/// a tree of real-world sample files used as literal parser-test input —
/// is not a source, resource, or module root by any Maven/Gradle
/// convention. `walk_source_files` prunes it entirely, so it is never
/// indexed at all, not even via the catch-all.
#[test]
fn bootstrap_excludes_non_standard_src_subdirectories_entirely() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    let src_main_java = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src_main_java).unwrap();
    std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
    let test_sourcecode = tmp.path().join("src/test/test_sourcecode");
    std::fs::create_dir_all(&test_sourcecode).unwrap();
    std::fs::write(test_sourcecode.join("Sample.java"), "class Sample {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let contents: FxHashSet<String> = report
        .files_indexed
        .iter()
        .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
        .collect();
    assert!(contents.contains("class Main {}"));
    assert!(
        !contents.contains("class Sample {}"),
        "a file under a non-standard src/test subdirectory must not be indexed at all"
    );
}

#[test]
fn bootstrap_indexes_convention_source_roots_and_the_wider_catch_all() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    let src_main_java = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src_main_java).unwrap();
    std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
    // Outside any convention source root — still indexed via the
    // unconditional whole-workspace-root catch-all (see
    // `resolve_modules`'s doc comment), just without a resolved target
    // version tag (default, not the module's own Java 8 in a real
    // Gradle project without version info here).
    std::fs::write(tmp.path().join("Scratch.java"), "class Scratch {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    // The catch-all also picks up the (empty) `build.gradle` itself
    // (recognized as Groovy source) — this test only cares about the
    // two Java files.
    let java_contents: FxHashSet<String> = report
        .files_indexed
        .iter()
        .filter(|&&id| vfs.language(id) == FileLanguage::Java)
        .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
        .collect();
    assert_eq!(
        java_contents,
        ["class Main {}".to_string(), "class Scratch {}".to_string()]
            .into_iter()
            .collect::<FxHashSet<_>>()
    );
}

#[test]
fn bootstrap_excludes_build_output_directories() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    // Compiled output, not source. `build/generated` is deliberately *not*
    // used here — see the test below.
    let build_dir = tmp.path().join("build/classes/java/main");
    std::fs::create_dir_all(&build_dir).unwrap();
    std::fs::write(build_dir.join("Stale.java"), "class Stale {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    assert_eq!(report.files_indexed.len(), 1);
}

/// Generated *source* under a build-output root is indexed.
///
/// `build/` and `target/` are excluded as build output, but
/// `build/generated/` and `target/generated-sources/` hold source, not
/// artifacts. A project using JavaCC, ANTLR, protobuf, JOOQ, or an
/// annotation processor keeps a large part of its API there, and excluding
/// it silently breaks completion, go-to-definition, and resolution against
/// that code.
#[test]
fn bootstrap_includes_generated_sources_under_build_output() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    let generated = tmp
        .path()
        .join("build/generated/sources/annotationProcessor");
    std::fs::create_dir_all(&generated).unwrap();
    std::fs::write(generated.join("Generated.java"), "class Generated {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    assert_eq!(
        report.files_indexed.len(),
        2,
        "generated source under build/generated must be indexed"
    );
}

/// A synced module whose source directory is `src/main` itself, as
/// `<sourceDirectory>src/main/</sourceDirectory>` makes it, compiles the
/// packages directly below it, so the walk keeps them; the workspace
/// root's catch-all walk still prunes a resource tree below its own
/// `src/main`.
#[test]
fn bootstrap_walks_a_synced_root_that_is_src_main_itself() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
    let package = tmp.path().join("src/main/org/example");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("Main.java"),
        "package org.example; class Main {}",
    )
    .unwrap();
    let mut module = java_module(":", None, None);
    module.path = None;
    module.source_roots[0].path = "src/main/".to_string();
    vlie_sync_core::write_project_config(tmp.path(), &project(vec![module])).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let java_contents: Vec<String> = report
        .files_indexed
        .iter()
        .filter(|&&id| vfs.language(id) == FileLanguage::Java)
        .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
        .collect();
    assert_eq!(
        java_contents,
        ["package org.example; class Main {}".to_string()]
    );

    let resources = tmp.path().join("src/test/resources");
    std::fs::create_dir_all(&resources).unwrap();
    std::fs::write(resources.join("Fixture.java"), "class Fixture {}").unwrap();
    let walked: Vec<PathBuf> = walk_source_files(tmp.path(), &mut Vec::new())
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert!(!walked.iter().any(|p| p.ends_with("Fixture.java")));
    let from_main: Vec<PathBuf> = walk_source_files(&tmp.path().join("src/main"), &mut Vec::new())
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert!(from_main.iter().any(|p| p.ends_with("Main.java")));
}

#[test]
fn excluded_build_output_does_not_pollute_layout_candidates() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("Main.java"), "class Main {}\n").unwrap();
    let build_dir = root.join("build/classes/java/main");
    std::fs::create_dir_all(&build_dir).unwrap();
    std::fs::write(build_dir.join("Ignored.java"), "class Ignored {}\n").unwrap();

    let vfs = Vfs::new();
    let reader = vfs.disk_reader();
    let scan = scan_workspace(root, &reader);
    assert_eq!(scan.discovered.len(), 1);
    assert_eq!(scan.layout.candidate_count(), 1);
    let snapshot = vfs.snapshot_for_scanner();
    assert!(!scan.layout.discovery_changed(&snapshot));

    // Modifying the excluded build output must not mark discovery changed.
    std::fs::write(build_dir.join("Ignored.java"), "class Ignored { int x; }\n").unwrap();
    assert!(!scan.layout.discovery_changed(&snapshot));
}

/// Build scripts and unknown extensions are excluded even when the file's
/// extension alone would pass language classification.
#[test]
fn walked_language_classifies_source_and_skips_build_configuration() {
    use std::path::Path;
    use vlie_workspace::layout::walked_language;

    for (name, language) in [
        ("A.java", Some(FileLanguage::Java)),
        ("B.kt", Some(FileLanguage::Kotlin)),
        ("script.kts", Some(FileLanguage::KotlinScript)),
        ("helper.groovy", Some(FileLanguage::Groovy)),
        ("plugin.gradle.kts", None),
        ("build.gradle", None),
        ("settings.gradle.kts", None),
        ("A.class", None),
        ("README", None),
    ] {
        assert_eq!(walked_language(Path::new(name)), language, "{name}");
    }
}

/// A retained read holds the decoded snapshot it fingerprinted. A discovery
/// for later reading has no retained bytes and reads the current source.
#[test]
fn discovery_read_retention_matches_the_selected_read_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("A.java");
    let before = "class A {}";
    let after = "class A { int n; }";
    std::fs::write(&path, before).unwrap();
    let reader = Vfs::new().disk_reader();
    let retained = vlie_workspace::bootstrap::discover_workspace_for_read(&root, &reader);
    let deferred = discover_workspace(&root, &reader);
    assert_eq!(retained.file_count(), 1);
    assert_eq!(deferred.file_count(), 1);
    std::fs::write(&path, after).unwrap();
    for (discovery, expected) in [(retained, before), (deferred, after)] {
        let mut count = 0;
        let scan = discovery.read(&reader, || count += 1);
        assert_eq!(count, 1);
        let [(actual, language, Ok(vlie_vfs::DiskRead::Loaded { content, hash, .. }))] =
            scan.discovered.as_slice()
        else {
            panic!("expected one loaded source");
        };
        assert_eq!(actual, &path);
        assert_eq!(*language, FileLanguage::Java);
        assert_eq!(content.as_ref(), expected);
        assert_eq!(*hash, vlie_core::ContentHash::of(expected));
    }
}
