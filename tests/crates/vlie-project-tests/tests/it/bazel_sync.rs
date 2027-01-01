// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for Bazel workspace detection, freshness tracking,
//! build-system selection, and real Bazel aspect sync (REQ-0678, REQ-1132,
//! REQ-9519, REQ-9520).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_fixtures::testing::lacks;
use vlie_sync_dispatch::detector::{DetectedBuildSystem, detect_project, enclosing_workspace};
use vlie_sync_dispatch::{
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
        model.model_features = vlie_sync_dispatch::MODEL_FEATURES;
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

/// REQ-9519, REQ-9520: runs real `vlie_sync_dispatch::sync_bazel` over a multi-target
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
    if let Ok(disk_cache) = std::env::var("VLIE_TEST_BAZEL_DISK_CACHE") {
        bazelrc.push_str(&format!("build --disk_cache={disk_cache}\n"));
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

/// REQ-9522: Android Java and Kotlin rules produce ordinary JVM modules.
/// The fixture resolves its Android SDK through a Bazel toolchain.
#[test]
fn real_android_bazel_sync_matches_compiler_actions() {
    fn action_section<'a>(args: &[&'a str], flag: &str) -> Vec<&'a str> {
        let Some(start) = args.iter().position(|word| {
            *word == flag
                || word
                    .strip_prefix(flag)
                    .is_some_and(|rest| rest.starts_with('='))
        }) else {
            return Vec::new();
        };
        let mut values = args[start]
            .split_once('=')
            .map(|(_, value)| value)
            .into_iter()
            .collect::<Vec<_>>();
        values.extend(args[start + 1..].iter().copied().take_while(|word| {
            if flag == "--javacopts" {
                *word != "--"
            } else {
                !word.starts_with("--")
            }
        }));
        values
    }

    let bazel = which::which("bazel").or_else(|_| which::which("bazelisk"));
    if lacks("bazel on PATH", bazel.is_ok()) {
        return;
    }
    let bazel = bazel.unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    // CI fetches the external repositories and builds the Android tools in this
    // same workspace before starting the test deadline. Local runs use a fresh
    // temporary workspace.
    let prepared = std::env::var_os("VLIE_TEST_BAZEL_ANDROID_WORKSPACE").map(PathBuf::from);
    let root = prepared.as_deref().unwrap_or(workspace.path());
    let _shutdown = BazelShutdownGuard {
        bazel: bazel.clone(),
        workspace: root.to_path_buf(),
    };
    if prepared.is_none() {
        write_file(
            &root.join("MODULE.bazel"),
            include_str!("../fixtures/bazel-android/MODULE.bazel"),
        );
        write_file(
            &root.join("BUILD.bazel"),
            include_str!("../fixtures/bazel-android/BUILD.bazel"),
        );
        write_file(
            &root.join("AndroidManifest.xml"),
            include_str!("../fixtures/bazel-android/AndroidManifest.xml"),
        );
        write_file(
            &root.join("res/values/strings.xml"),
            include_str!("../fixtures/bazel-android/res/values/strings.xml"),
        );
        write_file(
            &root.join("Lib.java"),
            include_str!("../fixtures/bazel-android/Lib.java"),
        );
        write_file(
            &root.join("App.java"),
            include_str!("../fixtures/bazel-android/App.java"),
        );
        write_file(
            &root.join("KLib.kt"),
            include_str!("../fixtures/bazel-android/KLib.kt"),
        );
        write_file(
            &root.join("Mixed.java"),
            include_str!("../fixtures/bazel-android/Mixed.java"),
        );
        write_file(
            &root.join("Jvm.kt"),
            include_str!("../fixtures/bazel-android/Jvm.kt"),
        );
        write_file(
            &root.join("KApp.kt"),
            include_str!("../fixtures/bazel-android/KApp.kt"),
        );
        write_file(
            &root.join("Processor.java"),
            include_str!("../fixtures/bazel-android/Processor.java"),
        );
    }
    let mut bazelrc = String::from(include_str!("../fixtures/bazel-android/.bazelrc"));
    if let Ok(output_root) = std::env::var("VLIE_TEST_BAZEL_OUTPUT_USER_ROOT") {
        bazelrc.push_str(&format!("startup --output_user_root={output_root}\n"));
    }
    if let Ok(repo_cache) = std::env::var("VLIE_TEST_BAZEL_REPO_CACHE") {
        bazelrc.push_str(&format!("common --repository_cache={repo_cache}\n"));
    }
    if let Ok(disk_cache) = std::env::var("VLIE_TEST_BAZEL_DISK_CACHE") {
        bazelrc.push_str(&format!("build --disk_cache={disk_cache}\n"));
    }
    write_file(&root.join(".bazelrc"), &bazelrc);
    let options = SyncOptions::new(root.to_path_buf())
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .with_cache_root(cache.path().to_path_buf())
        .with_progress(|message| eprintln!("{message}"));
    let model = sync_bazel(root, &options).expect("Android sync");
    // Bazel runs this test on few machines, so every difference between the
    // model and the compiler actions is collected and reported at once.
    let mut mismatches = Vec::<String>::new();
    if !model.is_complete() {
        mismatches.push(format!("failed builds: {:?}", model.failed_builds));
    }
    eprintln!("Querying Android fixture compiler actions");
    let result = Command::new(&bazel)
        .current_dir(root)
        .args([
            "aquery",
            "--output=jsonproto",
            "--include_param_files",
            r#"outputs(".*[.]jar$", deps(//...))"#,
        ])
        .output()
        .expect("Android compiler actions");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let graph: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let actions = graph["actions"].as_array().unwrap();
    let targets = graph["targets"].as_array().unwrap();
    let label = |action: &serde_json::Value| {
        targets
            .iter()
            .find(|target| target["id"] == action["targetId"])
            .and_then(|target| target["label"].as_str())
    };
    let compiler_args = |mnemonic: &str, source: &str| {
        actions
            .iter()
            .filter(|action| action["mnemonic"] == mnemonic)
            .filter_map(|action| {
                let mut args = Vec::new();
                for word in action["arguments"].as_array()? {
                    let word = word.as_str().unwrap();
                    let file = word
                        .strip_prefix('@')
                        .or_else(|| word.strip_prefix("--flagfile="))
                        .and_then(|path| {
                            action["paramFiles"]
                                .as_array()?
                                .iter()
                                .find(|file| file["execPath"] == path)
                        });
                    if let Some(file) = file {
                        if let Some(words) = file["arguments"].as_array() {
                            args.extend(words.iter().filter_map(serde_json::Value::as_str));
                        }
                    } else {
                        args.push(word);
                    }
                }
                args.contains(&source)
                    .then(|| (label(action).unwrap(), args))
            })
            .filter_map(|(label, args)| {
                let output = action_section(&args, "--output")
                    .into_iter()
                    .chain(action_section(&args, "--generated_java_srcjar"))
                    .next()?;
                // The selected configuration must have been built by the aspect.
                root.join(output)
                    .is_file()
                    .then_some((output, (label, args)))
            })
            .min_by_key(|(output, _)| *output)
            .map(|(_, action)| action)
    };
    // Map artifacts produced by a target back to that target. Header and
    // merged jars may be produced by separate actions from the compilers.
    let fragments = graph["pathFragments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|fragment| (fragment["id"].as_u64().unwrap(), fragment))
        .collect::<BTreeMap<_, _>>();
    let artifact_path = |artifact: &serde_json::Value| {
        let mut id = artifact["pathFragmentId"].as_u64();
        let mut parts = Vec::new();
        while let Some(fragment) = id.and_then(|id| fragments.get(&id)) {
            parts.push(fragment["label"].as_str().unwrap());
            id = fragment["parentId"].as_u64();
        }
        parts.reverse();
        parts.join("/")
    };
    let artifacts = graph["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|artifact| (artifact["id"].as_u64().unwrap(), artifact_path(artifact)))
        .collect::<BTreeMap<_, _>>();
    let mut producers = BTreeMap::new();
    for action in actions {
        if let Some(outputs) = action["outputIds"].as_array()
            && let Some(label) = label(action)
        {
            for id in outputs {
                if let Some(path) = artifacts.get(&id.as_u64().unwrap()) {
                    producers.insert(path.as_str(), label);
                }
            }
        }
    }

    let mut cases = vec![
        ("Javac", "Lib.java", true),
        ("Javac", "App.java", true),
        ("Javac", "Mixed.java", true),
        ("KotlinCompile", "KLib.kt", true),
        ("KotlinCompile", "KApp.kt", true),
        ("KotlinKapt", "KApp.kt", true),
        ("KotlinCompile", "Jvm.kt", false),
    ];
    let kapt_java = compiler_args("KotlinKapt", "KApp.kt").and_then(|(_, args)| {
        action_section(&args, "--generated_java_srcjar")
            .first()
            .copied()
    });
    match kapt_java {
        Some(srcjar) => cases.push(("Javac", srcjar, true)),
        None => mismatches.push("KApp.kt: no KAPT source archive".to_owned()),
    }
    let cases = cases
        .into_iter()
        .filter_map(|(mnemonic, source, android)| {
            let Some((label, args)) = compiler_args(mnemonic, source) else {
                mismatches.push(format!("no built {mnemonic} action for {source}"));
                return None;
            };
            Some((mnemonic, source, android, label, args))
        })
        .collect::<Vec<_>>();
    let mut source_outputs = BTreeMap::<&str, Vec<&str>>::new();
    for (_, _, _, label, args) in &cases {
        let outputs = source_outputs.entry(*label).or_default();
        outputs.extend(action_section(args, "--output"));
        outputs.extend(action_section(args, "--abi_jar"));
        outputs.extend(action_section(args, "--kapt_generated_stub_jar"));
    }
    let render = |classpath: &[ClasspathItem]| {
        classpath
            .iter()
            .map(|item| match item {
                ClasspathItem::Archive { index } => model.jar_pool[*index].path.clone(),
                _ => format!("{item:?}"),
            })
            .collect::<Vec<_>>()
    };
    // rules_android compiles Java against a jar it builds from `android.jar`,
    // so the platform is identified by its classes, not by a file name.
    let holds_android_platform = |classpath: &[ClasspathItem]| {
        classpath.iter().any(|item| {
            let ClasspathItem::Archive { index } = item else {
                return false;
            };
            fs::File::open(&model.jar_pool[*index].path)
                .ok()
                .and_then(|file| zip::ZipArchive::new(file).ok())
                .is_some_and(|mut jar| jar.by_name("android/app/Activity.class").is_ok())
        })
    };
    let mut expected_classpaths = BTreeMap::<(&str, &str), Vec<ClasspathItem>>::new();
    for (mnemonic, source, android, label, actual) in &cases {
        let (mnemonic, source, android, label) = (*mnemonic, *source, *android, *label);
        let Some(module) = model.modules.iter().find(|module| module.id == label) else {
            mismatches.push(format!("{label} {mnemonic} {source}: missing module"));
            continue;
        };
        // A target with Kotlin sources has a separate Java compilation.
        let compilation = module
            .compilations
            .iter()
            .find(|compilation| mnemonic == "Javac" && compilation.name.ends_with("Java"))
            .unwrap_or(&module.compilations[0]);
        let mut wrong = Vec::<String>::new();
        macro_rules! check {
            ($condition:expr, $($message:tt)+) => {
                if !$condition {
                    wrong.push(format!($($message)+));
                }
            };
        }
        check!(
            compilation.target_platform == vlie_core::TargetPlatform::Jvm,
            "target platform {:?}",
            compilation.target_platform
        );
        check!(!compilation.classpath_incomplete, "incomplete classpath");
        check!(
            !compilation.generated_sources_incomplete,
            "incomplete generated sources"
        );
        let includes = compilation
            .source_filter
            .as_ref()
            .map_or(&[][..], |filter| filter.includes.as_slice());
        if source.ends_with(".java") || source.ends_with(".kt") {
            check!(
                includes.iter().any(|path| path == source),
                "{source} is not included: {includes:?}"
            );
        }
        let language = if mnemonic == "Javac" {
            "java"
        } else {
            "kotlin"
        };
        check!(
            module
                .source_roots
                .iter()
                .any(|root| root.language.as_deref() == Some(language)),
            "no {language} source root"
        );

        let section = |flag: &str| action_section(actual, flag);
        let extension = if mnemonic == "Javac" { "java" } else { "kt" };
        for path in section("--sources")
            .into_iter()
            .filter(|path| Path::new(path).extension().is_some_and(|e| e == extension))
        {
            check!(
                includes
                    .iter()
                    .any(|entry| Path::new(path).ends_with(entry)),
                "missing source {path}"
            );
        }
        for jar in section("--bootclasspath")
            .into_iter()
            .filter(|_| android)
            .chain(section("--classpath"))
        {
            let archive = compilation.classpath.iter().find(|item| {
                matches!(item,
                ClasspathItem::Archive { index }
                    if Path::new(&model.jar_pool[*index].path).ends_with(jar))
            });
            let producer = producers.get(jar).copied();
            let edge = compilation.classpath.iter().find(|item| {
                matches!(item,
                ClasspathItem::Compilation { module, .. } if Some(module.as_str()) == producer)
            });
            // A source compiler output consumed by another compiler in the
            // same target is represented by the sources already in the model.
            let own_output = source_outputs[label].contains(&jar);
            let item = if mnemonic == "Javac"
                && compilation.name != module.compilations[0].name
                && own_output
            {
                let item = ClasspathItem::Compilation {
                    module: label.to_owned(),
                    compilation: module.compilations[0].name.clone(),
                };
                check!(compilation.classpath.contains(&item), "missing {jar}");
                Some(item)
            } else if own_output {
                check!(archive.is_none() && edge.is_none(), "self dependency {jar}");
                None
            } else {
                let item = archive.or(edge).cloned();
                check!(item.is_some(), "missing {jar}");
                item
            };
            if let Some(item) = item {
                let expected = expected_classpaths
                    .entry((label, compilation.name.as_str()))
                    .or_default();
                if !expected.contains(&item) {
                    expected.push(item);
                }
            }
        }
        for jar in section("--source_jars")
            .into_iter()
            .chain(section("--generated_sources_output"))
            .chain(section("--generated_java_srcjar"))
        {
            let Some(mut archive) = fs::File::open(root.join(jar))
                .ok()
                .and_then(|file| zip::ZipArchive::new(file).ok())
            else {
                wrong.push(format!("cannot open source archive {jar}"));
                continue;
            };
            for index in 0..archive.len() {
                let entry = archive.by_index(index).unwrap();
                let name = entry.name().unwrap();
                if name.ends_with(".java") || name.ends_with(".kt") {
                    check!(
                        module
                            .source_roots
                            .iter()
                            .filter(|root| root.generated)
                            .any(|source_root| {
                                root.join(&source_root.path).join(name.as_ref()).is_file()
                            }),
                        "missing generated source {name} from {jar}"
                    );
                }
            }
        }
        if android {
            check!(
                holds_android_platform(&compilation.classpath),
                "no Android platform on the classpath"
            );
        }
        let generated = |name: &str| {
            module
                .source_roots
                .iter()
                .filter(|root| root.generated)
                .any(|source_root| root.join(&source_root.path).join(name).is_file())
        };
        let processors = module.compiler.as_ref().map_or(&[][..], |compiler| {
            compiler.annotation_processors.as_slice()
        });
        let java_options = compilation
            .java_compiler_args
            .as_deref()
            .unwrap_or_default();
        let on_processor_path = |path: &str| {
            java_options
                .iter()
                .any(|option| std::env::split_paths(option).any(|entry| entry.ends_with(path)))
        };
        if mnemonic == "Javac" {
            let actual_options = section("--javacopts");
            check!(!actual_options.is_empty(), "no --javacopts");
            let lint = match source {
                "Lib.java" => Some("-Xlint:unchecked"),
                "App.java" => Some("-Xlint:deprecation"),
                _ => None,
            };
            if let Some(lint) = lint {
                check!(actual_options.contains(&lint), "action lacks {lint}");
            }
            check!(
                java_options
                    .iter()
                    .map(String::as_str)
                    .take(actual_options.len())
                    .eq(actual_options.iter().copied()),
                "javac options {java_options:?}, action {actual_options:?}"
            );
            for processor in section("--processors") {
                check!(
                    processors.iter().any(|value| value == processor),
                    "missing annotation processor {processor}"
                );
            }
            for path in section("--processorpath") {
                check!(on_processor_path(path), "missing processor path {path}");
            }
            if source == "Lib.java" || source == "App.java" {
                check!(
                    section("--processors").contains(&"sample.Processor"),
                    "action lacks sample.Processor"
                );
                let name = format!("sample/Generated{source}");
                check!(generated(&name), "missing generated source {name}");
            }
            if source == "Lib.java" {
                check!(
                    section("--sources")
                        .iter()
                        .any(|path| path.ends_with("Gen.java")),
                    "action lacks Gen.java"
                );
                check!(generated("Gen.java"), "missing generated source Gen.java");
            }
        } else if mnemonic == "KotlinKapt" {
            check!(
                section("--processors").contains(&"sample.Processor"),
                "action lacks sample.Processor"
            );
            check!(
                processors.iter().any(|value| value == "sample.Processor"),
                "missing annotation processor sample.Processor"
            );
            for path in section("--processorpath") {
                check!(on_processor_path(path), "missing processor path {path}");
            }
            check!(
                !section("--generated_java_srcjar").is_empty(),
                "action lacks a generated source archive"
            );
            check!(
                generated("sample/GeneratedKApp.java"),
                "missing generated source sample/GeneratedKApp.java"
            );
        } else {
            let options = compilation
                .kotlin_compiler_args
                .as_deref()
                .unwrap_or_default();
            for (flag, option) in [
                ("--kotlin_jvm_target", "-jvm-target"),
                ("--kotlin_language_version", "-language-version"),
                ("--kotlin_api_version", "-api-version"),
            ] {
                let Some(expected) = section(flag).first().copied() else {
                    wrong.push(format!("action lacks {flag}"));
                    continue;
                };
                check!(
                    options
                        .windows(2)
                        .any(|words| words[0] == option && words[1] == expected),
                    "missing {option} {expected} in {options:?}"
                );
            }
            if source == "Jvm.kt" {
                check!(
                    section("--kotlin_passthrough_flags").contains(&"-Werror"),
                    "action lacks -Werror"
                );
                check!(
                    section("--kotlin_jvm_target").contains(&"11"),
                    "action lacks JVM target 11"
                );
            }
            for option in section("--kotlin_passthrough_flags") {
                check!(
                    options.iter().any(|value| value == option),
                    "missing Kotlin option {option} in {options:?}"
                );
            }
        }
        if !wrong.is_empty() {
            mismatches.push(format!(
                "{label} {mnemonic} {source}, compilation {}: {}\n  \
                 action bootclasspath: {:?}\n  action classpath: {:?}\n  \
                 model classpath: {:?}",
                compilation.name,
                wrong.join("; "),
                section("--bootclasspath"),
                section("--classpath"),
                render(&compilation.classpath),
            ));
        }
    }
    for ((label, name), expected) in expected_classpaths {
        let compilation = model
            .modules
            .iter()
            .filter(|module| module.id == label)
            .flat_map(|module| &module.compilations)
            .find(|compilation| compilation.name == name);
        let actual = compilation.map_or(&[][..], |compilation| &compilation.classpath);
        if actual != expected {
            mismatches.push(format!(
                "{label}, compilation {name}: classpath differs from the compiler \
                 actions\n  expected: {:?}\n  model: {:?}",
                render(&expected),
                render(actual),
            ));
        }
    }
    for (mnemonic, source, dependent, dependencies) in [
        (
            "Javac",
            "App.java",
            None,
            &[
                ("Javac", "Lib.java"),
                ("KotlinCompile", "KLib.kt"),
                ("KotlinCompile", "KApp.kt"),
            ][..],
        ),
        (
            "KotlinCompile",
            "KApp.kt",
            Some(0),
            &[("KotlinCompile", "KLib.kt"), ("KotlinCompile", "Jvm.kt")][..],
        ),
    ] {
        let label = compiler_args(mnemonic, source).map(|(label, _)| label);
        let Some(module) = model
            .modules
            .iter()
            .find(|module| Some(module.id.as_str()) == label)
        else {
            // The missing action or module is already reported above.
            continue;
        };
        // Either every compilation of the module or only the one at `dependent`.
        let classpath = module
            .compilations
            .iter()
            .enumerate()
            .filter(|(index, _)| dependent.is_none_or(|wanted| wanted == *index))
            .flat_map(|(_, compilation)| compilation.classpath.iter().cloned())
            .collect::<Vec<_>>();
        for (dependency_mnemonic, dependency_source) in dependencies {
            let dependency =
                compiler_args(dependency_mnemonic, dependency_source).map(|(label, _)| label);
            if !classpath.iter().any(|item| {
                matches!(item,
                ClasspathItem::Compilation { module, .. } if Some(module.as_str()) == dependency)
            }) {
                mismatches.push(format!(
                    "{} {mnemonic} {source}: no edge to {dependency:?}\n  \
                     model classpath: {:?}",
                    module.id,
                    render(&classpath),
                ));
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} mismatches with the compiler actions:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
