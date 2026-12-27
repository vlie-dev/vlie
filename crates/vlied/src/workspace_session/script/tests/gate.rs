// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic gate of a transform on the workspaces the daemon retains.

use std::fmt::Write as _;
use std::sync::Barrier;

use vlie::cli::OutputFormat;
use vlie_common::evaluation::{EvalMode, Verify};

use super::*;
use crate::workspace_session::editor::{Restarts, next_wave};
use crate::{CheckError, CheckReporting, CheckRequest, CheckScope, Measure, QueryError};

const A: &str = "package p; public class A { public static int value() { return 1; } }";

/// Renames a method in its declaration alone.
const BREAKS: &str =
    "ctx.edits.replace(ctx.find('p.A#value').items[0].location, 'gone')\nctx.edits";

/// Renames it everywhere.
const RENAMES: &str = "ctx.edits.rename(ctx.find('p.A#value').items[0], 'gone')\nctx.edits";

/// A Java class that a Java and a Kotlin file use.
fn project() -> (tempfile::TempDir, PathBuf) {
    let (dir, root, file) = folder();
    std::fs::remove_file(file).unwrap();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    // An unknown name is an error only in a complete project model.
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 2, "modules": [{"id": ":app", "path": ".",
            "source_roots": [{"path": "p", "kind": "source", "language": "java"}],
            "dependencies": []}]}"#,
    )
    .unwrap();
    for (name, text) in [
        ("A.java", A),
        (
            "B.java",
            "package p; class B { int use() { return A.value(); } }",
        ),
        ("C.kt", "package p\nfun use() = A.value()\n"),
    ] {
        std::fs::write(root.join("p").join(name), text).unwrap();
    }
    (dir, root)
}

/// The result refuses the edits for the errors in both dependents.
fn assert_refused(output: &RunOutput) {
    let Err(ScriptError::Raised(error)) = &output.result else {
        panic!("the gate admitted the edits: {output:?}");
    };
    assert!(error.contains("B.java"), "{error}");
    assert!(error.contains("C.kt"), "{error}");
}

/// REQ-0643: the gate of a transform on an editor's workspace refuses a new
/// error in a Java and in a Kotlin dependent. Its turns leave the editor's
/// revision, so the next script reads the same warm state.
#[test]
fn a_transform_on_an_editors_workspace_is_gated() {
    let (_dir, root) = project();
    let editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let mut sources = Vec::new();
    let refused = run(
        &editor.endpoint,
        &root,
        TextSource::Overlay,
        BREAKS,
        &mut |source| sources.push(source),
    )
    .unwrap();
    assert_refused(&refused.output);
    assert_eq!(sources, [RunSource::Editor]);
    editor.has_applied(&root, &root.join("p/A.java"), A);
    let admitted = run(
        &editor.endpoint,
        &root,
        TextSource::Overlay,
        RENAMES,
        &mut |_| {},
    )
    .unwrap();
    assert!(admitted.output.result.unwrap().transaction.is_some());
    editor.has_applied(&root, &root.join("p/A.java"), A);
}

/// The gate of a script that read a copy of the editor's workspace runs on
/// that copy, for an edit during the run and for the text on disk.
#[test]
fn a_transform_on_a_copy_is_gated_on_the_copy() {
    let (_dir, root) = project();
    let a = root.join("p/A.java");
    let mut editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let edited = format!("{A} class Renamed {{}}");
    let waits = format!(
        "def wait():
    for _ in range(1000000000):
        if workspace.find('Renamed').total:
            return
wait()
{BREAKS}"
    );
    let endpoint = Arc::clone(&editor.endpoint);
    let mut sources = Vec::new();
    let refused = run(
        &endpoint,
        &root,
        TextSource::Overlay,
        &waits,
        &mut |source| {
            sources.push(source);
            if source == RunSource::Editor {
                editor.edit(&a, &edited);
            }
        },
    )
    .unwrap();
    assert_refused(&refused.output);
    assert_eq!(sources, [RunSource::Editor, RunSource::EditorCopy]);
    let refused = run(&endpoint, &root, TextSource::Disk, BREAKS, &mut |_| {}).unwrap();
    assert_refused(&refused.output);
    editor.has_applied(&root, &a, &edited);
}

