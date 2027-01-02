// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and fixture tests for Bazel workspace detection and aspect sync
//! (REQ-9519, REQ-9520).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustc_hash::FxHashSet;
use serde_json::json;

use vlie_sync_bazel::{actions, aspect_source, bep, extract_full, javac, model};
use vlie_sync_core::Extracted;
use vlie_sync_core::config::{ClasspathItem, CompilationConfig, ProjectConfig};
use vlie_sync_core::model_file::load_project_config;
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_inputs::hashes::collect_build_file_hashes;
use vlie_test_mocks::sync_backend::publish_extraction;

/// Extract from an explicitly selected fixture launcher with current hashes.
fn extract_with_bazel(
    bazel: &Path,
    root: &Path,
    options: &SyncOptions,
) -> Result<Extracted, SyncError> {
    let hashes = collect_build_file_hashes(root, None);
    let runner = vlie_sync_core::tool::TimedProcessRunner::new(options);
    vlie_sync_bazel::extract_with_runner(bazel, root, options, &hashes, &runner)
}

/// Accept the staged model and publish its generated sources.
fn build_project_config(
    workspace_root: &Path,
    execution_root: &Path,
    targets: Vec<model::AspectTarget>,
    failed_targets: &FxHashSet<String>,
) -> Result<ProjectConfig, SyncError> {
    model::prepare_project_config(workspace_root, execution_root, targets, failed_targets)?
        .commit(workspace_root)
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn write_srcjar(path: &Path, entries: &[(&str, &str)]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let file = fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, content) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[cfg(unix)]
fn write_executable(path: &Path, script: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    vlie_test_support::write_executable(path, script).unwrap();
}

fn trusted_options(root: &Path) -> SyncOptions {
    SyncOptions::new(root.to_path_buf())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
}

/// REQ-9519, REQ-9520: BEP NDJSON parsing extracts `.vlie-target.json` paths
/// from both percent-encoded `file://` URIs and `pathPrefix` + `name`,
/// deduplicates them, and records failed targets.
#[test]
fn parses_bep_ndjson_target_files_and_failures() {
    let exec_root = Path::new("/execroot/ws");
    let ndjson = concat!(
        r#"{"namedSetOfFiles":{"files":[{"name":"lib.vlie-target.json","uri":"file:///execroot/my%20ws/bazel-out/bin/lib/lib.vlie-target.json"}]}}"#,
        "\n",
        r#"{"namedSetOfFiles":{"files":[{"name":"lib.vlie-target.json","uri":"file:///execroot/my%20ws/bazel-out/bin/lib/lib.vlie-target.json"},{"name":"app.vlie-target.json","pathPrefix":["bazel-out","bin"],"uri":null},{"name":"ignored.jar","uri":"file:///execroot/ws/ignored.jar"}]}}"#,
        "\n",
        r#"{"id":{"targetCompleted":{"label":"//broken:broken"}},"completed":{"success":false}}"#,
        "\n",
        r#"{"id":{"targetCompleted":{"label":"//lib:lib"}},"completed":{"success":true}}"#,
        "\n",
    );

    let summary =
        bep::parse_bep_reader(std::io::Cursor::new(ndjson.as_bytes()), exec_root).unwrap();
    assert_eq!(
        summary.target_files,
        vec![
            PathBuf::from("/execroot/my ws/bazel-out/bin/lib/lib.vlie-target.json"),
            PathBuf::from("/execroot/ws/bazel-out/bin/app.vlie-target.json"),
        ]
    );
    assert_eq!(summary.failed_targets, vec!["//broken:broken"]);
}

/// REQ-9519, REQ-9520: for each Java target of a fixture workspace, the
/// synced `.vlie/project.json` records the exact sources, class paths,
/// compiler options, generated sources (including macro/genrule outputs and
/// annotation-processor `.srcjar`s), and annotation processors that Bazel
/// passes to `javac`.
#[cfg(unix)]
#[test]
fn imports_java_targets_with_classpaths_options_generated_sources_and_processors() {
    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let exec_dir = tempfile::tempdir().unwrap();
    let exec_root = exec_dir.path();
    let bin_dir = tempfile::tempdir().unwrap();

    // Workspace files.
    write_file(&root.join("MODULE.bazel"), "module(name = \"fixture\")\n");
    write_file(
        &root.join("lib/src/main/java/com/acme/Lib.java"),
        "package com.acme; public class Lib {}\n",
    );
    write_file(
        &root.join("app/src/main/java/com/acme/App.java"),
        "package com.acme; public class App {}\n",
    );
    write_file(
        &root.join("app/src/test/java/com/acme/AppTest.java"),
        "package com.acme; public class AppTest {}\n",
    );

    // Materialized artifacts in Bazel's execroot.
    write_file(&exec_root.join("external/maven/guava.jar"), "jar");
    write_file(&exec_root.join("external/maven/junit.jar"), "jar");
    write_file(&exec_root.join("external/maven/auto-value.jar"), "jar");
    write_file(
        &exec_root.join("bazel-out/k8-fastbuild/bin/lib/liblib-hjar.jar"),
        "hjar",
    );
    write_file(
        &exec_root.join("bazel-out/k8-fastbuild/bin/lib/liblib.jar"),
        "jar",
    );
    write_file(
        &exec_root.join("bazel-out/k8-fastbuild/bin/app/libapp-hjar.jar"),
        "hjar",
    );
    write_file(
        &exec_root.join("bazel-out/k8-fastbuild/bin/app/libapp.jar"),
        "jar",
    );
    write_file(
        &exec_root.join("bazel-out/k8-fastbuild/bin/app/GenHelper.java"),
        "package com.acme; public class GenHelper {}\n",
    );
    write_srcjar(
        &exec_root.join("bazel-out/k8-fastbuild/bin/app/libapp-gensrc.srcjar"),
        &[
            (
                "com/acme/AutoValue_App.java",
                "package com.acme; class AutoValue_App {}\n",
            ),
            // Malicious Zip Slip entry must be ignored.
            ("../escape.java", "class Escape {}"),
        ],
    );
    write_file(
        &exec_root.join("bazel-out/k8-fastbuild/bin/gen/MacroGenerated.java"),
        "package com.acme.gen; public class MacroGenerated {}\n",
    );
    write_srcjar(
        &exec_root.join("bazel-out/k8-fastbuild/bin/gen/macro_rules.srcjar"),
        &[(
            "com/acme/gen/FromSrcjar.java",
            "package com.acme.gen; public class FromSrcjar {}\n",
        )],
    );

    // Aspect JSON outputs for 4 targets: //lib:lib, //app:app, //app:app_test, //gen:gen_lib.
    let lib_json = exec_root.join("bazel-out/k8-fastbuild/bin/lib/lib.vlie-target.json");
    write_file(
        &lib_json,
        &json!({
            "label": "//lib:lib",
            "package": "lib",
            "name": "lib",
            "kind": "java_library",
            "is_test": false,
            "srcs": [{"path": "lib/src/main/java/com/acme/Lib.java", "short_path": "lib/src/main/java/com/acme/Lib.java", "is_source": true}],
            "generated_srcs": [],
            "generated_srcjars": [],
            "compile_classpath": ["external/maven/guava.jar"],
            "javac_options": ["--release", "21", "-Xlint:all", "-Werror"],
            "annotation_processors": [],
            "processor_classpath": [],
            "class_jars": ["bazel-out/k8-fastbuild/bin/lib/liblib.jar"],
            "compile_jars": ["bazel-out/k8-fastbuild/bin/lib/liblib-hjar.jar"],
            "deps": [],
            "exports": [],
            "java_home": "external/remotejdk21_linux"
        })
        .to_string(),
    );

    let app_json = exec_root.join("bazel-out/k8-fastbuild/bin/app/app.vlie-target.json");
    write_file(
        &app_json,
        &json!({
            "label": "//app:app",
            "package": "app",
            "name": "app",
            "kind": "java_binary",
            "is_test": false,
            "srcs": [{"path": "app/src/main/java/com/acme/App.java", "short_path": "app/src/main/java/com/acme/App.java", "is_source": true}],
            "generated_srcs": [{"path": "bazel-out/k8-fastbuild/bin/app/GenHelper.java", "short_path": "app/GenHelper.java", "is_source": false}],
            "generated_srcjars": [{"path": "bazel-out/k8-fastbuild/bin/app/libapp-gensrc.srcjar", "short_path": "app/libapp-gensrc.srcjar", "is_source": false}],
            "compile_classpath": [
                "bazel-out/k8-fastbuild/bin/lib/liblib-hjar.jar",
                "external/maven/guava.jar"
            ],
            "javac_options": ["-source", "17", "-target", "17", "-parameters", "-Aauto.value=true"],
            "annotation_processors": ["com.google.auto.value.processor.AutoValueProcessor"],
            "processor_classpath": ["external/maven/auto-value.jar"],
            "class_jars": ["bazel-out/k8-fastbuild/bin/app/libapp.jar"],
            "compile_jars": ["bazel-out/k8-fastbuild/bin/app/libapp-hjar.jar"],
            "deps": ["//lib:lib"],
            "exports": [],
            "java_home": null
        })
        .to_string(),
    );

    let test_json = exec_root.join("bazel-out/k8-fastbuild/bin/app/app_test.vlie-target.json");
    write_file(
        &test_json,
        &json!({
            "label": "//app:app_test",
            "package": "app",
            "name": "app_test",
            "kind": "java_test",
            "is_test": true,
            "srcs": [{"path": "app/src/test/java/com/acme/AppTest.java", "short_path": "app/src/test/java/com/acme/AppTest.java", "is_source": true}],
            "generated_srcs": [],
            "generated_srcjars": [],
            "compile_classpath": [
                "bazel-out/k8-fastbuild/bin/app/libapp-hjar.jar",
                "external/maven/junit.jar"
            ],
            "javac_options": ["--release=21"],
            "annotation_processors": [],
            "processor_classpath": [],
            "class_jars": [],
            "compile_jars": [],
            "deps": ["//app:app"],
            "exports": [],
            "java_home": null
        })
        .to_string(),
    );

    let gen_json = exec_root.join("bazel-out/k8-fastbuild/bin/gen/gen_lib.vlie-target.json");
    write_file(
        &gen_json,
        &json!({
            "label": "//gen:gen_lib",
            "package": "gen",
            "name": "gen_lib",
            "kind": "java_library",
            "is_test": false,
            "srcs": [],
            "generated_srcs": [{"path": "bazel-out/k8-fastbuild/bin/gen/MacroGenerated.java", "short_path": "gen/MacroGenerated.java", "is_source": false}],
            "generated_srcjars": [{"path": "bazel-out/k8-fastbuild/bin/gen/macro_rules.srcjar", "short_path": "gen/macro_rules.srcjar", "is_source": false}],
            "compile_classpath": [],
            "javac_options": ["--release", "21"],
            "annotation_processors": [],
            "processor_classpath": [],
            "class_jars": [],
            "compile_jars": [],
            "deps": [],
            "exports": [],
            "java_home": null
        })
        .to_string(),
    );

    let args_log = bin_dir.path().join("bazel-args.log");
    let fake_bazel = bin_dir.path().join("bazel");
    write_executable(
        &fake_bazel,
        &format!(
            r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "{args_log}"
if [ "$1" = "aquery" ]; then
  printf '{{"targets":[],"actions":[]}}\n'
  exit 0
fi
if [ "$1" = "info" ]; then
  printf 'release: release 8.9.0\nexecution_root: %s\n' "{exec_root}"
  exit 0
fi
bep=""
for arg in "$@"; do
  case "$arg" in
    --build_event_json_file=*) bep="${{arg#--build_event_json_file=}}" ;;
  esac
done
cat > "$bep" <<'EOF'
{{"namedSetOfFiles":{{"files":[{{"name":"lib.vlie-target.json","uri":"file://{lib_json}"}},{{"name":"app.vlie-target.json","uri":"file://{app_json}"}},{{"name":"app_test.vlie-target.json","uri":"file://{test_json}"}},{{"name":"gen_lib.vlie-target.json","uri":"file://{gen_json}"}}]}}}}
EOF
exit 0
"#,
            args_log = args_log.display(),
            exec_root = exec_root.display(),
            lib_json = lib_json.display(),
            app_json = app_json.display(),
            test_json = test_json.display(),
            gen_json = gen_json.display(),
        ),
    );

    let cache_dir = tempfile::tempdir().unwrap();
    let options = trusted_options(root).with_cache_root(cache_dir.path().to_path_buf());
    let model: ProjectConfig = publish_extraction(root, &options, || {
        extract_with_bazel(&fake_bazel, root, &options)
    })
    .unwrap();

    // Verify Bazel was invoked with --inject_repository and the bundled aspect.
    let logged = fs::read_to_string(&args_log).unwrap();
    assert!(
        logged.contains("--inject_repository=vlie_bazel_aspect="),
        "{logged}"
    );
    assert!(
        logged.contains("--aspects=@vlie_bazel_aspect//:vlie_aspect.bzl%vlie_java_aspect"),
        "{logged}"
    );
    assert!(
        logged.contains("--output_groups=vlie_info,vlie_artifacts"),
        "{logged}"
    );
    assert!(logged.contains("//..."), "{logged}");

    // Verify .vlie/project.json was written and reloads cleanly.
    let loaded = load_project_config(root).unwrap().expect("model written");
    assert_eq!(loaded.build_system.as_deref(), Some("bazel"));
    assert_eq!(loaded.module_edges_complete, Some(true));
    assert!(loaded.is_complete());
    assert_eq!(loaded.modules.len(), 4);
    assert!(
        loaded
            .modules
            .iter()
            .flat_map(|module| &module.compilations)
            .all(|compilation| compilation.kmp_metadata_visibility.is_none())
    );

    // Verify shared jar_pool deduplicates guava.jar across //lib:lib and //app:app.
    let guava_entries: Vec<_> = loaded
        .jar_pool
        .iter()
        .filter(|d| d.path.ends_with("external/maven/guava.jar"))
        .collect();
    assert_eq!(guava_entries.len(), 1, "jar_pool: {:?}", loaded.jar_pool);

    // 1. Verify //lib:lib
    let lib = loaded.modules.iter().find(|m| m.id == "//lib:lib").unwrap();
    assert_eq!(lib.path.as_deref(), Some("lib"));
    assert_eq!(lib.source_roots.len(), 1);
    assert_eq!(lib.source_roots[0].path, "lib/src/main/java/com/acme");
    assert!(!lib.source_roots[0].generated);
    let lib_comp = &lib.compilations[0];
    assert_eq!(lib_comp.name, "main");
    assert_eq!(lib_comp.java_release, Some(21));
    assert_eq!(
        lib_comp.java_compiler_args.as_deref(),
        Some(
            &[
                "--release".to_owned(),
                "21".to_owned(),
                "-Xlint:all".to_owned(),
                "-Werror".to_owned()
            ][..]
        )
    );
    assert!(
        lib_comp
            .java_home
            .as_deref()
            .is_some_and(|h| h.ends_with("external/remotejdk21_linux"))
    );
    assert!(
        lib_comp.java_output.is_none(),
        "Bazel class jars must not populate java_output: {:?}",
        lib_comp.java_output
    );
    assert_eq!(
        lib_comp.source_filter.as_ref().unwrap().includes,
        vec!["Lib.java"]
    );

    // 2. Verify //app:app (hand-written + generated genrule + annotation processor srcjar + workspace dep)
    let app = loaded.modules.iter().find(|m| m.id == "//app:app").unwrap();
    assert_eq!(app.source_roots.len(), 2);
    assert!(!app.source_roots[0].generated);
    assert!(app.source_roots[1].generated);
    assert!(app.source_roots[1].path.starts_with(".vlie/bazel-gen/"));
    let app_gen_dir = root.join(&app.source_roots[1].path);
    assert!(app_gen_dir.join("app/GenHelper.java").is_file());
    assert!(app_gen_dir.join("com/acme/AutoValue_App.java").is_file());
    assert!(
        !root.join(".vlie/bazel-gen/escape.java").exists(),
        "Zip Slip entry must not be extracted"
    );

    let app_comp = &app.compilations[0];
    assert_eq!(app_comp.java_source, Some(17));
    assert_eq!(app.compiler.as_ref().unwrap().java_target, Some(17));
    assert_eq!(
        app.compiler.as_ref().unwrap().annotation_processors,
        vec!["com.google.auto.value.processor.AutoValueProcessor"]
    );
    let app_args = app_comp.java_compiler_args.as_ref().unwrap();
    assert!(app_args.contains(&"-parameters".to_owned()));
    assert!(app_args.contains(&"-Aauto.value=true".to_owned()));
    assert!(app_args.windows(2).any(|w| {
        w[0] == "-processor" && w[1] == "com.google.auto.value.processor.AutoValueProcessor"
    }));
    assert!(app_args.contains(&"-processorpath".to_owned()));
    assert!(app_args.iter().any(|a| a.ends_with("auto-value.jar")));

    // Classpath order: //lib:lib compilation first, then guava.jar archive.
    assert_eq!(app_comp.classpath.len(), 2);
    assert_eq!(
        app_comp.classpath[0],
        ClasspathItem::Compilation {
            module: "//lib:lib".to_owned(),
            compilation: "main".to_owned(),
        }
    );
    assert!(matches!(
        app_comp.classpath[1],
        ClasspathItem::Archive { .. }
    ));
    assert!(app.module_deps.iter().any(|d| d.id == "//lib:lib"));

    // Source filter admits hand-written + generated files.
    let filter = app_comp.source_filter.as_ref().unwrap();
    assert!(filter.admits(Path::new("App.java")));
    assert!(filter.admits(Path::new("app/GenHelper.java")));
    assert!(filter.admits(Path::new("com/acme/AutoValue_App.java")));
    assert!(!filter.admits(Path::new("AppTest.java")));

    // 3. Verify //app:app_test (test target)
    let test_mod = loaded
        .modules
        .iter()
        .find(|m| m.id == "//app:app_test")
        .unwrap();
    assert_eq!(test_mod.source_roots[0].kind, "test");
    let test_comp = &test_mod.compilations[0];
    assert_eq!(test_comp.name, "test");
    assert!(test_comp.compiles_tests());
    assert_eq!(test_comp.java_release, Some(21));
    assert!(test_mod.module_deps.iter().any(|d| d.id == "//app:app"));

    // 4. Verify //gen:gen_lib (macro / generating-rule-only target)
    let gen_mod = loaded
        .modules
        .iter()
        .find(|m| m.id == "//gen:gen_lib")
        .unwrap();
    assert_eq!(gen_mod.source_roots.len(), 1);
    assert!(gen_mod.source_roots[0].generated);
    let gen_dir = root.join(&gen_mod.source_roots[0].path);
    assert!(gen_dir.join("gen/MacroGenerated.java").is_file());
    assert!(gen_dir.join("com/acme/gen/FromSrcjar.java").is_file());
    assert!(gen_mod.compilations[0].source_filter.is_none());

    // 5. Auxiliary Maven/Gradle subdirectories inside a Bazel workspace are
    //    not treated as nested builds.
    write_file(&root.join("examples/pom.xml"), "<project/>");
    assert!(vlie_sync_core::nested::nested_build_roots(root, &loaded).is_empty());

    let _ = model;
}

