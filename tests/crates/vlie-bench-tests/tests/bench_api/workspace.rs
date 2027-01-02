// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use vlie_bench::bench::workspace::{Template, WorkspaceBenchArgs, assemble, plan, run, sanitize};
use vlie_sync_dispatch::{ClasspathItem, ProjectConfig};

fn source_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
        let entry = entry.with_context(|| format!("listing {}", root.display()))?;
        if entry.file_type().is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|x| x == "java" || x == "kt")
        {
            files.push(entry.into_path());
        }
    }
    Ok(files)
}

#[test]
fn assembly_stops_at_the_requested_file_count() {
    let temp = tempfile::tempdir().unwrap();
    let corpus = temp.path().join("corpus");
    let project = corpus.join("project");
    let model = project.join(".vlie");
    std::fs::create_dir_all(&model).unwrap();
    let sources = project.join("src");
    std::fs::create_dir(&sources).unwrap();
    for (name, source) in [
        ("A.java", "class A {}"),
        ("B.kt", "class B"),
        ("C.java", "class C {}"),
        ("Ignored.java", "class Ignored {}"),
    ] {
        std::fs::write(sources.join(name), source).unwrap();
    }
    let config = serde_json::json!({
        "version": 3,
        "modules": [{
            "id": "main",
            "source_roots": [{
                "path": "src", "kind": "main", "language": "java", "excludes": ["Ignored.java"]
            }],
            "compilations": [{"name": "main", "source_roots": ["src"], "scopes": []}]
        }]
    });
    std::fs::write(model.join("project.json"), config.to_string()).unwrap();

    let out = temp.path().join("out");
    assert_eq!(assemble(&corpus, &out, 5).unwrap(), 5);
    let assembled = source_files(&out).unwrap();
    assert_eq!(assembled.len(), 5);
    assert!(
        assembled
            .iter()
            .all(|file| file.file_name().is_some_and(|n| n != "Ignored.java"))
    );
    let combined = vlie_sync_dispatch::load_project_config(&out)
        .unwrap()
        .unwrap();
    for module in combined.modules {
        let root = &module.source_roots[0].path;
        assert!(Path::new(root).is_relative());
        assert!(out.join(root).is_dir());
        assert_eq!(module.compilations[0].source_roots, [root.as_str()]);
    }
    let session = vlied_check::Session::open(&out, None, Some(1), |_| {}).unwrap();
    assert_eq!(session.files().len(), 5);
}

/// An assembly cut short leaves links to the corpus sources and no model.
/// Assembling over them again must not write through those links.
#[test]
fn assembling_over_a_partial_workspace_keeps_the_corpus_sources() {
    let temp = tempfile::tempdir().unwrap();
    let corpus = temp.path().join("corpus");
    let project = corpus.join("project");
    std::fs::create_dir_all(project.join(".vlie")).unwrap();
    std::fs::create_dir(project.join("src")).unwrap();
    let source = project.join("src/A.java");
    std::fs::write(&source, "class A {}").unwrap();
    let config = serde_json::json!({
        "version": 3,
        "modules": [{
            "id": "main",
            "source_roots": [{"path": "src", "kind": "main", "language": "java"}]
        }]
    });
    std::fs::write(project.join(".vlie/project.json"), config.to_string()).unwrap();
    let out = temp.path().join("out");
    assert_eq!(assemble(&corpus, &out, 1).unwrap(), 1);
    std::fs::remove_file(out.join(".vlie/project.json")).unwrap();

    let error = assemble(&corpus, &out, 1).unwrap_err();

    assert!(error.to_string().contains("out"), "{error:#}");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "class A {}");
}

#[test]
fn a_module_id_becomes_one_path_segment() {
    assert_eq!(sanitize(":core:api"), "_core_api");
    assert_eq!(sanitize(""), "root");
}

