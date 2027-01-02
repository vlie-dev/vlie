// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What ends a run early, and what it leaves behind.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use vlie_core::FileId;
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_script::{
    Analysis, Attached, CodeActionMode, Invocation, Limits, MAX_RESULT_CHARS, OverlayError,
    RunOutput, Script, ScriptError, Snapshot, StagedChange, StagedSnapshot, StagedTurns,
};
use vlie_test_mocks::{QueryRecorder, TestDb};

use crate::support::{
    OnePerFile, ROOT, eval, invocation, run_with, snapshot, test_staged_snapshot, text, workspace,
    workspace_in,
};

const JAVA: &str = "class A { void f() {} void g() { f(); } }";

fn limited(source: &str, limits: Limits) -> Result<String, ScriptError> {
    let db = workspace(&[("A.java", JAVA)]);
    text(run_with(&db, &Script::text("inline", source), &[], limits))
}

/// The bound counts every iteration, one with an empty body too, and the
/// host's own work (REQ-0784).
#[test]
fn a_runaway_loop_stops_at_the_tick_budget() {
    let limits = Limits {
        ticks: 100_000,
        ..Limits::default()
    };
    for source in [
        "for _ in range(1000000000): pass",
        "[None for _ in range(1000000000)]",
    ] {
        let source = format!("def run():\n    {source}\nrun()");
        let error = limited(&source, limits).unwrap_err();
        assert_eq!(
            error,
            ScriptError::Ticks {
                ticks: 100_000,
                call: None
            }
        );
        assert_eq!(error.to_string(), "script ran more than 100,000 ticks");
    }
    let calls = "def run():\n    d = workspace.find('A#f').items[0]\n    for _ in range(5000): d.refs()\nrun()";
    assert_eq!(
        limited(calls, limits),
        Err(ScriptError::Ticks {
            ticks: 100_000,
            call: Some("declaration.refs".to_owned())
        })
    );
}

/// The host learns the evaluator's count at a host call. What the script
/// ticks after its last one, and the items that call returned, are added
/// when the script has ended (REQ-0784).
#[test]
fn a_run_whose_ticks_pass_the_budget_after_the_last_call_fails() {
    let files: Vec<(String, &str)> = (0..300)
        .map(|n| (format!("F{n}.java"), "interface I {}"))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let db = workspace(&files);
    let run = |source: &str, ticks| {
        let limits = Limits {
            ticks,
            ..Limits::default()
        };
        let script = Script::text("inline", source);
        text(run_with(&db, &script, &[], limits))
    };
    let exceeded = |ticks| Err(ScriptError::Ticks { ticks, call: None });

    // 100 for the call and 300 for its items.
    let call = "workspace.files(limit = 300).total";
    assert_eq!(run(call, 399), exceeded(399));
    assert_eq!(run(call, 1_000).as_deref(), Ok("300"));

    // The evaluator's own 500 stay below the budget, as do the host's 400.
    let loops =
        format!("def run():\n    n = {call}\n    for _ in range(500): pass\n    return n\nrun()");
    assert_eq!(run(&loops, 800), exceeded(800));
    assert_eq!(run(&loops, 1_500).as_deref(), Ok("300"));
}

/// A short line after the cut would read as if it followed the last one.
#[test]
fn a_log_past_its_bound_keeps_nothing_after_the_cut() {
    let db = workspace(&[("A.java", JAVA)]);
    let source = "print('a' * 1000000)\nprint('b' * 1000000)\nprint('c')\nprint('d' * 1000000)\n1";
    let output = run_with(&db, &Script::text("inline", source), &[], Limits::default());
    let kept = output.log.trim_start_matches('a');
    assert_eq!(kept, "\n(the rest of the log is dropped)\n");
    assert_eq!(output.log.len() - kept.len(), 1_000_000);
    assert_eq!(text(output).as_deref(), Ok("1"));
}

#[test]
fn a_script_that_allocates_too_much_stops_at_the_heap_budget() {
    let limits = Limits {
        heap_bytes: 1 << 20,
        ..Limits::default()
    };
    let source = "def run():\n    x = []\n    for i in range(10000000): x.append(str(i))\nrun()";
    assert_eq!(
        limited(source, limits),
        Err(ScriptError::Heap { bytes: 1 << 20 })
    );
}

