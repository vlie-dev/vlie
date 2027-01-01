// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace bootstrap over a Bazel-synced `.vlie/project.json` (REQ-9519, REQ-9520).

use std::fs;
use std::path::Path;

use vlie_salsa::{VlieDatabase, javac_options_of};
use vlie_vfs::Vfs;

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("Bazel bootstrap fixture directory");
    }
    fs::write(path, content).expect("Bazel bootstrap fixture file");
}

/// REQ-9519, REQ-9520: bootstrapping a Bazel `.vlie/project.json` indexes
/// target-filtered hand-written sources and materialized `.vlie/bazel-gen/`
/// generated sources, marks only the generated root as generated, wires
/// inter-target module edges and external archives, and threads `-processor` /
/// `-processorpath` into `JavacOptions`.
#[test]
fn bootstraps_bazel_targets_with_generated_sources_filters_and_processors() {
    let dir = tempfile::tempdir().expect("Bazel bootstrap fixture tempdir");
    let root = dir
        .path()
        .canonicalize()
        .expect("Bazel bootstrap fixture root");

    // Two targets share the same package directory; each compiles only its own
    // source file via `source_filter`.
    write_file(&root.join("MODULE.bazel"), "module(name = \"fixture\")\n");
    write_file(
        &root.join("pkg/Lib.java"),
        "package com.acme; public class Lib {}\n",
    );
    write_file(
        &root.join("pkg/App.java"),
        "package com.acme; public class App { Lib lib; AutoValue_App gen; }\n",
    );
    write_file(
        &root.join(".vlie/bazel-gen/pkg_app_12345678/com/acme/AutoValue_App.java"),
        "package com.acme; class AutoValue_App {}\n",
    );
    let ext_jar = root.join("external/guava.jar");
    let proc_jar = root.join("external/auto-value.jar");
    write_file(&ext_jar, "jar");
    write_file(&proc_jar, "jar");

    let model = serde_json::json!({
        "version": 4,
        "build_system": "bazel",
        "module_edges_complete": true,
        "jar_pool": [
            {
                "id": ext_jar.display().to_string(),
                "group": "",
                "artifact": "guava",
                "version": "",
                "path": ext_jar.display().to_string(),
                "scope": "compile",
                "direct": true
            }
        ],
        "modules": [
            {
                "id": "//pkg:lib",
                "display_name": "//pkg:lib",
                "path": "pkg",
                "source_roots": [
                    {"path": "pkg", "kind": "source", "language": "java", "generated": false}
                ],
                "dependency_refs": [{"ref": 0, "scope": "compile"}],
                "compiler": {
                    "java_release": 21,
                    "java_compiler_args": ["--release", "21"]
                },
                "compilations": [
                    {
                        "name": "main",
                        "source_roots": ["pkg"],
                        "scopes": ["compile"],
                        "java_release": 21,
                        "java_compiler_args": ["--release", "21"],
                        "classpath": [{"ref": 0}],
                        "source_filter": {"includes": ["Lib.java"]}
                    }
                ]
            },
            {
                "id": "//pkg:app",
                "display_name": "//pkg:app",
                "path": "pkg",
                "source_roots": [
                    {"path": "pkg", "kind": "source", "language": "java", "generated": false},
                    {
                        "path": ".vlie/bazel-gen/pkg_app_12345678",
                        "kind": "source",
                        "language": "java",
                        "generated": true
                    }
                ],
                "dependency_refs": [{"ref": 0, "scope": "compile"}],
                "module_deps": [
                    {"id": "//pkg:lib", "scope": "compile", "exported": false, "compilation": "main"}
                ],
                "compiler": {
                    "java_source": 17,
                    "java_target": 17,
                    "annotation_processors": ["com.google.auto.value.processor.AutoValueProcessor"],
                    "java_compiler_args": [
                        "-source", "17",
                        "-target", "17",
                        "-processor", "com.google.auto.value.processor.AutoValueProcessor",
                        "-processorpath", proc_jar.display().to_string()
                    ]
                },
                "compilations": [
                    {
                        "name": "main",
                        "source_roots": ["pkg", ".vlie/bazel-gen/pkg_app_12345678"],
                        "scopes": ["compile"],
                        "java_source": 17,
                        "java_compiler_args": [
                            "-source", "17",
                            "-target", "17",
                            "-processor", "com.google.auto.value.processor.AutoValueProcessor",
                            "-processorpath", proc_jar.display().to_string()
                        ],
                        "classpath": [
                            {"module": "//pkg:lib", "compilation": "main"},
                            {"ref": 0}
                        ],
                        "source_filter": {
                            "includes": ["App.java", "com/acme/AutoValue_App.java"]
                        }
                    }
                ]
            }
        ]
    });
    write_file(&root.join(".vlie/project.json"), &model.to_string());

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(report.model_warning.is_none(), "{:?}", report.model_warning);

    let find_file = |suffix: &str| {
        report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).to_string_lossy().ends_with(suffix))
            .unwrap_or_else(|| panic!("expected indexed file ending with {suffix}"))
    };

    let lib_file = find_file("pkg/Lib.java");
    let app_file = find_file("pkg/App.java");
    let gen_file = find_file("com/acme/AutoValue_App.java");

    let ma = db.module_assignments().expect("module assignments");
    assert_eq!(ma.module_of(&db, lib_file).as_deref(), Some("//pkg:lib"));
    assert_eq!(ma.module_of(&db, app_file).as_deref(), Some("//pkg:app"));
    assert_eq!(ma.module_of(&db, gen_file).as_deref(), Some("//pkg:app"));

    // Generated root is marked generated; hand-written sources are not.
    assert!(!vlie_salsa::is_generated_path(
        &db,
        &vlie_core::logical_path(vfs.file_path(app_file))
    ));
    assert!(vlie_salsa::is_generated_path(
        &db,
        &vlie_core::logical_path(vfs.file_path(gen_file))
    ));

    // Compiler options including `-processor` and `-processorpath` reach JavacOptions.
    let app_javac = javac_options_of(&db, app_file);
    assert_eq!(
        app_javac.processors.as_deref(),
        Some(
            &[smol_str::SmolStr::new_static(
                "com.google.auto.value.processor.AutoValueProcessor"
            )][..]
        )
    );
    assert_eq!(app_javac.processor_path.as_deref(), Some(&[proc_jar][..]));

    // Compilation archives include the pooled external jar.
    let compilations = db.file_compilations().expect("compilations");
    let app_comp_id = compilations
        .compilation_of(&db, app_file)
        .expect("app comp");
    let app_comp = compilations
        .compilations(&db)
        .get(&app_comp_id)
        .expect("app compilation record");
    assert_eq!(app_comp.archives.as_deref(), Some(&[ext_jar][..]));

    // Bazel is treated as a synced build: compilations without `java_home`
    // are recorded as unpinned, matching Maven and Gradle.
    let compiler_opts = db.compiler_options().expect("compiler options");
    assert!(
        compiler_opts
            .unpinned_compilations(&db)
            .contains(&app_comp_id),
        "Bazel compilation without java_home must be marked unpinned"
    );
}