#[test]
fn run_rejects_zero_files_or_zero_runs() {
    let mut args = WorkspaceBenchArgs {
        files: 0,
        out: None,
        runs: 1,
        sample: 1,
        assemble_only: true,
    };
    assert!(run(&args).unwrap_err().to_string().contains("--files"));
    args.files = 1;
    args.runs = 0;
    assert!(run(&args).unwrap_err().to_string().contains("--runs"));
}

#[test]
fn assemble_ignores_absent_source_root_when_present_root_has_files() {
    let temp = tempfile::tempdir().unwrap();
    let corpus = temp.path().join("corpus");
    let project = corpus.join("maven-lib");
    let model = project.join(".vlie");
    let main_src = project.join("src/main/java");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::create_dir_all(&main_src).unwrap();
    std::fs::write(main_src.join("A.java"), "class A {}").unwrap();
    let config = serde_json::json!({
        "version": 3,
        "modules": [{
            "id": "main",
            "source_roots": [
                {"path": "src/main/java", "kind": "main", "language": "java"},
                {"path": "src/test/java", "kind": "test", "language": "java"}
            ],
            "compilations": [
                {"name": "main", "source_roots": ["src/main/java"], "scopes": []},
                {"name": "test", "source_roots": ["src/test/java"], "scopes": []}
            ]
        }]
    });
    std::fs::write(model.join("project.json"), config.to_string()).unwrap();

    let out = temp.path().join("out");
    assert_eq!(assemble(&corpus, &out, 1).unwrap(), 1);
    assert_eq!(source_files(&out).unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn assemble_propagates_unreadable_source_root_error() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempfile::tempdir().unwrap();
    let corpus = temp.path().join("corpus");
    let project = corpus.join("broken");
    let model = project.join(".vlie");
    let blocked = project.join("src/main/java");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::create_dir_all(&blocked).unwrap();
    std::fs::write(blocked.join("A.java"), "class A {}").unwrap();
    let config = serde_json::json!({
        "version": 3,
        "modules": [{
            "id": "main",
            "source_roots": [{"path": "src/main/java", "kind": "main", "language": "java"}],
            "compilations": [{"name": "main", "source_roots": ["src/main/java"], "scopes": []}]
        }]
    });
    std::fs::write(model.join("project.json"), config.to_string()).unwrap();

    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = temp.path().join("out");
    let result = assemble(&corpus, &out, 1);
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o755)).unwrap();

    let error = result.unwrap_err();
    assert!(format!("{error:#}").contains("src/main/java"), "{error:#}");
}

/// A template of one project whose modules have the given files per root.
fn template(name: &str, config: Value, files: &[&[&[&str]]]) -> Template {
    let config: ProjectConfig = serde_json::from_value(config).unwrap();
    Template {
        name: name.to_string(),
        config,
        files: files
            .iter()
            .map(|module| {
                module
                    .iter()
                    .map(|root| root.iter().map(PathBuf::from).collect())
                    .collect()
            })
            .collect(),
    }
}

fn root(path: &str) -> Value {
    json!({"path": path, "kind": "main", "language": "java"})
}

fn jar(path: &str) -> Value {
    json!({"id": path, "group": "g", "artifact": "a", "version": "1", "path": path, "scope": "compile"})
}

fn two_module_template(name: &str) -> Template {
    let config = json!({
        "version": 3,
        "jar_pool": [jar("one.jar"), jar("two.jar")],
        "modules": [
            {
                "id": ":lib",
                "source_roots": [root("/s/lib/a"), root("/s/lib/b")],
                "dependency_refs": [{"ref": 1}],
                "compilations": [{
                    "name": "main",
                    "source_roots": ["/s/lib/a", "/s/lib/b"],
                    "scopes": ["compile"],
                    "classpath": [{"ref": 0}]
                }]
            },
            {
                "id": ":app",
                "source_roots": [root("/s/app")],
                "module_deps": [{"id": ":lib"}],
                "compilations": [{
                    "name": "main",
                    "source_roots": ["/s/app"],
                    "scopes": ["compile"],
                    "classpath": [{"module": ":lib", "compilation": "main"}, {"ref": 1}]
                }]
            }
        ]
    });
    template(
        name,
        config,
        &[
            &[
                &["/s/lib/a/p/A.java", "/s/lib/a/B.java"],
                &["/s/lib/b/C.java"],
            ],
            &[&["/s/app/D.java"]],
        ],
    )
}