/// REQ-9519: Bazel 7 uses canonical `@@vlie_bazel_aspect` with
/// `--override_repository` and built-in `JavaInfo`; Bazel 8+ WORKSPACE repos
/// use `--override_repository` with `@vlie_bazel_aspect`; `--offline` forwards
/// `--nofetch` and reuses the exact same cached aspect directory across runs.
#[test]
fn version_aware_repo_flags_and_stable_cache_path_for_offline() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let exec_dir = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let options = trusted_options(root).with_cache_root(cache_dir.path().to_path_buf());
    let bazel = Path::new("bazel");
    let hashes = std::collections::BTreeMap::new();
    write_file(&root.join("MODULE.bazel"), "");
    let mock = MockProcessRunner::new();
    let script_release = |release: &str| {
        let info = format!(
            "release: release {release}\nexecution_root: {}\n",
            exec_dir.path().display()
        );
        mock.script_with(bazel, move |request| {
            let stdout = if request.args[0] == "info" {
                info.as_bytes().to_vec()
            } else {
                Vec::new()
            };
            Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout,
                stderr: Vec::new(),
            })
        });
    };
    script_release("7.7.3");
    vlie_sync_bazel::extract_with_runner(bazel, root, &options, &hashes, &mock).unwrap();
    script_release("8.9.0");
    vlie_sync_bazel::extract_with_runner(bazel, root, &options, &hashes, &mock).unwrap();
    let offline = options.offline();
    vlie_sync_bazel::extract_with_runner(bazel, root, &offline, &hashes, &mock).unwrap();
    fs::remove_file(root.join("MODULE.bazel")).unwrap();
    write_file(&root.join("WORKSPACE"), "");
    vlie_sync_bazel::extract_with_runner(bazel, root, &offline, &hashes, &mock).unwrap();
    let builds: Vec<Vec<String>> = mock
        .recorded_requests()
        .into_iter()
        .filter(|request| request.args[0] == "build")
        .map(|request| {
            request
                .args
                .into_iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        })
        .collect();
    assert_eq!(builds.len(), 4);
    let has_flag = |build: &[String], flag: &str| build.iter().any(|arg| arg.starts_with(flag));
    assert!(has_flag(
        &builds[0],
        "--override_repository=vlie_bazel_aspect="
    ));
    assert!(has_flag(
        &builds[0],
        "--aspects=@@vlie_bazel_aspect//:vlie_aspect.bzl%vlie_java_aspect"
    ));
    let inject = |index: usize| {
        builds[index]
            .iter()
            .find(|arg| arg.starts_with("--inject_repository=vlie_bazel_aspect="))
            .unwrap()
    };
    assert_eq!(inject(1), inject(2));
    let aspect_path = inject(1)
        .strip_prefix("--inject_repository=vlie_bazel_aspect=")
        .unwrap();
    assert!(Path::new(aspect_path).join("vlie_aspect.bzl").is_file());
    assert!(!has_flag(&builds[1], "--nofetch"));
    assert!(has_flag(&builds[2], "--nofetch"));
    assert!(has_flag(
        &builds[3],
        "--override_repository=vlie_bazel_aspect="
    ));
    assert!(has_flag(
        &builds[3],
        "--aspects=@vlie_bazel_aspect//:vlie_aspect.bzl%vlie_java_aspect"
    ));
}

/// REQ-1129, REQ-8698: when some Bazel targets fail under `--keep_going`, the
/// targets that succeeded are kept, unaffected targets stay complete, and
/// targets with failed dependencies or missing generated/classpath artifacts
/// are reported by `incomplete_compilations()`.
#[test]
fn partial_bazel_failure_keeps_succeeded_targets_and_marks_incomplete() {
    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let exec_dir = tempfile::tempdir().unwrap();
    let exec_root = exec_dir.path();

    write_file(&root.join("MODULE.bazel"), "");
    write_file(&root.join("ok/Ok.java"), "class Ok {}");
    write_file(&root.join("dep/Dep.java"), "class Dep {}");
    write_file(&root.join("gen/Gen.java"), "class Gen {}");
    let ok_json = exec_root.join("ok.vlie-target.json");
    write_file(
        &ok_json,
        &json!({
            "label": "//ok:ok",
            "package": "ok",
            "name": "ok",
            "kind": "java_library",
            "is_test": false,
            "srcs": [{"path": "ok/Ok.java", "short_path": "ok/Ok.java", "is_source": true}]
        })
        .to_string(),
    );
    let dep_json = exec_root.join("dep.vlie-target.json");
    write_file(
        &dep_json,
        &json!({
            "label": "//dep:dep",
            "package": "dep",
            "name": "dep",
            "kind": "java_library",
            "is_test": false,
            "srcs": [{"path": "dep/Dep.java", "short_path": "dep/Dep.java", "is_source": true}],
            "deps": ["//bad:bad"]
        })
        .to_string(),
    );
    let gen_json = exec_root.join("gen.vlie-target.json");
    write_file(
        &gen_json,
        &json!({
            "label": "//gen:gen",
            "package": "gen",
            "name": "gen",
            "kind": "java_library",
            "is_test": false,
            "srcs": [{"path": "gen/Gen.java", "short_path": "gen/Gen.java", "is_source": true}],
            "generated_srcs": [{"path": "bazel-out/bin/gen/Missing.java", "short_path": "gen/Missing.java", "is_source": false}],
            "compile_classpath": ["external/maven/missing.jar"]
        })
        .to_string(),
    );

    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let fake_bazel = Path::new("bazel");
    let execution_root = exec_root.canonicalize().unwrap();
    let runner = MockProcessRunner::new();
    runner.script_with(fake_bazel, move |request| {
        let output = match request.args[0].to_str().unwrap() {
            "info" => ProcessOutput { success: true, code: Some(0), stdout: format!("release: release 8.9.0\nexecution_root: {}\n", execution_root.display()).into_bytes(), stderr: Vec::new() },
            "aquery" => ProcessOutput { success: true, code: Some(0), stdout: br#"{"targets":[],"actions":[]}"#.to_vec(), stderr: Vec::new() },
            "build" => {
                let bep = request.args.iter().find_map(|arg| arg.to_str()?.strip_prefix("--build_event_json_file=")).unwrap();
                let files = json!({"namedSetOfFiles": {"files": [
                    {"name": "ok.vlie-target.json"},
                    {"name": "dep.vlie-target.json"},
                    {"name": "gen.vlie-target.json"}
                ]}});
                let failed = json!({"id": {"targetCompleted": {"label": "//bad:bad"}}, "completed": {"success": false}});
                fs::write(bep, format!("{files}\n{failed}\n"))?;
                ProcessOutput { success: false, code: Some(1), stdout: Vec::new(), stderr: b"ERROR: //bad:bad: compilation failed".to_vec() }
            }
            other => panic!("unexpected Bazel request {other}"),
        };
        Ok(output)
    });
    let options = trusted_options(root);
    let hashes = collect_build_file_hashes(root, None);
    let extracted =
        vlie_sync_bazel::extract_with_runner(fake_bazel, root, &options, &hashes, &runner).unwrap();
    assert_eq!(extracted.config.modules.len(), 3);
    assert!(!extracted.config.is_complete());
    assert!(
        extracted.config.failed_builds[0]
            .error
            .contains("ERROR: //bad:bad: compilation failed")
    );

    let incomplete: Vec<(String, String)> = extracted
        .config
        .incomplete_compilations()
        .into_iter()
        .collect();
    assert!(
        !incomplete.iter().any(|(m, _)| m == "//ok:ok"),
        "unaffected target stays complete: {incomplete:?}"
    );
    assert!(
        incomplete.iter().any(|(m, _)| m == "//dep:dep"),
        "target depending on failed target must be incomplete: {incomplete:?}"
    );
    assert!(
        incomplete.iter().any(|(m, _)| m == "//gen:gen"),
        "target with missing generated source / classpath jar must be incomplete: {incomplete:?}"
    );
    let gen_comp = &extracted
        .config
        .modules
        .iter()
        .find(|m| m.id == "//gen:gen")
        .unwrap()
        .compilations[0];
    assert!(gen_comp.generated_sources_incomplete);
    assert!(gen_comp.classpath_incomplete);
}

/// REQ-1128, REQ-1142, REQ-1130, REQ-1140: total Bazel failure, network
/// failure, and timeout return the matching `SyncError` variants.
#[cfg(unix)]
#[test]
fn total_failure_network_failure_and_timeout_report_matching_errors() {
    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let exec_dir = tempfile::tempdir().unwrap();
    let bin_dir = tempfile::tempdir().unwrap();
    write_file(&root.join("MODULE.bazel"), "");

    // 1. Total failure
    let fail_bazel = bin_dir.path().join("bazel-fail");
    write_executable(
        &fail_bazel,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"info\" ]; then echo \"{}\"; exit 0; fi\necho 'ERROR: syntax error in BUILD' >&2\nexit 1\n",
            exec_dir.path().display()
        ),
    );
    let err = extract_with_bazel(&fail_bazel, root, &trusted_options(root)).unwrap_err();
    assert!(
        matches!(err, SyncError::BazelFailed(ref msg) if msg.contains("ERROR: syntax error in BUILD")),
        "{err:?}"
    );

    // 2. Network failure
    let net_bazel = bin_dir.path().join("bazel-net");
    write_executable(
        &net_bazel,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"info\" ]; then echo \"{}\"; exit 0; fi\necho 'ERROR: UnknownHostException: bcr.bazel.build' >&2\nexit 1\n",
            exec_dir.path().display()
        ),
    );
    let err = extract_with_bazel(&net_bazel, root, &trusted_options(root)).unwrap_err();
    assert!(matches!(err, SyncError::Download(..)), "{err:?}");

    // 3. Timeout
    let slow_bazel = bin_dir.path().join("bazel-slow");
    write_executable(
        &slow_bazel,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"info\" ]; then echo \"{}\"; exit 0; fi\nsleep 10\n",
            exec_dir.path().display()
        ),
    );
    let mut timeout_opts = trusted_options(root);
    timeout_opts.timeout = Duration::from_millis(150);
    let err = extract_with_bazel(&slow_bazel, root, &timeout_opts).unwrap_err();
    assert!(
        matches!(
            err,
            SyncError::Timeout {
                tool: BuildTool::Bazel,
                ..
            }
        ),
        "{err:?}"
    );
}