/// Holds the editor's writer until `release` answers, and changes the
/// revision before the turn ends.
fn hold_writer(
    endpoint: &Arc<SessionEndpoint>,
    root: &Path,
    release: impl FnOnce() + Send + 'static,
) -> std::thread::JoinHandle<()> {
    let held = Arc::new(Barrier::new(2));
    let (endpoint, root, holds) = (Arc::clone(endpoint), root.to_path_buf(), Arc::clone(&held));
    let turn = std::thread::spawn(move || {
        endpoint
            .call(root, &Arc::default(), move |state| {
                holds.wait();
                release();
                // Reading the disk in place of unsaved text is a write.
                state.command_snapshot(TextSource::Disk, None, Isolation::Shared)
            })
            .unwrap()
            .unwrap();
    });
    held.wait();
    turn
}

/// A change that reaches the writer before the gate restarts the script, and
/// its answer comes from the newer state.
#[test]
fn a_change_before_the_gates_turn_restarts_the_script() {
    let (_dir, root) = project();
    let a = root.join("p/A.java");
    let mut editor = Editor::open(&[&root]);
    let edited = format!("{A} class Unsaved {{}}");
    editor.edit(&a, &edited);
    editor.has_applied(&root, &a, &edited);
    settle(&editor.endpoint, &root);
    let mut sources = Vec::new();
    let mut turn = None;
    let refused = run(
        &editor.endpoint,
        &root,
        TextSource::Overlay,
        BREAKS,
        &mut |source| {
            if source == RunSource::Editor {
                // The script ends well before the writer is released.
                turn = Some(hold_writer(&editor.endpoint, &root, || {
                    std::thread::sleep(Duration::from_secs(2));
                }));
            }
            sources.push(source);
        },
    )
    .unwrap();
    turn.unwrap().join().unwrap();
    assert_refused(&refused.output);
    assert_eq!(sources, [RunSource::Editor, RunSource::EditorCopy]);
}

/// REQ-0788: a script cancelled while its gate waits for the writer ends at
/// once, before the writer is free.
#[test]
fn a_cancelled_script_leaves_the_queue_of_the_writer() {
    let (_dir, root) = project();
    let editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let cancelled = AtomicBool::new(false);
    let (release, released) = mpsc::channel::<()>();
    let mut released = Some(released);
    let mut turn = None;
    let output = std::thread::scope(|scope| {
        run_script_with_editor(
            &editor.endpoint,
            &root,
            TextSource::Overlay,
            ScriptCall {
                script: &Script::text("inline", RENAMES),
                arguments: Arguments::Text(&[]),
                ticks: None,
                attached: Attached::Nothing,
                cancelled: &cancelled,
            },
            &mut |_| {},
            &mut |_| {
                let released = released.take().expect("the script runs once");
                turn = Some(hold_writer(&editor.endpoint, &root, move || {
                    let _ = released.recv();
                }));
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_secs(1));
                    cancelled.store(true, Ordering::Release);
                });
            },
        )
    })
    .unwrap();
    assert_eq!(output.output.result, Err(ScriptError::Cancelled));
    drop(release);
    turn.unwrap().join().unwrap();
}