#[test]
fn a_plan_repeats_the_templates_and_stops_at_the_target() {
    let templates = [two_module_template("x"), two_module_template("y")];
    let planned = plan(&templates, Path::new("/out"), 10).unwrap();
    assert_eq!(planned.links.len(), 10);
    let ids: Vec<&str> = planned
        .config
        .modules
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    // x, y, then the first two files of the next round.
    assert_eq!(
        ids,
        [
            "c0/x::lib",
            "c0/x::app",
            "c0/y::lib",
            "c0/y::app",
            "c1/x::lib",
            "c1/x::app"
        ]
    );
    assert_eq!(
        planned.links[0],
        (
            PathBuf::from("/s/lib/a/p/A.java"),
            PathBuf::from("/out/c0/x/_lib/r0/p/A.java")
        )
    );
    assert_eq!(
        planned.links[9].1,
        PathBuf::from("/out/c1/x/_lib/r0/B.java")
    );
    // The last module got no file, so it keeps no root.
    assert!(planned.config.modules[5].source_roots.is_empty());
    assert!(
        planned.config.modules[5].compilations[0]
            .source_roots
            .is_empty()
    );
}

#[test]
fn a_root_that_got_no_file_leaves_the_model_and_its_compilations() {
    let planned = plan(&[two_module_template("x")], Path::new("/out"), 2).unwrap();
    let lib = &planned.config.modules[0];
    let roots: Vec<&str> = lib.source_roots.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(roots, ["/out/c0/x/_lib/r0"]);
    assert_eq!(lib.compilations[0].source_roots, roots);
}

#[test]
fn a_copy_prefixes_ids_and_offsets_pool_indices_per_project() {
    let templates = [two_module_template("x"), two_module_template("y")];
    let planned = plan(&templates, Path::new("/out"), 8).unwrap();
    let config = &planned.config;
    // Each project's pool enters once.
    assert_eq!(config.jar_pool.len(), 4);
    assert_eq!(config.module_edges_complete, Some(true));
    let (lib, app) = (&config.modules[2], &config.modules[3]);
    assert_eq!(lib.id, "c0/y::lib");
    assert_eq!(lib.display_name.as_deref(), Some("c0/y::lib"));
    assert_eq!(lib.path.as_deref(), Some("/out/c0/y/_lib"));
    assert_eq!(lib.dependency_refs[0].index, 3);
    assert_eq!(app.module_deps[0].id, "c0/y::lib");
    assert_eq!(
        lib.compilations[0].classpath,
        [ClasspathItem::Archive { index: 2 }]
    );
    assert_eq!(
        app.compilations[0].classpath,
        [
            ClasspathItem::Compilation {
                module: "c0/y::lib".to_string(),
                compilation: "main".to_string()
            },
            ClasspathItem::Archive { index: 3 }
        ]
    );
}

#[test]
fn templates_without_a_file_cannot_reach_a_target() {
    let empty = template("e", json!({"version": 3, "modules": []}), &[]);
    assert!(plan(&[empty], Path::new("/out"), 1).is_err());
    assert!(plan(&[], Path::new("/out"), 1).is_err());
}

#[test]
fn every_character_that_is_not_a_path_safe_ascii_one_becomes_an_underscore() {
    for (id, segment) in [
        ("core-api_2", "core-api_2"),
        ("a/b\\c..d", "a_b_c__d"),
        ("é", "_"),
        ("..", "__"),
    ] {
        assert_eq!(sanitize(id), segment, "{id:?}");
    }
}
