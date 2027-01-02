// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::support::{generated_stems, module_with_roots, project, write_java};
use vlie_salsa::VlieDatabase;
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::bootstrap_workspace;

/// A source root the project model declares generated marks its files
/// generated wherever it lies, and an ordinary synced root, trusted all
/// the same, marks none.
#[test]
fn a_declared_generated_root_marks_its_files_generated() {
    let tmp = tempfile::TempDir::new().unwrap();
    write_java(tmp.path(), "src/main/java/Written.java", "class Written {}");
    write_java(tmp.path(), "gen/java/Emitted.java", "class Emitted {}");
    let config = project(vec![module_with_roots(
        "m",
        &[("src/main/java", false), ("gen/java", true)],
        &[],
    )]);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    assert_eq!(report.files_indexed.len(), 2);
    assert_eq!(generated_stems(&db, &vfs, &report), ["Emitted"]);
}

/// With no project model, a file under any of the four conventional
/// generated-source directories is generated, one under compiled output
/// is not indexed.
#[test]
fn unsynced_generated_source_directories_mark_their_files_generated() {
    let tmp = tempfile::TempDir::new().unwrap();
    for (rel, class) in [
        ("src/Written.java", "Written"),
        (
            "target/generated-sources/annotations/p/MavenAnno.java",
            "MavenAnno",
        ),
        (
            "target/generated-test-sources/test-annotations/p/MavenTest.java",
            "MavenTest",
        ),
        (
            "build/generated/sources/annotationProcessor/p/GradleAnno.java",
            "GradleAnno",
        ),
        ("build/generated-src/p/GradleSrc.java", "GradleSrc"),
        ("target/classes/Stale.java", "Stale"),
    ] {
        write_java(tmp.path(), rel, &format!("class {class} {{}}"));
    }

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let indexed: Vec<String> = {
        let mut names: Vec<String> = report
            .files_indexed
            .iter()
            .map(|&id| {
                vfs.file_path(id)
                    .file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        indexed,
        [
            "GradleAnno",
            "GradleSrc",
            "MavenAnno",
            "MavenTest",
            "Written"
        ]
    );
    assert_eq!(
        generated_stems(&db, &vfs, &report),
        ["GradleAnno", "GradleSrc", "MavenAnno", "MavenTest"]
    );
}

/// A workspace checked out under a generated-source directory is
/// hand-written, and only the generated directories inside it aren't.
#[test]
fn a_workspace_under_a_generated_directory_is_hand_written() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().join("build/generated/proj");
    write_java(&root, "src/Written.java", "class Written {}");
    write_java(&root, "build/generated/Emitted.java", "class Emitted {}");

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);

    assert_eq!(report.files_indexed.len(), 2);
    assert_eq!(generated_stems(&db, &vfs, &report), ["Emitted"]);
}

/// A generated file a module republishes byte for byte is one indexed
/// file, owned by the first module in order, which the republishing
/// module, depending on it, still sees. A republishing module that
/// depends on nothing keeps its copy.
#[test]
fn a_republished_generated_file_is_indexed_once_for_a_dependent_module() {
    let tmp = tempfile::TempDir::new().unwrap();
    let text = "package p; public class Parser {}";
    write_java(tmp.path(), "core/gen/p/Parser.java", text);
    write_java(tmp.path(), "web/gen/p/Parser.java", text);
    write_java(tmp.path(), "solo/gen/p/Parser.java", text);
    write_java(
        tmp.path(),
        "web/src/p/Use.java",
        "package p; class Use { Parser parser; Absent absent; }",
    );
    let mut config = project(vec![
        module_with_roots("core", &[("core/gen", true)], &[]),
        module_with_roots("web", &[("web/src", false), ("web/gen", true)], &[":core"]),
        module_with_roots("solo", &[("solo/gen", true)], &[]),
    ]);
    config.module_edges_complete = Some(true);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let mut kept: Vec<String> = report
        .files_indexed
        .iter()
        .map(|&id| vfs.file_path(id).to_string_lossy().into_owned())
        .filter(|p| p.ends_with("Parser.java"))
        .collect();
    kept.sort();
    assert_eq!(
        kept.len(),
        2,
        "core's copy serves web; solo keeps its own: {kept:?}"
    );
    assert!(
        kept[0].contains("/core/") && kept[1].contains("/solo/"),
        "{kept:?}"
    );
    assert_eq!(
        generated_stems(&db, &vfs, &report),
        ["Parser", "Parser"],
        "each kept copy is generated"
    );
    // `web` resolves the type through `core`'s copy: only the name no
    // file declares is unresolved.
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let user = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).ends_with("web/src/p/Use.java"))
        .unwrap();
    let unresolved: Vec<String> =
        vlie_analysis::all_diagnostics(&db, db.lookup_file(user).unwrap())
            .iter()
            .filter(|d| d.kind.default_severity() == vlie_diagnostics::Severity::Error)
            .map(|d| d.message().into_owned())
            .collect();
    assert_eq!(unresolved.len(), 1, "{unresolved:?}");
    assert!(unresolved[0].contains("Absent"), "{unresolved:?}");
}

/// Regression test: a synced source root whose path happens to sit
/// under a `target/`-named directory (Maven's build-output convention —
/// `target/generated-sources/annotations`, where an annotation
/// processor's own generated code lands) must still be indexed. The
/// generic `target/`/`build/` exclusion patterns
/// (`vlie_vfs::exclusion::ExclusionSet`) exist to keep an *unconfigured*
/// recursive scan from indexing raw build output — they must not
/// override an explicit source root a real synced project model
/// (`.vlie/project.json`) deliberately named as such. Before this fix, a
/// call to a method a real annotation-processor-generated class declared
/// (vavr's `io.vavr.Patterns`, generated from `@Patterns`-annotated
/// classes into `target/generated-sources/annotations`) read as
/// unresolved even though the generated file genuinely existed on disk
/// and was correctly listed in `project.json` — the file was silently
/// dropped by `DiskReader`'s exclusion check before ever
/// reaching the Salsa workspace.
#[test]
fn bootstrap_indexes_a_synced_source_root_under_a_build_output_directory_name() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project></project>").unwrap();
    let generated = tmp
        .path()
        .join("target/generated-sources/annotations/io/vavr");
    std::fs::create_dir_all(&generated).unwrap();
    std::fs::write(
        generated.join("Patterns.java"),
        "package io.vavr; public final class Patterns {}",
    )
    .unwrap();

    let config = vlie_project_model::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("maven".to_string()),
        modules: vec![vlie_project_model::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![vlie_project_model::SourceRootConfig {
                path: "target/generated-sources/annotations".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: true,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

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
        vec!["package io.vavr; public final class Patterns {}".to_string()],
        "a synced source root under a target/ directory must still be indexed"
    );
    let source = db.lookup_file(report.files_indexed[0]).unwrap();
    assert!(
        db.module_assignments()
            .unwrap()
            .is_declared_generated_path(&db, source.path(&db))
    );
}
