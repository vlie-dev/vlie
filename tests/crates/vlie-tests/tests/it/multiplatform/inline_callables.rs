// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Platform-view resolution of inline callables from distinct archive copies.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Compile a single Kotlin source file into a JVM jar using `kotlinc`.
fn compile_kotlin_jar(dir: &Path, name: &str, source: &str) -> Option<PathBuf> {
    let has_kotlinc = std::process::Command::new("kotlinc")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success());
    if vlie_fixtures::testing::lacks("kotlinc", has_kotlinc) {
        return None;
    }
    let src = dir.join(format!("{name}.kt"));
    let jar = dir.join(format!("{name}.jar"));
    std::fs::write(&src, source).unwrap();
    let status = std::process::Command::new("kotlinc")
        .arg("-d")
        .arg(&jar)
        .arg(&src)
        .status()
        .expect("invoke kotlinc");
    assert!(status.success(), "kotlinc failed for {name}: {status}");
    Some(jar)
}

/// Build a `javaMain` + `jvmMain` + `androidMain` project where `javaMain`
/// reads one archive copy of `lib.LoopsKt` and the refining JVM/Android
/// compilations read a second copy whose members sit at different indices.
struct DistinctArchiveProject {
    dir: tempfile::TempDir,
    _libs_dir: tempfile::TempDir,
}

fn distinct_archive_project(source: &str) -> Option<DistinctArchiveProject> {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("kotlin-stdlib", false);
        return None;
    };
    let dir = tempfile::tempdir().unwrap();
    let libs_dir = tempfile::tempdir().unwrap();
    let libs = libs_dir.path();

    let common_jar = compile_kotlin_jar(
        libs,
        "LoopsCommon",
        "@file:JvmName(\"LoopsKt\")\n\
         package lib\n\n\
         fun pad0() {}\n\
         fun pad1() {}\n\
         inline fun <T> List<T>.eachItem(action: (T) -> Unit) {\n    \
             for (item in this) action(item)\n\
         }\n\
         fun <T> List<T>.eachPlain(action: (T) -> Unit) {\n    \
             for (item in this) action(item)\n\
         }\n\
         inline fun <T> List<T>.eachCross(crossinline action: (T) -> Unit) {\n    \
             for (item in this) action(item)\n\
         }\n",
    )?;
    let platform_jar = compile_kotlin_jar(
        libs,
        "LoopsPlatform",
        "@file:JvmName(\"LoopsKt\")\n\
         package lib\n\n\
         inline fun <T> List<T>.eachItem(action: (T) -> Unit) {\n    \
             for (item in this) action(item)\n\
         }\n\
         fun <T> List<T>.eachPlain(action: (T) -> Unit) {\n    \
             for (item in this) action(item)\n\
         }\n\
         inline fun <T> List<T>.eachCross(crossinline action: (T) -> Unit) {\n    \
             for (item in this) action(item)\n\
         }\n\
         fun extra0() {}\n\
         fun extra1() {}\n",
    )?;

    let src_dir = dir.path().join("src/javaMain/kotlin");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::write(src_dir.join("FirstPrefix.kt"), source).unwrap();
    std::fs::create_dir_all(dir.path().join("src/jvmMain/kotlin")).unwrap();
    std::fs::create_dir_all(dir.path().join("src/androidMain/kotlin")).unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();

    let model = json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "module_edges_complete": true,
        "jar_pool": [
            {
                "id": "org.jetbrains.kotlin:kotlin-stdlib:test",
                "group": "org.jetbrains.kotlin",
                "artifact": "kotlin-stdlib",
                "version": "test",
                "path": stdlib.to_string_lossy(),
                "scope": "compile"
            },
            {
                "id": "fixture:loops-common:1.0",
                "group": "fixture",
                "artifact": "loops-common",
                "version": "1.0",
                "path": common_jar.to_string_lossy(),
                "scope": "compile"
            },
            {
                "id": "fixture:loops-platform:1.0",
                "group": "fixture",
                "artifact": "loops-platform",
                "version": "1.0",
                "path": platform_jar.to_string_lossy(),
                "scope": "compile"
            }
        ],
        "modules": [{
            "id": "app",
            "source_roots": [
                { "path": "src/javaMain/kotlin", "kind": "source", "language": "kotlin" },
                { "path": "src/jvmMain/kotlin", "kind": "source", "language": "kotlin" },
                { "path": "src/androidMain/kotlin", "kind": "source", "language": "kotlin" }
            ],
            "dependency_refs": [
                { "ref": 0, "scope": "javaMain" },
                { "ref": 1, "scope": "javaMain" },
                { "ref": 0, "scope": "jvmMain" },
                { "ref": 2, "scope": "jvmMain" },
                { "ref": 0, "scope": "androidMain" },
                { "ref": 2, "scope": "androidMain" }
            ],
            "compilations": [
                {
                    "name": "javaMain",
                    "target_platform": "common",
                    "source_roots": ["src/javaMain/kotlin"],
                    "scopes": ["javaMain"],
                    "kmp_depends_on": [],
                    "classpath": [{ "ref": 0 }, { "ref": 1 }]
                },
                {
                    "name": "jvmMain",
                    "target_platform": "jvm",
                    "source_roots": ["src/jvmMain/kotlin"],
                    "scopes": ["jvmMain"],
                    "kmp_depends_on": ["javaMain"],
                    "classpath": [{ "ref": 0 }, { "ref": 2 }]
                },
                {
                    "name": "androidMain",
                    "target_platform": "android",
                    "source_roots": ["src/androidMain/kotlin"],
                    "scopes": ["androidMain"],
                    "kmp_depends_on": ["javaMain"],
                    "classpath": [{ "ref": 0 }, { "ref": 2 }]
                }
            ],
            "module_deps": []
        }]
    });
    std::fs::write(dir.path().join(".vlie/project.json"), model.to_string()).unwrap();

    Some(DistinctArchiveProject {
        dir,
        _libs_dir: libs_dir,
    })
}