fn find_bazel_on_path() -> Option<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in ["bazel", "bazelisk", "bazel.exe", "bazelisk.exe"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

struct BazelShutdown {
    bazel: std::path::PathBuf,
    workspace: std::path::PathBuf,
}

impl Drop for BazelShutdown {
    fn drop(&mut self) {
        let _ = std::process::Command::new(&self.bazel)
            .current_dir(&self.workspace)
            .arg("shutdown")
            .status();
    }
}

/// REQ-9519, REQ-9520: end-to-end `vlie_sync_dispatch::sync_bazel` followed by
/// `vlie_workspace::bootstrap_workspace` indexes hand-written and generated
/// Bazel Java sources, wires inter-target module edges, and threads Bazel's
/// `javac` options into Salsa.
#[test]
fn syncs_and_bootstraps_real_bazel_workspace() {
    let bazel = find_bazel_on_path();
    if vlie_fixtures::testing::lacks("bazel on PATH", bazel.is_some()) {
        return;
    }
    let bazel = bazel.expect("checked above");

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("canonical root");
    let cache_dir = tempfile::tempdir().expect("cache dir");
    let _shutdown = BazelShutdown {
        bazel,
        workspace: root.clone(),
    };

    write_file(
        &root.join("MODULE.bazel"),
        "module(name = \"bootstrap_fixture\")\nbazel_dep(name = \"rules_java\", version = \"8.14.0\")\n",
    );
    let mut bazelrc = String::from(
        "build --java_runtime_version=remotejdk_21 --tool_java_runtime_version=remotejdk_21\n",
    );
    if let Ok(output_root) = std::env::var("VLIE_TEST_BAZEL_OUTPUT_USER_ROOT") {
        bazelrc.push_str(&format!("startup --output_user_root={output_root}\n"));
    }
    if let Ok(repo_cache) = std::env::var("VLIE_TEST_BAZEL_REPO_CACHE") {
        bazelrc.push_str(&format!("common --repository_cache={repo_cache}\n"));
    }
    write_file(&root.join(".bazelrc"), &bazelrc);

    write_file(
        &root.join("lib/Lib.java"),
        "package com.acme;\npublic class Lib { public static int val() { return 1; } }\n",
    );
    write_file(
        &root.join("lib/BUILD.bazel"),
        r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(
    name = "lib",
    srcs = ["Lib.java"],
    javacopts = ["-Xlint:all"],
    visibility = ["//visibility:public"],
)
"#,
    );
    write_file(
        &root.join("gen/BUILD.bazel"),
        r#"load("@rules_java//java:defs.bzl", "java_library")
genrule(
    name = "gen_src",
    outs = ["Gen.java"],
    cmd = "printf 'package com.acme.gen; public class Gen { public static int x() { return 2; } }\\n' > $@",
)
java_library(
    name = "gen",
    srcs = [":gen_src"],
    visibility = ["//visibility:public"],
)
"#,
    );
    write_file(
        &root.join("app/App.java"),
        "package com.acme;\nimport com.acme.gen.Gen;\npublic class App { int v() { return Lib.val() + Gen.x(); } }\n",
    );
    write_file(
        &root.join("app/BUILD.bazel"),
        r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(
    name = "app",
    srcs = ["App.java"],
    deps = ["//lib:lib", "//gen:gen"],
)
"#,
    );

    let options = vlie_sync_core::SyncOptions::new(root.clone())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
        .with_cache_root(cache_dir.path().to_path_buf());
    let synced = vlie_sync_dispatch::sync_bazel(&root, &options).expect("real Bazel sync");
    assert!(synced.is_complete());

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(report.model_warning.is_none(), "{:?}", report.model_warning);

    let find_file = |suffix: &str| {
        report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).to_string_lossy().ends_with(suffix))
            .unwrap_or_else(|| panic!("expected indexed file ending with {suffix}"))
    };
    let lib_file = find_file("lib/Lib.java");
    let app_file = find_file("app/App.java");
    let gen_file = find_file("gen/Gen.java");

    let ma = db.module_assignments().expect("module assignments");
    assert_eq!(ma.module_of(&db, lib_file).as_deref(), Some("//lib:lib"));
    assert_eq!(ma.module_of(&db, app_file).as_deref(), Some("//app:app"));
    assert_eq!(ma.module_of(&db, gen_file).as_deref(), Some("//gen:gen"));
    assert!(vlie_salsa::is_generated_path(
        &db,
        &vlie_core::logical_path(vfs.file_path(gen_file))
    ));
    assert!(!vlie_salsa::is_generated_path(
        &db,
        &vlie_core::logical_path(vfs.file_path(app_file))
    ));
}

