// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Real Kotlin JVM Bazel workspace sync (REQ-9519, REQ-9520).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use vlie_fixtures::testing::lacks;
use vlie_sync_dispatch::{ClasspathItem, SyncOptions, TrustPolicy, sync_bazel};

struct Shutdown {
    bazel: PathBuf,
    workspace: PathBuf,
}

impl Drop for Shutdown {
    fn drop(&mut self) {
        let _ = Command::new(&self.bazel)
            .current_dir(&self.workspace)
            .arg("shutdown")
            .status();
    }
}

fn write(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("fixture parent")).expect("create fixture directory");
    fs::write(path, content).expect("write fixture file");
}

fn action_arguments(graph: &Value, label: &str, mnemonic: &str) -> Vec<String> {
    let target = graph["targets"]
        .as_array()
        .expect("Bazel action graph targets")
        .iter()
        .find(|t| t["label"] == label)
        .expect("target in action graph");
    let action = graph["actions"]
        .as_array()
        .expect("Bazel action graph actions")
        .iter()
        .find(|a| a["targetId"] == target["id"] && a["mnemonic"] == mnemonic)
        .expect("compiler action");
    let mut args = Vec::new();
    if let Some(arguments) = action["arguments"].as_array() {
        args.extend(
            arguments
                .iter()
                .map(|v| v.as_str().expect("compiler argument").to_owned()),
        );
    }
    if let Some(files) = action["paramFiles"].as_array() {
        for file in files {
            args.extend(
                file["arguments"]
                    .as_array()
                    .expect("parameter file arguments")
                    .iter()
                    .map(|v| v.as_str().expect("compiler argument").to_owned()),
            );
        }
    }
    args
}

fn flag_values<'a>(args: &'a [String], flag: &str) -> &'a [String] {
    let Some(start) = args.iter().position(|arg| arg == flag) else {
        return &[];
    };
    let values = &args[start + 1..];
    let end = values
        .iter()
        .position(|arg| arg.starts_with("--"))
        .unwrap_or(values.len());
    &values[..end]
}

