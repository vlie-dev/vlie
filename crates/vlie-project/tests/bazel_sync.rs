// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for Bazel workspace detection, freshness tracking,
//! build-system selection, and real Bazel aspect sync (REQ-0678, REQ-1132,
//! REQ-9519, REQ-9520).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_common::testing::lacks;
use vlie_project::detector::{DetectedBuildSystem, detect_project, enclosing_workspace};
use vlie_project::{
    ClasspathItem, Freshness, ProjectConfig, SyncError, SyncOptions, TrustPolicy,
    collect_build_file_hashes, load_project_config, model_freshness, needs_first_sync,
    stale_anchors, sync, sync_bazel, write_project_config,
};

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture parent dir");
    }
    fs::write(path, content).expect("write fixture file");
}

/// REQ-9519: a directory named `workspace/` or a lowercase `workspace` file
/// never triggers Bazel detection, enclosing workspace, or first-sync prompts;
/// a nested Maven project under `workspace/app/` resolves to `workspace/app/`.
#[test]
fn rejects_workspace_directory_and_lowercase_workspace_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // 1. A directory named `workspace/` containing a Maven project in `app/`.
    let app = root.join("workspace/app");
    write_file(&app.join("pom.xml"), "<project/>");
    write_file(&app.join("src/main/java/App.java"), "public class App {}\n");

    assert!(detect_project(root).is_none());
    assert!(!needs_first_sync(root));
    assert_eq!(
        enclosing_workspace(&app.join("src/main/java")).as_deref(),
        Some(app.as_path())
    );

    // 2. A lowercase `workspace` file is not the Bazel `WORKSPACE` marker.
    let lower_dir = tempfile::tempdir().unwrap();
    write_file(&lower_dir.path().join("workspace"), "");
    assert!(detect_project(lower_dir.path()).is_none());
    assert!(!needs_first_sync(lower_dir.path()));

    // 3. An exact uppercase `WORKSPACE` file is recognized.
    let exact_dir = tempfile::tempdir().unwrap();
    write_file(&exact_dir.path().join("WORKSPACE"), "");
    let detected = detect_project(exact_dir.path()).expect("WORKSPACE detected");
    assert_eq!(detected.build_system, DetectedBuildSystem::Bazel);
    assert!(needs_first_sync(exact_dir.path()));
}