#[test]
fn bootstraps_mixed_bazel_sources_and_qualified_kotlin_friends() {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path().canonicalize().expect("workspace root");
    write_file(&root.join("MODULE.bazel"), "module(name = \"mixed\")");
    write_file(
        &root.join("pkg/Mixed.kt"),
        "class Mixed(val friend: Friend) { fun result() = friend.value() }",
    );
    write_file(&root.join("pkg/Helper.java"), "class Helper {}");
    write_file(
        &root.join("lib/Friend.kt"),
        "class Friend { internal fun value() = 1 }",
    );
    write_file(&root.join(".vlie/project.json"), &serde_json::json!({
        "version":4, "build_system":"bazel", "module_edges_complete":true,
        "modules":[
            {"id":"//lib:friend","source_roots":[{"path":"lib","kind":"source","language":"kotlin"}],
             "compilations":[{"name":"main","source_roots":["lib"],"scopes":["compile"]}]},
            {"id":"//pkg:mixed","source_roots":[
                {"path":"pkg","kind":"source","language":"kotlin"},
                {"path":"pkg","kind":"source","language":"java"}],
             "compilations":[
                {"name":"main","source_roots":["pkg"],"scopes":["compile"],"depends_on":["mainJava"],
                 "friend_module_compilations":[{"module":"//lib:friend","compilation":"main"}],
                 "classpath":[{"module":"//lib:friend","compilation":"main"}],
                 "source_filter":{"includes":["Mixed.kt"]}},
                {"name":"mainJava","source_roots":["pkg"],"scopes":["compile"],"depends_on":["main"],
                 "java_compiler_args":["--enable-preview","-processor","example.Processor"],
                 "source_filter":{"includes":["Helper.java"]}}]}
        ]
    }).to_string());
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(report.model_warning.is_none(), "{:?}", report.model_warning);
    let file = |suffix: &str| {
        report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(suffix))
            .expect("indexed source")
    };
    let mixed = file("Mixed.kt");
    let helper = file("Helper.java");
    let friend = file("Friend.kt");
    let compilations = db.file_compilations().expect("compilations");
    assert_eq!(
        compilations
            .compilation_of(&db, mixed)
            .expect("Kotlin compilation")
            .name,
        "main"
    );
    assert_eq!(
        compilations
            .compilation_of(&db, helper)
            .expect("Java compilation")
            .name,
        "mainJava"
    );
    assert!(javac_options_of(&db, helper).enable_preview);
    assert!(vlie_salsa::can_read_internal(&db, mixed, friend));
}