/// REQ-0643: a transform on the retained command session is gated as well,
/// and the session stays warm with the texts on disk.
#[test]
fn a_transform_on_a_command_session_is_gated() {
    let (_dir, root) = project();
    let state = "[[d.name for d in workspace.find('p.A#value').items], \
                  [str(d) for d in workspace.diagnostics().items]]";
    let mut session = WorkspaceSession::retained();
    let mut answers = Vec::new();
    for script in [state, BREAKS, RENAMES, state] {
        let call = ScriptCall {
            script: &Script::text("inline", script),
            arguments: Arguments::Text(&[]),
            ticks: None,
            attached: Attached::Nothing,
            cancelled: &AtomicBool::new(false),
        };
        let mut read = None;
        let output = session
            .run_script(&root, &[], call, &mut |_| {}, &mut |source| {
                read = Some(source);
            })
            .unwrap();
        answers.push((read.unwrap(), output));
    }
    let [before, refused, admitted, after] = answers.try_into().unwrap();
    assert_eq!(before.0, RunSource::ColdSession);
    assert_eq!(refused.0, RunSource::WarmSession);
    assert_refused(&refused.1);
    assert_eq!(admitted.0, RunSource::WarmSession);
    assert!(admitted.1.result.unwrap().transaction.is_some());
    assert_eq!(after.0, RunSource::WarmSession);
    let before = before.1.result.unwrap().text;
    assert!(before.contains("value"), "{before}");
    assert_eq!(after.1.result.unwrap().text, before);
}

/// Gives the gate a turn that writes the texts it already has, which cancels
/// every other snapshot as a proposed text does.
fn gate(endpoint: &SessionEndpoint, root: &Path) {
    let revision = endpoint
        .call(root.to_path_buf(), &Arc::default(), |state| {
            state.command_snapshot(TextSource::Overlay, None, Isolation::Shared)
        })
        .unwrap()
        .unwrap()
        .revision;
    endpoint
        .call(root.to_path_buf(), &Arc::default(), move |state| {
            state.gate_turn(revision, |workspace| {
                let changes: Vec<_> = workspace
                    .vfs
                    .all_files()
                    .filter_map(|file| {
                        let source = vlie_salsa::Db::lookup_file(workspace.db, file)?;
                        Some(vlie_workspace::TemporarySource::Edit {
                            file,
                            path: source.path(workspace.db).clone(),
                            text: "package p; class Proposed { int n = \"\"; }".into(),
                        })
                    })
                    .collect();
                vlie_workspace::with_temporary_sources(
                    workspace.db,
                    workspace.vfs,
                    workspace.layout,
                    &changes,
                    |_, _, _| (),
                )
                .unwrap();
            })
        })
        .unwrap()
        .unwrap();
}