/// REQ-0678, REQ-1132, REQ-9519: Bazel build-file hashing does not prune
/// `src/`, `build/`, `out/`, or `target/` packages, still prunes `bazel-*`
/// output directories, and `stale_anchors` lands on the Bazel root descriptor
/// when the only change is a removed `BUILD` file.
#[test]
fn tracks_bazel_build_files_under_src_build_out_target_and_anchors_removals() {
    for marker in ["MODULE.bazel", "WORKSPACE.bazel", "WORKSPACE"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        write_file(&root.join(marker), "");
        write_file(&root.join("src/main/java/com/acme/BUILD"), "");
        write_file(&root.join("src/defs.bzl"), "");
        write_file(&root.join("build/BUILD.bazel"), "");
        write_file(&root.join("out/BUILD"), "");
        write_file(&root.join("target/BUILD"), "");
        write_file(&root.join("bazel-bin/ignored/BUILD"), "");
        write_file(&root.join("bazel-out/ignored/defs.bzl"), "");

        let hashes = collect_build_file_hashes(root, None);
        for expected in [
            marker,
            "src/main/java/com/acme/BUILD",
            "src/defs.bzl",
            "build/BUILD.bazel",
            "out/BUILD",
            "target/BUILD",
        ] {
            assert!(
                hashes.contains_key(expected),
                "marker {marker}: missing {expected} in {hashes:?}"
            );
        }
        assert!(
            !hashes
                .keys()
                .any(|k| k.starts_with("bazel-bin") || k.starts_with("bazel-out")),
            "Bazel output dirs must remain pruned: {hashes:?}"
        );

        let mut model: ProjectConfig =
            serde_json::from_str(r#"{"version":4,"build_system":"bazel","modules":[]}"#).unwrap();
        model.model_features = vlie_project::MODEL_FEATURES;
        model.build_files = Some(hashes);
        write_project_config(root, &model).unwrap();
        assert_eq!(model_freshness(root, &model), Freshness::Current);

        // Removing the BUILD file under `src/` marks the model stale and
        // anchors the diagnostic on the root Bazel descriptor rather than
        // `.vlie/project.json`.
        fs::remove_file(root.join("src/main/java/com/acme/BUILD")).unwrap();
        let freshness = model_freshness(root, &model);
        assert!(
            matches!(freshness, Freshness::Stale { .. }),
            "removing src/.../BUILD must stale the model: {freshness:?}"
        );
        let anchors = stale_anchors(root, freshness.changed());
        assert_eq!(anchors, vec![root.join(marker)]);
    }
}

/// REQ-0678, REQ-9519: when a workspace holds both `pom.xml` and
/// `MODULE.bazel`, an existing `.vlie/project.json` recording `"bazel"` keeps
/// selecting Bazel on subsequent syncs instead of switching to Maven.
#[test]
fn recorded_bazel_model_keeps_selecting_bazel_when_pom_also_exists() {
    let dir = tempfile::tempdir().unwrap();
    let trust_dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_file(&root.join("pom.xml"), "<project/>");
    write_file(&root.join("MODULE.bazel"), "module(name = \"dual\")\n");

    let options =
        SyncOptions::new(root.to_path_buf()).with_trust_config_dir(trust_dir.path().to_path_buf());

    // Without a recorded model, Maven takes precedence over Bazel.
    let err = sync(root, &options).unwrap_err();
    assert!(
        matches!(
            err,
            SyncError::Untrusted {
                build_tool: "Maven"
            }
        ),
        "{err:?}"
    );

    // Once `.vlie/project.json` records `"build_system": "bazel"`, sync keeps
    // selecting Bazel.
    let model: ProjectConfig =
        serde_json::from_str(r#"{"version":4,"build_system":"bazel","modules":[]}"#).unwrap();
    write_project_config(root, &model).unwrap();

    let err = sync(root, &options).unwrap_err();
    assert!(
        matches!(
            err,
            SyncError::Untrusted {
                build_tool: "Bazel"
            }
        ),
        "{err:?}"
    );
}

struct BazelShutdownGuard {
    bazel: PathBuf,
    workspace: PathBuf,
}

impl Drop for BazelShutdownGuard {
    fn drop(&mut self) {
        let _ = Command::new(&self.bazel)
            .current_dir(&self.workspace)
            .arg("shutdown")
            .status();
    }
}

#[derive(Default, Debug)]
struct AqueryJavacAction {
    sources: Vec<String>,
    classpath: Vec<String>,
    javacopts: Vec<String>,
    processors: Vec<String>,
    processorpath: Vec<String>,
}

/// Parse `bazel aquery "mnemonic(Javac, //...)"` text output per target label.
fn parse_aquery_javac(text: &str) -> BTreeMap<String, AqueryJavacAction> {
    let mut actions = BTreeMap::new();
    let mut current_target: Option<String> = None;
    let mut current_cmd = Vec::new();
    let mut in_cmd = false;

    let flush = |target: &mut Option<String>,
                 cmd: &mut Vec<String>,
                 out: &mut BTreeMap<String, AqueryJavacAction>| {
        let Some(label) = target.take() else {
            cmd.clear();
            return;
        };
        // Ignore exec/tool configuration actions (e.g. `[for tool]` plugins)
        // when we already captured the target-configuration action.
        if out.contains_key(&label) {
            cmd.clear();
            return;
        }
        let mut parsed = AqueryJavacAction::default();
        let mut section = "";
        for token in cmd.drain(..) {
            if token == "--" {
                section = "";
                continue;
            }
            if matches!(
                token.as_str(),
                "--sources"
                    | "--classpath"
                    | "--javacopts"
                    | "--processors"
                    | "--processorpath"
                    | "--bootclasspath"
                    | "--system"
                    | "--output"
                    | "--native_header_output"
                    | "--generated_sources_output"
                    | "--output_manifest_proto"
                    | "--output_deps_proto"
                    | "--target_label"
                    | "--strict_java_deps"
                    | "--direct_dependencies"
                    | "--experimental_fix_deps_tool"
                    | "--reduce_classpath_mode"
                    | "--deps_artifacts"
            ) {
                section = match token.as_str() {
                    "--sources" => "sources",
                    "--classpath" => "classpath",
                    "--javacopts" => "javacopts",
                    "--processors" => "processors",
                    "--processorpath" => "processorpath",
                    _ => "",
                };
                continue;
            }
            match section {
                "sources" => parsed.sources.push(token),
                "classpath" => parsed.classpath.push(token),
                "javacopts" => parsed.javacopts.push(token),
                "processors" => parsed.processors.push(token),
                "processorpath" => parsed.processorpath.push(token),
                _ => {}
            }
        }
        out.insert(label, parsed);
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("action '") {
            flush(&mut current_target, &mut current_cmd, &mut actions);
            in_cmd = false;
        } else if let Some(label) = line.strip_prefix("Target: ") {
            current_target = Some(label.trim().to_owned());
        } else if line.starts_with("Command Line: ") {
            in_cmd = true;
        } else if in_cmd {
            let ended = line.ends_with(')');
            let cleaned = line
                .trim_end_matches('\\')
                .trim()
                .trim_end_matches(')')
                .trim();
            let unquoted = cleaned
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .unwrap_or(cleaned);
            if !unquoted.is_empty() {
                current_cmd.push(unquoted.to_owned());
            }
            if ended {
                in_cmd = false;
            }
        }
    }
    flush(&mut current_target, &mut current_cmd, &mut actions);
    actions
}

/// REQ-9519, REQ-9520: runs real `vlie_project::sync_bazel` over a multi-target
/// Bazel fixture workspace (hand-written `java_library`, macro/`genrule`,
/// `java_common.merge` generating rule without `compilation_info`,
/// `java_plugin` annotation processor, and consumer with `javacopts`),
/// compares the synced `.vlie/project.json` against `bazel aquery`'s own
/// `Javac` inputs, and verifies a follow-up `--offline` (`--nofetch`) sync
/// succeeds using the cached aspect repository.
#[test]
fn real_bazel_sync_matches_aquery_and_supports_offline_resync() {
    let bazel = which::which("bazel").or_else(|_| which::which("bazelisk"));
    if lacks("bazel on PATH", bazel.is_ok()) {
        return;
    }
    let bazel = bazel.unwrap();

    let ws_dir = tempfile::tempdir().unwrap();
    let root = ws_dir.path();
    let cache_dir = tempfile::tempdir().unwrap();
    let _shutdown = BazelShutdownGuard {
        bazel: bazel.clone(),
        workspace: root.to_path_buf(),
    };

    write_file(
        &root.join("MODULE.bazel"),
        "module(name = \"vlie_bazel_fixture\")\nbazel_dep(name = \"rules_java\", version = \"8.14.0\")\n",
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

    // //lib:lib
    write_file(
        &root.join("lib/Lib.java"),
        "package com.acme;\npublic class Lib { public static String greet() { return \"hi\"; } }\n",
    );
    write_file(
        &root.join("lib/BUILD.bazel"),
        r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(
    name = "lib",
    srcs = ["Lib.java"],
    javacopts = ["-Xlint:all", "-parameters"],
    visibility = ["//visibility:public"],
)
"#,
    );

    // //gen:gen_lib (macro + genrule)
    write_file(
        &root.join("gen/macros.bzl"),
        r#"load("@rules_java//java:defs.bzl", "java_library")
def gen_java_lib(name, class_name):
    native.genrule(
        name = name + "_src",
        outs = [class_name + ".java"],
        cmd = "printf 'package com.acme.gen; public class %s { public static int v() { return 42; } }\\n' " + class_name + " > $@",
    )
    java_library(
        name = name,
        srcs = [":" + name + "_src"],
        visibility = ["//visibility:public"],
    )
"#,
    );
    write_file(
        &root.join("gen/wrapper.bzl"),
        "load(\":macros.bzl\", _gen_java_lib = \"gen_java_lib\")\ndef gen_java_lib(name, class_name):\n    _gen_java_lib(name, class_name)\n",
    );
    write_file(
        &root.join("gen/BUILD.bazel"),
        "load(\":wrapper.bzl\", \"gen_java_lib\")\ngen_java_lib(name = \"gen_lib\", class_name = \"GeneratedVal\")\n",
    );

    // //proto:msg_java (generating rule via java_common.merge -> compilation_info == None)
    write_file(
        &root.join("proto/rules.bzl"),
        r#"load("@rules_java//java:defs.bzl", "JavaInfo", "java_common")
def _merged_gen_impl(ctx):
    srcjar = ctx.actions.declare_file(ctx.label.name + ".srcjar")
    ctx.actions.run_shell(
        outputs = [srcjar],
        command = """python3 -c "import sys, zipfile; z = zipfile.ZipFile(sys.argv[1], 'w'); z.writestr('com/acme/proto/Msg.java', 'package com.acme.proto; public class Msg { public static int id() { return 99; } }'); z.close()" "$1" """,
        arguments = [srcjar.path],
    )
    out_jar = ctx.actions.declare_file("lib" + ctx.label.name + ".jar")
    java_tc = ctx.toolchains["@bazel_tools//tools/jdk:toolchain_type"].java
    compiled = java_common.compile(
        ctx,
        source_jars = [srcjar],
        output = out_jar,
        deps = [d[JavaInfo] for d in ctx.attr.deps],
        java_toolchain = java_tc,
    )
    return [java_common.merge([compiled])]

merged_gen_java = rule(
    implementation = _merged_gen_impl,
    attrs = {"deps": attr.label_list(providers = [JavaInfo])},
    toolchains = ["@bazel_tools//tools/jdk:toolchain_type"],
    fragments = ["java"],
)
"#,
    );
    write_file(
        &root.join("proto/BUILD.bazel"),
        r#"load(":rules.bzl", "merged_gen_java")
merged_gen_java(
    name = "msg_java",
    deps = ["//lib:lib"],
    visibility = ["//visibility:public"],
)
"#,
    );

    // //proc:anno + //proc:my_proc
    write_file(
        &root.join("proc/GenTag.java"),
        "package com.acme.proc;\npublic @interface GenTag {}\n",
    );
    write_file(
        &root.join("proc/MyProc.java"),
        r#"package com.acme.proc;
import java.io.*;
import java.util.*;
import javax.annotation.processing.*;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.*;
@SupportedAnnotationTypes("com.acme.proc.GenTag")
@SupportedSourceVersion(SourceVersion.RELEASE_11)
public class MyProc extends AbstractProcessor {
    private boolean done;
    @Override public boolean process(Set<? extends TypeElement> annos, RoundEnvironment env) {
        if (done) return false;
        done = true;
        try {
            var f = processingEnv.getFiler().createSourceFile("com.acme.ProcGenerated");
            try (Writer w = f.openWriter()) {
                w.write("package com.acme; public class ProcGenerated { public static int n() { return 7; } }\n");
            }
        } catch (IOException e) { throw new RuntimeException(e); }
        return true;
    }
}
"#,
    );
    write_file(
        &root.join("proc/BUILD.bazel"),
        r#"load("@rules_java//java:defs.bzl", "java_library", "java_plugin")
java_library(name = "anno", srcs = ["GenTag.java"], visibility = ["//visibility:public"])
java_plugin(
    name = "my_proc",
    srcs = ["MyProc.java"],
    processor_class = "com.acme.proc.MyProc",
    generates_api = True,
    visibility = ["//visibility:public"],
)
"#,
    );

    // //app:app
    write_file(
        &root.join("app/App.java"),
        r#"package com.acme;
import com.acme.gen.GeneratedVal;
import com.acme.proto.Msg;
import com.acme.proc.GenTag;
@GenTag
public class App {
    int run() { return GeneratedVal.v() + Msg.id() + ProcGenerated.n() + Lib.greet().length(); }
}
"#,
    );
    write_file(
        &root.join("app/BUILD.bazel"),
        r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(
    name = "app",
    srcs = ["App.java"],
    deps = ["//lib:lib", "//gen:gen_lib", "//proto:msg_java", "//proc:anno"],
    plugins = ["//proc:my_proc"],
    javacopts = ["-Acustom.opt=hello", "-Xlint:unchecked"],
)
"#,
    );

    // 1. Run real online sync_bazel.
    let options = SyncOptions::new(root.to_path_buf())
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .with_cache_root(cache_dir.path().to_path_buf());
    let model = sync_bazel(root, &options).expect("real Bazel sync succeeds");
    assert_eq!(model.build_system.as_deref(), Some("bazel"));
    assert!(
        model.is_complete(),
        "failed_builds: {:?}",
        model.failed_builds
    );
    assert!(model.incomplete_compilations().is_empty());

    // 2. Compare synced model against `bazel aquery "mnemonic(Javac, //...)"`.
    let aquery_out = Command::new(&bazel)
        .current_dir(root)
        .args(["aquery", "mnemonic(Javac, //...)"])
        .output()
        .expect("run bazel aquery");
    assert!(
        aquery_out.status.success(),
        "bazel aquery failed: {}",
        String::from_utf8_lossy(&aquery_out.stderr)
    );
    let aquery = parse_aquery_javac(&String::from_utf8_lossy(&aquery_out.stdout));

    for label in [
        "//lib:lib",
        "//gen:gen_lib",
        "//proto:msg_java",
        "//proc:anno",
        "//app:app",
    ] {
        let module = model
            .modules
            .iter()
            .find(|m| m.id == label)
            .unwrap_or_else(|| panic!("missing imported module {label}"));
        let comp = &module.compilations[0];
        let aq = aquery
            .get(label)
            .unwrap_or_else(|| panic!("missing aquery action for {label}"));

        // Compare javacopts and bootclasspath (for targets with compilation_info).
        if label != "//proto:msg_java" {
            let model_args = comp.java_compiler_args.as_ref().expect("javac args");
            for expected_opt in &aq.javacopts {
                assert!(
                    model_args.contains(expected_opt),
                    "{label}: model javac args {model_args:?} missing aquery opt {expected_opt:?}"
                );
            }
            assert!(
                model_args.contains(&"-bootclasspath".to_owned()),
                "{label}: missing -bootclasspath in {model_args:?}"
            );
        }

        // Compare hand-written sources with aquery's --sources.
        for src in &aq.sources {
            if !src.starts_with("bazel-out/") {
                let file_name = Path::new(src).file_name().unwrap().to_str().unwrap();
                let filter = comp.source_filter.as_ref().expect("source filter");
                assert!(
                    filter.includes.iter().any(|p| p.ends_with(file_name)),
                    "{label}: source_filter {:?} missing aquery source {src}",
                    filter.includes
                );
            }
        }

        // Compare annotation processors & processor path.
        assert_eq!(
            module.compiler.as_ref().unwrap().annotation_processors,
            aq.processors,
            "{label}: processors mismatch"
        );
        if !aq.processorpath.is_empty() {
            let model_args = comp.java_compiler_args.as_ref().unwrap();
            assert!(
                model_args.contains(&"-processorpath".to_owned()),
                "{label}: missing -processorpath in {model_args:?}"
            );
        }

        // Compare classpath entry count with aquery's --classpath.
        assert_eq!(
            comp.classpath.len(),
            aq.classpath.len(),
            "{label}: classpath len mismatch: model={:?} vs aquery={:?}",
            comp.classpath,
            aq.classpath
        );
    }

    // Verify generated sources were materialized for all three generator kinds.
    let gen_mod = model
        .modules
        .iter()
        .find(|m| m.id == "//gen:gen_lib")
        .unwrap();
    assert!(
        root.join(&gen_mod.source_roots[0].path)
            .join("gen/GeneratedVal.java")
            .is_file()
    );

    let proto_mod = model
        .modules
        .iter()
        .find(|m| m.id == "//proto:msg_java")
        .unwrap();
    assert!(
        root.join(&proto_mod.source_roots[0].path)
            .join("com/acme/proto/Msg.java")
            .is_file()
    );
    assert_eq!(
        proto_mod.compilations[0].classpath,
        vec![ClasspathItem::Compilation {
            module: "//lib:lib".to_owned(),
            compilation: "main".to_owned(),
        }]
    );

    let app_mod = model.modules.iter().find(|m| m.id == "//app:app").unwrap();
    let app_gen_root = app_mod.source_roots.iter().find(|r| r.generated).unwrap();
    assert!(
        root.join(&app_gen_root.path)
            .join("com/acme/ProcGenerated.java")
            .is_file()
    );

    // Edits to a BUILD package and to a macro select their reverse
    // dependencies, and produce the same model as a fresh full extraction.
    for (path, affected, unrelated) in [
        ("lib/BUILD.bazel", "//lib:lib", "//gen:gen_lib"),
        ("gen/macros.bzl", "//gen:gen_lib", "//lib:lib"),
    ] {
        let file = root.join(path);
        let content = fs::read_to_string(&file).unwrap();
        let edited = if path.ends_with(".bzl") {
            content.replace(
                "srcs = [\":\" + name + \"_src\"],",
                concat!(
                    "srcs = [\":\" + name + \"_src\"],\n",
                    "        javacopts = [\"-g\"],"
                ),
            )
        } else {
            content.replace("-parameters", "-g")
        };
        assert_ne!(content, edited);
        write_file(&file, &edited);
        let (sender, receiver) = std::sync::mpsc::channel();
        let observed = options.clone().with_progress(move |message| {
            let _ = sender.send(message.to_owned());
        });
        let incremental = sync_bazel(root, &observed).expect("incremental sync succeeds");
        let invocations: Vec<_> = receiver
            .try_iter()
            .filter(|message| message.starts_with("Running Bazel aspect over "))
            .collect();
        assert_eq!(invocations.len(), 1, "{invocations:?}");
        assert!(invocations[0].contains(affected), "{invocations:?}");
        assert!(invocations[0].contains("//app:app"), "{invocations:?}");
        assert!(!invocations[0].contains(unrelated), "{invocations:?}");
        let mut full = sync_bazel(root, &options).expect("full refresh succeeds");
        let mut incremental = incremental;
        full.synced_at = None;
        incremental.synced_at = None;
        assert_eq!(
            serde_json::to_value(incremental).unwrap(),
            serde_json::to_value(full).unwrap()
        );
    }

    // 3. Follow-up `--offline` (`--nofetch`) sync reuses the stable cached
    //    aspect directory and succeeds.
    let mut offline_opts = options.clone();
    offline_opts.offline = true;
    let offline_model = sync_bazel(root, &offline_opts).expect("offline Bazel sync succeeds");
    assert!(offline_model.is_complete());
    assert_eq!(offline_model.modules.len(), model.modules.len());
    let loaded = load_project_config(root).unwrap().expect("reloaded model");
    assert_eq!(loaded.modules.len(), model.modules.len());

    // 4. Scoped sync (`REQ-9521`) imports only the targets matched by the
    //    pattern (including positive + negative exclusions), keeps unmatched
    //    and excluded workspace dependencies on the compile classpath as
    //    archive entries, and rejects invalid or nonexistent patterns with an
    //    error naming the pattern.
    let scoped_opts = options.clone().with_bazel_targets(vec!["//app/...".into()]);
    let scoped_model = sync_bazel(root, &scoped_opts).expect("scoped Bazel sync succeeds");
    let scoped_ids: Vec<&str> = scoped_model.modules.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(scoped_ids, vec!["//app:app"]);
    assert!(
        scoped_model.modules[0].compilations[0]
            .classpath
            .iter()
            .any(|item| matches!(
                item,
                ClasspathItem::Archive { index }
                    if scoped_model.jar_pool[*index]
                        .path
                        .ends_with("liblib-hjar.jar")
            )),
        "unmatched workspace dependency must remain available as a classpath archive"
    );

    // Negative exclusion: include `//app/...` and `//lib/...` then exclude
    // `//lib/...`; `//lib:lib` must be omitted from modules while its jar
    // stays on `//app:app`'s compile classpath.
    let excluded_opts = options.clone().with_bazel_targets(vec![
        "//app/...".into(),
        "//lib/...".into(),
        "-//lib/...".into(),
    ]);
    let excluded_model =
        sync_bazel(root, &excluded_opts).expect("scoped Bazel sync with negative pattern succeeds");
    let excluded_ids: Vec<&str> = excluded_model
        .modules
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(excluded_ids, vec!["//app:app"]);
    assert!(
        excluded_model.modules[0].compilations[0]
            .classpath
            .iter()
            .any(|item| matches!(
                item,
                ClasspathItem::Archive { index }
                    if excluded_model.jar_pool[*index]
                        .path
                        .ends_with("liblib-hjar.jar")
            )),
        "excluded workspace dependency must remain available as a classpath archive"
    );

    let invalid_opts = options.clone().with_bazel_targets(vec!["//app/*".into()]);
    let invalid_err = sync_bazel(root, &invalid_opts).unwrap_err();
    assert!(
        invalid_err.to_string().contains("//app/*"),
        "invalid pattern error must name pattern: {invalid_err}"
    );

    let nonexistent_opts = options.with_bazel_targets(vec!["//no_such_pkg/...".into()]);
    let nonexistent_err = sync_bazel(root, &nonexistent_opts).unwrap_err();
    assert!(
        nonexistent_err.to_string().contains("//no_such_pkg/..."),
        "Bazel-rejected pattern error must name pattern: {nonexistent_err}"
    );
}