/// The size is the whole result's, not the size where writing stopped
/// (REQ-0785).
#[test]
fn an_oversized_result_fails_with_its_size_and_the_bound() {
    let error = limited("'x' * 2000000", Limits::default()).unwrap_err();
    assert_eq!(
        error,
        ScriptError::ResultSize {
            chars: 2_000_002,
            bound: MAX_RESULT_CHARS
        }
    );
    assert_eq!(
        error.to_string(),
        "script result is 2,000,002 characters, over the 60,000-character bound"
    );
    let fits = format!("'é' * {}", MAX_RESULT_CHARS - 2);
    assert!(limited(&fits, Limits::default()).is_ok());
}

/// An analysis that waits until its run is stopped or its snapshot is
/// superseded.
struct Waiting {
    /// The calls that wait before the rest answer.
    waits: AtomicUsize,
    /// Set when a call starts to wait.
    entered: Arc<AtomicBool>,
    /// Whether what waits is a query on another thread.
    elsewhere: bool,
}

impl Waiting {
    fn new(waits: usize) -> Arc<Waiting> {
        Arc::new(Waiting {
            waits: AtomicUsize::new(waits),
            entered: Arc::default(),
            elsewhere: false,
        })
    }

    /// Calls that wait for a query another thread runs, as a script on an
    /// editor's database waits for a request's.
    fn elsewhere(waits: usize) -> Arc<Waiting> {
        Arc::new(Waiting {
            waits: AtomicUsize::new(waits),
            entered: Arc::default(),
            elsewhere: true,
        })
    }
}

/// Unwinds as Salsa does once a query on another thread unwound, whatever
/// the reason.
fn propagate() -> ! {
    std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
}

impl Analysis for Waiting {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        _: &[FileId],
        _: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        use salsa::Database as _;
        let take = |n: usize| n.checked_sub(1);
        if self
            .waits
            .try_update(Ordering::AcqRel, Ordering::Acquire, take)
            .is_ok()
        {
            self.entered.store(true, Ordering::Release);
            let ended = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                loop {
                    db.unwind_if_revision_cancelled();
                    std::thread::sleep(Duration::from_millis(1));
                }
            }));
            let Err::<std::convert::Infallible, _>(cancelled) = ended;
            if self.elsewhere {
                propagate();
            }
            std::panic::resume_unwind(Box::new(cancelled));
        }
        Some(Vec::new())
    }

    fn staged_snapshot(
        &self,
        base: &VlieDatabase,
        changes: &[vlie_script::StagedChange],
        cancellation: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<vlie_script::StagedSnapshot, vlie_script::OverlayError> {
        crate::support::test_staged_snapshot(base, changes, cancellation)
    }
}

/// The native call the script is stuck in is what the message names.
#[test]
fn the_deadline_ends_a_host_call_that_never_returns() {
    let db = workspace(&[("A.java", JAVA)]);
    let analysis = Waiting::new(usize::MAX);
    let limits = Limits {
        deadline: Duration::from_secs(1),
        ..Limits::default()
    };
    let output = vlie_script::run(
        invocation(&Script::text("inline", "workspace.diagnostics()"), limits),
        &AtomicBool::new(false),
        &mut || Snapshot {
            db: db.clone(),
            root: ROOT.into(),
            analysis: Arc::clone(&analysis) as Arc<dyn Analysis>,
            scripts: vlie_script::packaged_scripts(Vec::new),
        },
    );
    let error = output.result.unwrap_err();
    assert_eq!(
        error,
        ScriptError::Deadline {
            seconds: 1,
            single_call: true
        }
    );
    assert_eq!(
        error.to_string(),
        "script ran past its 1-second deadline in a single native call"
    );
}

/// The write waits for every handle of the database, so it returns only when
/// the cancelled run has let go of its snapshot (REQ-0788).
#[test]
fn a_run_cancelled_during_refs_releases_its_snapshot() {
    let mut db = workspace(&[("A.java", JAVA)]);
    let cancelled = AtomicBool::new(false);
    let source = "def run():\n    d = workspace.find('A#f').items[0]\n    for _ in range(1000000): d.refs()\nrun()";
    let output = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            cancelled.store(true, Ordering::Release);
        });
        let limits = Limits {
            ticks: u64::MAX >> 1,
            ..Limits::default()
        };
        vlie_script::run(
            invocation(&Script::text("inline", source), limits),
            &cancelled,
            &mut || snapshot(&db),
        )
    });
    assert_eq!(output.result, Err(ScriptError::Cancelled));
    edit_only_file(&mut db, "class B {}");
    assert_eq!(
        eval(
            &db,
            "[d.name for d in workspace.files().items[0].declarations()]"
        )
        .as_deref(),
        Ok(r#"["B"]"#)
    );
}

