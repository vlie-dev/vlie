// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check` on calls and imports of the functions and extensions of
//! common source sets, from the source sets that refine them and from other
//! modules.

use std::path::Path;

/// A Kotlin compilation of the module at `module`, named for its source set,
/// with `extra` fields of the project model.
fn compilation(
    root: &Path,
    module: &str,
    name: &str,
    extra: serde_json::Value,
) -> serde_json::Value {
    let mut compilation = serde_json::json!({
        "name": name,
        "target_platform": if name.starts_with("jvm") { "jvm" } else { "common" },
        "source_roots": [root.join(module).join("src").join(name).join("kotlin").to_string_lossy()],
        "scopes": [if name.ends_with("Test") { "test" } else { "compile" }]
    });
    if let (Some(fields), serde_json::Value::Object(extra)) = (compilation.as_object_mut(), extra) {
        fields.extend(extra);
    }
    compilation
}

/// A module at `path` with the compilations `compilations` and dependencies
/// on the modules `deps`.
fn module(
    id: &str,
    path: &str,
    compilations: &[serde_json::Value],
    deps: &[&str],
) -> serde_json::Value {
    let source_roots: Vec<serde_json::Value> = compilations
        .iter()
        .map(|compilation| {
            serde_json::json!({
                "path": compilation["source_roots"][0],
                "kind": if compilation["scopes"][0] == "test" { "test" } else { "source" },
                "language": "kotlin",
                "generated": false
            })
        })
        .collect();
    let module_deps: Vec<serde_json::Value> = deps
        .iter()
        .map(|dep| serde_json::json!({ "id": dep, "scope": "compile", "exported": false }))
        .collect();
    serde_json::json!({
        "id": id,
        "path": path,
        "source_roots": source_roots,
        "module_deps": module_deps,
        "compilations": compilations
    })
}

/// The code and file of each diagnostic `vlie check` reports for the files
/// `files` under `root` with the modules `modules`, which the check must read
/// as the project model: it warns of a model it can't read and falls back to
/// convention detection, which would leave the source sets untested.
fn check(
    root: &Path,
    files: &[(&str, &str)],
    modules: &[serde_json::Value],
) -> Vec<(String, String)> {
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a source file's directory"))
            .expect("source set directory");
        std::fs::write(path, text).expect("source file");
    }
    let model = serde_json::json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "module_edges_complete": true,
        "modules": modules
    });
    std::fs::create_dir_all(root.join(".vlie")).expect("model directory");
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).expect("project model");
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--format",
            "json",
            "--project",
        ])
        .arg(root)
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie binary");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("project model") && !stderr.contains("convention detection"),
        "the project model must load: {stderr}"
    );
    // Each project has an error, so a check that ran exits with 1.
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    let mut platform = Vec::new();
    let findings = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let diagnostic: serde_json::Value =
                serde_json::from_str(line).expect("a JSON diagnostic per line");
            if diagnostic["code"] == "J33062" {
                platform.push(diagnostic);
                return None;
            }
            let field = |name: &str| diagnostic[name].as_str().unwrap_or_default().to_owned();
            Some((field("code"), field("file")))
        })
        .collect();
    assert_eq!(platform.len(), 1, "{platform:?}");
    assert!(
        platform[0]["message"]
            .as_str()
            .unwrap()
            .contains("Kotlin stdlib")
    );
    findings
}

/// Whether `diagnostics` is the one unresolved call each project makes in
/// `file`, so that the check analyzed the project's files.
fn only_the_unresolved_call(diagnostics: &[(String, String)], file: &str) -> bool {
    matches!(diagnostics, [(code, path)] if code == "K06004" && path.ends_with(file))
}