/// Verify Bazel 8+/9+ aspect source loads `JavaInfo` from `@rules_java` while
/// Bazel 7 uses built-in `JavaInfo`, and that the aspect handles target runtime
/// toolchains, `boot_classpath`, `javac_options` tokenization, and generating
/// rules without `compilation_info`.
#[test]
fn bundled_aspect_contains_required_definitions() {
    assert!(aspect_source(true).starts_with("load(\"@rules_java//java/common:java_info.bzl\""));
    assert!(!aspect_source(false).contains("@rules_java"));
    assert!(aspect_source(false).contains("vlie_java_aspect = aspect("));
    assert!(aspect_source(false).contains("vlie_java_scoped_aspect = aspect("));
    assert!(aspect_source(false).contains("attr_aspects = []"));
    assert!(aspect_source(false).contains("runtime_toolchain_type"));
    assert!(aspect_source(false).contains("boot_classpath"));
    assert!(aspect_source(false).contains("ctx.tokenize"));
    assert!(aspect_source(false).contains("transitive_compile_time_jars"));
}

/// REQ-9519: Bzlmod workspaces retry once with `--override_repository` when
/// an older Bazel rejects `--inject_repository`.
#[test]
fn bzlmod_falls_back_to_override_repository_when_inject_unrecognized() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let exec_dir = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    write_file(&root.join("MODULE.bazel"), "");
    let bazel = Path::new("bazel");
    let options = trusted_options(root).with_cache_root(cache_dir.path().to_path_buf());
    let hashes = std::collections::BTreeMap::new();
    for options in [
        options.clone(),
        options.with_bazel_targets(vec!["//app/...".to_owned(), "-//app/old/...".to_owned()]),
    ] {
        let runner = MockProcessRunner::new();
        let exec = exec_dir.path().display().to_string();
        runner.script_with(bazel, move |request| {
            let is_info = request.args[0] == "info";
            let inject = request
                .args
                .iter()
                .any(|arg| arg.to_string_lossy().starts_with("--inject_repository="));
            Ok(ProcessOutput {
                success: !inject,
                code: Some(if inject { 2 } else { 0 }),
                stdout: if is_info {
                    exec.as_bytes().to_vec()
                } else {
                    Vec::new()
                },
                stderr: if inject {
                    b"ERROR: Unrecognized option: --inject_repository=vlie_bazel_aspect".to_vec()
                } else {
                    Vec::new()
                },
            })
        });
        let extracted =
            vlie_sync_bazel::extract_with_runner(bazel, root, &options, &hashes, &runner).unwrap();
        assert_eq!(extracted.config.build_system.as_deref(), Some("bazel"));
        let builds: Vec<Vec<String>> = runner
            .recorded_requests()
            .into_iter()
            .filter(|request| request.args[0] == "build")
            .map(|request| {
                request
                    .args
                    .into_iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect()
            })
            .collect();
        assert_eq!(builds.len(), 2);
        let configured = &options.settings.bazel.targets;
        let aspect = if configured.is_empty() {
            "vlie_java_aspect"
        } else {
            "vlie_java_scoped_aspect"
        };
        for (build, repository, aspect_prefix) in [
            (&builds[0], "--inject_repository=", "@vlie_bazel_aspect"),
            (&builds[1], "--override_repository=", "@@vlie_bazel_aspect"),
        ] {
            assert!(
                build.iter().any(|arg| arg.starts_with(repository)),
                "{build:?}"
            );
            assert!(build.contains(&format!(
                "--aspects={aspect_prefix}//:vlie_aspect.bzl%{aspect}"
            )));
            let operands = build
                .iter()
                .skip_while(|arg| *arg != "--")
                .skip(1)
                .map(String::as_str)
                .collect::<Vec<_>>();
            if configured.is_empty() {
                assert_eq!(operands, ["//..."]);
            } else {
                assert_eq!(
                    operands,
                    configured.iter().map(String::as_str).collect::<Vec<_>>()
                );
            }
        }
    }
}

#[test]
fn javac_empty_output_dir_names_the_execution_root() {
    let args = javac::tokenize_javac_options(&["-d first -d ''".into()], false);
    let parsed = javac::parse_javac_options(&args);
    assert_eq!(parsed.output_dir.as_deref(), Some(""));
    let operand = javac::tokenize_javac_options(&["-encoding -d not-a-dir".into()], false);
    assert_eq!(javac::parse_javac_options(&operand).output_dir, None);
    let execution_root = Path::new("/exec/root");
    assert_eq!(
        model::resolve_execroot_path(execution_root, parsed.output_dir.as_deref().unwrap()),
        execution_root.to_path_buf()
    );
}

/// Direct model-builder tests: shell-escaped `javac_options` tokenization,
/// `-processor`/`-d` handling, `boot_classpath` forwarding, external-repo
/// sources & `../<repo>/` generated `short_path` materialization, and atomic
/// `.vlie/bazel-gen` preservation on corrupt `.srcjar`.
#[test]
fn model_builder_handles_javac_options_bootclasspath_external_srcs_and_atomic_staging() {
    let ws = tempfile::tempdir().unwrap();
    let exec = tempfile::tempdir().unwrap();
    write_file(&ws.path().join("pkg/A.java"), "class A {}");
    write_file(
        &exec.path().join("external/ext_repo/Ext.java"),
        "package ext; public class Ext {}",
    );
    write_file(
        &exec
            .path()
            .join("bazel-out/k8-fastbuild/bin/external/ext_repo/Gen.java"),
        "package ext; public class Gen {}",
    );
    write_file(
        &exec.path().join("external/jdk11/platformclasspath.jar"),
        "bootjar",
    );

    let target: model::AspectTarget = serde_json::from_value(json!({
        "label": "//pkg:a",
        "package": "pkg",
        "name": "a",
        "kind": "java_library",
        "is_test": false,
        "srcs": [
            {"path": "pkg/A.java", "short_path": "pkg/A.java", "is_source": true},
            {"path": "external/ext_repo/Ext.java", "short_path": "../ext_repo/Ext.java", "is_source": true}
        ],
        "generated_srcs": [
            {"path": "bazel-out/k8-fastbuild/bin/external/ext_repo/Gen.java", "short_path": "../ext_repo/Gen.java", "is_source": false}
        ],
        "boot_classpath": ["external/jdk11/platformclasspath.jar"],
        "javac_options": [
            "-source 11 -target 11",
            "-processor com.acme.ProcA,com.acme.ProcB",
            "-Amsg='hello world'",
            "-d bazel-out/classes"
        ],
        "javac_options_tokenized": false,
        "annotation_processors": ["com.acme.ProcA"]
    }))
    .unwrap();

    let cfg =
        build_project_config(ws.path(), exec.path(), vec![target], &FxHashSet::default()).unwrap();
    let module = &cfg.modules[0];
    let compiler = module.compiler.as_ref().unwrap();
    assert_eq!(compiler.java_source, Some(11));
    assert_eq!(compiler.java_target, Some(11));
    assert_eq!(
        compiler.annotation_processors,
        vec!["com.acme.ProcA", "com.acme.ProcB"]
    );
    let args = module.compilations[0].java_compiler_args.as_ref().unwrap();
    assert!(args.contains(&"-Amsg=hello world".to_owned()), "{args:?}");
    assert!(
        args.windows(2)
            .any(|w| w[0] == "-bootclasspath" && w[1].ends_with("platformclasspath.jar")),
        "{args:?}"
    );
    assert!(
        module.compilations[0]
            .java_output
            .as_deref()
            .is_some_and(|p| p.ends_with("bazel-out/classes"))
    );

    // External-repo `srcs` and `../ext_repo/` generated files were materialized
    // under `.vlie/bazel-gen/<target>/_external/ext_repo/...`.
    let gen_root = module
        .source_roots
        .iter()
        .find(|r| r.generated)
        .expect("materialized generated root");
    let gen_dir = ws.path().join(&gen_root.path);
    assert!(gen_dir.join("_external/ext_repo/Ext.java").is_file());
    assert!(gen_dir.join("_external/ext_repo/Gen.java").is_file());
    assert!(!module.compilations[0].generated_sources_incomplete);
    assert!(!module.compilations[0].classpath_incomplete);

    // A corrupt `.srcjar` on the next sync fails WITHOUT deleting the previous
    // `.vlie/bazel-gen` files.
    write_file(&exec.path().join("bazel-out/bad.srcjar"), "not a zip");
    let broken: model::AspectTarget = serde_json::from_value(json!({
        "label": "//pkg:broken",
        "package": "pkg",
        "name": "broken",
        "kind": "java_library",
        "is_test": false,
        "generated_srcjars": [{"path": "bazel-out/bad.srcjar", "short_path": "pkg/bad.srcjar", "is_source": false}]
    }))
    .unwrap();
    let err = build_project_config(ws.path(), exec.path(), vec![broken], &FxHashSet::default())
        .unwrap_err();
    assert!(matches!(err, SyncError::ParseError(_)), "{err:?}");
    assert!(
        gen_dir.join("_external/ext_repo/Ext.java").is_file(),
        "failed sync must preserve existing .vlie/bazel-gen tree"
    );
}