fn edit_only_file(db: &mut TestDb, text: &str) {
    let workspace = db.workspace().expect("the workspace is sealed");
    let file = db.lookup_file(workspace.files(db.db())[0]);
    db.set_file_text(file.expect("the workspace has a file"), text);
}

/// Runs a script that waits in its first attempts, as `analysis` says, while
/// another thread edits the file once for each.
fn run_during_edits(analysis: &Arc<Waiting>, mode: EvalMode) -> (RunOutput, usize) {
    /// Lets the editing thread go when the run ends, by a panic too.
    struct Ended<'a>(&'a AtomicBool);
    impl Drop for Ended<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    let db = Mutex::new(workspace(&[("A.java", JAVA)]));
    let waits = analysis.waits.load(Ordering::Acquire);
    let entered = Arc::clone(&analysis.entered);
    let ended = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for edit in 0..waits {
                while !entered.swap(false, Ordering::AcqRel) {
                    if ended.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                // Waits in the write until the run drops its snapshot. The
                // run can't take the next one before the lock is free.
                let mut db = db.lock();
                edit_only_file(&mut db, &format!("class Edit{edit} {{}}"));
            }
        });
        let _ended = Ended(&ended);
        let read = "print('started')\nworkspace.diagnostics()\n[d.name for d in workspace.files().items[0].declarations()]";
        let code = if mode == EvalMode::ReadOnly {
            read.to_owned()
        } else {
            format!("tx.insert('A.java', 0, '// staged\\n')\n{read}")
        };
        let script = Script::text("inline", code).with_evaluation(mode, Verify::ParseOk);
        let mut snapshots = 0;
        let output = vlie_script::run(
            invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            &mut || {
                snapshots += 1;
                Snapshot {
                    db: db.lock().clone(),
                    root: ROOT.into(),
                    analysis: Arc::clone(analysis) as Arc<dyn Analysis>,
                    scripts: vlie_script::packaged_scripts(Vec::new),
                }
            },
        );
        (output, snapshots)
    })
}

/// One edit restarts the run on the new state, whose log starts anew, and
/// the answer mixes no two states (REQ-0665).
#[test]
fn a_run_restarts_once_on_the_newer_snapshot() {
    // The edit may unwind a query of the run's own, or one on another thread
    // that the run waits for.
    for analysis in [Waiting::new(1), Waiting::elsewhere(1)] {
        let (output, snapshots) = run_during_edits(&analysis, EvalMode::ReadOnly);
        assert_eq!(snapshots, 2);
        assert_eq!(output.log, "started\n");
        assert_eq!(text(output).as_deref(), Ok(r#"["Edit0"]"#));
    }
}

/// A staging evaluation keeps the original edit coordinates and ends on
/// cancellation instead of retrying against changed source.
#[test]
fn a_staging_run_conflicts_when_the_snapshot_changes() {
    for mode in [EvalMode::DryRun, EvalMode::Commit] {
        for analysis in [Waiting::new(1), Waiting::elsewhere(1)] {
            let (output, snapshots) = run_during_edits(&analysis, mode);
            assert_eq!(snapshots, 1);
            assert_eq!(output.result, Err(ScriptError::Conflict));
            assert!(output.log.is_empty());
        }
    }
}

/// A panic on another thread is no edit: the next state would meet it again,
/// so it reaches the caller.
#[test]
fn a_panic_the_run_waited_for_is_raised_again() {
    struct Panicked;
    impl Analysis for Panicked {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            propagate()
        }
    }
    let db = workspace(&[("A.java", JAVA)]);
    let attempts = AtomicUsize::new(0);
    let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        vlie_script::run(
            invocation(
                &Script::text("inline", "workspace.diagnostics()"),
                Limits::default(),
            ),
            &AtomicBool::new(false),
            &mut || {
                attempts.fetch_add(1, Ordering::AcqRel);
                Snapshot {
                    db: db.db().clone(),
                    root: ROOT.into(),
                    analysis: Arc::new(Panicked),
                    scripts: vlie_script::packaged_scripts(Vec::new),
                }
            },
        )
    }))
    .unwrap_err();
    assert!(matches!(
        raised.downcast_ref(),
        Some(salsa::Cancelled::PropagatedPanic)
    ));
    assert_eq!(attempts.into_inner(), 1);
}

