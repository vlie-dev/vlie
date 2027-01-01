// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;

use std::path::PathBuf;
use vlied_check::check::*;
use vlied_engine::{run_check_scoped};
use vlied_check::{Session};
use vlied_script_commands::{script};
use vlied_tests::gate_class;

#[test]
fn scoped_class_file_and_sibling_checks_respect_working_set() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("core/src/main/java/core")).unwrap();
    std::fs::create_dir_all(root.join("web/src/main/java/web")).unwrap();
    std::fs::write(root.join("core/pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("web/pom.xml"), "<project/>").unwrap();
    std::fs::write(
        root.join("core/src/main/java/core/UseCore.java"),
        "package core;\nimport com.example.Gate;\nclass UseCore { Gate gate; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("web/src/main/java/web/UseWeb.java"),
        "package web;\nimport com.example.Gate;\nclass UseWeb { Gate gate; }\n",
    )
    .unwrap();

    let classes = root.join("deps/classes");
    std::fs::create_dir_all(classes.join("com/example")).unwrap();
    std::fs::write(classes.join("com/example/Gate.class"), gate_class(70)).unwrap();

    let home = root.join("jdk-25");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("release"), "JAVA_VERSION=\"25\"\n").unwrap();

    let write_model = |working_set: &[&str]| {
        let dep = serde_json::json!({
            "id": "gate", "group": "g", "artifact": "gate", "version": "1",
            "path": classes.to_string_lossy(), "scope": "compile"
        });
        let module = |id: &str, dir: &str, bad_enc: &str| {
            serde_json::json!({
                "id": id,
                "path": dir,
                "source_roots": [{"path": format!("{dir}/src/main/java"), "kind": "source", "language": "java"}],
                "dependencies": [dep],
                "compiler": {"java_compiler_args": ["-encoding", bad_enc]},
                "compilations": [{
                    "name": "main",
                    "source_roots": [format!("{dir}/src/main/java")],
                    "scopes": ["compile"],
                    "java_source": 17,
                    "java_home": home.to_string_lossy()
                }]
            })
        };
        let model = serde_json::json!({
            "version": 2,
            "build_system": "maven",
            "working_set": working_set,
            "modules": [
                module(":core", "core", "BAD_CORE"),
                module(":web", "web", "BAD_WEB"),
            ]
        });
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    };

    // 1. Scoped working set `:core`: only `:core`'s class-file finding reports.
    write_model(&[":core"]);
    let scoped =
        run_check_scoped(root, None, Some(1), None, None, Measure::default(), |_| {}).unwrap();
    let cf_paths: Vec<PathBuf> = scoped
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion)
        .map(|d| d.path.clone())
        .collect();
    assert_eq!(cf_paths, vec![PathBuf::from("core/pom.xml")]);

    // 2. Explicit `--file` on excluded `:web` does not widen compilation/class-file scope.
    let web_java = root.join("web/src/main/java/web/UseWeb.java");
    let file_scoped = run_check_scoped(
        root,
        None,
        Some(1),
        Some(&web_java),
        None,
        Measure::default(),
        |_| {},
    )
    .unwrap();
    assert!(
        !file_scoped
            .diagnostics
            .iter()
            .any(|d| d.path.ends_with("web/pom.xml")),
        "excluded :web descriptor must not report under --file"
    );

    // 3. Sibling `Session::diagnostics` scopes class-file and option findings.
    let session = Session::open(root, None, Some(1), |_| {}).unwrap();
    let session_diags = session.diagnostics(session.files()).unwrap();
    assert!(session_diags.iter().any(|d| d.diagnostic.kind
        == DiagnosticKind::ClassFileBigMajorVersion
        && d.path.ends_with("core/pom.xml")));
    assert!(
        !session_diags
            .iter()
            .any(|d| d.path.ends_with("web/pom.xml")),
        "Session::diagnostics must exclude :web descriptor"
    );

    // 4. Sibling Starlark `workspace.diagnostics()` and staged overlay checks.
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let script_ws = script::ScriptWorkspace::open(root, None, &[], &cancelled, |_| {}).unwrap();
    let out = script_ws
        .run(
            &vlie_script::Script::text("diag", "workspace.diagnostics()"),
            vlie_script::Arguments::Text(&[]),
            None,
            vlie_script::Attached::Diagnostics,
            &cancelled,
        )
        .result
        .unwrap();
    assert!(out.text.contains("BAD_CORE"), "{}", out.text);
    assert!(!out.text.contains("BAD_WEB"), "{}", out.text);

    let overlay_out = script_ws
        .run(
            &vlie_script::Script::text(
                "overlay",
                r#"workspace.diagnostics(overlays=[{"path": "web/src/main/java/web/UseWeb.java", "text": "package web;\nimport com.example.Gate;\nclass UseWeb { Gate gate; int x; }\n"}])"#,
            ),
            vlie_script::Arguments::Text(&[]),
            None,
            vlie_script::Attached::Diagnostics,
            &cancelled,
        )
        .result
        .unwrap();
    assert!(
        overlay_out.text.contains("BAD_CORE"),
        "{}",
        overlay_out.text
    );
    assert!(
        !overlay_out.text.contains("BAD_WEB"),
        "{}",
        overlay_out.text
    );

    // 5. Unrestricted control: both `:core` and `:web` class-file findings report.
    write_model(&[]);
    let unrestricted =
        run_check_scoped(root, None, Some(1), None, None, Measure::default(), |_| {}).unwrap();
    let mut all_cf: Vec<PathBuf> = unrestricted
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion)
        .map(|d| d.path.clone())
        .collect();
    all_cf.sort();
    assert_eq!(
        all_cf,
        vec![PathBuf::from("core/pom.xml"), PathBuf::from("web/pom.xml"),]
    );
}