/// REQ-9519, REQ-9520: parses captured real Bazel 8.9.0 BEP NDJSON and
/// `.vlie-target.json` payloads (including `//lib:lib`, `//gen:gen_lib`,
/// `//proto:msg_java` from a `java_common.merge` rule without
/// `compilation_info`, and `//app:app` with annotation processing) into a
/// complete [`ProjectConfig`].
#[test]
fn parses_captured_bazel_8_9_bep_and_target_payloads() {
    let exec_root = Path::new("/execroot/_main");
    let captured_bep = concat!(
        r#"{"id":{"namedSet":{"id":"2"}},"namedSetOfFiles":{"files":[{"name":"lib/lib.vlie-target.json","uri":"file:///execroot/_main/bazel-out/aarch64-fastbuild/bin/lib/lib.vlie-target.json","pathPrefix":["bazel-out","aarch64-fastbuild","bin"],"digest":"9dd3ecaa","length":"1036"}]}}"#,
        "\n",
        r#"{"id":{"namedSet":{"id":"4"}},"namedSetOfFiles":{"files":[{"name":"gen/gen_lib.vlie-target.json","uri":"file:///execroot/_main/bazel-out/aarch64-fastbuild/bin/gen/gen_lib.vlie-target.json","pathPrefix":["bazel-out","aarch64-fastbuild","bin"],"digest":"bbb36ffa","length":"1076"}]}}"#,
        "\n",
        r#"{"id":{"namedSet":{"id":"7"}},"namedSetOfFiles":{"files":[{"name":"lib/lib.vlie-target.json","uri":"file:///execroot/_main/bazel-out/aarch64-fastbuild/bin/lib/lib.vlie-target.json","pathPrefix":["bazel-out","aarch64-fastbuild","bin"],"digest":"9dd3ecaa","length":"1036"},{"name":"proto/msg_java.vlie-target.json","uri":"file:///execroot/_main/bazel-out/aarch64-fastbuild/bin/proto/msg_java.vlie-target.json","pathPrefix":["bazel-out","aarch64-fastbuild","bin"],"digest":"efb91bf5","length":"738"}]}}"#,
        "\n",
        r#"{"id":{"namedSet":{"id":"11"}},"namedSetOfFiles":{"files":[{"name":"app/app.vlie-target.json","uri":"file:///execroot/_main/bazel-out/aarch64-fastbuild/bin/app/app.vlie-target.json","pathPrefix":["bazel-out","aarch64-fastbuild","bin"],"digest":"44bd0ea6","length":"1546"}],"fileSets":[{"id":"7"}]}}"#,
        "\n",
        r#"{"id":{"targetCompleted":{"label":"//app:app","configuration":{"id":"5e9fafa5"}}},"completed":{"success":true}}"#,
        "\n",
    );
    let summary =
        bep::parse_bep_reader(std::io::Cursor::new(captured_bep.as_bytes()), exec_root).unwrap();
    assert_eq!(summary.target_files.len(), 4);
    assert!(summary.failed_targets.is_empty());

    let ws = tempfile::tempdir().unwrap();
    let exec = tempfile::tempdir().unwrap();
    write_file(
        &ws.path().join("lib/Lib.java"),
        "package com.acme; public class Lib {}",
    );
    write_file(
        &ws.path().join("app/App.java"),
        "package com.acme; public class App {}",
    );
    write_file(
        &exec
            .path()
            .join("bazel-out/aarch64-fastbuild/bin/gen/GeneratedVal.java"),
        "package com.acme.gen; public class GeneratedVal {}",
    );
    write_file(
        &exec.path().join(
            "bazel-out/aarch64-fastbuild/bin/external/rules_java+/toolchains/platformclasspath.jar",
        ),
        "boot",
    );
    write_file(
        &exec
            .path()
            .join("bazel-out/aarch64-fastbuild/bin/proc/libanno-hjar.jar"),
        "hjar",
    );
    let processor_jar = exec
        .path()
        .join("bazel-out/aarch64-opt-exec-ST-d57f47055a04/bin/proc/libmy_proc.jar");
    write_file(&processor_jar, "jar");
    write_srcjar(
        &exec
            .path()
            .join("bazel-out/aarch64-fastbuild/bin/proto/libmsg_java-src.jar"),
        &[(
            "com/acme/proto/Msg.java",
            "package com.acme.proto; public class Msg {}",
        )],
    );
    write_srcjar(
        &exec
            .path()
            .join("bazel-out/aarch64-fastbuild/bin/app/libapp-gensrc.jar"),
        &[(
            "com/acme/ProcGenerated.java",
            "package com.acme; public class ProcGenerated {}",
        )],
    );

    // Real payloads captured from Bazel 8.9.0 running `vlie_aspect.bzl`.
    let raw_targets = [
        r#"{"annotation_processors":[],"boot_classpath":["bazel-out/aarch64-fastbuild/bin/external/rules_java+/toolchains/platformclasspath.jar"],"class_jars":["bazel-out/aarch64-fastbuild/bin/lib/liblib.jar"],"compile_classpath":[],"compile_jars":["bazel-out/aarch64-fastbuild/bin/lib/liblib-hjar.jar"],"deps":[],"exports":[],"generated_srcjars":[],"generated_srcs":[],"is_test":false,"java_home":"external/rules_java++toolchains+remotejdk21_linux_aarch64","javac_options":["-source","11","-target","11","-g","-parameters","-Xlint:all","-parameters"],"javac_options_tokenized":true,"kind":"java_library","label":"//lib:lib","name":"lib","package":"lib","processor_classpath":[],"srcs":[{"is_source":true,"path":"lib/Lib.java","short_path":"lib/Lib.java"}]}"#,
        r#"{"annotation_processors":[],"boot_classpath":["bazel-out/aarch64-fastbuild/bin/external/rules_java+/toolchains/platformclasspath.jar"],"class_jars":["bazel-out/aarch64-fastbuild/bin/gen/libgen_lib.jar"],"compile_classpath":[],"compile_jars":["bazel-out/aarch64-fastbuild/bin/gen/libgen_lib-hjar.jar"],"deps":[],"exports":[],"generated_srcjars":[],"generated_srcs":[{"is_source":false,"path":"bazel-out/aarch64-fastbuild/bin/gen/GeneratedVal.java","short_path":"gen/GeneratedVal.java"}],"is_test":false,"java_home":"external/rules_java++toolchains+remotejdk21_linux_aarch64","javac_options":["-source","11","-target","11"],"javac_options_tokenized":true,"kind":"java_library","label":"//gen:gen_lib","name":"gen_lib","package":"gen","processor_classpath":[],"srcs":[]}"#,
        r#"{"annotation_processors":[],"boot_classpath":[],"class_jars":["bazel-out/aarch64-fastbuild/bin/proto/libmsg_java.jar"],"compile_classpath":["bazel-out/aarch64-fastbuild/bin/lib/liblib-hjar.jar"],"compile_jars":["bazel-out/aarch64-fastbuild/bin/proto/libmsg_java-hjar.jar"],"deps":["//lib:lib"],"exports":[],"generated_srcjars":[{"is_source":false,"path":"bazel-out/aarch64-fastbuild/bin/proto/libmsg_java-src.jar","short_path":"proto/libmsg_java-src.jar"}],"generated_srcs":[],"is_test":false,"java_home":"external/rules_java++toolchains+remotejdk21_linux_aarch64","javac_options":[],"javac_options_tokenized":true,"kind":"merged_gen_java","label":"//proto:msg_java","name":"msg_java","package":"proto","processor_classpath":[],"srcs":[]}"#,
        r#"{"annotation_processors":["com.acme.proc.MyProc"],"boot_classpath":["bazel-out/aarch64-fastbuild/bin/external/rules_java+/toolchains/platformclasspath.jar"],"class_jars":["bazel-out/aarch64-fastbuild/bin/app/libapp.jar"],"compile_classpath":["bazel-out/aarch64-fastbuild/bin/lib/liblib-hjar.jar","bazel-out/aarch64-fastbuild/bin/gen/libgen_lib-hjar.jar","bazel-out/aarch64-fastbuild/bin/proto/libmsg_java-hjar.jar","bazel-out/aarch64-fastbuild/bin/proc/libanno-hjar.jar"],"compile_jars":["bazel-out/aarch64-fastbuild/bin/app/libapp-hjar.jar"],"deps":["//lib:lib","//gen:gen_lib","//proto:msg_java","//proc:anno"],"exports":[],"generated_srcjars":[{"is_source":false,"path":"bazel-out/aarch64-fastbuild/bin/app/libapp-gensrc.jar","short_path":"app/libapp-gensrc.jar"}],"generated_srcs":[],"is_test":false,"java_home":"external/rules_java++toolchains+remotejdk21_linux_aarch64","javac_options":["-source","11","-target","11","-g","-parameters","-Acustom.opt=hello","-Xlint:unchecked"],"javac_options_tokenized":true,"kind":"java_library","label":"//app:app","name":"app","package":"app","processor_classpath":["bazel-out/aarch64-opt-exec-ST-d57f47055a04/bin/proc/libmy_proc.jar"],"srcs":[{"is_source":true,"path":"app/App.java","short_path":"app/App.java"}]}"#,
    ];
    let targets: Vec<model::AspectTarget> = raw_targets
        .iter()
        .map(|raw| serde_json::from_str(raw).unwrap())
        .collect();

    let cfg = build_project_config(ws.path(), exec.path(), targets, &FxHashSet::default()).unwrap();
    assert!(cfg.is_complete());
    assert!(cfg.incomplete_compilations().is_empty());

    let proto = cfg
        .modules
        .iter()
        .find(|m| m.id == "//proto:msg_java")
        .unwrap();
    assert!(proto.source_roots[0].generated);
    assert!(
        ws.path()
            .join(&proto.source_roots[0].path)
            .join("com/acme/proto/Msg.java")
            .is_file()
    );
    assert_eq!(
        proto.compilations[0].classpath,
        vec![ClasspathItem::Compilation {
            module: "//lib:lib".to_owned(),
            compilation: "main".to_owned(),
        }]
    );

    let app = cfg.modules.iter().find(|m| m.id == "//app:app").unwrap();
    assert_eq!(
        app.compiler.as_ref().unwrap().annotation_processors,
        vec!["com.acme.proc.MyProc"]
    );
    let app_gen = app.source_roots.iter().find(|r| r.generated).unwrap();
    assert!(
        ws.path()
            .join(&app_gen.path)
            .join("com/acme/ProcGenerated.java")
            .is_file()
    );
    assert_eq!(app.compilations[0].java_source, Some(11));

    // Missing processor artifacts also make an otherwise complete
    // compilation incomplete.
    std::fs::remove_file(processor_jar).unwrap();
    let targets = raw_targets
        .iter()
        .map(|raw| serde_json::from_str(raw).unwrap())
        .collect();
    let cfg = build_project_config(ws.path(), exec.path(), targets, &FxHashSet::default()).unwrap();
    assert!(!cfg.is_complete());
    let app = cfg.modules.iter().find(|m| m.id == "//app:app").unwrap();
    assert!(app.compilations[0].classpath_incomplete);
}

/// REQ-9521: scoping Bazel sync to target patterns uses the non-propagating
/// `vlie_java_scoped_aspect`, passes `--` before the patterns (supporting
/// negative exclusions), imports only the matched targets as modules, and
/// keeps unmatched workspace dependencies on the compile classpath as archive
/// entries in `jar_pool`.
#[cfg(unix)]
#[test]
fn scoped_bazel_sync_imports_only_matched_targets_and_resolves_unmatched_deps_via_jars() {
    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let exec_dir = tempfile::tempdir().unwrap();
    let exec_root = exec_dir.path();
    let bin_dir = tempfile::tempdir().unwrap();

    write_file(&root.join("MODULE.bazel"), "module(name = \"monorepo\")\n");
    write_file(
        &root.join("services/Svc.java"),
        "package svc; public class Svc {}",
    );
    write_file(
        &root.join("services/Helper.java"),
        "package svc; public class Helper {}",
    );
    write_file(
        &root.join("services/legacy/Legacy.java"),
        "package svc.legacy; public class Legacy {}",
    );
    write_file(
        &root.join("common/Common.java"),
        "package common; public class Common {}",
    );

    let common_jar = exec_root.join("bazel-out/k8-fastbuild/bin/common/libcommon-hjar.jar");
    write_file(&common_jar, "hjar");
    let legacy_jar =
        exec_root.join("bazel-out/k8-fastbuild/bin/services/legacy/liblegacy-hjar.jar");
    write_file(&legacy_jar, "hjar");
    let helper_jar = exec_root.join("bazel-out/k8-fastbuild/bin/services/libhelper-hjar.jar");
    write_file(&helper_jar, "hjar");

    let legacy_json =
        exec_root.join("bazel-out/k8-fastbuild/bin/services/legacy/legacy.vlie-target.json");
    write_file(
        &legacy_json,
        &json!({
            "label": "//services/legacy:legacy",
            "package": "services/legacy",
            "name": "legacy",
            "kind": "java_library",
            "is_test": false,
            "srcs": [{"path": "services/legacy/Legacy.java", "short_path": "services/legacy/Legacy.java", "is_source": true}],
            "compile_jars": ["bazel-out/k8-fastbuild/bin/services/legacy/liblegacy-hjar.jar"]
        })
        .to_string(),
    );

    let helper_json = exec_root.join("bazel-out/k8-fastbuild/bin/services/helper.vlie-target.json");
    write_file(
        &helper_json,
        &json!({
            "label": "//services:helper",
            "package": "services",
            "name": "helper",
            "kind": "java_library",
            "is_test": false,
            "srcs": [{"path": "services/Helper.java", "short_path": "services/Helper.java", "is_source": true}],
            "compile_jars": ["bazel-out/k8-fastbuild/bin/services/libhelper-hjar.jar"]
        })
        .to_string(),
    );

    let svc_json = exec_root.join("bazel-out/k8-fastbuild/bin/services/svc.vlie-target.json");
    write_file(
        &svc_json,
        &json!({
            "label": "//services:svc",
            "package": "services",
            "name": "svc",
            "kind": "java_library",
            "is_test": false,
            "srcs": [{"path": "services/Svc.java", "short_path": "services/Svc.java", "is_source": true}],
            "compile_classpath": [
                "bazel-out/k8-fastbuild/bin/services/libhelper-hjar.jar",
                "bazel-out/k8-fastbuild/bin/services/legacy/liblegacy-hjar.jar",
                "bazel-out/k8-fastbuild/bin/common/libcommon-hjar.jar"
            ],
            "deps": ["//services:helper", "//services/legacy:legacy", "//common:common"]
        })
        .to_string(),
    );

    let args_log = bin_dir.path().join("args.log");
    let fake_bazel = bin_dir.path().join("bazel");
    write_executable(
        &fake_bazel,
        &format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{args_log}"
if [ "$1" = "info" ]; then
  printf 'release: release 8.9.0\nexecution_root: %s\n' "{exec_root}"
  exit 0
fi
if [ "$1" = "aquery" ]; then
  printf '%s\n' '{{}}'
  exit 0
fi
in_patterns=0
include_services=0
exclude_legacy=0
for arg in "$@"; do
  if [ "$in_patterns" = "1" ]; then
    case "$arg" in
      //services/...) include_services=1 ;;
      -//services/legacy/...) exclude_legacy=1 ;;
    esac
  else
    case "$arg" in
      --build_event_json_file=*) bep="${{arg#--build_event_json_file=}}" ;;
      --) in_patterns=1 ;;
    esac
  fi
done
if [ "$include_services" = "1" ] && [ "$exclude_legacy" = "0" ]; then
  cat > "$bep" <<'EOF'
{{"namedSetOfFiles":{{"files":[{{"name":"helper.vlie-target.json","uri":"file://{helper_json}"}},{{"name":"svc.vlie-target.json","uri":"file://{svc_json}"}},{{"name":"legacy.vlie-target.json","uri":"file://{legacy_json}"}}]}}}}
EOF
elif [ "$include_services" = "1" ]; then
  cat > "$bep" <<'EOF'
{{"namedSetOfFiles":{{"files":[{{"name":"helper.vlie-target.json","uri":"file://{helper_json}"}},{{"name":"svc.vlie-target.json","uri":"file://{svc_json}"}}]}}}}
EOF
fi
exit 0
"#,
            args_log = args_log.display(),
            exec_root = exec_root.display(),
            helper_json = helper_json.display(),
            svc_json = svc_json.display(),
            legacy_json = legacy_json.display(),
        ),
    );

    // Without the negative exclusion pattern, `//services/legacy:legacy` is included.
    let unfiltered = extract_with_bazel(
        &fake_bazel,
        root,
        &trusted_options(root).with_bazel_targets(vec!["//services/...".to_owned()]),
    )
    .unwrap();
    let unfiltered_ids: Vec<&str> = unfiltered
        .config
        .modules
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(
        unfiltered_ids,
        vec![
            "//services/legacy:legacy",
            "//services:helper",
            "//services:svc"
        ]
    );

    // With `-//services/legacy/...`, `//services/legacy:legacy` is excluded
    // from workspace modules while its compile jar stays on `//services:svc`'s
    // classpath in `jar_pool`.
    let options = trusted_options(root).with_bazel_targets(vec![
        "//services/...".to_owned(),
        "-//services/legacy/...".to_owned(),
    ]);
    let extracted = extract_with_bazel(&fake_bazel, root, &options).unwrap();

    let logged = fs::read_to_string(&args_log).unwrap();
    assert!(
        logged.contains("--aspects=@vlie_bazel_aspect//:vlie_aspect.bzl%vlie_java_scoped_aspect"),
        "scoped sync must use non-propagating aspect: {logged}"
    );
    assert!(
        logged.contains(" -- //services/... -//services/legacy/..."),
        "scoped sync must pass '--' before patterns: {logged}"
    );

    let ids: Vec<&str> = extracted
        .config
        .modules
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(ids, vec!["//services:helper", "//services:svc"]);

    let svc = extracted
        .config
        .modules
        .iter()
        .find(|m| m.id == "//services:svc")
        .unwrap();
    // Matched dependency `//services:helper` is wired as a workspace compilation;
    // excluded `//services/legacy:legacy` and unmatched `//common:common` are
    // resolved through `jar_pool`.
    assert!(
        svc.compilations[0]
            .classpath
            .contains(&ClasspathItem::Compilation {
                module: "//services:helper".to_owned(),
                compilation: "main".to_owned(),
            })
    );
    for expected_jar in [
        "services/legacy/liblegacy-hjar.jar",
        "common/libcommon-hjar.jar",
    ] {
        assert!(
            svc.compilations[0].classpath.iter().any(|item| matches!(
                item,
                ClasspathItem::Archive { index }
                    if extracted.config.jar_pool[*index]
                        .path
                        .ends_with(expected_jar)
            )),
            "missing expected archive {expected_jar} in {:?}",
            extracted.config.jar_pool
        );
    }
    assert!(extracted.config.is_complete());
}

