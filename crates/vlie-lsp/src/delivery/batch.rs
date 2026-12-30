// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics batch push and workspace pulls run: the files it
//! reports on, the units it analyzes in which order, and the workers the
//! background budget lets it run (REQ-1300, REQ-8796). A batch a change
//! cancels goes on inside its run on the newer snapshots the executor
//! grants, so the stages whose dependencies remain valid come back as
//! memo hits (REQ-9887).

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gen_lsp_types::Uri;
use vlie_analysis::{DriverEvent, Jobs, Resumed, Schedule, UnitReport};
use vlie_common::FileId;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_service::diagnostics::Demand;

use crate::diagnostics::{
    Descriptors, FileReport, Rendering, descriptor_reports_in, file_diagnostics_from_reports,
};
use crate::executor::Snapshots;
use crate::priority::{Budget, Workers};
use crate::server::{ModuleWorkingSets, ServerState, UriMapper};

/// One file a batch reports on, with the views it analyzes.
#[derive(Clone)]
pub(super) struct Target {
    pub(super) file: FileId,
    pub(super) views: Vec<FileId>,
    pub(super) uri: Uri,
    pub(super) version: Option<i32>,
    /// Why the file receives full-CST diagnostics (REQ-1837).
    pub(super) demand: Demand,
}

/// Main-loop inputs captured for one snapshot job.
pub(super) struct Batch {
    pub(super) targets: Vec<Target>,
    active: Option<FileId>,
    /// The workers the configuration asks for, which the batch runs as
    /// far as `budget` has permits free (REQ-1300).
    jobs: Jobs,
    budget: Option<Budget>,
    pub(super) rendering: Rendering,
    uris: UriMapper,
    stale: Arc<BTreeSet<PathBuf>>,
    working_sets: ModuleWorkingSets,
    admission: Admission,
}

/// Whether what delivery admitted when a batch was planned is still
/// admitted: no close has taken a file out of delivery since (REQ-9907).
#[derive(Clone)]
struct Admission {
    withdrawals: Arc<AtomicU64>,
    planned: u64,
}

impl Admission {
    fn holds(&self) -> bool {
        self.withdrawals.load(Ordering::Acquire) == self.planned
    }
}

/// Each target owns one contiguous range of units, in physical-view order.
pub(super) struct Plan {
    units: Vec<SourceFile>,
    pub(super) ranges: Vec<Range<usize>>,
    schedule: Schedule,
}

impl Plan {
    /// The target that owns the unit at `index`.
    pub(super) fn owner(&self, index: usize) -> usize {
        self.ranges.partition_point(|range| range.end <= index)
    }
}

/// A batch that ran to the end: its plan, and the reports of the round that
/// finished clean, with the snapshot that round ran on.
pub(super) struct Analyzed {
    pub(super) db: VlieDatabase,
    pub(super) plan: Plan,
    pub(super) reports: Vec<UnitReport>,
}

/// The session's job limit follows its initialization option, VLIE_JOBS,
/// project configuration, then machine parallelism (SPC-0130).
pub(crate) fn analysis_jobs(state: &ServerState) -> Jobs {
    vlie_analysis::resolve_jobs(
        state.requested_jobs,
        state.project_config().and_then(|c| c.analysis.jobs),
    )
    .0
}

impl Batch {
    pub(super) fn new(state: &ServerState, targets: Vec<Target>) -> Self {
        Self {
            targets,
            active: state.delivery.last_active,
            jobs: analysis_jobs(state),
            budget: state.background.clone(),
            rendering: state.delivery.rendering,
            uris: state.uri_mapper(),
            stale: state.delivery.stale.clone(),
            working_sets: state.workspace.working_sets.module_selection(),
            admission: Admission {
                withdrawals: state.delivery.withdrawals.clone(),
                planned: state.delivery.withdrawals.load(Ordering::Acquire),
            },
        }
    }

    pub(super) fn with_targets(&self, targets: Vec<Target>) -> Self {
        Self {
            targets,
            active: self.active,
            jobs: self.jobs,
            budget: self.budget.clone(),
            rendering: self.rendering,
            uris: self.uris.clone(),
            stale: self.stale.clone(),
            working_sets: self.working_sets.clone(),
            admission: self.admission.clone(),
        }
    }

    pub(super) fn plan(&self, db: &VlieDatabase) -> Plan {
        let mut units = Vec::new();
        let mut ranges = Vec::with_capacity(self.targets.len());
        let mut priority = Vec::new();
        let mut active = Vec::new();
        for target in &self.targets {
            let start = units.len();
            units.extend(target.views.iter().filter_map(|&id| db.lookup_file(id)));
            let range = start..units.len();
            if target.demand == Demand::Open {
                if Some(target.file) == self.active {
                    active.extend_from_slice(&units[range.clone()]);
                } else {
                    priority.extend_from_slice(&units[range.clone()]);
                }
            }
            ranges.push(range);
        }
        active.extend(priority);
        Plan {
            units,
            ranges,
            schedule: Schedule::PriorityFirst(active),
        }
    }