#[test]
fn kotlin_jvm_sync_imports_pure_and_mixed_targets() {
    let bazel = which::which("bazel").or_else(|_| which::which("bazelisk"));
    if lacks("bazel on PATH", bazel.is_ok()) {
        return;
    }
    let bazel = bazel.unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let _shutdown = Shutdown {
        bazel: bazel.clone(),
        workspace: root.to_path_buf(),
    };
    write(
        root,
        "MODULE.bazel",
        r#"
module(name = "vlie_kotlin_fixture")
bazel_dep(name = "rules_java", version = "8.14.0")
bazel_dep(name = "rules_kotlin", version = "2.2.0")
"#,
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
    write(root, ".bazelrc", &bazelrc);
    write(
        root,
        "app/BUILD.bazel",
        r#"
load("@rules_kotlin//kotlin:jvm.bzl", "kt_jvm_library")
load("@rules_kotlin//kotlin:core.bzl", "kt_kotlinc_options", "kt_ksp_plugin", "kt_compiler_plugin")
load("@rules_java//java:defs.bzl", "java_plugin")
kt_kotlinc_options(name = "opts", warn = "error")
genrule(name = "gen", outs = ["Generated.kt"], cmd = "echo 'class Generated' > $@")
kt_compiler_plugin(name = "allopen", id = "org.jetbrains.kotlin.allopen", compile_phase = True, options = {"annotation": "OpenForTesting"}, deps = ["@rules_kotlin//kotlin/compiler:allopen-compiler-plugin"])
kt_jvm_library(name = "pure", srcs = ["Pure.kt", ":gen"], kotlinc_opts = ":opts", plugins = [":allopen"])
kt_jvm_library(name = "ksp_provider", srcs = ["Provider.kt"], deps = ["@rules_kotlin//kotlin/compiler:symbol-processing-api"], resources = ["src/main/resources/META-INF/services/com.google.devtools.ksp.processing.SymbolProcessorProvider"])
kt_ksp_plugin(name = "ksp_plugin", processor_class = "FixtureProvider", deps = [":ksp_provider"])
kt_jvm_library(name = "ksp", srcs = ["Ksp.kt"], plugins = [":ksp_plugin"])
java_plugin(name = "processor", srcs = ["Processor.java"], processor_class = "Processor", generates_api = True)
kt_jvm_library(name = "mixed", srcs = ["Mixed.kt", "Helper.java"], associates = [":pure"], plugins = [":processor"])
"#,
    );
    write(
        root,
        "app/Pure.kt",
        "class Pure { internal fun value() = 1 }\n",
    );
    write(
        root,
        "app/Mixed.kt",
        "class Mixed(val helper: Helper, val pure: Pure) { fun value() = pure.value() }\n",
    );
    write(root, "app/Helper.java", "public class Helper {}\n");
    write(root, "app/Ksp.kt", "class KspTarget\n");
    write(
        root,
        "app/Provider.kt",
        r#"
import com.google.devtools.ksp.processing.*
import com.google.devtools.ksp.symbol.KSAnnotated
class FixtureProvider : SymbolProcessorProvider {
    override fun create(environment: SymbolProcessorEnvironment): SymbolProcessor =
        object : SymbolProcessor {
            private var generated = false
            override fun process(resolver: Resolver): List<KSAnnotated> {
                if (!generated) {
                    generated = true
                    environment.codeGenerator.createNewFile(Dependencies(false), "", "KspGenerated", "kt")
                        .bufferedWriter().use { it.write("class KspGenerated") }
                }
                return emptyList()
            }
        }
}
"#,
    );
    write(
        root,
        "app/src/main/resources/META-INF/services/com.google.devtools.ksp.processing.SymbolProcessorProvider",
        "FixtureProvider\n",
    );
    write(
        root,
        "app/Processor.java",
        r#"
import java.io.*;
import java.util.*;
import javax.annotation.processing.*;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.*;
@SupportedAnnotationTypes("*")
public class Processor extends AbstractProcessor {
    private boolean done;
    @Override public SourceVersion getSupportedSourceVersion() {
        return SourceVersion.latestSupported();
    }
    @Override public boolean process(Set<? extends TypeElement> annotations, RoundEnvironment env) {
        if (done || env.processingOver()) return false;
        done = true;
        try (Writer writer = processingEnv.getFiler().createSourceFile("GeneratedByProcessor").openWriter()) {
            writer.write("public class GeneratedByProcessor {}");
        } catch (IOException e) { throw new RuntimeException(e); }
        return false;
    }
}
"#,
    );
    let options = SyncOptions::new(root.to_path_buf())
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .with_cache_root(cache.path().to_path_buf());
    let model = sync_bazel(root, &options).expect("Kotlin Bazel sync");
    assert!(model.is_complete(), "{:?}", model.failed_builds);
    let pure = model.modules.iter().find(|m| m.id == "//app:pure").unwrap();
    assert_eq!(pure.compilations.len(), 1);
    let pure_comp = &pure.compilations[0];
    assert!(
        pure_comp
            .kotlin_compiler_args
            .as_ref()
            .unwrap()
            .iter()
            .any(|a| a == "-Werror")
    );
    assert!(
        pure.source_roots
            .iter()
            .any(|r| r.generated && root.join(&r.path).join("app/Generated.kt").is_file())
    );
    let ksp = model
        .modules
        .iter()
        .find(|module| module.id == "//app:ksp")
        .expect("KSP target");
    assert!(
        ksp.compiler
            .as_ref()
            .unwrap()
            .annotation_processors
            .iter()
            .any(|processor| processor == "FixtureProvider")
    );
    let generated_ksp_path = ksp.compilations[0]
        .source_filter
        .as_ref()
        .unwrap()
        .includes
        .iter()
        .find(|path| path.ends_with("KspGenerated.kt"))
        .expect("generated KSP source in Kotlin compilation");
    assert!(ksp.source_roots.iter().any(|root_config| {
        root_config.generated
            && root
                .join(&root_config.path)
                .join(generated_ksp_path)
                .is_file()
    }));
    let mixed = model
        .modules
        .iter()
        .find(|m| m.id == "//app:mixed")
        .unwrap();
    assert_eq!(mixed.compilations.len(), 2);
    assert!(
        mixed.compilations[0]
            .friend_module_compilations
            .iter()
            .any(|f| f.module == "//app:pure" && f.compilation == "main")
    );
    assert!(
        mixed
            .compiler
            .as_ref()
            .unwrap()
            .annotation_processors
            .iter()
            .any(|p| p == "Processor")
    );
    assert!(mixed.source_roots.iter().any(|r| {
        r.generated
            && root
                .join(&r.path)
                .join("GeneratedByProcessor.java")
                .is_file()
    }));
    let kotlin = &mixed.compilations[0];
    let java = &mixed.compilations[1];
    assert!(kotlin.kotlin_compiler_args.is_some());
    assert!(java.java_compiler_args.is_some());
    assert!(kotlin.classpath.contains(&ClasspathItem::Compilation {
        module: "//app:pure".to_owned(),
        compilation: "main".to_owned()
    }));
    assert!(
        kotlin
            .source_filter
            .as_ref()
            .unwrap()
            .includes
            .contains(&"Mixed.kt".to_owned())
    );
    assert!(
        java.source_filter
            .as_ref()
            .unwrap()
            .includes
            .contains(&"Helper.java".to_owned())
    );
    assert!(
        !java
            .source_filter
            .as_ref()
            .unwrap()
            .includes
            .contains(&"Mixed.kt".to_owned())
    );
    let query = Command::new(&bazel)
        .current_dir(root)
        .args([
            "aquery",
            r#"mnemonic("KotlinCompile|KotlinKapt|KotlinKsp|KotlinKsp2", //...)"#,
            "--output=jsonproto",
            "--include_param_files",
        ])
        .output()
        .unwrap();
    assert!(
        query.status.success(),
        "{}",
        String::from_utf8_lossy(&query.stderr)
    );
    let graph: Value = serde_json::from_slice(&query.stdout).unwrap();
    for module in [pure, mixed] {
        let args = action_arguments(&graph, &module.id, "KotlinCompile");
        let compilation = &module.compilations[0];
        let compiler_args = compilation.kotlin_compiler_args.as_ref().unwrap();
        for (flag, option) in [
            ("--kotlin_jvm_target", "-jvm-target"),
            ("--kotlin_api_version", "-api-version"),
            ("--kotlin_language_version", "-language-version"),
        ] {
            let expected = flag_values(&args, flag);
            assert_eq!(expected.len(), 1);
            assert!(
                compiler_args
                    .windows(2)
                    .any(|pair| pair[0] == option && pair[1] == expected[0])
            );
        }
        for option in flag_values(&args, "--kotlin_passthrough_flags") {
            assert!(compiler_args.contains(option));
        }
        let jars = flag_values(&args, "--classpath");
        assert_eq!(compilation.classpath.len(), jars.len());
        for (entry, jar) in compilation.classpath.iter().zip(jars) {
            match entry {
                ClasspathItem::Archive { index } => {
                    assert!(model.jar_pool[*index].path.ends_with(jar), "{jar}");
                }
                ClasspathItem::Compilation {
                    module,
                    compilation,
                } => {
                    assert_eq!(module, "//app:pure");
                    assert_eq!(compilation, "main");
                    assert!(jar.contains("pure"));
                }
            }
        }
        for source in flag_values(&args, "--sources")
            .iter()
            .filter(|source| source.ends_with(".kt"))
        {
            let source_name = Path::new(source).file_name().unwrap().to_str().unwrap();
            assert!(
                compilation
                    .source_filter
                    .as_ref()
                    .unwrap()
                    .includes
                    .iter()
                    .any(|entry| entry.ends_with(source_name)),
                "{source}"
            );
        }
    }
    let pure_args = pure.compilations[0].kotlin_compiler_args.as_ref().unwrap();
    assert!(
        pure_args
            .iter()
            .any(|option| option.starts_with("-Xplugin="))
    );
    assert!(
        pure_args
            .iter()
            .any(|option| option.contains("annotation=OpenForTesting"))
    );
    let ksp_action = action_arguments(&graph, "//app:ksp", "KotlinKsp");
    assert_eq!(
        ksp.compiler.as_ref().unwrap().annotation_processors,
        flag_values(&ksp_action, "--processors")
    );
    let ksp_args = ksp.compilations[0].java_compiler_args.as_ref().unwrap();
    let processor_path = ksp_args
        .windows(2)
        .find(|pair| pair[0] == "-processorpath")
        .expect("KSP processor path");
    for jar in flag_values(&ksp_action, "--processorpath") {
        assert!(std::env::split_paths(&processor_path[1]).any(|path| path.ends_with(jar)));
    }
    let kapt = action_arguments(&graph, "//app:mixed", "KotlinKapt");
    assert_eq!(
        mixed.compiler.as_ref().unwrap().annotation_processors,
        flag_values(&kapt, "--processors")
    );
}
