// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script over a workspace on disk that changes while it runs.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Map;
use vlie_script::{Arguments, Attached, RunOutput, Script, ScriptError};
use vlied::script::{OpenError, ScriptWorkspace};

/// Loops until the workspace has the type `New`, which it has only after an
/// edit. A run that kept its first state would end at the deadline.
const WAITS_FOR_NEW: &str = "def run():
    for _ in range(1000000000):
        if workspace.find('p.New').total:
            return [d.target for f in workspace.files().items for d in f.declarations()]
run()";

fn workspace() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("creates a directory");
    std::fs::create_dir(root.path().join("p")).expect("creates the package");
    std::fs::write(root.path().join("p/A.java"), "package p;\nclass Old {}\n")
        .expect("writes the class");
    std::fs::write(
        root.path().join(".vlie.toml"),
        "[starlark]\nscript_ticks = 1000000000\n",
    )
    .expect("writes the settings");
    root
}

fn open(root: &Path) -> ScriptWorkspace {
    ScriptWorkspace::open(root, None, &[], &AtomicBool::new(false), |warning| {
        panic!("{warning}")
    })
    .expect("the workspace loads")
}

fn run(workspace: &ScriptWorkspace, code: &str, cancelled: &AtomicBool) -> RunOutput {
    workspace.run(
        &Script::text("inline", code),
        Arguments::Json(&Map::new()),
        None,
        Attached::Nothing,
        cancelled,
    )
}

/// REQ-0665: an edit on disk during the run starts it again, on a state that
/// holds the whole edit and nothing of the one before.
#[test]
fn an_edit_on_disk_restarts_the_run_on_the_new_state() {
    let root = workspace();
    let loaded = open(root.path());
    let output = std::thread::scope(|scope| {
        scope.spawn(|| {
            // The run is in its loop by then, and an edit that comes before
            // it gives the same answer.
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(
                root.path().join("p/A.java"),
                "package p;\nclass New { int bad = \"\"; }\n",
            )
            .unwrap();
        });
        run(&loaded, WAITS_FOR_NEW, &AtomicBool::new(false))
    });
    assert_eq!(output.result.unwrap().text, r#"["p.New","p.New#bad"]"#);
    // The diagnostics read the files of the same state.
    let next = run(
        &loaded,
        "[len(workspace.file('p/A.java').diagnostics()), workspace.find('p.Old').total]",
        &AtomicBool::new(false),
    );
    assert_eq!(next.result.unwrap().text, "[1,0]");
}

/// REQ-0788: a cancelled run ends inside the parallel analysis, and the same
/// workspace answers the next one.
#[test]
fn a_run_cancelled_during_its_diagnostics_leaves_the_workspace_usable() {
    let root = workspace();
    for file in 0..60 {
        let mut text = format!("package p;\nclass F{file} {{\n");
        for method in 0..60 {
            writeln!(
                text,
                "    int m{method}(int a) {{ int b = \"\"; return b > 3 ? m{method}(b) : a; }}"
            )
            .unwrap();
        }
        text.push_str("}\n");
        std::fs::write(root.path().join(format!("p/F{file}.java")), text).unwrap();
    }
    let loaded = open(root.path());
    let cancelled = AtomicBool::new(false);
    let endless = "def run():\n    for _ in range(1000000000): workspace.diagnostics()\nrun()";
    let (output, took) = std::thread::scope(|scope| {
        let requested = scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            cancelled.store(true, Ordering::Release);
            Instant::now()
        });
        let output = run(&loaded, endless, &cancelled);
        let ended = Instant::now();
        (output, ended.duration_since(requested.join().unwrap()))
    });
    assert_eq!(output.result, Err(ScriptError::Cancelled));
    assert!(took < Duration::from_secs(10), "{took:?}");
    let next = run(
        &loaded,
        "len([d for d in workspace.diagnostics(limit = 10000).items if d.file.startswith('p/')])",
        &AtomicBool::new(false),
    );
    assert_eq!(next.result.unwrap().text, "3600");
}

/// REQ-0788: a request that arrives before the run ends the load.
#[test]
fn a_cancelled_load_gives_no_workspace() {
    let root = workspace();
    let opened = ScriptWorkspace::open(root.path(), None, &[], &AtomicBool::new(true), |_| {});
    assert!(matches!(
        opened.map(|_| ()),
        Err(OpenError::Load(vlied::CheckError::Analysis(
            vlie_analysis::DriverError::Cancelled
        )))
    ));
}

#[test]
fn transform_semantic_gate_refuses_dependent_errors_and_restores_workspace() {
    let root = workspace();
    // Missing-name diagnostics require a complete project model.
    std::fs::create_dir(root.path().join(".vlie")).unwrap();
    std::fs::write(
        root.path().join(".vlie/project.json"),
        r#"{"version": 2, "modules": [{"id": ":app", "path": ".",
            "source_roots": [{"path": "p", "kind": "source", "language": "java"}],
            "dependencies": []}]}"#,
    )
    .unwrap();
    std::fs::write(
        root.path().join("p/A.java"),
        "package p; public class A { public static int value() { return 1; } }",
    )
    .unwrap();
    std::fs::write(
        root.path().join("p/B.java"),
        "package p; class B { int use() { return A.value(); } }",
    )
    .unwrap();
    std::fs::write(
        root.path().join("p/C.kt"),
        "package p\nfun use() = A.value()\n",
    )
    .unwrap();
    let loaded = open(root.path());
    let error = run(
        &loaded,
        "ctx.edits.replace(ctx.find('p.A#value').items[0].location, 'gone')\nctx.edits",
        &AtomicBool::new(false),
    )
    .result
    .unwrap_err()
    .to_string();
    assert!(error.contains("B.java"), "{error}");
    assert!(error.contains("C.kt"), "{error}");
    assert!(error.contains("value"), "{error}");
    let clean = run(
        &loaded,
        "ctx.edits.rename(ctx.find('p.A#value').items[0], 'gone')\nctx.edits",
        &AtomicBool::new(false),
    );
    assert!(clean.result.unwrap().transaction.is_some());
    assert_eq!(
        std::fs::read_to_string(root.path().join("p/A.java")).unwrap(),
        "package p; public class A { public static int value() { return 1; } }"
    );
}