fn check_all_views(root: &Path) -> Vec<(String, String)> {
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--quiet",
            "--format",
            "json",
            "--project",
        ])
        .arg(root)
        .env("VLIE_STORE", "0")
        .env("XDG_CACHE_HOME", root.join(".cache"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    let mut found: Vec<(String, String)> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let d: Value = serde_json::from_str(line).unwrap();
            let file = d["file"].as_str().unwrap();
            let line_no = d["range"]["start"]["line"].as_u64().unwrap();
            let code = d["code"].as_str().unwrap();
            let message = d["message"].as_str().unwrap().to_owned();
            (format!("{file}:{line_no} {code}"), message)
        })
        .collect();
    found.sort();
    found
}

/// Body of `multiplatform::a_platform_view_resolves_inline_callable_for_non_local_return`.
pub(super) fn run_non_local_return_check() {
    let source = "\
import lib.eachCross
import lib.eachItem
import lib.eachPlain

fun String.firstPrefix(prefixes: List<String>): String {
    prefixes.eachItem { prefix ->
        if (startsWith(prefix)) return prefix
    }
    return this
}

fun String.stdlibPrefix(prefixes: List<String>): String {
    prefixes.forEach { prefix ->
        if (startsWith(prefix)) return prefix
    }
    return this
}

fun String.plainPrefix(prefixes: List<String>): String {
    prefixes.eachPlain { prefix ->
        if (startsWith(prefix)) return prefix
    }
    return this
}

fun String.crossPrefix(prefixes: List<String>): String {
    prefixes.eachCross { prefix ->
        if (startsWith(prefix)) return prefix
    }
    return this
}
";
    let Some(project) = distinct_archive_project(source) else {
        return;
    };
    let found = check_all_views(project.dir.path());

    // Only `plainPrefix` (line 20) and `crossPrefix` (line 27) should emit
    // K19009, and both must fire in every view (no `[only in ...]` tag).
    let sites: Vec<&str> = found.iter().map(|(site, _)| site.as_str()).collect();
    assert_eq!(
        sites,
        [
            "src/javaMain/kotlin/FirstPrefix.kt:20 K19009",
            "src/javaMain/kotlin/FirstPrefix.kt:27 K19009",
        ],
        "unexpected diagnostics: {found:?}"
    );
    for (site, message) in &found {
        assert!(
            !message.contains("[only in"),
            "expected {site} in every view, got: {message}"
        );
    }
}

/// A platform view (`jvmMain`, `androidMain`) refining a shared source set
/// (`javaMain`) also resolves inline callables from its own archive copy for
/// non-local `break` and `continue` (and loop-exit smart casts): inline
/// lambdas stay clean while non-inline and `crossinline` lambdas keep
/// `K19010`/`K19011` in every view.
#[test]
fn a_platform_view_resolves_inline_callable_for_non_local_loop_jump() {
    let source = "\
import lib.eachCross
import lib.eachItem
import lib.eachPlain

fun inlineLoopJump(prefixes: List<String>): Int {
    var matched: String? = null
    while (true) {
        prefixes.eachItem { prefix ->
            if (prefix.isEmpty()) continue
            matched = prefix
            break
        }
        return 0
    }
    return matched.length
}

fun plainLoopJump(prefixes: List<String>) {
    while (true) {
        prefixes.eachPlain { prefix ->
            if (prefix.isEmpty()) continue
            break
        }
    }
}

fun crossLoopJump(prefixes: List<String>) {
    while (true) {
        prefixes.eachCross { prefix ->
            if (prefix.isEmpty()) continue
            break
        }
    }
}
";
    let Some(project) = distinct_archive_project(source) else {
        return;
    };
    let found = check_all_views(project.dir.path());

    // `inlineLoopJump` stays clean (including smart-casting `matched` after
    // the inline `break`), while `plainLoopJump` and `crossLoopJump` report
    // K19011 on `continue` and K19010 on `break` in every view.
    let sites: Vec<&str> = found.iter().map(|(site, _)| site.as_str()).collect();
    assert_eq!(
        sites,
        [
            "src/javaMain/kotlin/FirstPrefix.kt:20 K19011",
            "src/javaMain/kotlin/FirstPrefix.kt:21 K19010",
            "src/javaMain/kotlin/FirstPrefix.kt:29 K19011",
            "src/javaMain/kotlin/FirstPrefix.kt:30 K19010",
        ],
        "unexpected diagnostics: {found:?}"
    );
    for (site, message) in &found {
        assert!(
            !message.contains("[only in"),
            "expected {site} in every view, got: {message}"
        );
    }
}
