// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A stopped run unwinds the query it is in, on every thread it is on.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use salsa::Database as _;
use vlie_core::{FileId, Language};
use vlie_salsa::VlieDatabase;
use vlie_script::{Analysis, CodeActionMode, Limits, Script, ScriptError, Snapshot};
use vlie_test_mocks::TestDb;

use crate::support::{ROOT, invocation, snapshot};

/// How long the hook below holds each query of a cancelled `refs`, longer
/// than the run takes to notice the request.
const HOLD: Duration = Duration::from_millis(50);

/// The request comes from inside a query `refs` runs, so the call has
/// started and hasn't returned. It must unwind there: the workspace has
/// enough bodies left that finishing them would take seconds (REQ-0788).
#[test]
fn a_cancelled_run_unwinds_the_query_refs_is_in() {
    const CALLERS: usize = 200;
    let armed = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::new(AtomicBool::new(false));
    let bodies = Arc::new(AtomicUsize::new(0));
    let mut db = TestDb::with_event_hook({
        let (armed, cancelled, bodies) = (
            Arc::clone(&armed),
            Arc::clone(&cancelled),
            Arc::clone(&bodies),
        );
        move |event| {
            if armed.load(Ordering::Acquire)
                && matches!(event.kind, salsa::EventKind::WillExecute { .. })
                && format!("{:?}", event.kind).contains("inference")
            {
                bodies.fetch_add(1, Ordering::AcqRel);
                cancelled.store(true, Ordering::Release);
                std::thread::sleep(HOLD);
            }
        }
    });
    let mut source = String::from("class A {\n    void f() {}\n");
    for n in 0..CALLERS {
        writeln!(source, "    void g{n}() {{ f(); }}").unwrap();
    }
    source.push_str("}\n");
    db.add_file_at(&format!("{ROOT}/A.java"), &source, Language::Java);
    db.seal_workspace();

    let find = "d = workspace.find('A#f').items[0]\n";
    let refs = format!("{find}print('before')\nn = d.refs().total\nprint('after')\nn");
    let run = |script: &str, cancelled: &AtomicBool| {
        let script = Script::text("inline", script);
        vlie_script::run(
            invocation(&script, Limits::default()),
            cancelled,
            &mut || snapshot(&db),
        )
    };
    armed.store(true, Ordering::Release);
    let output = run(&refs, &cancelled);
    armed.store(false, Ordering::Release);
    assert_eq!(output.result, Err(ScriptError::Cancelled));
    assert_eq!(output.log, "before\n");
    let reached = bodies.load(Ordering::Acquire);
    assert!((1..CALLERS).contains(&reached), "{reached} bodies");

    // The same database answers the next run.
    let next = run(&refs, &AtomicBool::new(false));
    assert_eq!(next.result.unwrap().text, CALLERS.to_string());
}

/// An analysis on threads of its own, each of which queries a clone of the
/// snapshot for as long as it is let.
struct Workers {
    /// The workers that unwound.
    unwound: Arc<AtomicUsize>,
}

/// How many threads [`Workers`] starts.
const WORKERS: usize = 3;

impl Analysis for Workers {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        _: &[FileId],
        _: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        let handles: Vec<VlieDatabase> = (0..WORKERS).map(|_| db.clone()).collect();
        std::thread::scope(|scope| {
            for db in handles {
                scope.spawn(move || {
                    let work = std::panic::AssertUnwindSafe(|| {
                        loop {
                            // A read of an input checks for a cancellation.
                            db.unwind_if_revision_cancelled();
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    });
                    let _: Result<(), _> = salsa::Cancelled::catch(work);
                    self.unwound.fetch_add(1, Ordering::AcqRel);
                });
            }
        });
        None
    }
}

/// The deadline has to reach the threads the analysis started: `run` returns
/// only when each of them has let go of its clone (REQ-0784).
#[test]
fn the_deadline_unwinds_the_workers_of_an_analysis() {
    let mut db = TestDb::new();
    db.add_file_at(&format!("{ROOT}/A.java"), "class A {}", Language::Java);
    db.seal_workspace();
    let unwound = Arc::new(AtomicUsize::new(0));
    let limits = Limits {
        deadline: Duration::from_secs(1),
        ..Limits::default()
    };
    let output = vlie_script::run(
        invocation(&Script::text("inline", "workspace.diagnostics()"), limits),
        &AtomicBool::new(false),
        &mut || Snapshot {
            db: db.db().clone(),
            root: ROOT.into(),
            analysis: Arc::new(Workers {
                unwound: Arc::clone(&unwound),
            }),
            scripts: vlie_script::packaged_scripts(Vec::new),
        },
    );
    assert_eq!(
        output.result,
        Err(ScriptError::Deadline {
            seconds: 1,
            single_call: true
        })
    );
    assert_eq!(unwound.load(Ordering::Acquire), WORKERS);
    // A write waits for every clone, so this returns only when none is left.
    db.db_mut().trigger_cancellation();
}