    /// Every unit of the batch analyzed on the run's `snapshots`, at the
    /// startup level the database had reached when the run started, with
    /// `events` seeing each unit's outcome, with the snapshot of its round
    /// and the plan, as the driver delivers it; `None` when the snapshots
    /// gave out before a round finished clean, or when a close withdrew a
    /// file from delivery before a round started, a start that waited
    /// included: the plan would analyze that file again, so the batch ends,
    /// and the close publishes the other documents anew.
    ///
    /// The plan is made on the first snapshot, and every round runs it: a
    /// round's snapshot comes only under the run's rerun rules and from the
    /// same storage, so its input handles remain valid.
    ///
    /// The batch runs on the permit of the request or job that calls it,
    /// which backs a round's snapshot, and each worker clones a handle of
    /// its own, so it runs only the workers the background budget has
    /// permits free for now, and returns them when it ends or unwinds: the
    /// handles a batch holds never outnumber the permits, and background
    /// work never holds more handles than the budget (REQ-1300, REQ-8796).
    pub(super) fn diagnostics(
        &self,
        snapshots: &mut Snapshots,
        events: impl FnMut(&VlieDatabase, &Plan, DriverEvent<'_>),
    ) -> Option<Analyzed> {
        let first = self.admitted(snapshots)?;
        self.diagnostics_from(first, snapshots, events)
    }

    /// The next of `snapshots`, or `None` once they give out or a close has
    /// withdrawn a file from delivery since the batch was planned. A snapshot
    /// is granted after the handlers before it have run, so the check after
    /// it sees every close its revision holds.
    pub(super) fn admitted(&self, snapshots: &mut Snapshots) -> Option<VlieDatabase> {
        snapshots.next().filter(|_| self.admission.holds())
    }

    /// Like [`Self::diagnostics`], starting from an already-[`Self::admitted`]
    /// `first` snapshot so callers that partition cached and uncached targets
    /// reuse it.
    pub(super) fn diagnostics_from(
        &self,
        first: VlieDatabase,
        snapshots: &mut Snapshots,
        mut events: impl FnMut(&VlieDatabase, &Plan, DriverEvent<'_>),
    ) -> Option<Analyzed> {
        let plan = self.plan(&first);
        // Only the stages the startup level supports: a type stage run before
        // the index and classpath load reports names it can't see yet.
        let level = first.availability();
        let wanted = self.jobs.threads().min(plan.units.len());
        let workers = self
            .budget
            .as_ref()
            .map_or_else(Workers::serial, |budget| budget.workers(wanted));
        let mut first = Some(first);
        let resumed = vlie_analysis::diagnostics_resuming(
            || first.take().or_else(|| self.admitted(snapshots)),
            &plan.units,
            &plan.schedule,
            workers.jobs(),
            level,
            |db, event| events(db, &plan, event),
        );
        drop(workers);
        let Resumed { db, reports } = resumed.ok()?;
        Some(Analyzed { db, plan, reports })
    }

    /// What goes on build files, on `db` (REQ-9997, REQ-1132).
    pub(super) fn descriptors(&self, db: &VlieDatabase) -> Descriptors {
        descriptor_reports_in(db, self.rendering, &self.stale, &self.working_sets)
    }

    pub(super) fn render(&self, db: &VlieDatabase, reports: &[UnitReport]) -> FileReport {
        file_diagnostics_from_reports(db, reports, self.rendering, &self.uris)
    }
}
#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::time::Duration;

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use rustc_hash::FxHashMap;
    use serde_json::{Value, json};
    use vlie_common::Diagnostic;
    use vlie_salsa::Db;

    use super::*;
    use crate::executor::{Reruns, on_job, spawn_resuming_job};
    use crate::guard::tests::{Wire, hold_until_cancelled};
    use crate::uri;

    /// The jobs the scenario's client asks for, as a 16-CPU host has.
    const JOBS: usize = 16;

    /// Workspace files in the batch: enough that every worker still holds
    /// its handle while the held report waits, blocked on the full
    /// completion channel with the rest of the batch still to run.
    const FILES: usize = 96;

    /// Methods in each file but the first, so that each of those takes
    /// longer to analyze than the first, and the workers can't run out of
    /// files before the held report arrives.
    const METHODS: usize = 6;

    /// The file the update edits, which the batch analyzes first.
    const EDITED: &str = "F0.java";

    /// The edited file's text after the update: a change inside a body,
    /// which leaves every declaration the other files can see as it was.
    const EDITED_TEXT: &str = "class F0 { int f() { return 1 } }\n";

    /// The unit whose report the batch's first round holds until the edit
    /// cancels it. The driver delivers in schedule order, so the units
    /// before it, the edited file's and one the edit leaves alone, have
    /// finished on the old text by then.
    const HELD: usize = 2;

    /// The text of workspace file `i`.
    fn text(i: usize) -> String {
        if i == 0 {
            return "class F0 { int f() { return 1; } }\n".to_owned();
        }
        let methods: String = (0..METHODS)
            .map(|k| {
                format!(
                    "    int m{k}(int a) {{ int b = a * {k}; String s = \"v\" + b; \
                     return s.length() + b; }}\n"
                )
            })
            .collect();
        format!("class F{i} {{\n{methods}}}\n")
    }

    /// Run a diagnostics batch over every workspace file, [`EDITED`] first,
    /// as a resuming background job, as a push publish does, whose first
    /// round holds the report of unit [`HELD`] until a write cancels it.
    enum HeldBatch {}

    impl Request for HeldBatch {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/heldBatch");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// The live snapshots and the background permits taken, answered on
    /// the main loop.
    enum Live {}

    impl Request for Live {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/live");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// A batch that ran to the end: the diagnostics it found in [`EDITED`],
    /// the runs and rounds it took, and the untouched files whose round-one
    /// stage results a later round got back as the same memoized values.
    struct Converged {
        found: usize,
        total: usize,
        runs: usize,
        rounds: usize,
        syntax_reused: usize,
        semantic_reused: usize,
    }

    /// An idle rebuild can land after a cancelled diagnostic round drops
    /// its snapshot. The next run must prepare a new plan for the storage.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_batch_cancelled_before_an_idle_rebuild_prepares_a_new_plan() {
        use crate::executor::{Resuming, run_on_snapshot};
        use crate::guard::Update;
        use vlie_salsa::{Durability, VfsChange, apply_vfs_changes};

        struct Edit(FileId);
        struct Rebuild;

        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("A.java"), "class A {}").unwrap();
        std::fs::write(workspace.path().join("B.kt"), "class B").unwrap();
        let root = workspace.path().to_path_buf();
        let mut wire = Wire::serve(move |router| {
            router.event::<Edit>(|state, Edit(file)| {
                state.internal_change();
                state.before_db_mutation(Update::Disk);
                apply_vfs_changes(
                    &mut state.workspace.db,
                    &[VfsChange::modify(file, "class A {".into(), Durability::LOW)],
                );
                std::ops::ControlFlow::Continue(())
            });
            router.event::<Rebuild>(|state, _| {
                // This event is queued from Requeued, before the next
                // snapshot request. Let the cancelled round release its
                // snapshot, as the idle action requires.
                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while state.workspace.db.outstanding_snapshots() != 0 {
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::yield_now();
                }
                crate::idle::rebuild(state);
                std::ops::ControlFlow::Continue(())
            });
            router.request::<HeldBatch, _>(move |state, _| {
                let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                let root = root.clone();
                run_on_snapshot::<HeldBatch, Value, _, _>(
                    state,
                    move |state| {
                        let mapper = state.uri_mapper();
                        let targets: Vec<_> = ["A.java", "B.kt"]
                            .into_iter()
                            .map(|name| {
                                let file = state.workspace.vfs.lookup(&root.join(name)).unwrap();
                                Target {
                                    file,
                                    views: state.workspace.vfs.ids_of(file),
                                    uri: mapper.uri(file, state.workspace.vfs.file_path(file)),
                                    version: None,
                                    demand: Demand::Requested,
                                }
                            })
                            .collect();
                        let edited = targets[0].file;
                        let batch = Batch::new(state, targets);
                        let runs = runs.clone();
                        let client = state.client.clone();
                        Resuming(move |snapshots: &mut Snapshots| {
                            let run = runs.fetch_add(1, Ordering::SeqCst) + 1;
                            let analyzed = batch.diagnostics(snapshots, |db, _, event| {
                                match event {
                                    DriverEvent::Finished(0, _) if run == 1 => {
                                        client.emit(Edit(edited)).unwrap();
                                        let (started, _waiting) = mpsc::channel();
                                        // AssertUnwindSafe: this holds no mutable state
                                        // and only waits for cancellation of this round.
                                        let held = salsa::Cancelled::catch(
                                            std::panic::AssertUnwindSafe(|| {
                                                hold_until_cancelled(db, &started);
                                            }),
                                        );
                                        assert!(held.is_err());
                                    }
                                    DriverEvent::Requeued { .. } if run == 1 => {
                                        client.emit(Rebuild).unwrap();
                                    }
                                    _ => {}
                                }
                            })?;
                            let found = analyzed.reports[analyzed.plan.ranges[0].clone()]
                                .iter()
                                .map(|report| report.diagnostics.len())
                                .sum::<usize>();
                            Some(json!({"runs": run, "found": found}))
                        })
                    },
                    Reruns::ALWAYS,
                    None,
                )
            });
        });
        wire.initialize_ready(json!({
            "processId": null,
            "rootUri": uri::from_path(workspace.path()).0,
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "initializationOptions": {"jobs": 1},
            "trace": "messages"
        }))
        .await;
        wire.wait_for_usage_collection().await;
        wire.send_request(1, "test/heldBatch", Value::Null).await;
        let answer = wire.response(1).await;
        assert_eq!(answer["result"]["runs"], 2, "{answer}");
        assert!(answer["result"]["found"].as_u64().unwrap() > 0, "{answer}");
    }

    /// REQ-1300, REQ-8796, REQ-9887: a batch whose client asks for 16 jobs
    /// takes its workers from the background budget, so at the edit, and
    /// again while the round after it runs, the live handles stay within
    /// the budget and under the guard's limit, and the guard stays idle.
    /// The batch the edit cancelled goes on inside the same run on the
    /// edited text. Files the edit left alone keep their syntax stage memos;
    /// the semantic stage also stays memoized when the edited file already
    /// has LOW durability.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parallel_batch_across_an_edit_stays_within_the_budget() {
        parallel_batch_across_edit(false).await;
        parallel_batch_across_edit(true).await;
    }