/// A common file's class, function and extension, imported and called from
/// the common source set's files and from the platform source set's, bind
/// one declaration each: the platform source set reads the common file as
/// well, and a second declaration from it would make every import and call
/// of them ambiguous.
#[test]
fn a_platform_source_set_reads_each_common_declaration_once() {
    let tmp = tempfile::TempDir::new().expect("temporary project");
    let root = tmp.path();
    let app = vec![
        compilation(root, "app", "commonMain", serde_json::json!({})),
        compilation(
            root,
            "app",
            "jvmMain",
            serde_json::json!({ "kmp_depends_on": ["commonMain"] }),
        ),
    ];
    let diagnostics = check(
        root,
        &[
            (
                "app/src/commonMain/kotlin/p/Box.kt",
                "package p\n\nclass Box<T>(val value: T)\n\n\
                 fun <T> box(value: T): Box<T> = Box(value)\n\n\
                 fun <T> Box<T>.unbox(): T = value\n",
            ),
            (
                "app/src/commonMain/kotlin/p/Same.kt",
                "package p\n\nfun <T> rebox(value: T): Box<T> = box(value)\n\n\
                 fun <T> again(box: Box<T>): T = box.unbox()\n",
            ),
            (
                "app/src/commonMain/kotlin/q/Use.kt",
                "package q\n\nimport p.Box\nimport p.box\nimport p.unbox\n\n\
                 fun <T> made(value: T): Box<T> = box(value)\n\n\
                 fun <T> opened(box: Box<T>): T = box.unbox()\n",
            ),
            (
                "app/src/jvmMain/kotlin/p/Platform.kt",
                "package p\n\nfun <T> platform(value: T): T = box(value).unbox()\n\n\
                 fun broken(): Int = missing()\n",
            ),
        ],
        &[module(":app", "app", &app, &[])],
    );
    assert!(
        only_the_unresolved_call(&diagnostics, "Platform.kt"),
        "{diagnostics:#?}"
    );
}

/// A platform test source set calls a common extension on a class another
/// module declares as a subtype of the extension's receiver type: the
/// receiver type is one class in both modules and in every source set that
/// refines the common one, so the extension takes the receiver and the other
/// module's import of the type isn't ambiguous.
#[test]
fn a_common_extension_takes_a_receiver_another_module_types() {
    let tmp = tempfile::TempDir::new().expect("temporary project");
    let root = tmp.path();
    let utils = || serde_json::json!([{ "module": ":utils", "compilation": "commonMain" }]);
    let app = vec![
        compilation(root, "app", "commonMain", serde_json::json!({})),
        compilation(
            root,
            "app",
            "commonTest",
            serde_json::json!({
                "friend_compilations": ["commonMain"],
                "depends_on": ["commonMain"],
                "classpath": utils()
            }),
        ),
        compilation(
            root,
            "app",
            "jvmMain",
            serde_json::json!({ "kmp_depends_on": ["commonMain"] }),
        ),
        compilation(
            root,
            "app",
            "jvmTest",
            serde_json::json!({
                "kmp_depends_on": ["commonTest"],
                "friend_compilations": ["jvmMain"],
                "depends_on": ["jvmMain"],
                "classpath": utils()
            }),
        ),
    ];
    let utils = vec![compilation(
        root,
        "utils",
        "commonMain",
        serde_json::json!({ "classpath": [{ "module": ":app", "compilation": "commonMain" }] }),
    )];
    let diagnostics = check(
        root,
        &[
            (
                "app/src/commonMain/kotlin/p/Ctx.kt",
                "package p\n\ninterface Ctx\n\nfun Ctx.child(): Int = 1\n",
            ),
            (
                "utils/src/commonMain/kotlin/u/TestCtx.kt",
                "package u\n\nimport p.Ctx\n\nclass TestCtx : Ctx\n",
            ),
            (
                "app/src/commonTest/kotlin/p/UseTest.kt",
                "package p\n\nimport u.TestCtx\n\nfun f(): Int = TestCtx().child()\n\n\
                 fun broken(): Int = missing()\n",
            ),
        ],
        &[
            module(":app", "app", &app, &[":utils"]),
            module(":utils", "utils", &utils, &[":app"]),
        ],
    );
    assert!(
        only_the_unresolved_call(&diagnostics, "UseTest.kt"),
        "{diagnostics:#?}"
    );
}