/// REQ-9521: invalid Bazel target patterns fail before Bazel is invoked, and
/// patterns that pass syntax validation but are rejected by Bazel fail with an
/// error naming the rejected pattern.
#[cfg(unix)]
#[test]
fn invalid_and_bazel_rejected_target_patterns_fail_naming_the_pattern() {
    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let exec_dir = tempfile::tempdir().unwrap();
    let bin_dir = tempfile::tempdir().unwrap();
    write_file(&root.join("MODULE.bazel"), "");

    let invoked_marker = bin_dir.path().join("bazel-was-invoked");
    let fake_bazel = bin_dir.path().join("bazel");
    write_executable(
        &fake_bazel,
        &format!(
            r#"#!/bin/sh
touch "{marker}"
if [ "$1" = "info" ]; then
  printf 'release: release 8.9.0\nexecution_root: %s\n' "{exec_root}"
  exit 0
fi
case "$*" in
  *//missing/pkg/...)
    echo "ERROR: Skipping '//missing/pkg/...': no targets found beneath 'missing/pkg'" >&2
    exit 1
    ;;
  *)
    echo "ERROR: target evaluation failed" >&2
    exit 1
    ;;
esac
"#,
            marker = invoked_marker.display(),
            exec_root = exec_dir.path().display(),
        ),
    );

    // 1. Syntactically invalid pattern fails BEFORE Bazel starts.
    let bad_opts = trusted_options(root).with_bazel_targets(vec!["//services/*".to_owned()]);
    let err = extract_with_bazel(&fake_bazel, root, &bad_opts).unwrap_err();
    assert!(
        matches!(err, SyncError::InvalidBazelTarget { ref pattern, .. } if pattern == "//services/*"),
        "{err:?}"
    );
    assert!(err.to_string().contains("//services/*"), "{err}");
    assert!(
        !invoked_marker.exists(),
        "Bazel must not be invoked for a syntactically invalid pattern"
    );

    // 2. Syntactically valid pattern rejected by Bazel with its own message.
    let missing_opts =
        trusted_options(root).with_bazel_targets(vec!["//missing/pkg/...".to_owned()]);
    let err = extract_with_bazel(&fake_bazel, root, &missing_opts).unwrap_err();
    assert!(matches!(err, SyncError::BazelFailed(_)), "{err:?}");
    assert!(err.to_string().contains("//missing/pkg/..."), "{err}");

    // 3. Even when Bazel's stderr omits the pattern, the error still names it.
    let opaque_opts =
        trusted_options(root).with_bazel_targets(vec!["//opaque/pkg:target".to_owned()]);
    let err = extract_with_bazel(&fake_bazel, root, &opaque_opts).unwrap_err();
    assert!(matches!(err, SyncError::BazelFailed(_)), "{err:?}");
    assert!(err.to_string().contains("//opaque/pkg:target"), "{err}");

    // 4. Multi-pattern total failure where stderr names one pattern and omits
    //    the other still includes the complete requested pattern list.
    let mixed_opts = trusted_options(root).with_bazel_targets(vec![
        "//missing/pkg/...".to_owned(),
        "//second/missing/...".to_owned(),
    ]);
    let err = extract_with_bazel(&fake_bazel, root, &mixed_opts).unwrap_err();
    assert!(matches!(err, SyncError::BazelFailed(_)), "{err:?}");
    let msg = err.to_string();
    assert!(msg.contains("//missing/pkg/..."), "{msg}");
    assert!(msg.contains("//second/missing/..."), "{msg}");

    // 5. Multi-pattern total failure with opaque stderr names every requested pattern.
    let multi_opaque_opts = trusted_options(root).with_bazel_targets(vec![
        "//first/opaque/...".to_owned(),
        "//second/opaque:lib".to_owned(),
    ]);
    let err = extract_with_bazel(&fake_bazel, root, &multi_opaque_opts).unwrap_err();
    assert!(matches!(err, SyncError::BazelFailed(_)), "{err:?}");
    let msg = err.to_string();
    assert!(msg.contains("//first/opaque/..."), "{msg}");
    assert!(msg.contains("//second/opaque:lib"), "{msg}");
}

/// REQ-9519, REQ-9520: configured Kotlin worker options and generated sources
/// are imported alongside the Java compilation of a mixed target.
#[test]
fn configured_kotlin_actions_create_mixed_compilations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let exec = root.join("exec");
    write_file(&root.join("app/Hello.kt"), "class Hello");
    write_file(&root.join("app/Helper.java"), "class Helper {}");
    write_file(&exec.join("external/stdlib.jar"), "");
    write_file(&exec.join("external/processor.jar"), "");
    write_file(&exec.join("external/ksp.jar"), "");
    write_srcjar(
        &exec.join("external/ksp2.jar"),
        &[(
            "META-INF/services/com.google.devtools.ksp.processing.SymbolProcessorProvider",
            "example.Ksp2Provider\n",
        )],
    );
    write_file(&root.join("lib/Friend.kt"), "internal class Friend");
    write_file(&exec.join("bazel-out/friend.jar"), "");
    let friend: model::AspectTarget = serde_json::from_value(json!({
        "label": "//lib:friend", "package": "lib", "srcs": [{"path":"lib/Friend.kt"}],
        "compile_jars": ["bazel-out/friend.jar"]
    }))
    .unwrap();
    write_srcjar(
        &exec.join("bazel-out/generated.jar"),
        &[
            ("generated/Gen.kt", "class Gen"),
            ("generated/Gen.java", "class GenJava {}"),
        ],
    );
    let mut target: model::AspectTarget = serde_json::from_value(json!({
        "label": "//app:app",
        "package": "app",
        "is_kotlin": true,
        "srcs": [{"path":"app/Hello.kt"}, {"path":"app/Helper.java"}]
    }))
    .unwrap();
    let graph = json!({
        "targets": [{"id": 1, "label": "//app:app"}],
        "actions": [
            {"targetId":1, "mnemonic":"KotlinCompile", "paramFiles":[{"arguments":[
                "--sources", "app/Hello.kt", "app/Helper.java",
                "--source_jars", "bazel-out/generated.jar",
                "--classpath", "external/stdlib.jar", "bazel-out/friend.jar",
                "--kotlin_friend_paths", "bazel-out/friend.jar",
                "--kotlin_jvm_target", "17",
                "--kotlin_api_version", "2.0",
                "--kotlin_language_version", "2.1",
                "--kotlin_passthrough_flags", "-Xcontext-receivers"
            ]}]},
            {"targetId":1, "mnemonic":"KotlinKapt", "paramFiles":[{"arguments":[
                "--processors", "example.Processor",
                "--processorpath", "external/processor.jar"
            ]}]},
            {"targetId":1, "mnemonic":"KotlinKsp", "arguments":[
                "--processors", "example.KspProvider", "--processorpath", "external/ksp.jar"
            ]},
            {"targetId":1, "mnemonic":"KotlinKsp2", "arguments":[
                "--processor_classpath", "external/ksp2.jar"
            ]},
            {"targetId":1, "mnemonic":"Javac", "arguments":[
                "--sources", "app/Helper.java", "--source_jars", "bazel-out/generated.jar",
                "--classpath", "external/stdlib.jar", "--javacopts", "-source", "17", "--"
            ]}
        ]
    });
    let actions = actions::parse_actions(&serde_json::to_vec(&graph).unwrap()).unwrap();
    target.apply_actions(actions.actions_for(&target));
    let config =
        build_project_config(root, &exec, vec![target, friend], &FxHashSet::default()).unwrap();
    let module = &config.modules[0];
    assert_eq!(module.compilations.len(), 2);
    let kotlin = &module.compilations[0];
    let java = &module.compilations[1];
    assert_eq!(kotlin.name, "main");
    assert_eq!(java.name, "mainJava");
    assert_eq!(
        kotlin.kotlin_compiler_args.as_ref().unwrap(),
        &[
            "-jvm-target",
            "17",
            "-api-version",
            "2.0",
            "-language-version",
            "2.1",
            &format!(
                "-Xfriend-paths={}",
                exec.join("bazel-out/friend.jar").display()
            ),
            "-Xcontext-receivers"
        ]
    );
    assert_eq!(java.java_source, Some(17));
    assert_eq!(kotlin.friend_module_compilations[0].module, "//lib:friend");
    assert_eq!(kotlin.friend_module_compilations[0].compilation, "main");
    assert_eq!(kotlin.depends_on, ["mainJava"]);
    assert_eq!(java.depends_on, ["main"]);
    assert!(
        module
            .source_roots
            .iter()
            .any(|r| r.path == "app" && r.language.as_deref() == Some("java"))
    );
    assert!(
        module
            .source_roots
            .iter()
            .any(|r| r.path == "app" && r.language.as_deref() == Some("kotlin"))
    );
    assert!(
        !kotlin
            .source_filter
            .as_ref()
            .unwrap()
            .includes
            .contains(&"Helper.java".to_owned())
    );
    assert_eq!(
        module.compiler.as_ref().unwrap().annotation_processors,
        [
            "example.Processor",
            "example.KspProvider",
            "example.Ksp2Provider"
        ]
    );
    let generated = module.source_roots.iter().find(|r| r.generated).unwrap();
    assert!(
        root.join(&generated.path)
            .join("generated/Gen.kt")
            .is_file()
    );
    assert!(
        root.join(&generated.path)
            .join("generated/Gen.java")
            .is_file()
    );
    assert!(
        kotlin
            .source_filter
            .as_ref()
            .unwrap()
            .includes
            .contains(&"Hello.kt".to_owned())
    );
    assert!(
        !java
            .source_filter
            .as_ref()
            .unwrap()
            .includes
            .contains(&"Hello.kt".to_owned())
    );
    assert!(
        !java
            .source_filter
            .as_ref()
            .unwrap()
            .includes
            .contains(&"generated/Gen.kt".to_owned())
    );
}