/// REQ-9522: Android and Kotlin JVM compilations use ordinary language roots,
/// including mixed hand-written and generated source directories.
#[test]
fn bootstraps_bazel_android_and_kotlin_mixed_roots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    write_file(&root.join("MODULE.bazel"), "module(name = \"fixture\")\n");
    let generated = ".vlie/bazel-gen/android";
    for (path, content) in [
        ("android/Lib.java", "package sample; public class Lib {}"),
        ("android/Lib.kt", "package sample\nclass KLib"),
        (
            ".vlie/bazel-gen/android/Gen.java",
            "package sample; class Gen {}",
        ),
        (
            ".vlie/bazel-gen/android/Gen.kt",
            "package sample\nclass KGen",
        ),
        ("jvm/Jvm.kt", "package sample\nclass Jvm"),
    ] {
        write_file(&root.join(path), content);
    }
    let model = serde_json::json!({
        "version": 4, "build_system": "bazel", "module_edges_complete": true,
        "modules": [
            {"id": "//android:lib", "path": "android", "source_roots": [
                {"path": "android", "kind": "source", "language": "java"},
                {"path": "android", "kind": "source", "language": "kotlin"},
                {"path": generated, "kind": "source", "language": "java", "generated": true},
                {"path": generated, "kind": "source", "language": "kotlin", "generated": true}
            ], "compilations": [{"name": "main", "source_roots": ["android", generated],
                "scopes": ["compile"], "source_filter": {"includes": [
                    "Lib.java", "Lib.kt", "Gen.java", "Gen.kt"]},
                "java_compiler_args": ["--release", "17"],
                "kotlin_compiler_args": ["-jvm-target", "17"]}]},
            {"id": "//jvm:lib", "path": "jvm", "source_roots": [
                {"path": "jvm", "kind": "source", "language": "kotlin"}
            ], "compilations": [{"name": "main", "source_roots": ["jvm"],
                "scopes": ["compile"], "kotlin_compiler_args": ["-jvm-target", "17"]}]}
        ]
    });
    write_file(&root.join(".vlie/project.json"), &model.to_string());
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(report.model_warning.is_none(), "{:?}", report.model_warning);
    let assignments = db.module_assignments().unwrap();
    for (suffix, module, generated) in [
        ("android/Lib.java", "//android:lib", false),
        ("android/Lib.kt", "//android:lib", false),
        ("android/Gen.java", "//android:lib", true),
        ("android/Gen.kt", "//android:lib", true),
        ("jvm/Jvm.kt", "//jvm:lib", false),
    ] {
        let id = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(suffix))
            .unwrap_or_else(|| panic!("missing indexed source {suffix}"));
        assert_eq!(assignments.module_of(&db, id).as_deref(), Some(module));
        assert_eq!(
            vlie_salsa::is_generated_path(&db, &vlie_core::logical_path(vfs.file_path(id))),
            generated
        );
    }
}