/// Waits until some call reads a snapshot of the editor's database.
fn wait_for_reader(endpoint: &SessionEndpoint, root: &Path) {
    let deadline = Instant::now() + PATIENCE;
    while is_read(endpoint, root) != Some(true) {
        assert!(Instant::now() < deadline, "no call reads the workspace");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Waits until the editor's own background work ends, so only what a test
/// starts reads or changes the workspace.
fn settle(endpoint: &SessionEndpoint, root: &Path) {
    let mut quiet = 0;
    while quiet < 30 {
        quiet = if is_read(endpoint, root) == Some(false) {
            quiet + 1
        } else {
            0
        };
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether a call reads a snapshot of the editor's database, or `None` while
/// indexing or the first usage collection has yet to publish its inputs.
fn is_read(endpoint: &SessionEndpoint, root: &Path) -> Option<bool> {
    endpoint
        .call(root.to_path_buf(), &Arc::default(), |state| {
            let snapshot = state.command_snapshot(TextSource::Overlay, None, Isolation::Shared)?;
            // A background usage collection can be between snapshots before
            // publishing completion statistics and changing the revision.
            if snapshot.db.availability() != vlie_salsa::AvailabilityLevel::FullSemantic
                || snapshot.db.completion_stats().is_none()
            {
                return Ok(None);
            }
            let revision = snapshot.revision;
            drop(snapshot);
            match state.command_wave(revision) {
                Ok(_) => Ok(Some(false)),
                Err(SessionError::Busy) => Ok(Some(true)),
                Err(error) => Err(error),
            }
        })
        .ok()?
        .ok()?
}

/// A `check` a gate cancels starts again, once for the one gate, and reports
/// what it does alone: nothing of the proposed texts.
#[test]
fn a_check_beside_a_gate_starts_again_and_succeeds() {
    check_beside(|endpoint, root| gate(endpoint, root));
}

/// The same for a staged read of another script.
#[test]
fn a_check_beside_a_staged_read_starts_again_and_succeeds() {
    check_beside(|endpoint, root| {
        let (output, sources) = stage(endpoint, root, CHECKS, &mut || {});
        assert_eq!(sources, [RunSource::Editor]);
        assert_eq!(output.output.result.unwrap().text, CHECKED);
    });
}

/// A staged `ws.diagnostics()` or `file.diagnostics()` is one turn, so a
/// check beside it restarts once as well.
#[test]
fn a_check_beside_staged_diagnostics_starts_again_and_succeeds() {
    check_beside(|endpoint, root| {
        let script = "tx.insert('p/B.java', 11, 'class Extra { Missing m; } ')
len([d for d in ws.diagnostics(['p/B.java']).items if d.file == 'p/B.java'])";
        let (output, sources) = stage(endpoint, root, script, &mut || {});
        assert_eq!(sources, [RunSource::Editor]);
        assert_eq!(output.output.result.unwrap().text, "1");
    });
}

/// Runs `turn` while a `check` reads the editor's workspace, and compares the
/// check's findings with those it has alone.
fn check_beside(turn: impl FnOnce(&Arc<SessionEndpoint>, &Path)) {
    let (_dir, root) = project();
    for class in 0..20 {
        let mut text = format!("package p;\nclass F{class} {{\n");
        for method in 0..40 {
            writeln!(
                text,
                "    int m{method}(int a) {{ int b = a + 1; return b > 3 ? m{method}(b) : a; }}"
            )
            .unwrap();
        }
        text.push_str("    int bad = \"\";\n}\n");
        std::fs::write(root.join(format!("p/F{class}.java")), text).unwrap();
    }
    let editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    // Each finding's file, code and range.
    let check = || {
        let mut session = WorkspaceSession::retained();
        session.set_editor(Some(Arc::clone(&editor.endpoint)));
        let request = CheckRequest {
            project_dir: &root,
            config_path: None,
            jobs_flag: Some(1),
            scope: CheckScope::WorkingSet,
            min_severity: None,
            reporting: CheckReporting {
                measure: Measure::default(),
                format: OutputFormat::Compact,
            },
        };
        let outcome = session.check(request, |_| {}).unwrap();
        let findings = outcome.diagnostics.iter().map(|found| {
            let diagnostic = &found.diagnostic;
            format!(
                "{} {:?} {:?}",
                found.path.display(),
                diagnostic.code(),
                diagnostic.range
            )
        });
        findings.collect::<Vec<_>>()
    };
    let (beside, alone) = std::thread::scope(|scope| {
        let spawn = || {
            std::thread::Builder::new()
                .stack_size(vlie_common::depth::stack_size())
                .spawn_scoped(scope, check)
                .unwrap()
        };
        let beside = spawn();
        wait_for_reader(&editor.endpoint, &root);
        turn(&editor.endpoint, &root);
        // The turn waited for the only snapshot of the first run to go, so
        // this one is the second run's.
        wait_for_reader(&editor.endpoint, &root);
        (beside.join().unwrap(), spawn().join().unwrap())
    });
    assert!(alone.len() >= 20, "{alone:?}");
    assert_eq!(beside, alone);
}

/// A gate that cancels a check's next wave before the check has read it is
/// what the check restarts after.
#[test]
fn a_gate_right_after_a_wave_counts_as_a_gate() {
    let (_dir, root) = project();
    let editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let revision = editor.revision(&root);
    let ended = std::thread::scope(|scope| {
        snapshot_result(None, |reads| -> Result<(), CheckError> {
            let (db, mark) = next_wave(&editor.endpoint, &root, &Arc::default(), revision)?;
            scope.spawn(|| gate(&editor.endpoint, &root));
            let is_live = || salsa::Database::unwind_if_revision_cancelled(&db);
            while salsa::Cancelled::catch(AssertUnwindSafe(is_live)).is_ok() {
                std::thread::sleep(Duration::from_millis(1));
            }
            reads.snapshot(mark);
            is_live();
            unreachable!("the gate cancelled the wave");
        })
    });
    assert!(
        matches!(ended, Err(CheckError::Editor(SessionError::Gate))),
        "{:?}",
        ended.err().map(|error| error.to_string())
    );
}

/// A call that a second gate cancels fails, and its error names the gate. An
/// edit between them doesn't count.
#[test]
fn a_call_two_gates_cancel_names_the_gate() {
    let error = call_two_turns_cancel(|endpoint, root| gate(endpoint, root));
    assert!(error.contains("semantic gate"), "{error}");
}

/// The error of a call that staged reads cancel twice names them.
#[test]
fn a_call_two_staged_reads_cancel_names_the_staged_read() {
    let error = call_two_turns_cancel(|endpoint, root| {
        let (output, _) = stage(endpoint, root, CHECKS, &mut || {});
        assert_eq!(output.output.result.unwrap().text, CHECKED);
    });
    assert!(error.contains("staged read"), "{error}");
}

/// The error of a call that `turn` cancels twice, with an edit in between.
fn call_two_turns_cancel(turn: impl Fn(&Arc<SessionEndpoint>, &Path)) -> String {
    let (_dir, root) = project();
    let a = root.join("p/A.java");
    let mut editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let endpoint = Arc::clone(&editor.endpoint);
    let (reading, wait_reading) = mpsc::channel();
    let call = std::thread::spawn({
        let (endpoint, root) = (Arc::clone(&endpoint), root.clone());
        move || {
            let mut restarts = Restarts::default();
            loop {
                let ended = snapshot_result(None, |reads| -> Result<(), QueryError> {
                    let snapshot = endpoint.call(root.clone(), &Arc::default(), |state| {
                        state.command_snapshot(TextSource::Overlay, None, Isolation::Shared)
                    })??;
                    reads.snapshot(snapshot.gate.clone());
                    reading.send(()).unwrap();
                    loop {
                        salsa::Database::unwind_if_revision_cancelled(&snapshot.db);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                });
                match ended {
                    Err(QueryError::Editor(error)) if restarts.allow(&error) => {}
                    ended => return ended,
                }
            }
        }
    });
    wait_reading.recv().unwrap();
    turn(&endpoint, &root);
    wait_reading.recv().unwrap();
    editor.edit(&a, &format!("{A}\n"));
    wait_reading.recv().unwrap();
    turn(&endpoint, &root);
    call.join().unwrap().unwrap_err().to_string()
}

/// Stages a use of an unknown type in Java and in Kotlin, and checks the
/// staged state.
const CHECKS: &str = "tx.insert('p/B.java', 11, 'class Extra { Missing m; } ')
tx.insert('p/C.kt', 10, 'class More(val x: Absent)\\n')
sorted([d.file + ' ' + d.code for d in tx.check().items if d.file.startswith('p/')])";

/// What [`CHECKS`] answers.
const CHECKED: &str = r#"["p/B.java J06007","p/C.kt K06001"]"#;

fn staging(script: &str) -> Script {
    Script::text("inline", script).with_evaluation(EvalMode::DryRun, Verify::ParseOk)
}

/// Runs `script` in a dry run on the editor's workspace, calling `started`
/// before the first attempt, and gives the states its attempts read.
fn stage(
    endpoint: &Arc<SessionEndpoint>,
    root: &Path,
    script: &str,
    started: &mut dyn FnMut(),
) -> (EditorRun, Vec<RunSource>) {
    let script = staging(script);
    let call = ScriptCall {
        script: &script,
        arguments: Arguments::Text(&[]),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &AtomicBool::new(false),
    };
    let mut sources = Vec::new();
    let output = run_script_with_editor(
        endpoint,
        root,
        TextSource::Overlay,
        call,
        &mut |_| {},
        &mut |source| {
            if sources.is_empty() {
                started();
            }
            sources.push(source);
        },
    )
    .unwrap();
    (output, sources)
}

/// REQ-0668, REQ-6221: staged reads run in the write turn of the editor's
/// workspace and of the retained command session. Both leave the workspace at
/// its revision with its own texts, and answer alike.
#[test]
fn staged_reads_take_a_turn_that_leaves_the_workspace_as_it_was() {
    let (_dir, root) = project();
    let b = root.join("p/B.java");
    let saved = std::fs::read_to_string(&b).unwrap();
    let editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let revision = editor.revision(&root);
    let (output, sources) = stage(&editor.endpoint, &root, CHECKS, &mut || {});
    assert_eq!(sources, [RunSource::Editor]);
    assert_eq!(output.output.result.unwrap().text, CHECKED);
    assert_eq!(editor.revision(&root), revision);
    editor.has_applied(&root, &b, &saved);

    let mut session = WorkspaceSession::retained();
    for script in [staging(CHECKS), staging(CHECKS)] {
        let call = ScriptCall {
            script: &script,
            arguments: Arguments::Text(&[]),
            ticks: None,
            attached: Attached::Nothing,
            cancelled: &AtomicBool::new(false),
        };
        let output = session
            .run_script(&root, &[], call, &mut |_| {}, &mut |_| {})
            .unwrap();
        assert_eq!(output.result.unwrap().text, CHECKED);
    }
    assert_eq!(std::fs::read_to_string(&b).unwrap(), saved);
}

/// Another call's write turn leaves every input as it was, so the staging run
/// it cancels starts again instead of ending in a conflict.
#[test]
fn a_staging_run_a_turn_cancels_starts_again() {
    let (_dir, root) = project();
    let editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let endpoint = Arc::clone(&editor.endpoint);
    let mut turn = None;
    let (output, sources) = stage(&editor.endpoint, &root, CHECKS, &mut || {
        let (endpoint, root) = (Arc::clone(&endpoint), root.clone());
        turn = Some(std::thread::spawn(move || gate(&endpoint, &root)));
        // The turn's write now waits for the snapshot the script holds.
        std::thread::sleep(Duration::from_secs(1));
    });
    turn.unwrap().join().unwrap();
    assert_eq!(sources, [RunSource::Editor, RunSource::EditorCopy]);
    assert_eq!(output.output.result.unwrap().text, CHECKED);
}

/// Each turn gives a created file the id the first one gave it, so a handle
/// on its declaration resolves in a later turn of the run, on the command
/// session and on the editor's workspace.
#[test]
fn a_handle_on_a_created_file_resolves_in_later_turns() {
    let (_dir, root) = project();
    let script = "tx.create_file('p/New.java', 'package p; class New {}')
tx.create_file('p/More.kt', 'package p\\nclass More\\n')
found = [ws.find('New').items[0], ws.file('p/More.kt').declarations()[0]]
[d.name for d in found]";
    let expected = r#"["New","More"]"#;
    let editor = Editor::open(&[&root]);
    settle(&editor.endpoint, &root);
    let (output, sources) = stage(&editor.endpoint, &root, script, &mut || {});
    assert_eq!(sources, [RunSource::Editor]);
    assert_eq!(output.output.result.unwrap().text, expected);

    let script = staging(script);
    let call = ScriptCall {
        script: &script,
        arguments: Arguments::Text(&[]),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &AtomicBool::new(false),
    };
    let output = WorkspaceSession::retained()
        .run_script(&root, &[], call, &mut |_| {}, &mut |_| {})
        .unwrap();
    assert_eq!(output.result.unwrap().text, expected);
}