#[test]
fn kotlin_actions_prefer_target_configuration_and_validate_plugins() {
    let graph = json!({
        "targets": [{"id":1,"label":"//app:lib"}],
        "configuration":[{"id":1,"isTool":true},{"id":2,"isTool":false}],
        "actions":[
            {"targetId":1,"configurationId":1,"mnemonic":"KotlinCompile","arguments":["--kotlin_jvm_target","8"]},
            {"targetId":1,"configurationId":1,"mnemonic":"KotlinKapt","arguments":["--processors","ToolOnly"]},
            {"targetId":1,"configurationId":2,"mnemonic":"KotlinCompile","arguments":[
                "--kotlin_jvm_target","17","--compiler_plugin_classpath","plugin.jar",
                "--compiler_plugin_options","example:key=value",
                "--plugins_payload", "{\"plugins\":[{\"id\":\"example.modern\",\"classpath\":[\"modern.jar\"],\"options\":[{\"key\":\"setting\",\"value\":\"on\"}],\"phases\":[\"PLUGIN_PHASE_COMPILE\"]}]}"
            ]}
        ]
    });
    let parsed = actions::parse_actions(&serde_json::to_vec(&graph).unwrap()).unwrap();
    let target = |label: &str| {
        serde_json::from_value::<model::AspectTarget>(json!({"label": label})).unwrap()
    };
    let actions = parsed.actions_for(&target("//app:lib"));
    assert!(actions.kapt.is_none());
    let inputs = actions.kotlin.as_ref().unwrap();
    let root = Path::new("/exec");
    let args = inputs.kotlin_args(root).unwrap();
    assert!(args.windows(2).any(|pair| pair == ["-jvm-target", "17"]));
    assert!(args.contains(&"-Xplugin=/exec/plugin.jar".to_owned()));
    assert!(args.contains(&"plugin:example:key=value".to_owned()));
    assert!(args.contains(&"-Xplugin=/exec/modern.jar".to_owned()));
    assert!(args.contains(&"plugin:example.modern:setting=on".to_owned()));
    let invalid = json!({
        "targets":[{"id":1,"label":"//app:bad"}],
        "actions":[{"targetId":1,"mnemonic":"KotlinCompile","arguments":["--plugins_payload","invalid"]}]
    });
    let parsed = actions::parse_actions(&serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(matches!(
        parsed
            .actions_for(&target("//app:bad"))
            .kotlin
            .as_ref()
            .unwrap()
            .kotlin_args(root),
        Err(SyncError::ParseError(_))
    ));
}

#[test]
fn failed_kotlin_action_query_preserves_aspect_targets() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cache = tempfile::tempdir().unwrap();
    let options = trusted_options(root).with_cache_root(cache.path().to_path_buf());
    write_file(&root.join("MODULE.bazel"), "");
    write_file(&root.join("lib/Lib.java"), "class Lib {}");
    write_file(&root.join("app/App.kt"), "class App");
    let java = root.join("lib.vlie-target.json");
    let kotlin = root.join("app.vlie-target.json");
    write_file(
        &java,
        &json!({"label":"//lib:lib", "package":"lib", "srcs":[{"path":"lib/Lib.java"}]})
            .to_string(),
    );
    write_file(&kotlin, &json!({"label":"//app:app", "package":"app","is_kotlin":true, "srcs":[{"path":"app/App.kt"}]}).to_string());
    let bazel = Path::new("bazel");
    let runner = MockProcessRunner::new();
    let info = format!(
        "release: release 8.9.0\nexecution_root: {}\n",
        root.display()
    );
    let bep = json!({"namedSetOfFiles":{"files":[
        {"name":"lib.vlie-target.json"}, {"name":"app.vlie-target.json"}
    ]}})
    .to_string();
    let script_query = |stdout: Vec<u8>, stderr: &'static str| {
        let info = info.clone();
        let bep = bep.clone();
        runner.script_with(bazel, move |request| match request.args[0].to_str() {
            Some("info") => Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: info.as_bytes().to_vec(),
                stderr: Vec::new(),
            }),
            Some("aquery") => Ok(ProcessOutput {
                success: false,
                code: Some(1),
                stdout: stdout.clone(),
                stderr: stderr.as_bytes().to_vec(),
            }),
            Some("build") => {
                let path = request
                    .args
                    .iter()
                    .find_map(|arg| arg.to_str()?.strip_prefix("--build_event_json_file="))
                    .expect("Bazel BEP output path");
                fs::write(path, &bep)?;
                Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
            _ => Err(std::io::Error::other("unexpected Bazel request")),
        });
    };
    let hashes = collect_build_file_hashes(root, None);
    script_query(Vec::new(), "ERROR: cannot query actions");
    let result =
        vlie_sync_bazel::extract_with_runner(bazel, root, &options, &hashes, &runner).unwrap();
    assert_eq!(result.config.modules.len(), 2);
    assert!(!result.config.failed_builds.is_empty());
    assert!(result.config.modules[0].compilations[0].classpath_incomplete);
    assert!(!result.config.modules[1].compilations[0].classpath_incomplete);
    // A custom rule may expose only JavaInfo and omit the aspect's Kotlin hint.
    write_file(&kotlin, &json!({"label":"//app:app", "package":"app","is_kotlin":false, "srcs":[{"path":"app/App.kt"}]}).to_string());
    let partial = json!({
        "targets":[{"id":1,"label":"//app:app"}],
        "actions":[{"targetId":1,"mnemonic":"KotlinCompile","arguments":["--sources","app/App.kt"]}]
    });
    script_query(
        serde_json::to_vec(&partial).unwrap(),
        "ERROR: cannot query actions",
    );
    let partial_model =
        vlie_sync_bazel::extract_with_runner(bazel, root, &options, &hashes, &runner)
            .unwrap()
            .config;
    assert!(partial_model.modules[0].compilations[0].classpath_incomplete);
    assert!(
        partial_model.modules[0].compilations[0]
            .kotlin_compiler_args
            .is_some()
    );
    assert!(!partial_model.modules[1].compilations[0].classpath_incomplete);
    script_query(Vec::new(), "ERROR: UnknownHostException: bcr.bazel.build");
    assert!(matches!(
        vlie_sync_bazel::extract_with_runner(bazel, root, &options, &hashes, &runner),
        Err(SyncError::Download(..))
    ));
    let requests = runner.recorded_requests();
    assert!(
        requests
            .iter()
            .filter(|request| request.args[0] == "aquery")
            .all(
                |request| request.args.contains(&"--include_param_files".into())
                    && request.args.contains(&"--include_artifacts=false".into())
            )
    );
}

/// Publish an extracted fixture model with the metadata of a successful sync.
fn publish_incremental_model(root: &Path, mut model: ProjectConfig) -> ProjectConfig {
    assert!(model.is_complete());
    model.model_features = vlie_sync_core::MODEL_FEATURES;
    model.build_files = Some(collect_build_file_hashes(root, None));
    vlie_sync_core::write_project_config(root, &model).unwrap();
    model
}

/// The same extraction path merges affected targets before constructing the
/// shared jar index, including when a macro affects a different package.
#[cfg(unix)]
#[test]
fn incremental_bazel_sync_matches_full_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cache = tempfile::tempdir().unwrap();
    let options = trusted_options(root).with_cache_root(cache.path().to_path_buf());
    write_file(&root.join("MODULE.bazel"), "module(name = 'fixture')");
    write_file(&root.join("lib/BUILD"), "# lib");
    write_file(&root.join("app/BUILD"), "# app");
    write_file(&root.join("other/BUILD"), "# other");
    write_file(&root.join("tools/defs.bzl"), "# macro");
    let mut files = Vec::new();
    for (package, source) in [
        ("lib", "Lib.java"),
        ("app", "App.kt"),
        ("other", "Other.kt"),
    ] {
        let source_path = format!("{package}/{source}");
        write_file(&root.join(&source_path), "// source");
        let metadata = root.join(format!("{package}.vlie-target.json"));
        let target = json!({
            "label": format!("//{package}:{package}"), "package": package,
            "srcs": [{"path":source_path}], "is_kotlin": package != "lib",
            "compile_jars": if package == "lib" { vec!["lib/lib.jar"] } else { vec![] },
            "deps": if package == "app" { vec!["//lib:lib"] } else { vec![] },
        });
        write_file(&metadata, &target.to_string());
        files.push(json!({"name":format!("{package}.vlie-target.json"), "uri":format!("file://{}", metadata.display())}));
    }
    let full = json!({"namedSetOfFiles":{"files":files}});
    let delta = json!({"namedSetOfFiles":{"files": [files[0], files[1]]}});
    let other = json!({"namedSetOfFiles":{"files": [files[2]]}});
    write_file(&root.join("lib/lib.jar"), "");
    write_file(&root.join("other/dependency.jar"), "");
    let actions = json!({"targets":[{"id":1,"label":"//app:app"},{"id":2,"label":"//other:other"}],"actions":[
        {"targetId":1,"mnemonic":"KotlinCompile","arguments":["--sources","app/App.kt","--classpath","lib/lib.jar"]},
        {"targetId":2,"mnemonic":"KotlinCompile","arguments":["--sources","other/Other.kt","--classpath","other/dependency.jar","--kotlin_jvm_target","17"]}
    ]});
    let fake = root.join("bazel");
    let log = root.join("build-log");
    let action_log = root.join("action-log");
    write_executable(
        &fake,
        &format!(
            r#"#!/bin/sh
set -eu
case "$1" in
info) printf 'release: release 8.9.0\nexecution_root: %s\n' '{root}'; exit 0;;
query)
  case "$2" in
    rbuildfiles*) printf '//lib:BUILD\n';;
    *toolchain*|*test_suite*) :;;
    *rdeps*//other/...?*) :;;
    *rdeps*) printf '//lib:lib\n//app:app\n';;
    *//other/...*) printf '//other:other\n';;
    attr*) :;;
    *) exit 1;;
  esac
  exit 0;;
aquery) printf '%s\n' "$2" >> '{action_log}'; printf '%s\n' '{actions}'; exit 0;;
esac
printf '%s\n' "$*" >> '{log}'
for arg in "$@"; do
  case "$arg" in --build_event_json_file=*) bep="${{arg#--build_event_json_file=}}";; esac
done
case "$*" in
  *"-- //other/..."*) printf '%s\n' '{other}' > "$bep";;
  *vlie_java_scoped_aspect*) printf '%s\n' '{delta}' > "$bep";;
  *) printf '%s\n' '{full}' > "$bep";;
esac
"#,
            root = root.display(),
            log = log.display(),
            action_log = action_log.display()
        ),
    );
    publish_incremental_model(
        root,
        extract_with_bazel(&fake, root, &options).unwrap().config,
    );
    for path in ["lib/BUILD", "tools/defs.bzl"] {
        write_file(&root.join(path), "# edit");
        let mut metadata: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join("lib.vlie-target.json")).unwrap())
                .unwrap();
        metadata["javac_options"] = json!(["-g"]);
        write_file(&root.join("lib.vlie-target.json"), &metadata.to_string());
        let incremental = extract_with_bazel(&fake, root, &options).unwrap().config;
        let logged = fs::read_to_string(&log).unwrap();
        let last = logged.lines().last().unwrap();
        assert!(last.contains("vlie_java_scoped_aspect"), "{last}");
        assert!(last.ends_with("-- //app:app //lib:lib"), "{last}");
        let queries = fs::read_to_string(&action_log).unwrap();
        let query = queries.lines().last().unwrap();
        assert!(
            query.contains("set(\"//lib:lib\" \"//app:app\")"),
            "{query}"
        );
        assert!(!query.contains("deps(//...)"), "{query}");
        let hashes = collect_build_file_hashes(root, None);
        let runner = vlie_sync_core::tool::TimedProcessRunner::new(&options);
        let full = extract_full(&fake, root, &options, &hashes, &runner)
            .unwrap()
            .config;
        assert_eq!(
            serde_json::to_value(&incremental).unwrap(),
            serde_json::to_value(full).unwrap()
        );
        publish_incremental_model(root, incremental);
    }
    let scoped = options.with_bazel_targets(vec!["//other/...".to_owned()]);
    let scoped_model = extract_with_bazel(&fake, root, &scoped).unwrap().config;
    assert_eq!(scoped_model.modules.len(), 1);
    assert_eq!(scoped_model.modules[0].id, "//other:other");
    publish_incremental_model(root, scoped_model);
    let before = fs::read_to_string(&log).unwrap();
    write_file(&root.join("lib/BUILD"), "# another edit");
    let unaffected = extract_with_bazel(&fake, root, &scoped).unwrap().config;
    assert_eq!(unaffected.modules.len(), 1);
    assert_eq!(unaffected.modules[0].id, "//other:other");
    assert_eq!(fs::read_to_string(&log).unwrap(), before);
    publish_incremental_model(root, unaffected);
    fs::remove_file(root.join("lib/BUILD")).unwrap();
    extract_with_bazel(&fake, root, &scoped).unwrap();
    assert!(
        fs::read_to_string(log)
            .unwrap()
            .lines()
            .last()
            .unwrap()
            .ends_with("-- //other/...")
    );
}

mod actions_tests;
mod artifact_tests;
mod impact_tests;
mod incremental_tests;