    async fn parallel_batch_across_edit(unsaved_on_open: bool) {
        // In the second case the open buffer already differs from disk, so
        // the subsequent body edit changes no input's durability. In the
        // first case an identical open leaves the disk text at MEDIUM and
        // the edit lowers it to LOW, which Salsa cannot backdate.
        let workspace = tempfile::tempdir().expect("a workspace");
        for i in 0..FILES {
            let disk_text = if i == 0 && unsaved_on_open {
                "class F0 { int f() { return 0; } }\n".to_owned()
            } else {
                text(i)
            };
            let written = std::fs::write(workspace.path().join(format!("F{i}.java")), disk_text);
            assert!(written.is_ok(), "{written:?}");
        }
        let edited = uri::from_path(&workspace.path().join(EDITED)).0;
        let (started, holding) = mpsc::channel();
        let hold = Arc::new(AtomicBool::new(true));
        // Round two holds the same unit until the test has sampled it.
        let (resumed, holding_again) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Arc::new(parking_lot::Mutex::new(released));
        let hold_again = Arc::new(AtomicBool::new(true));
        let priority = crate::priority::PriorityLayer::for_jobs(Jobs::pool(JOBS));
        let first = edited.clone();
        let mut wire = Wire::serve_with_priority(&priority, move |router| {
            router.request::<HeldBatch, _>(move |state, _| {
                let mapper = state.uri_mapper();
                let mut targets: Vec<Target> = state
                    .workspace
                    .db
                    .workspace()
                    .into_iter()
                    .flat_map(|workspace| workspace.files(&state.workspace.db).iter().copied())
                    .map(|file| Target {
                        file,
                        views: state.workspace.vfs.ids_of(file),
                        uri: mapper.uri(file, state.workspace.vfs.file_path(file)),
                        version: None,
                        // The request names every file, as a pull does.
                        demand: Demand::Requested,
                    })
                    .collect();
                // Every target is requested, so the batch runs in this order.
                targets.sort_by_key(|target| (target.uri.0 != first, target.file));
                let edited_target = targets.first().expect("the edited file is in the batch");
                assert_eq!(edited_target.uri.0, first);
                let expected = if unsaved_on_open {
                    salsa::Durability::LOW
                } else {
                    salsa::Durability::MEDIUM
                };
                for &view in &edited_target.views {
                    assert_eq!(state.workspace.db.file_durability(view), Some(expected));
                }
                let batch = Batch::new(state, targets);
                let (started, hold) = (started.clone(), hold.clone());
                let (resumed, released, hold_again) =
                    (resumed.clone(), released.clone(), hold_again.clone());
                let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                // No later edit's own job redoes this one, so the batch goes
                // on after an edit, on the edited text.
                spawn_resuming_job(state, "held batch", Reruns::ALWAYS, move |snapshots| {
                    let runs = runs.fetch_add(1, Ordering::SeqCst) + 1;
                    let mut rounds = 1;
                    let mut first: FxHashMap<usize, Stages> = FxHashMap::default();
                    let mut syntax_reused = 0;
                    let mut semantic_reused = 0;
                    let analyzed = batch.diagnostics(snapshots, |db, plan, event| match event {
                        DriverEvent::Finished(index, report) => {
                            if index == HELD && hold.swap(false, Ordering::SeqCst) {
                                // Held as a slow unit would be, until the
                                // edit cancels the round, which goes on to
                                // see the rest of its units cancelled.
                                let held =
                                    salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                                        hold_until_cancelled(db, &started);
                                    }));
                                assert!(held.is_err(), "the edit cancelled the round");
                            }
                            if index == HELD
                                && rounds == 2
                                && hold_again.swap(false, Ordering::SeqCst)
                            {
                                let _ = resumed.send(());
                                let _ = released.lock().recv_timeout(Duration::from_secs(30));
                            }
                            // The edited target is first. None of its views
                            // can establish reuse for an unaffected file.
                            if plan.owner(index) == 0 {
                                return;
                            }
                            let Some(result) = stages(db, report.unit) else {
                                return;
                            };
                            if rounds == 1 {
                                first.insert(index, result);
                            } else if let Some(kept) = first.get(&index) {
                                syntax_reused +=
                                    usize::from(Arc::ptr_eq(&kept.syntax, &result.syntax));
                                semantic_reused +=
                                    usize::from(Arc::ptr_eq(&kept.semantic, &result.semantic));
                            }
                        }
                        DriverEvent::Cancelled(_) => {}
                        DriverEvent::Requeued { .. } => rounds += 1,
                    })?;
                    let edited = batch
                        .targets
                        .iter()
                        .position(|target| target.uri.0.ends_with(EDITED))
                        .map_or(0..0, |owner| analyzed.plan.ranges[owner].clone());
                    let reports = &analyzed.reports[edited];
                    for &view in &batch.targets[0].views {
                        assert_eq!(
                            analyzed.db.file_durability(view),
                            Some(salsa::Durability::LOW)
                        );
                    }
                    Some(Converged {
                        found: reports.iter().map(|r| r.diagnostics.len()).sum(),
                        total: analyzed.reports.iter().map(|r| r.diagnostics.len()).sum(),
                        runs,
                        rounds,
                        syntax_reused,
                        semantic_reused,
                    })
                });
                std::future::ready(Ok(Value::Null))
            });
            router.request::<Live, _>(|state, _| {
                let budget = state.background.as_ref();
                std::future::ready(Ok(json!({
                    "snapshots": state.workspace.db.outstanding_snapshots(),
                    "taken": budget.map(Budget::taken),
                    "slots": budget.map(Budget::slots),
                })))
            });
            on_job::<Converged>(router, |state, converged| {
                let Converged {
                    found,
                    total,
                    runs,
                    rounds,
                    syntax_reused,
                    semantic_reused,
                } = converged;
                let report = json!({
                    "found": found, "total": total, "runs": runs,
                    "rounds": rounds, "syntax_reused": syntax_reused,
                    "semantic_reused": semantic_reused,
                });
                crate::window::log_info(&state.client, format!("held batch converged: {report}"));
            });
        });
        // A pull client, so the open warms one file serially and no
        // publish runs a batch of its own.
        wire.initialize_ready(json!({
            "processId": null,
            "rootUri": uri::from_path(workspace.path()).0,
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "initializationOptions": {"jobs": JOBS},
            "trace": "messages"
        }))
        .await;
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": edited, "languageId": "java", "version": 1, "text": text(0),
            }}),
        )
        .await;
        wire.wait_for_usage_collection().await;
        settle(&mut wire).await;

        wire.send_request(1, "test/heldBatch", Value::Null).await;
        assert!(wire.response(1).await.get("result").is_some());
        holding
            .recv_timeout(Duration::from_secs(30))
            .expect("the batch holds a report");
        // What the edit will find: the batch's handles, and the permits
        // background work holds.
        wire.send_request(2, "test/live", Value::Null).await;
        let live = wire.response(2).await["result"].clone();
        let count = |key: &str| live[key].as_u64().expect("a count");
        let (snapshots, taken, slots) = (count("snapshots"), count("taken"), count("slots"));
        assert_eq!(
            slots, 8,
            "16 jobs size the budget at half the guard's limit: {live}"
        );
        assert!(
            snapshots > 2,
            "the batch runs in parallel at the edit: {live}"
        );
        assert!(snapshots <= taken, "each handle holds a permit: {live}");
        assert!(
            taken + 2 <= slots,
            "the batch leaves two permits for requests: {live}"
        );
        assert!(
            snapshots <= crate::guard::MAX_OUTSTANDING_SNAPSHOTS as u64,
            "a lone batch leaves the guard headroom: {live}"
        );

        // Background requests for the open document answer while the
        // batch holds its workers, never after its last unit (REQ-9882).
        answer_beside_the_batch(&mut wire, &edited, 3).await;
        assert!(
            !wire.seen().iter().any(converged),
            "the batch was still held when the requests answered"
        );

        wire.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": edited, "version": 2},
                "contentChanges": [{"text": EDITED_TEXT}]
            }),
        )
        .await;
        holding_again
            .recv_timeout(Duration::from_secs(30))
            .expect("the round after the edit holds a report");
        // The round the edit requeued takes its snapshots under the same
        // budget the first one did. The edit also starts a job of its own on
        // a permit the batch left. The held batch keeps every permit it took,
        // so what is still taken once that job ends is the batch's.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let live = loop {
            wire.send_request(6, "test/live", Value::Null).await;
            let live = wire.response(6).await["result"].clone();
            let is_reserve_free = live["taken"].as_u64().is_some_and(|n| n + 2 <= slots);
            if is_reserve_free || std::time::Instant::now() > deadline {
                break live;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let count = |key: &str| live[key].as_u64().expect("a count");
        let (snapshots, taken) = (count("snapshots"), count("taken"));
        assert!(snapshots >= 1, "round two holds its snapshot: {live}");
        assert!(snapshots <= taken, "each handle holds a permit: {live}");
        assert!(
            taken + 2 <= slots,
            "round two leaves two permits for requests: {live}"
        );
        assert!(
            snapshots <= crate::guard::MAX_OUTSTANDING_SNAPSHOTS as u64,
            "round two leaves the guard headroom: {live}"
        );
        let _ = release.send(());
        let converged = wire.until(converged).await;
        let report: Value = converged["params"]["message"]
            .as_str()
            .and_then(|text| text.strip_prefix("held batch converged: "))
            .and_then(|report| serde_json::from_str(report).ok())
            .unwrap_or_default();
        let count = |key: &str| report[key].as_u64().unwrap_or_default();
        assert_ne!(
            count("found"),
            0,
            "the batch analyzed the edited text: {report}"
        );
        assert_eq!(
            count("runs"),
            1,
            "the batch went on inside its run: {report}"
        );
        assert!(
            count("rounds") >= 2,
            "the edit requeued the batch: {report}"
        );
        assert_eq!(
            count("total"),
            count("found"),
            "only the edited file reports: {report}"
        );
        assert!(
            count("syntax_reused") > 0,
            "a file the edit left alone kept its syntax stage memo: {report}"
        );
        if unsaved_on_open {
            assert!(
                count("semantic_reused") > 0,
                "a file the LOW-durability edit left alone kept its semantic stage memo: {report}"
            );
        }
        // An editor request after the update answers on the edited text.
        wire.send_request(
            5,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": edited}}),
        )
        .await;
        let pulled = wire.response(5).await;
        assert_eq!(pulled["result"]["kind"], "full", "{pulled}");
        assert_ne!(pulled["result"]["items"], json!([]), "{pulled}");
        assert!(
            !wire.seen().iter().any(|m| m["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("database snapshots were live"))),
            "the edit found the guard idle: {:?}",
            wire.seen()
        );
    }

    /// REQ-1300, REQ-9882: a workspace pull at 16 jobs runs its batch on
    /// the background budget's workers and leaves a document pull and a
    /// code lens request room to answer before the pull does.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_workspace_pull_leaves_document_requests_room() {
        let workspace = tempfile::tempdir().expect("a workspace");
        for i in 0..FILES {
            let written = std::fs::write(workspace.path().join(format!("F{i}.java")), text(i));
            assert!(written.is_ok(), "{written:?}");
        }
        let edited = uri::from_path(&workspace.path().join(EDITED)).0;
        let priority = crate::priority::PriorityLayer::for_jobs(Jobs::pool(JOBS));
        let mut wire = Wire::serve_with_priority(&priority, |router| {
            router.request::<Live, _>(|state, _| {
                let budget = state.background.as_ref();
                std::future::ready(Ok(json!({
                    "snapshots": state.workspace.db.outstanding_snapshots(),
                    "taken": budget.map(Budget::taken),
                })))
            });
        });
        wire.initialize_ready(json!({
            "processId": null,
            "rootUri": uri::from_path(workspace.path()).0,
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "initializationOptions": {"jobs": JOBS},
            "trace": "messages"
        }))
        .await;
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": edited, "languageId": "java", "version": 1, "text": text(0),
            }}),
        )
        .await;
        wire.wait_for_usage_collection().await;
        settle(&mut wire).await;

        wire.send_request(1, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        // The pull's batch has taken its workers once background work
        // holds more permits than the pull's own.
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                wire.send_request(-3, "test/live", Value::Null).await;
                let live = wire.response(-3).await;
                if live["result"]["taken"]
                    .as_u64()
                    .is_some_and(|taken| taken > 2)
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("the pull's batch runs on workers");
        answer_beside_the_batch(&mut wire, &edited, 2).await;
        assert!(
            !wire.seen().iter().any(|m| m["id"] == 1),
            "the document requests answered before the workspace pull"
        );
        // The files are clean, and a clean file the client holds no result
        // for is left out (REQ-9856).
        let pulled = wire.response(1).await;
        assert_eq!(pulled["result"]["items"], json!([]), "{pulled}");
    }

    /// A workspace pull after a body-only edit reuses retained reports from the
    /// shared `DiagnosticCache` for untouched files even when the workspace
    /// exceeds Salsa's bounded LRU limits (`full_cst = 64`,
    /// `function_body`/`inference` = `128`), and clears the cache on a
    /// signature edit so callers refresh.
    #[tokio::test(flavor = "multi_thread")]
    async fn workspace_pull_after_body_edit_reuses_untouched_files_past_lru_cap() {
        let workspace = tempfile::tempdir().expect("a workspace");
        for i in 0..FILES {
            let written = std::fs::write(workspace.path().join(format!("F{i}.java")), text(i));
            assert!(written.is_ok(), "{written:?}");
        }
        let edited = uri::from_path(&workspace.path().join(EDITED)).0;
        let priority = crate::priority::PriorityLayer::for_jobs(Jobs::Serial);
        let mut wire = Wire::serve_with_priority(&priority, |router| {
            router.request::<Live, _>(|state, _| {
                std::future::ready(Ok(json!({
                    "snapshots": state.workspace.db.outstanding_snapshots(),
                })))
            });
        });
        wire.initialize_ready(json!({
            "processId": null,
            "rootUri": uri::from_path(workspace.path()).0,
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "initializationOptions": {"jobs": 1},
            "trace": "messages"
        }))
        .await;
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": edited, "languageId": "java", "version": 1, "text": text(0),
            }}),
        )
        .await;
        wire.wait_for_usage_collection().await;
        settle(&mut wire).await;

        // Initial workspace pull populates the shared DiagnosticCache for all
        // 96 files (exceeding full_cst LRU 64 and body/inference LRU 128).
        wire.send_request(1, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        let initial = wire.response(1).await;
        assert_eq!(initial["result"]["items"], json!([]), "{initial}");
        settle(&mut wire).await;

        // Body-only edit to F0.java introducing a syntax error inside the body.
        wire.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": edited, "version": 2},
                "contentChanges": [{"text": EDITED_TEXT}]
            }),
        )
        .await;

        let before = vlie_analysis::counters::work_counts();
        wire.send_request(2, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        let after_body = wire.response(2).await;
        let body_delta =
            vlie_common::counters::delta(&before, &vlie_analysis::counters::work_counts());
        let items = after_body["result"]["items"]
            .as_array()
            .expect("workspace diagnostic items");
        assert_eq!(
            items.len(),
            1,
            "only edited F0.java has diagnostics: {after_body}"
        );
        assert_eq!(items[0]["uri"], edited, "{after_body}");
        assert_ne!(items[0]["items"], json!([]), "{after_body}");

        let counter = |work: &[vlie_common::counters::WorkCount], name: &str| -> u64 {
            work.iter()
                .find(|entry| entry.name == name)
                .map_or(0, |entry| entry.value)
        };
        assert_eq!(
            counter(&body_delta, "files_collected"),
            1,
            "workspace pull after body edit must collect only the edited file: {body_delta:?}"
        );
        assert_eq!(
            counter(&body_delta, "full_parses"),
            1,
            "workspace pull after body edit must not re-parse untouched files: {body_delta:?}"
        );
        assert_eq!(
            counter(&body_delta, "semantic_files"),
            1,
            "workspace pull after body edit must not re-check untouched files: {body_delta:?}"
        );
        // F0.java has 2 bodies (`f` and the implicit constructor); 95 untouched
        // files hold 570 methods that must not re-run.
        assert!(
            counter(&body_delta, "bodies_lowered") <= 2,
            "workspace pull after body edit must not re-lower untouched bodies: {body_delta:?}"
        );
        assert!(
            counter(&body_delta, "bodies_inferred") <= 2,
            "workspace pull after body edit must not re-infer untouched bodies: {body_delta:?}"
        );
        assert!(
            counter(&body_delta, "flow_bodies") <= 2,
            "workspace pull after body edit must not re-run flow on untouched bodies: {body_delta:?}"
        );

        // Signature edit to F0.java must clear the cache so workspace pull
        // re-checks the workspace.
        settle(&mut wire).await;
        wire.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": edited, "version": 3},
                "contentChanges": [{"text": "class F0 { String f() { return \"ok\"; } }\n"}]
            }),
        )
        .await;
        let before_sig = vlie_analysis::counters::work_counts();
        wire.send_request(3, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        let after_sig = wire.response(3).await;
        let sig_delta =
            vlie_common::counters::delta(&before_sig, &vlie_analysis::counters::work_counts());
        assert_eq!(after_sig["result"]["items"], json!([]), "{after_sig}");
        assert!(
            counter(&sig_delta, "full_parses") > 1,
            "signature edit must invalidate untouched cached files: {sig_delta:?}"
        );
    }

    /// SPC-0262: a workspace pull after a body edit preserves delivery order
    /// across cached and uncached files — active open document first, other
    /// open documents next, and closed files in exact workspace order.
    #[tokio::test(flavor = "multi_thread")]
    async fn workspace_pull_preserves_delivery_order_across_cached_and_uncached_targets() {
        let workspace = tempfile::tempdir().expect("a workspace");
        let files = [
            ("F0.java", "public class F0 { int bad = true; }\n"),
            (
                "F1.java",
                "public class F1 { public void before() { int a = 1; } public void run() {} int bad = true; }\n",
            ),
            ("F2.java", "public class F2 { int bad = true; }\n"),
            ("F3.java", "public class F3 extends F1 { void run() {} }\n"),
            ("F4.java", "public class F4 { int bad = true; }\n"),
        ];
        for (name, content) in files {
            std::fs::write(workspace.path().join(name), content).unwrap();
        }
        let u = |name: &str| uri::from_path(&workspace.path().join(name)).0;
        let priority = crate::priority::PriorityLayer::for_jobs(Jobs::Serial);
        let mut wire = Wire::serve_with_priority(&priority, |router| {
            router.request::<Live, _>(|state, _| {
                std::future::ready(Ok(json!({
                    "snapshots": state.workspace.db.outstanding_snapshots(),
                })))
            });
        });
        wire.initialize_ready(json!({
            "processId": null,
            "rootUri": uri::from_path(workspace.path()).0,
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "initializationOptions": {"jobs": 1},
            "trace": "messages"
        }))
        .await;
        // Open F0 first, then F1 so F1 is the active open document.
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": u("F0.java"), "languageId": "java", "version": 1, "text": files[0].1,
            }}),
        )
        .await;
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": u("F1.java"), "languageId": "java", "version": 1, "text": files[1].1,
            }}),
        )
        .await;
        wire.wait_for_usage_collection().await;
        settle(&mut wire).await;

        // First pull caches all 5 files and establishes workspace order of closed files.
        wire.send_request(1, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        let initial = wire.response(1).await;
        let uris_of = |response: &Value| -> Vec<String> {
            response["result"]["items"]
                .as_array()
                .expect("items array")
                .iter()
                .map(|item| item["uri"].as_str().expect("uri").to_owned())
                .collect()
        };
        let initial_uris = uris_of(&initial);
        assert_eq!(initial_uris.len(), 5, "{initial}");
        assert_eq!(initial_uris[0], u("F1.java"), "active open file first");
        assert_eq!(initial_uris[1], u("F0.java"), "other open file second");
        let closed_workspace_order = initial_uris[2..].to_vec();
        settle(&mut wire).await;

        // Body-only edit in active F1.java shifts `run()`, invalidating active
        // F1.java and closed F3.java (via `OverrideWeakerAccess` related
        // location) while F0, F2, and F4 stay cached.
        wire.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": u("F1.java"), "version": 2},
                "contentChanges": [{
                    "text": "public class F1 { public void before() { int a = 1; int b = a + 2; } public void run() {} int bad = true; }\n"
                }]
            }),
        )
        .await;
        wire.send_request(2, "workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        let after_edit = wire.response(2).await;
        let after_uris = uris_of(&after_edit);
        assert_eq!(
            after_uris,
            [vec![u("F1.java"), u("F0.java")], closed_workspace_order,].concat(),
            "cached and uncached targets must preserve active-open, other-open, workspace-closed order"
        );
    }

    struct Stages {
        syntax: Arc<[Diagnostic]>,
        semantic: Arc<[Diagnostic]>,
    }

    /// The results of two diagnostic stages for `unit`, which Salsa memoizes,
    /// unlike the report the driver composes from the stages, or `None` when
    /// a change cancelled `db`'s revision. A stage that runs again returns a
    /// new allocation even for equal findings.
    fn stages(db: &VlieDatabase, unit: SourceFile) -> Option<Stages> {
        // The queries leave no partial state on cancellation.
        salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| Stages {
            syntax: vlie_parser::queries::syntax_diagnostics(db, unit),
            semantic: vlie_analysis::semantic_diagnostics(db, unit),
        }))
        .ok()
    }

    /// Whether `message` is the log line of a held batch that ran to the
    /// end.
    fn converged(message: &Value) -> bool {
        message["method"] == "window/logMessage"
            && message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.starts_with("held batch converged"))
    }

    /// Send a document pull and a code lens request for `uri`, as
    /// requests `id` and `id + 1`, and check both answer.
    async fn answer_beside_the_batch(wire: &mut Wire, uri: &str, id: i64) {
        let document = json!({"textDocument": {"uri": uri}});
        wire.send_request(id, "textDocument/diagnostic", document.clone())
            .await;
        wire.send_request(id + 1, "textDocument/codeLens", document)
            .await;
        let pulled = wire.response(id).await;
        assert_eq!(pulled["result"]["kind"], "full", "{pulled}");
        let lenses = wire.response(id + 1).await;
        assert!(lenses.get("result").is_some(), "{lenses}");
    }

    /// Wait until no snapshot is live, as the opens' warm-ups end.
    async fn settle(wire: &mut Wire) {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                wire.send_request(-2, "test/live", Value::Null).await;
                if wire.response(-2).await["result"]["snapshots"] == 0 {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the opens' snapshots dropped");
    }
}