/// A `PropagatedPanic` caused by another thread unwinding on a stale lazy
/// source load is a workspace change, not a real panic, so the run restarts
/// cleanly on the next snapshot instead of panicking.
#[test]
fn a_propagated_panic_during_a_stale_lazy_load_restarts_the_run() {
    struct StalePropagated {
        triggered: AtomicBool,
    }
    impl Analysis for StalePropagated {
        fn diagnostics(
            &self,
            db: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            if !self.triggered.swap(true, Ordering::AcqRel) {
                db.mark_stale_load();
                propagate();
            }
            Some(Vec::new())
        }
    }

    let first_db = workspace(&[("A.java", JAVA)]);
    let second_db = workspace(&[("A.java", "class Updated {}")]);
    let analysis = Arc::new(StalePropagated {
        triggered: AtomicBool::new(false),
    });
    let attempts = AtomicUsize::new(0);
    let output = vlie_script::run(
        invocation(
            &Script::text(
                "inline",
                "workspace.diagnostics()\n[d.name for d in workspace.files().items[0].declarations()]",
            ),
            Limits::default(),
        ),
        &AtomicBool::new(false),
        &mut || {
            let attempt = attempts.fetch_add(1, Ordering::AcqRel);
            let db = if attempt == 0 {
                first_db.db().clone()
            } else {
                second_db.db().clone()
            };
            Snapshot {
                db,
                root: ROOT.into(),
                analysis: Arc::clone(&analysis) as Arc<dyn Analysis>,
                scripts: vlie_script::packaged_scripts(Vec::new),
            }
        },
    );
    assert_eq!(attempts.into_inner(), 2);
    assert_eq!(text(output).as_deref(), Ok(r#"["Updated"]"#));
}

#[test]
fn a_second_edit_during_the_run_ends_it() {
    for analysis in [Waiting::new(2), Waiting::elsewhere(2)] {
        let (output, snapshots) = run_during_edits(&analysis, EvalMode::ReadOnly);
        assert_eq!(snapshots, 2);
        assert_eq!(output.result, Err(ScriptError::ChangedTwice));
    }
}

/// A workspace that is gone when the run needs its next state gives the
/// caller's own error, and nothing of the attempt before.
#[test]
fn a_run_without_a_second_snapshot_ends_with_the_callers_error() {
    let mut db = workspace(&[("A.java", JAVA)]);
    let analysis = Waiting::new(1);
    let first = Snapshot {
        db: db.db().clone(),
        root: ROOT.into(),
        analysis: Arc::clone(&analysis) as Arc<dyn Analysis>,
        scripts: vlie_script::packaged_scripts(Vec::new),
    };
    let mut snapshots = vec![first];
    let output = std::thread::scope(|scope| {
        let run = scope.spawn(move || {
            vlie_script::try_run(
                invocation(
                    &Script::text("inline", "workspace.diagnostics()"),
                    Limits::default(),
                ),
                &AtomicBool::new(false),
                &mut || snapshots.pop().ok_or("the workspace closed"),
            )
        });
        while !analysis.entered.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        edit_only_file(&mut db, "class Edited {}");
        run.join().expect("the run ends")
    });
    assert_eq!(output.err(), Some("the workspace closed"));
}

/// Runs share neither a heap nor a budget (REQ-0666).
#[test]
fn concurrent_runs_answer_as_they_do_alone() {
    let db = workspace(&[("A.java", JAVA)]);
    let source = |n: usize| {
        format!(
            "x = [{n}]\ndef run():\n    for i in range(2000): x.append(i)\n    print({n})\n    return (len(x), x[0], workspace.find('A#f').items[0].callers().total)\nrun()"
        )
    };
    // Each run takes over half of this budget.
    let limits = Limits {
        ticks: 5_000,
        ..Limits::default()
    };
    let alone: Vec<RunOutput> = (0..4)
        .map(|n| run_with(&db, &Script::text("inline", source(n)), &[], limits))
        .collect();
    assert_eq!(text(alone[3].clone()).as_deref(), Ok("[2001,3,1]"));
    let handles: Vec<VlieDatabase> = (0..4).map(|_| db.db().clone()).collect();
    let together: Vec<RunOutput> = std::thread::scope(|scope| {
        let runs: Vec<_> = handles
            .into_iter()
            .enumerate()
            .map(|(n, db)| {
                scope.spawn(move || run_with(&db, &Script::text("inline", source(n)), &[], limits))
            })
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    assert_eq!(together, alone);
}

/// Each staged re-snapshot is charged against the tick budget so a script that
/// stages and reads in a loop stops cleanly at its budget.
#[test]
fn staging_and_reading_in_a_loop_stops_at_the_tick_budget() {
    let db = workspace(&[("A.java", JAVA)]);
    let source = r#"
def run():
    for i in range(100):
        tx.create_file('New' + str(i) + '.java', 'class New' + str(i) + ' {}')
        tx.check(['A.java'])
run()
"#;
    let limits = Limits {
        ticks: 25_000,
        ..Limits::default()
    };
    let script =
        Script::text("stage_loop", source).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let error = text(run_with(&db, &script, &[], limits)).unwrap_err();
    assert_eq!(
        error,
        ScriptError::Ticks {
            ticks: 25_000,
            call: Some("tx.check".to_owned()),
        }
    );
}

/// Unwinds from Salsa cancellation or `vlie_runtime::cancellation::checkpoint()`
/// inside `Analysis::staged_snapshot` must return `ScriptError::Cancelled`
/// cleanly rather than panicking through the Starlark evaluator.
#[test]
fn cancellation_during_staged_snapshot_returns_clean_error() {
    struct UnwindingStage {
        via_checkpoint: bool,
    }
    impl Analysis for UnwindingStage {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }

        fn staged_snapshot(
            &self,
            _: &VlieDatabase,
            _: &[vlie_script::StagedChange],
            cancellation: Arc<vlie_salsa::CallCancellation>,
        ) -> Result<vlie_script::StagedSnapshot, vlie_script::OverlayError> {
            if self.via_checkpoint {
                cancellation.cancel();
                vlie_runtime::cancellation::checkpoint();
            }
            std::panic::resume_unwind(Box::new(salsa::Cancelled::Local))
        }
    }

    let db = workspace(&[("A.java", JAVA)]);
    let script = Script::text(
        "cancel_stage",
        "tx.insert('A.java', 0, '// staged\\n')\nws.file('A.java').declarations()",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    for via_checkpoint in [false, true] {
        let output = vlie_script::run(
            invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            &mut || Snapshot {
                db: db.clone(),
                root: ROOT.into(),
                analysis: Arc::new(UnwindingStage { via_checkpoint }),
                scripts: vlie_script::packaged_scripts(Vec::new),
            },
        );
        assert_eq!(
            output.result,
            Err(ScriptError::Cancelled),
            "via_checkpoint={via_checkpoint}"
        );
    }
}

/// A host whose staged reads take write turns, which it counts.
#[derive(Default)]
struct Turns {
    taken: AtomicUsize,
}

impl Analysis for Turns {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        OnePerFile.diagnostics(db, files, fixes)
    }

    fn staged_turns(&self) -> Option<&dyn StagedTurns> {
        Some(self)
    }
}

impl StagedTurns for Turns {
    fn read(
        &self,
        base: VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<vlie_salsa::CallCancellation>,
        cached: &mut Option<StagedSnapshot>,
        read: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
    ) -> Result<VlieDatabase, OverlayError> {
        self.taken.fetch_add(1, Ordering::SeqCst);
        if cached.is_none() && !changes.is_empty() {
            *cached = Some(test_staged_snapshot(&base, changes, cancellation)?);
        }
        read(&base, cached.as_ref());
        Ok(base)
    }
}

/// The output of a dry run of `source` on a host with write turns, the
/// turns it took, and the drafts of the workspace it made.
fn in_turns(source: &str, ticks: u64) -> (RunOutput, usize, usize) {
    let recorder = QueryRecorder::new(Arc::default());
    let db = workspace_in(TestDb::with_recorder(&recorder), &[("A.java", JAVA)]);
    let analysis = Arc::new(Turns::default());
    let script = Script::text("inline", source).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let limits = Limits {
        ticks,
        ..Limits::default()
    };
    let invocation = Invocation {
        attached: Attached::Diagnostics,
        ..invocation(&script, limits)
    };
    let (output, drafts) = recorder.observe_drafts(|| {
        vlie_script::run(invocation, &AtomicBool::new(false), &mut || Snapshot {
            analysis: Arc::clone(&analysis) as Arc<dyn Analysis>,
            ..snapshot(db.db())
        })
    });
    let taken = analysis.taken.load(Ordering::SeqCst);
    (output, taken, drafts.len())
}

/// Reads of one staging version are charged one by one, so a script that
/// reads in a loop stops at its budget.
#[test]
fn repeated_staged_reads_stop_at_the_tick_budget() {
    let source = r"
def run():
    tx.create_file('New.java', 'class New {}')
    for i in range(1000):
        tx.check(['A.java'])
run()
";
    let (output, taken, _) = in_turns(source, 25_000);
    assert_eq!(
        text(output),
        Err(ScriptError::Ticks {
            ticks: 25_000,
            call: Some("tx.check".to_owned()),
        })
    );
    // 10,000 ticks for the version and 1,000 for each read leave no more.
    assert!((10..=14).contains(&taken), "{taken}");
}

/// A host call on staged state takes one write turn, and so does completing
/// the diagnostics of a result or showing a declaration in it.
#[test]
fn each_read_of_staged_state_takes_one_turn() {
    let staged = "tx.create_file('New.java', 'class New {}')\n";
    for (read, turns) in [
        ("len(ws.diagnostics().items)", 1),
        // Finding the file takes the other turn.
        ("len(ws.file('A.java').diagnostics())", 2),
        // Those, then completing the returned diagnostic.
        ("ws.file('A.java').diagnostics()", 3),
        // The query, then showing the declaration.
        ("ws.find('New').items[0]", 2),
        ("ws.find('A#f').items[0].type", 2),
        // Finding the class, then reading its supertypes in one turn.
        ("ws.find('A').items[0].supertypes()", 2),
    ] {
        let (output, taken, drafts) = in_turns(&format!("{staged}{read}"), 1_000_000);
        assert!(output.result.is_ok(), "{read}: {:?}", output.result);
        assert_eq!(taken, turns, "{read}");
        assert_eq!(drafts, 1, "{read}");
    }
}

#[test]
fn dag_rendering_is_capped_before_exponential_expansion() {
    let db = workspace(&[("A.java", JAVA)]);
    // 30-level binary DAG: x_0 = ["a"] (5 chars), x_{k} = [x_{k-1}, x_{k-1}]
    // has exact length 8 * 2^30 - 3 = 8_589_934_589 characters.
    let source = r#"
def run():
    x = ['a']
    for _ in range(30):
        x = [x, x]
    return x
run()
"#;
    let script = Script::text("dag", source);
    let error = text(run_with(&db, &script, &[], Limits::default())).unwrap_err();
    assert_eq!(
        error,
        ScriptError::ResultSize {
            chars: 8_589_934_589,
            bound: vlie_script::MAX_RESULT_CHARS,
        }
    );

    // A flat list over 100,000 items also reports its exact full rendered size.
    let list_script = Script::text("big_list", "list(range(200000))");
    let list_err = text(run_with(&db, &list_script, &[], Limits::default())).unwrap_err();
    assert_eq!(
        list_err,
        ScriptError::ResultSize {
            chars: 1_288_891,
            bound: vlie_script::MAX_RESULT_CHARS,
        }
    );

    // A shared large string repeated many times reports its exact size without
    // rescanning the string payload on every reference.
    let shared_str = Script::text("shared_str", "s = 'x' * 1000000\n[s] * 1000000");
    let shared_err = text(run_with(&db, &shared_str, &[], Limits::default())).unwrap_err();
    assert_eq!(
        shared_err,
        ScriptError::ResultSize {
            chars: 1_000_003_000_001,
            bound: vlie_script::MAX_RESULT_CHARS,
        }
    );
}

#[test]
fn runaway_loop_with_inline_args_reports_configured_tick_limit() {
    let db = workspace(&[("A.java", JAVA)]);
    let source = r#"
ARGS = {
    'n': arg.int(default = 1, doc = 'Count.'),
}

def main(args):
    total = 0
    for i in range(100000):
        total += i
    return total
"#;
    let limits = Limits {
        ticks: 5_000,
        ..Limits::default()
    };
    let script = Script::text("args_loop", source);
    let error = text(run_with(&db, &script, &[], limits)).unwrap_err();
    assert_eq!(
        error,
        ScriptError::Ticks {
            ticks: 5_000,
            call: None,
        }
    );
}