/// Android application providers can merge away compilation metadata.
/// The resolved actions supply that data, including Kotlin worker inputs.
#[cfg(unix)]
#[test]
fn android_jvm_compiler_actions() {
    let ws = tempfile::tempdir().unwrap();
    let exec = tempfile::tempdir().unwrap();
    write_file(&ws.path().join("MODULE.bazel"), "");
    let mut target_files = Vec::new();
    let mut action_targets = Vec::new();
    let mut actions = Vec::new();
    let output_root = "bazel-out/cfg/bin";
    let resource_jar = format!("{output_root}/resources.jar");
    let lib_jar = "bazel-out/split/bin/lib-kt.jar";
    for (id, name, kind) in [
        (1, "lib", "android_library"),
        (2, "app", "android_binary_internal"),
        (3, "jvm", "kt_jvm_library"),
        (4, "test", "android_local_test"),
        (6, "helper", "kt_android_library_helper"),
        (7, "android_jvm", "kt_jvm_library"),
    ] {
        let label = format!("//{name}:{name}");
        let java = format!("{name}/App.java");
        let kotlin = format!("{name}/App.kt");
        let generated = format!("{output_root}/{name}-kapt.srcjar");
        let kt_jar = format!("{output_root}/{name}-kt.jar");
        let java_jar = format!("{output_root}/{name}-java.jar");
        let platform_jar = if name == "jvm" {
            "sdk/jvm.jar"
        } else {
            "sdk/android.jar"
        };
        write_file(&ws.path().join(&java), "class App {}");
        write_file(&ws.path().join(&kotlin), "class KApp");
        write_srcjar(
            &exec.path().join(&generated),
            &[("Gen.kt", "class Gen"), ("Gen.java", "class JGen {}")],
        );
        write_file(&exec.path().join(&kt_jar), "jar");
        write_file(&exec.path().join(&java_jar), "jar");
        let target_path = exec.path().join(format!("{name}.vlie-target.json"));
        let mut class_jars = vec![java_jar.clone(), kt_jar.clone()];
        if name == "lib" {
            class_jars.push(resource_jar.clone());
        }
        write_file(
            &target_path,
            &json!({
                "label": label, "kind": kind, "package": name,
                "output_root": output_root,
                "is_test": name == "test",
                "srcs": [{"path": java}, {"path": kotlin}],
                "class_jars": class_jars,
            })
            .to_string(),
        );
        target_files.push(json!({
            "name": format!("{name}.vlie-target.json"),
            "uri": format!("file://{}", target_path.display()),
        }));
        action_targets.push(json!({"id": id, "label": label}));
        let mut java_args = vec![
            "--output",
            &java_jar,
            "--sources",
            &java,
            "--source_jars",
            &generated,
            "--classpath",
            platform_jar,
            &kt_jar,
        ];
        if name != "jvm" {
            java_args.push(&resource_jar);
        }
        if name == "app" {
            java_args.push(lib_jar);
        }
        java_args.extend([
            "--bootclasspath",
            "sdk/platform.jar",
            "--javacopts",
            "--source",
            "11",
            "--",
            "--processors",
            "sample.Processor",
            "--processorpath",
            "proc.jar",
        ]);
        actions.push(json!({"targetId": id, "mnemonic": "Javac", "arguments": java_args}));
        actions.push(json!({"targetId": id, "mnemonic": "KotlinCompile",
            "arguments": ["--output", kt_jar, "--flagfile=compile.params"],
            "paramFiles": [{"execPath": "compile.params", "arguments": [
                "--sources", kotlin, "--source_jars", generated,
                "--classpath", platform_jar, "--kotlin_jvm_target", "11",
                "--kotlin_passthrough_flags", "-Werror", "-jvm-target", "17",
                "--plugins_payload", concat!(
                    r#"{"plugins":[{"id":"fixture.plugin","classpath":["plugin.jar"],"#,
                    r#""options":[{"key":"mode","value":"strict"}],"#,
                    r#""phases":["PLUGIN_PHASE_COMPILE"]}]}"#,
                ),
            ]}]
        }));
        actions.push(
            json!({"targetId": id, "mnemonic": "KotlinKapt", "arguments": [
                "--sources", kotlin, "--processors", "sample.KaptProcessor",
                "--processorpath", "kapt.jar", "--generated_java_srcjar", generated,
            ]}),
        );
        // Another configuration shares the label and sources but was not built.
        actions.push(json!({"targetId": id, "mnemonic": "Javac", "arguments": [
            "--output", format!("bazel-out/other/bin/{name}.jar"),
            "--sources", java, "--classpath", "unbuilt.jar",
            "--javacopts", "-source", "8", "--",
        ]}));
    }
    // A built split configuration has its own action outputs. The app
    // consumes its lib jar while the model uses lib's primary configuration.
    let split_target = exec.path().join("split.vlie-target.json");
    write_file(
        &split_target,
        &json!({
            "label": "//lib:lib", "kind": "android_library", "package": "lib",
            "output_root": "bazel-out/split/bin",
            "srcs": [{"path": "lib/App.java"}, {"path": "lib/App.kt"}],
            "class_jars": [lib_jar, "bazel-out/split/bin/lib-java.jar"],
        })
        .to_string(),
    );
    target_files.push(json!({
        "name": "split.vlie-target.json", "uri": format!("file://{}", split_target.display()),
    }));
    action_targets.push(json!({"id": 5, "label": "//lib:lib"}));
    actions.push(json!({"targetId": 5, "mnemonic": "Javac", "arguments": [
        "--output", "bazel-out/split/bin/lib-java.jar", "--sources", "lib/App.java",
        "--classpath", lib_jar, "--javacopts", "-source", "8", "--",
    ]}));
    actions.push(
        json!({"targetId": 5, "mnemonic": "KotlinCompile", "arguments": [
            "--output", lib_jar, "--sources", "lib/App.kt", "--classpath", "sdk/android.jar",
        ]}),
    );
    write_file(&exec.path().join(lib_jar), "jar");
    write_file(&exec.path().join("bazel-out/split/bin/lib-java.jar"), "jar");
    for jar in [
        "sdk/android.jar",
        "sdk/jvm.jar",
        "sdk/platform.jar",
        "proc.jar",
        "kapt.jar",
        "plugin.jar",
        &resource_jar,
    ] {
        write_file(&exec.path().join(jar), "jar");
    }
    let graph = json!({"targets": action_targets, "actions": actions});
    let bep = json!({"namedSetOfFiles": {"files": target_files}});
    let bin = tempfile::tempdir().unwrap();
    let bazel = bin.path().join("bazel");
    let partial = bin.path().join("partial.json");
    let status = bin.path().join("status");
    write_executable(
        &bazel,
        &format!(
            r#"#!/bin/sh
set -eu
if [ "$1" = info ]; then
  printf 'release: release 8.9.0\nexecution_root: %s\n' "{exec_root}"
  exit 0
fi
if [ "$1" = aquery ]; then
  for arg in "$@"; do
    case "$arg" in
      --query_file=*) test -s "${{arg#--query_file=}}" ;;
    esac
  done
  if [ -f "{partial}" ]; then
    cat "{partial}"
    exit "$(cat "{status}")"
  fi
  cat <<'EOF'
{graph}
EOF
  exit 0
fi
for arg in "$@"; do
  case "$arg" in
    --build_event_json_file=*) bep="${{arg#--build_event_json_file=}}" ;;
  esac
done
cat > "$bep" <<'EOF'
{bep}
EOF
"#,
            exec_root = exec.path().display(),
            partial = partial.display(),
            status = status.display()
        ),
    );
    let cache = tempfile::tempdir().unwrap();
    let options = trusted_options(ws.path()).with_cache_root(cache.path().to_path_buf());
    let project = publish_extraction(ws.path(), &options, || {
        extract_with_bazel(&bazel, ws.path(), &options)
    })
    .unwrap();
    assert_eq!(project.modules.len(), 6);
    for module in &project.modules {
        let [kotlin, java] = module.compilations.as_slice() else {
            panic!("{}: expected Kotlin and Java compilations", module.id);
        };
        assert_eq!(java.java_source, Some(11));
        let kotlin_args = kotlin.kotlin_compiler_args.as_ref().unwrap();
        assert_eq!(
            kotlin_args,
            &[
                "-jvm-target",
                "11",
                "-Werror",
                "-jvm-target",
                "17",
                &format!("-Xplugin={}", exec.path().join("plugin.jar").display()),
                "-P",
                "plugin:fixture.plugin:mode=strict",
            ]
        );
        assert_eq!(
            module.compiler.as_ref().unwrap().annotation_processors,
            ["sample.KaptProcessor", "sample.Processor"]
        );
        for compilation in [kotlin, java] {
            assert_eq!(compilation.target_platform, vlie_core::TargetPlatform::Jvm);
            assert!(!compilation.classpath_incomplete);
        }
        let archives = |compilation: &CompilationConfig| {
            compilation
                .classpath
                .iter()
                .filter_map(|item| match item {
                    ClasspathItem::Archive { index } => {
                        Some(project.jar_pool[*index].path.as_str())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        if module.id == "//jvm:jvm" {
            for archives in [archives(kotlin), archives(java)] {
                assert_eq!(archives.len(), 1);
                assert!(archives[0].ends_with("jvm.jar"));
            }
        } else {
            let kotlin_archives = archives(kotlin);
            assert_eq!(kotlin_archives.len(), 1);
            assert!(kotlin_archives[0].ends_with("android.jar"));
            let java_archives = archives(java);
            assert_eq!(java_archives.len(), 3);
            assert!(java_archives[0].ends_with("platform.jar"));
            assert!(java_archives[1].ends_with("android.jar"));
            assert!(java_archives[2].ends_with("resources.jar"));
        }
        if module.id == "//app:app" {
            assert!(java.classpath.contains(&ClasspathItem::Compilation {
                module: "//lib:lib".to_owned(),
                compilation: "main".to_owned(),
            }));
        }
        assert!(
            module
                .source_roots
                .iter()
                .all(|root| root.language.is_some())
        );
        for generated in [false, true] {
            for language in ["java", "kotlin"] {
                assert!(
                    module
                        .source_roots
                        .iter()
                        .any(|root| root.generated == generated
                            && root.language.as_deref() == Some(language))
                );
            }
        }
        let root = module
            .source_roots
            .iter()
            .find(|root| root.generated)
            .unwrap();
        assert!(ws.path().join(&root.path).join("Gen.kt").is_file());
        assert!(ws.path().join(&root.path).join("Gen.java").is_file());
        for (compilation, source) in [(kotlin, "App.kt"), (java, "App.java")] {
            let filter = compilation.source_filter.as_ref().unwrap();
            assert!(filter.includes.iter().any(|path| path == source));
        }
    }

    let mut partial_graph = graph;
    partial_graph["actions"]
        .as_array_mut()
        .unwrap()
        .retain(|action| action["targetId"] != 6);
    write_file(&partial, &partial_graph.to_string());
    // A successful query without a target's actions leaves only that target
    // incomplete. A failed one cannot certify any compiler inputs.
    for (code, failed_builds) in [("0", 0), ("1", 1)] {
        write_file(&status, code);
        let project = extract_with_bazel(&bazel, ws.path(), &options)
            .unwrap()
            .config;
        assert_eq!(project.failed_builds.len(), failed_builds);
        assert!(project.failed_builds.iter().all(|b| !b.error.is_empty()));
        for module in project.modules {
            let expected = failed_builds == 1 || module.id == "//helper:helper";
            for compilation in &module.compilations {
                assert_eq!(
                    (
                        compilation.classpath_incomplete,
                        compilation.generated_sources_incomplete
                    ),
                    (expected, expected),
                    "{} {}",
                    module.id,
                    compilation.name
                );
            }
        }
    }
}

/// A mixed Android target, or one whose Java comes from KAPT, needs a Javac
/// action besides its Kotlin one.
#[test]
fn android_target_without_javac_action_is_incomplete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_file(&root.join("M.java"), "class M {}");
    write_file(&root.join("M.kt"), "class KM");
    let graph = json!({
        "targets": [{"id": 1, "label": "//:mixed"}, {"id": 2, "label": "//:kapt"}],
        "actions": [
            {"targetId": 1, "mnemonic": "KotlinCompile", "arguments": ["--sources", "M.kt"]},
            {"targetId": 2, "mnemonic": "KotlinCompile", "arguments": ["--sources", "M.kt"]},
            {"targetId": 2, "mnemonic": "KotlinKapt", "arguments": [
                "--sources", "M.kt", "--generated_java_srcjar", "Kapt.srcjar"]},
        ]
    });
    let graph = actions::parse_actions(&serde_json::to_vec(&graph).unwrap()).unwrap();
    for (label, sources) in [
        ("//:mixed", json!([{"path": "M.java"}, {"path": "M.kt"}])),
        ("//:kapt", json!([{"path": "M.kt"}])),
    ] {
        let mut target: model::AspectTarget = serde_json::from_value(
            json!({"label": label, "kind": "android_library", "srcs": sources}),
        )
        .unwrap();
        target.apply_actions(graph.actions_for(&target));
        assert!(target.actions_incomplete(), "{label}");
        let config = build_project_config(root, root, vec![target], &FxHashSet::default()).unwrap();
        let compilation = &config.modules[0].compilations[0];
        assert!(compilation.classpath_incomplete, "{label}");
        assert!(compilation.generated_sources_incomplete, "{label}");
    }
}

/// KAPT's stub jar stands for the module's sources, while its class jar
/// stays an archive even though the providers expose it.
#[test]
fn kapt_jars_map_to_compilation_or_archive() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_file(&root.join("K.kt"), "class K");
    write_file(&root.join("B.java"), "class B {}");
    write_file(&root.join("stubs.jar"), "");
    write_file(&root.join("classes.jar"), "");
    let mut library: model::AspectTarget = serde_json::from_value(json!({
        "label": "//:lib", "is_kotlin": true, "srcs": [{"path": "K.kt"}],
        "class_jars": ["classes.jar"]
    }))
    .unwrap();
    let consumer: model::AspectTarget = serde_json::from_value(json!({
        "label": "//:use", "srcs": [{"path": "B.java"}],
        "compile_classpath": ["stubs.jar", "classes.jar"]
    }))
    .unwrap();
    let graph = json!({
        "targets": [{"id": 1, "label": "//:lib"}],
        "actions": [
            {"targetId": 1, "mnemonic": "KotlinCompile", "arguments": ["--sources", "K.kt"]},
            {"targetId": 1, "mnemonic": "KotlinKapt", "arguments": [
                "--sources", "K.kt", "--kapt_generated_stub_jar", "stubs.jar",
                "--kapt_generated_class_jar", "classes.jar"]},
        ]
    });
    let graph = actions::parse_actions(&serde_json::to_vec(&graph).unwrap()).unwrap();
    library.apply_actions(graph.actions_for(&library));
    let config =
        build_project_config(root, root, vec![library, consumer], &FxHashSet::default()).unwrap();
    let classpath = &config.modules[1].compilations[0].classpath;
    assert_eq!(classpath.len(), 2);
    assert_eq!(
        classpath[0],
        ClasspathItem::Compilation {
            module: "//:lib".to_owned(),
            compilation: "main".to_owned(),
        }
    );
    let ClasspathItem::Archive { index } = classpath[1] else {
        panic!("class jar mapped to {:?}", classpath[1]);
    };
    assert!(config.jar_pool[index].path.ends_with("classes.jar"));
}

#[test]
fn bep_uses_execroot_for_malformed_local_uris() {
    let exec_root = Path::new("execroot");
    let uris = [
        "file:///wrong%/a.vlie-target.json",
        "file:///wrong%a/a.vlie-target.json",
        "file:///wrong%GG/a.vlie-target.json",
        "file:///wrong%FF/a.vlie-target.json",
        "file://another-host/a.vlie-target.json",
        "bytestream://cache/a.vlie-target.json",
        "file:///wrong%",
        "file:///wrong%a",
    ];
    for uri in uris {
        let event = json!({"namedSetOfFiles": {"files": [{
            "name": "a.vlie-target.json",
            "uri": uri,
            "pathPrefix": ["bazel-out", "bin"]
        }]}});
        let summary = bep::parse_bep_reader(event.to_string().as_bytes(), exec_root).unwrap();
        assert_eq!(
            summary.target_files,
            [exec_root.join("bazel-out/bin/a.vlie-target.json")],
            "{uri}"
        );
    }
}

#[test]
fn bep_keeps_local_unicode_paths_and_reports_physical_line_numbers() {
    let exec_root = Path::new("execroot");
    let valid = json!({"namedSetOfFiles": {"files": [
        {"name": "a.vlie-target.json", "uri": "file://localhost/a%20b/%C3%A9.vlie-target.json"},
        {"name": "a.vlie-target.json", "uri": "file:///a%20b/%c3%a9.vlie-target.json"},
        {"name": "b.jar", "uri": "file:///ignored"}
    ]}});
    let failed = json!({"id": {"targetCompleted": {"label": "//:failed"}}, "completed": {}});
    let ndjson = format!("\n{valid}\n{failed}\n{failed}\n");
    let summary = bep::parse_bep_reader(ndjson.as_bytes(), exec_root).unwrap();
    assert_eq!(
        summary.target_files,
        [PathBuf::from("/a b/é.vlie-target.json")]
    );
    assert_eq!(summary.failed_targets, ["//:failed"]);

    let malformed = format!("{ndjson}\n{{");
    let error = bep::parse_bep_reader(malformed.as_bytes(), exec_root).unwrap_err();
    assert!(matches!(error, SyncError::ParseError(message) if message.contains("line 6:")));
}

#[test]
fn javac_shell_words_preserve_quotes_escapes_and_already_tokenized_input() {
    let raw = [
        r#"--release '21' -Aname="two words""#.to_owned(),
        r#"-Atext=escaped\ space -Adouble="a\q\"b""#.to_owned(),
        "-d ''".to_owned(),
        "\t  ".to_owned(),
    ];
    let args = javac::tokenize_javac_options(&raw, false);
    assert_eq!(
        args,
        [
            "--release",
            "21",
            "-Aname=two words",
            "-Atext=escaped space",
            r#"-Adouble=a\q"b"#,
            "-d",
            ""
        ]
    );
    assert_eq!(javac::tokenize_javac_options(&raw, true), raw);
}

#[test]
fn javac_options_keep_last_level_and_only_explicit_compiler_metadata() {
    let args = [
        "--release=17",
        "--release",
        "21",
        "-source=8",
        "--source",
        "17",
        "--target=8",
        "-target",
        "21",
        "-processor",
        "a.P, b.P,,a.P",
        "-processor",
        "c.P,b.P",
        "--processor-path=processors.jar",
        "-Xbootclasspath:platform.jar",
        "--system",
        "none",
        "-d",
        "classes",
        "-encoding",
        "--release=8",
    ]
    .map(str::to_owned);
    assert_eq!(
        javac::parse_javac_options(&args),
        javac::ParsedJavacOptions {
            release: Some(21),
            source: Some(17),
            target: Some(21),
            output_dir: Some("classes".to_owned()),
            processors: vec!["a.P".to_owned(), "b.P".to_owned(), "c.P".to_owned()],
            has_processor_path: true,
            has_boot_class_path: true,
            has_system: true,
        }
    );
    for invalid in [
        "--release=latest",
        "--release=256",
        "--source=",
        "--target=-1",
        "-d",
        "-processor",
    ] {
        assert_eq!(
            javac::parse_javac_options(&[invalid.to_owned()]),
            javac::ParsedJavacOptions::default(),
            "{invalid}"
        );
    }
}

#[test]
fn javac_processor_module_path_prevents_plain_processor_path_injection() {
    for tokens in [
        vec![
            "--processor-module-path".to_owned(),
            "plugins.jar".to_owned(),
        ],
        vec!["--processor-module-path=plugins.jar".to_owned()],
    ] {
        assert!(javac::parse_javac_options(&tokens).has_processor_path);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_file(&root.join("A.java"), "class A {}\n");
        let target: model::AspectTarget = serde_json::from_value(json!({
            "label": "//:app", "kind": "java_library", "srcs": [{"path": "A.java"}],
            "javac_options": tokens, "javac_options_tokenized": true,
            "processor_classpath": ["plugins.jar"]
        }))
        .unwrap();
        let config = build_project_config(root, root, vec![target], &FxHashSet::default()).unwrap();
        let args = &config.modules[0].compilations[0].java_compiler_args;
        assert_eq!(args.as_deref(), Some(tokens.as_slice()));
    }
}

#[test]
fn generated_sources_skip_unsafe_archive_entries_and_mark_missing_inputs() {
    let ws = tempfile::tempdir().unwrap();
    let exec = tempfile::tempdir().unwrap();
    write_srcjar(
        &exec.path().join("sources.srcjar"),
        &[
            ("pkg/Valid.java", "class Valid {}"),
            ("../Escaped.java", "class Escaped {}"),
            ("pkg/Other.kt", "class Other"),
            ("pkg/data.txt", "data"),
        ],
    );
    let target: model::AspectTarget = serde_json::from_value(json!({
        "label": "//:generator", "kind": "java_library",
        "generated_srcs": [{"path": "missing.java"}],
        "generated_srcjars": [{"path": "sources.srcjar"}]
    }))
    .unwrap();
    let config =
        build_project_config(ws.path(), exec.path(), vec![target], &FxHashSet::default()).unwrap();
    let module = &config.modules[0];
    assert!(module.compilations[0].generated_sources_incomplete);
    let generated = ws.path().join(&module.source_roots[0].path);
    assert!(generated.join("pkg/Valid.java").is_file());
    assert!(!generated.parent().unwrap().join("Escaped.java").exists());
    assert!(!generated.join("pkg/Other.kt").exists());
    assert!(!generated.join("pkg/data.txt").exists());
}

#[test]
fn bazel_info_requires_a_nonempty_execution_root() {
    use vlie_core::ProcessOutput;
    use vlie_sync_bazel::BazelInfo;
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let bazel = Path::new("bazel");
    let options = SyncOptions::new(root.to_path_buf());
    let runner = MockProcessRunner::new();
    let query = |stdout: &str| {
        runner.script_ok(
            bazel,
            ProcessOutput {
                success: true,
                code: Some(0),
                stdout: stdout.as_bytes().to_vec(),
                stderr: Vec::new(),
            },
        );
        BazelInfo::query(bazel, root, &options, &runner)
    };
    let execution_root = if cfg!(windows) {
        "C:/execroot/app"
    } else {
        "/execroot/app"
    };
    for (text, major) in [
        (
            format!("release: release 8.9.0\nexecution_root: {execution_root}\n"),
            Some(8),
        ),
        (
            format!("execution_root: {execution_root}\nrelease: development version\n"),
            None,
        ),
        (format!("{execution_root}\n"), None),
        (
            format!("\n release: 9.0.0-rc3 \n execution_root: {execution_root} \n"),
            Some(9),
        ),
    ] {
        let info = query(&text).unwrap();
        assert_eq!(info.execution_root, PathBuf::from(execution_root));
        assert_eq!(info.major_version, major);
    }
    for text in [
        "",
        "execution_root:",
        "release:development",
        "release: release 8.0.0",
        "one\ntwo",
        "relative/path",
        "execution_root: relative/path",
    ] {
        assert!(
            matches!(query(text), Err(SyncError::ParseError(message)) if message.contains("did not report execution_root")),
            "{text:?}"
        );
    }
    #[cfg(unix)]
    assert_eq!(
        query("/execroot/a: b").unwrap().execution_root,
        PathBuf::from("/execroot/a: b")
    );
    let requests = runner.recorded_requests();
    assert!(
        requests
            .iter()
            .all(|request| request.current_dir.as_deref() == Some(root)
                && request.args
                    == ["info", "release", "execution_root"].map(std::ffi::OsString::from))
    );
}

#[test]
fn bep_rejects_nul_in_local_uri_and_falls_back_to_execroot() {
    let event = json!({"namedSetOfFiles": {"files": [{
        "name": "a.vlie-target.json",
        "uri": "file:///wrong%00/a.vlie-target.json",
        "pathPrefix": ["bazel-out", "bin"]
    }]}});
    let execroot = Path::new("execroot");
    let summary = bep::parse_bep_reader(event.to_string().as_bytes(), execroot).unwrap();
    assert_eq!(
        summary.target_files,
        [execroot.join("bazel-out/bin/a.vlie-target.json")]
    );
}

#[test]
fn bep_stream_read_error_is_not_a_partial_success() {
    use std::io::{BufReader, ErrorKind};
    use vlie_test_mocks::reader::{ReadStep, ScriptedReader};

    let valid = json!({"namedSetOfFiles": {"files": [{"name": "a.vlie-target.json"}]}});
    let reader = ScriptedReader::new([
        ReadStep::Bytes(format!("{valid}\n").into_bytes()),
        ReadStep::Error(ErrorKind::PermissionDenied),
    ]);
    let error = bep::parse_bep_reader(BufReader::new(reader), Path::new("execroot")).unwrap_err();
    assert!(
        matches!(error, SyncError::IoError(error) if error.kind() == ErrorKind::PermissionDenied)
    );
}

#[test]
fn generated_sources_staging_is_discarded_until_commit_and_empty_commit_removes_old_tree() {
    let workspace = tempfile::tempdir().unwrap();
    let execution = tempfile::tempdir().unwrap();
    let live = workspace.path().join(".vlie/bazel-gen");
    write_file(&live.join("old/Old.java"), "class Old {}");
    write_file(&execution.path().join("bazel-out/A.java"), "class A {}");
    let target: model::AspectTarget = serde_json::from_value(json!({
        "label": "//:a", "kind": "java_library",
        "generated_srcs": [{"path": "bazel-out/A.java", "short_path": "A.java"}]
    }))
    .unwrap();
    let prepared = model::prepare_project_config(
        workspace.path(),
        execution.path(),
        vec![target.clone()],
        &FxHashSet::default(),
    )
    .unwrap();
    assert!(live.join("old/Old.java").is_file());
    drop(prepared);
    assert!(live.join("old/Old.java").is_file());
    assert_eq!(
        fs::read_dir(workspace.path().join(".vlie"))
            .unwrap()
            .count(),
        1
    );

    let committed = build_project_config(
        workspace.path(),
        execution.path(),
        vec![target],
        &FxHashSet::default(),
    )
    .unwrap();
    let generated = committed.modules[0]
        .source_roots
        .iter()
        .find(|root| root.generated)
        .unwrap();
    assert_eq!(
        fs::read_to_string(workspace.path().join(&generated.path).join("A.java")).unwrap(),
        "class A {}"
    );
    assert!(!live.join("old/Old.java").exists());
    build_project_config(
        workspace.path(),
        execution.path(),
        Vec::new(),
        &FxHashSet::default(),
    )
    .unwrap();
    assert!(!live.exists());
    assert_eq!(
        fs::read_dir(workspace.path().join(".vlie"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn generated_source_directory_names_are_distinct_for_sanitized_labels_and_long_names() {
    let workspace = tempfile::tempdir().unwrap();
    let execution = tempfile::tempdir().unwrap();
    let long = "a".repeat(200);
    let labels = [
        "//foo/bar:a".to_owned(),
        "//foo_bar:a".to_owned(),
        format!("//{long}:a"),
        format!("//{long}:b"),
    ];
    let mut targets = Vec::new();
    for (index, label) in labels.iter().enumerate() {
        let file = format!("bazel-out/Gen{index}.java");
        write_file(
            &execution.path().join(&file),
            &format!("class Gen{index} {{}}"),
        );
        targets.push(
            serde_json::from_value::<model::AspectTarget>(json!({
                "label": label, "kind": "java_library",
                "generated_srcs": [{"path": file, "short_path": "Gen.java"}]
            }))
            .unwrap(),
        );
    }
    let model = build_project_config(
        workspace.path(),
        execution.path(),
        targets,
        &FxHashSet::default(),
    )
    .unwrap();
    let mut roots = FxHashSet::default();
    assert_eq!(model.modules.len(), labels.len());
    for module in &model.modules {
        let index = labels.iter().position(|label| label == &module.id).unwrap();
        let generated = module
            .source_roots
            .iter()
            .find(|root| root.generated)
            .unwrap();
        let path = workspace.path().join(&generated.path);
        assert!(path.file_name().unwrap().len() <= 129);
        assert!(roots.insert(generated.path.clone()));
        assert_eq!(
            fs::read_to_string(path.join("Gen.java")).unwrap(),
            format!("class Gen{index} {{}}")
        );
    }
}

#[test]
fn oversized_generated_srcjar_entry_preserves_previous_generated_tree() {
    let workspace = tempfile::tempdir().unwrap();
    let execution = tempfile::tempdir().unwrap();
    let live = workspace.path().join(".vlie/bazel-gen/old/Old.java");
    write_file(&live, "class Old {}");
    let archive_path = execution.path().join("large.srcjar");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive_path).unwrap());
    zip.start_file("Huge.java", zip::write::SimpleFileOptions::default())
        .unwrap();
    let chunk = [b'x'; 64 * 1024];
    for _ in 0..512 {
        zip.write_all(&chunk).unwrap();
    }
    zip.write_all(b"x").unwrap();
    zip.finish().unwrap();
    let target: model::AspectTarget = serde_json::from_value(json!({
        "label": "//:a", "kind": "java_library",
        "generated_srcjars": [{"path": "large.srcjar"}]
    }))
    .unwrap();
    let error = build_project_config(
        workspace.path(),
        execution.path(),
        vec![target],
        &FxHashSet::default(),
    )
    .unwrap_err();
    assert!(
        matches!(error, SyncError::ParseError(message) if message.contains("33554432 byte limit") && message.contains("Huge.java"))
    );
    assert_eq!(fs::read_to_string(live).unwrap(), "class Old {}");
    assert_eq!(
        fs::read_dir(workspace.path().join(".vlie"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn malformed_bep_is_reported_only_when_bazel_itself_succeeded() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    for (success, network_error) in [(true, false), (false, false), (false, true)] {
        let root = tempfile::tempdir().unwrap();
        let execution = tempfile::tempdir().unwrap();
        write_file(&root.path().join("MODULE.bazel"), "");
        let execution_root = execution.path().canonicalize().unwrap();
        let bazel = Path::new("bazel");
        let runner = MockProcessRunner::new();
        runner.script_with(bazel, move |request| {
            if request.args.first().is_some_and(|arg| arg == "info") {
                return Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: format!(
                        "release: release 8.9.0\nexecution_root: {}\n",
                        execution_root.display()
                    )
                    .into_bytes(),
                    stderr: Vec::new(),
                });
            }
            let bep = request
                .args
                .iter()
                .find_map(|arg| arg.to_str()?.strip_prefix("--build_event_json_file="))
                .unwrap();
            fs::write(bep, "\n{bad-json\n")?;
            let stderr = if network_error {
                b"ERROR: UnknownHostException: bcr.bazel.build".to_vec()
            } else {
                b"ERROR: syntax error in BUILD".to_vec()
            };
            Ok(ProcessOutput {
                success,
                code: Some(i32::from(!success)),
                stdout: Vec::new(),
                stderr,
            })
        });
        let options = trusted_options(root.path())
            .with_environment(std::iter::empty::<(&str, &str)>().collect());
        let result = vlie_sync_bazel::extract_with_runner(
            bazel,
            root.path(),
            &options,
            &collect_build_file_hashes(root.path(), None),
            &runner,
        );
        assert_eq!(runner.recorded_requests().len(), 2);
        if success {
            assert!(
                matches!(result, Err(SyncError::ParseError(message)) if message.contains("line 2:"))
            );
        } else if network_error {
            assert!(matches!(result, Err(SyncError::Download(..))));
        } else {
            assert!(
                matches!(result, Err(SyncError::BazelFailed(message)) if message.contains("syntax error in BUILD"))
            );
        }
    }
}
