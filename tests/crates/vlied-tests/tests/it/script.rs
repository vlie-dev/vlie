// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script over a workspace on disk that changes while it runs.

use std::convert::Infallible;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Map;
use vlie_salsa::VlieDatabase;
use vlie_script::{Arguments, Attached, Limits, RunOutput, Script, ScriptError};
use vlie_test_mocks::QueryRecorder;
use vlied_check::Sources;
use vlied_engine::{RunSource, WorkspaceSession};
use vlied_script_commands::script::gate::Gated;
use vlied_script_commands::script::live::Revision;
use vlied_script_commands::script::{
    OpenError, ScriptCall, ScriptRun, ScriptWorkspace, finish_staged, run_on,
};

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

/// What `script` gives over the workspace at `root`, and the queries of each
/// draft its run takes from it: on a retained session, and on the revision
/// that a script workspace reads, each of which ends with the semantic gate.
fn observed_runs(root: &Path, script: &Script) -> [(RunOutput, Vec<Vec<String>>); 2] {
    let cancelled = AtomicBool::new(false);
    let call = ScriptCall {
        script,
        arguments: Arguments::Json(&Map::new()),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &cancelled,
    };
    let recorder = QueryRecorder::new(Arc::default());
    let observed =
        |db: &VlieDatabase| db.rebuild_into(VlieDatabase::with_event_hook(recorder.hook()));
    let warn = |warning: &str| panic!("{warning}");

    let mut session = WorkspaceSession::default();
    let loaded = session
        .prepare(root, None, None, None, Sources::Project, &mut { warn })
        .expect("the session loads")
        .loaded;
    loaded.db = observed(&loaded.db);
    let on_session = recorder.observe_drafts(|| {
        session
            .run_script(root, &[], call, &mut { warn }, &mut |source| {
                assert_eq!(source, RunSource::WarmSession);
            })
            .expect("the session runs the script")
    });

    let opened = open(root);
    let settings = opened.check_settings();
    let revision = opened.revision();
    let db = observed(&revision.db);
    let revision = Revision {
        config: db.diagnostics_config().expect("a loaded configuration"),
        db,
        ..revision
    };
    let on_revision = recorder.observe_drafts(|| {
        let limits = Limits {
            ticks: 1_000_000_000,
            ..Limits::default()
        };
        let started = Instant::now();
        let Ok(ScriptRun {
            mut output,
            prepared,
            trial,
            ..
        }) = run_on(settings, limits, call, &mut || {
            Ok::<_, Infallible>(revision.clone())
        });
        let workspace = Gated {
            db: &revision.db,
            vfs: &revision.vfs,
            layout: &revision.layout,
        };
        let budget = (started, limits);
        finish_staged(settings, script, &mut output, prepared, &cancelled, |tx| {
            settings.gate_delta(&workspace, tx, trial, budget, || false)
        });
        output
    });
    [on_session, on_revision]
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
    let (entered, wait_entered) = std::sync::mpsc::channel();
    use tracing_subscriber::layer::Context;
    use tracing_subscriber::prelude::*;

    struct DiagnosticEntry(parking_lot::Mutex<Option<std::sync::mpsc::Sender<()>>>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for DiagnosticEntry {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            if event.metadata().target() == "vlied_script_commands::diagnostics"
                && let Some(entered) = self.0.lock().take()
            {
                let _ = entered.send(());
            }
        }
    }

    let subscriber = tracing_subscriber::registry()
        .with(DiagnosticEntry(parking_lot::Mutex::new(Some(entered))));
    let output = std::thread::scope(|scope| {
        let cancel = &cancelled;
        scope.spawn(move || {
            wait_entered.recv_timeout(Duration::from_secs(60)).unwrap();
            cancel.store(true, Ordering::Release);
        });
        tracing::subscriber::with_default(subscriber, || run(&loaded, endless, &cancelled))
    });
    assert_eq!(output.result, Err(ScriptError::Cancelled));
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
        Err(OpenError::Load(vlied_check::CheckError::Analysis(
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

/// The writer checks the exact snapshot the preview and semantic gate read,
/// even if an external process changes the disk before the write turn ends.
#[test]
fn transform_refuses_disk_changes_after_preview() {
    use vlie_workspace_writes::write::WriteOptions;
    use vlied_edit_commands::transaction::{
        render_unified_diff, to_write_batch_with_reader, write_batch,
    };
    use vlied_script_commands::script::ScriptCall;

    let root = workspace();
    let java = root.path().join("p/A.java");
    let kotlin = root.path().join("p/B.kt");
    let original = "package p;\nclass Old {}\n";
    let changed = "package p;\nclass Old {} // external edit\n";
    let kt = "package p\nclass B\n";
    std::fs::write(&kotlin, kt).unwrap();
    let loaded = open(root.path());
    let script = Script::text(
        "inline",
        "ctx.edits.rename(ctx.find('p.Old').items[0], 'New')\nctx.edits.rename(ctx.find('p.B').items[0], 'NewB')\nctx.edits",
    );
    let cancelled = AtomicBool::new(false);
    let result = loaded.run_with_transaction(
        ScriptCall {
            script: &script,
            arguments: Arguments::Json(&Map::new()),
            ticks: None,
            attached: Attached::Nothing,
            cancelled: &cancelled,
        },
        |db, vfs, tx, _| {
            let diff = render_unified_diff(db, tx, Some(root.path())).unwrap();
            assert!(diff.contains("A.java") && diff.contains("B.kt"), "{diff}");
            assert_eq!(std::fs::read_to_string(&java).unwrap(), original);
            std::fs::write(&java, changed).unwrap();
            let batch = to_write_batch_with_reader(db, tx, &vfs.disk_reader()).unwrap();
            let error = write_batch(
                root.path(),
                &batch,
                &WriteOptions {
                    allow_dirty: true,
                    ..WriteOptions::default()
                },
            )
            .unwrap_err();
            assert!(
                matches!(
                    error,
                    vlie_workspace_writes::write::WriteError::HashMismatch { .. }
                ),
                "{error}"
            );
            Err(ScriptError::Raised(error.to_string()))
        },
    );
    assert!(result.result.is_err());
    assert_eq!(std::fs::read_to_string(&java).unwrap(), changed);
    assert_eq!(std::fs::read_to_string(&kotlin).unwrap(), kt);
}

/// REQ-6221: staging on an owned workspace honors the explicit verification
/// mode. The transform gate must not revalidate a finished transaction.
#[test]
fn staging_uses_its_selected_verification_on_an_owned_workspace() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let root = workspace();
    let path = root.path().join("p/A.java");
    let source = std::fs::read_to_string(&path).unwrap();
    let end = source.rfind('}').unwrap();
    let loaded = open(root.path());
    let preview = |code: &str, verify| {
        let script = Script::text("inline", code).with_evaluation(EvalMode::DryRun, verify);
        loaded
            .run(
                &script,
                Arguments::Json(&Map::new()),
                None,
                Attached::Nothing,
                &AtomicBool::new(false),
            )
            .result
    };
    let invalid = format!("tx.delete('p/A.java', {end}, {})", end + 1);
    assert!(preview(&invalid, Verify::ParseOk).is_err());
    let report = preview(&invalid, Verify::None)
        .unwrap()
        .transaction_report
        .unwrap();
    assert_eq!(report.status, "dry_run");

    let semantic = format!("tx.insert('p/A.java', {end}, 'int bad = \"\";')");
    let report = preview(&semantic, Verify::ParseOk)
        .unwrap()
        .transaction_report
        .unwrap();
    assert_eq!(report.status, "dry_run");
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

/// How many of `queries` type a file.
fn type_queries(queries: &[String]) -> usize {
    queries
        .iter()
        .filter(|query| query.contains("type_diagnostics("))
        .count()
}

/// REQ-6221: repeated trial reads and the final diagnostic delta need only
/// one isolated source revision, including when a transaction creates a file.
#[test]
fn staged_reads_and_final_delta_share_one_draft() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let root = workspace();
    let path = root.path().join("p/A.java");
    let source = std::fs::read_to_string(&path).unwrap();
    let end = source.rfind('}').unwrap();
    for (edit, checked) in [
        (
            format!("tx.insert('p/A.java', {end}, 'int n = 1;')"),
            "p/A.java",
        ),
        (
            "tx.create_file('p/New.java', 'package p; class New {}')".to_owned(),
            "p/New.java",
        ),
    ] {
        let script = Script::text(
            "inline",
            format!(
                "before = [d.code for d in tx.check(['p/A.java']).items]\n\
             {edit}\n\
             first = [d.code for d in tx.check(['{checked}']).items]\n\
             second = [d.code for d in tx.check(['{checked}']).items]\n\
             [before, first, second]",
            ),
        )
        .with_evaluation(EvalMode::DryRun, Verify::NoNewErrors);
        for (output, drafts) in observed_runs(root.path(), &script) {
            let result = output.result.unwrap();
            let codes: Vec<Vec<String>> = serde_json::from_str(&result.text).unwrap();
            assert_eq!(codes.len(), 3);
            assert_eq!(codes[1], codes[0], "{edit}");
            assert_eq!(codes[2], codes[1], "{edit}");
            let report = result.transaction_report.unwrap();
            assert_eq!(report.status, "dry_run");
            assert!(report.diagnostics_delta.unwrap().introduced.is_empty());
            assert_eq!(drafts.len(), 1, "{edit}");
            assert_eq!(type_queries(&drafts[0]), 1, "{edit}");
        }
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    assert!(!root.path().join("p/New.java").exists());
}

/// A valid transaction with no effective source changes reads the base
/// revision, including when the script asks for staged diagnostics.
#[test]
fn empty_or_unchanged_staging_never_allocates_a_draft() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let root = workspace();
    let source = std::fs::read_to_string(root.path().join("p/A.java")).unwrap();
    let start = source.find("Old").unwrap();
    for code in [
        "after = [d.code for d in tx.check(['p/A.java']).items]".to_owned(),
        format!(
            "tx.replace('p/A.java', {start}, {}, 'Old')\nafter = [d.code for d in tx.check().items]",
            start + 3
        ),
    ] {
        let script = Script::text(
            "inline",
            format!(
                "before = [d.code for d in tx.check(['p/A.java']).items]\n{code}\n[before, after]",
            ),
        )
        .with_evaluation(EvalMode::DryRun, Verify::NoNewErrors);
        for (output, drafts) in observed_runs(root.path(), &script) {
            let text = output.result.unwrap().text;
            let codes: Vec<Vec<String>> = serde_json::from_str(&text).unwrap();
            assert_eq!(codes.len(), 2);
            assert_eq!(codes[1], codes[0], "{code}");
            assert!(drafts.is_empty(), "{code}");
        }
    }
}

/// Explicit overlays equal to the staged text read the existing trial.
/// Repeated overlays of a different text share their own independent trial.
#[test]
fn staged_explicit_overlays_reuse_equal_source_states() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let root = workspace();
    let source = std::fs::read_to_string(root.path().join("p/A.java")).unwrap();
    let end = source.rfind('}').unwrap();
    let staged = source.replace("{}", "{int n = 1;}");
    let overlay = source.replace("{}", "{int n = 2;}");
    let code = format!(
        "before = [d.code for d in workspace.diagnostics(['p/A.java']).items]\n\
         tx.insert('p/A.java', {end}, 'int n = 1;')\n\
         a = workspace.diagnostics(['p/A.java'], overlays = [{{'path': 'p/A.java', 'text': {staged:?}}}]).items\n\
         b = workspace.diagnostics(['p/A.java'], overlays = [{{'path': 'p/A.java', 'text': {overlay:?}}}]).items\n\
         c = workspace.diagnostics(['p/A.java'], overlays = [{{'path': 'p/A.java', 'text': {overlay:?}}}]).items\n\
         [before, [d.code for d in a], [d.code for d in b], [d.code for d in c]]",
    );
    let script =
        Script::text("inline", code).with_evaluation(EvalMode::DryRun, Verify::NoNewErrors);
    for (output, drafts) in observed_runs(root.path(), &script) {
        let result = output.result.unwrap();
        let codes: Vec<Vec<String>> = serde_json::from_str(&result.text).unwrap();
        assert_eq!(codes.len(), 4);
        for after in &codes[1..] {
            assert_eq!(*after, codes[0]);
        }
        assert_eq!(result.transaction_report.unwrap().status, "dry_run");
        assert_eq!(drafts.len(), 2);
        for queries in drafts {
            assert_eq!(type_queries(&queries), 1);
        }
    }
    assert_eq!(
        std::fs::read_to_string(root.path().join("p/A.java")).unwrap(),
        source
    );
}

/// Logical paths also round-trip through the owned workspace's staged resource
/// operations, including targets that do not yet exist on disk.
#[test]
fn staging_resource_operations_resolve_native_paths() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let root = workspace();
    let kotlin = root.path().join("p/B.kt");
    std::fs::write(&kotlin, "package p\nclass B\n").unwrap();
    let loaded = open(root.path());
    let script = Script::text(
        "inline",
        "tx.rename_file('p/A.java', 'p/Renamed.java', update_references = False)\ntx.create_file('p/New.kt', 'package p\\nclass New\\n')\ntx.delete_file('p/B.kt')",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let output = loaded.run(
        &script,
        Arguments::Json(&Map::new()),
        None,
        Attached::Nothing,
        &AtomicBool::new(false),
    );
    let report = output.result.unwrap().transaction_report.unwrap();
    assert_eq!(report.status, "dry_run");
    assert_eq!(report.files_changed, 3);
    for name in ["A.java", "Renamed.java", "B.kt", "New.kt"] {
        assert!(report.diff.contains(name), "{}", report.diff);
    }
    assert!(root.path().join("p/A.java").is_file());
    assert!(kotlin.is_file());
    assert!(!root.path().join("p/Renamed.java").exists());
    assert!(!root.path().join("p/New.kt").exists());
}

/// A staged resource keeps its FileId across reads of the owned workspace.
#[test]
fn staged_resource_handles_resolve_in_later_turns() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let root = workspace();
    let loaded = open(root.path());
    let script = Script::text(
        "inline",
        "tx.rename_file('p/A.java', 'Renamed.java', update_references = False)\ntx.create_file('p/New.java', 'package p; class New {}')\ntx.create_file('p/More.kt', 'package p\\nclass More\\n')\nfound = [ws.file('p/Renamed.java').declarations()[0], ws.find('New').items[0], ws.file('p/More.kt').declarations()[0]]\n[d.name for d in found]",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = loaded
        .run(
            &script,
            Arguments::Json(&Map::new()),
            None,
            Attached::Nothing,
            &AtomicBool::new(false),
        )
        .result
        .unwrap();
    assert_eq!(result.text, r#"["Old","New","More"]"#);
    assert!(root.path().join("p/A.java").is_file());
    for name in ["Renamed.java", "New.java", "More.kt"] {
        assert!(!root.path().join("p").join(name).exists());
    }
}
