// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics batch push and workspace pulls run: the files it
//! reports on, the units it analyzes in which order, and the workers the
//! background budget lets it run (REQ-1300, REQ-8796). A batch a change
//! cancels goes on inside its run on the newer snapshots the executor
//! grants, so the stages of the units the change left alone come back as
//! memo hits
//! (REQ-9887).

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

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
    /// gave out before a round finished clean.
    ///
    /// The plan is made on the first snapshot, and every round runs it: a
    /// round's snapshot comes only under the run's rerun rules, which never
    /// go on after a reload, so its files keep their ids.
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
        mut events: impl FnMut(&VlieDatabase, &Plan, DriverEvent<'_>),
    ) -> Option<Analyzed> {
        let first = snapshots.next()?;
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
            || first.take().or_else(|| snapshots.next()),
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
    use std::sync::atomic::{AtomicBool, Ordering};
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
    /// the runs and rounds it took, and the files whose round-one stage
    /// result ([`stage`]) a later round got back as the same memoized value.
    struct Converged {
        found: usize,
        runs: usize,
        rounds: usize,
        reused: usize,
    }

    /// REQ-1300, REQ-8796, REQ-9887: a batch whose client asks for 16 jobs
    /// takes its workers from the background budget, so at the edit, and
    /// again while the round after it runs, the live handles stay within
    /// the budget and under the guard's limit, and the guard stays idle.
    /// The batch the edit cancelled goes on inside the same run on the
    /// edited text, and the files the edit left alone keep their memoized
    /// stage results.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parallel_batch_across_an_edit_stays_within_the_budget() {
        // Files on disk, which no open warms the diagnostics of.
        let workspace = tempfile::tempdir().expect("a workspace");
        for i in 0..FILES {
            let written = std::fs::write(workspace.path().join(format!("F{i}.java")), text(i));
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
                // No target is open, so the batch runs them in this order.
                targets.sort_by_key(|target| (target.uri.0 != first, target.file));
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
                    let mut first: FxHashMap<usize, Arc<[Diagnostic]>> = FxHashMap::default();
                    let mut reused = 0;
                    let analyzed = batch.diagnostics(snapshots, |db, _, event| match event {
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
                            let Some(result) = stage(db, report.unit) else {
                                return;
                            };
                            if rounds == 1 {
                                first.insert(index, result);
                            } else if first
                                .get(&index)
                                .is_some_and(|kept| Arc::ptr_eq(kept, &result))
                            {
                                reused += 1;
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
                    Some(Converged {
                        found: reports.iter().map(|r| r.diagnostics.len()).sum(),
                        runs,
                        rounds,
                        reused,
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
                    runs,
                    rounds,
                    reused,
                } = converged;
                let report = json!({
                    "found": found, "runs": runs, "rounds": rounds, "reused": reused,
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
        assert!(
            count("reused") > 0,
            "a file the edit left alone kept its memoized stage result: {report}"
        );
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

    /// The result of one diagnostic stage for `unit`, which Salsa memoizes,
    /// unlike the report the driver composes from the stages, or `None` when
    /// a change cancelled `db`'s revision. A stage that runs again returns a
    /// new allocation even for equal findings.
    fn stage(db: &VlieDatabase, unit: SourceFile) -> Option<Arc<[Diagnostic]>> {
        // The query leaves no partial state on cancellation.
        salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            vlie_analysis::semantic_diagnostics(db, unit)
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
