// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics batch push and workspace pulls run: the files it
//! reports on, the units it analyzes in which order, and the workers the
//! background budget lets it run (REQ-1300, REQ-8796).

use std::ops::Range;

use gen_lsp_types::Uri;
use vlie_analysis::{Jobs, Schedule, UnitReport};
use vlie_common::FileId;
use vlie_salsa::{DiagnosticsConfig, SourceFile, VlieDatabase};
use vlie_service::diagnostics::Demand;

use crate::diagnostics::{
    FileReport, Rendering, file_diagnostics_from_reports, resume_cancellation,
};
use crate::priority::{Budget, Workers};
use crate::server::ServerState;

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
    pub(super) config: Option<DiagnosticsConfig>,
    pub(super) rendering: Rendering,
}

/// Each target owns one contiguous range of units, in physical-view order.
pub(super) struct Plan {
    units: Vec<SourceFile>,
    pub(super) ranges: Vec<Range<usize>>,
    schedule: Schedule,
}

pub(crate) fn analysis_jobs(state: &ServerState) -> Jobs {
    vlie_analysis::resolve_jobs(
        state.requested_jobs,
        state.project_config.as_ref().and_then(|c| c.analysis.jobs),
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
            config: state.delivery.config,
            rendering: state.delivery.rendering,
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

    /// Every unit of `plan` analyzed on `db`, at the startup level the
    /// database has reached, with `on_report` seeing each report as the
    /// driver delivers it.
    ///
    /// The batch runs on the permit of the request or job that calls it,
    /// which backs `db`, and each worker clones a handle of its own, so it
    /// runs only the workers the background budget has permits free for
    /// now, and returns them when it ends or unwinds: the handles a batch
    /// holds never outnumber the permits, and background work never holds
    /// more handles than the budget (REQ-1300, REQ-8796).
    pub(super) fn diagnostics(
        &self,
        db: &VlieDatabase,
        plan: &Plan,
        on_report: impl FnMut(usize, &UnitReport),
    ) -> Vec<UnitReport> {
        let wanted = self.jobs.threads().min(plan.units.len());
        let workers = self
            .budget
            .as_ref()
            .map_or_else(Workers::serial, |budget| budget.workers(wanted));
        // Only the stages the startup level supports: a type stage run before
        // the index and classpath load reports names it can't see yet.
        let reports = vlie_analysis::diagnostics_for_streaming_at(
            db,
            &plan.units,
            &plan.schedule,
            workers.jobs(),
            db.availability(),
            on_report,
        );
        drop(workers);
        reports.unwrap_or_else(|_| resume_cancellation(db))
    }

    pub(super) fn render(&self, db: &VlieDatabase, reports: &[UnitReport]) -> FileReport {
        let views: Vec<_> = reports
            .iter()
            .map(|r| (r.unit, r.diagnostics.as_ref()))
            .collect();
        file_diagnostics_from_reports(db, &views, self.config, self.rendering)
    }
}
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};
    use vlie_salsa::Db;

    use super::*;
    use crate::executor::{Reruns, on_job, spawn_job};
    use crate::guard::tests::{Wire, hold_until_cancelled};
    use crate::uri;

    /// The jobs the scenario's client asks for, as a 16-CPU host has.
    const JOBS: usize = 16;

    /// Workspace files in the batch: enough that every worker still holds
    /// its handle while the first report waits, blocked on the full
    /// completion channel with the rest of the batch still to run.
    const FILES: usize = 96;

    /// Methods in each file but the first, so that each of those takes
    /// longer to analyze than the first, whose report the batch holds, and
    /// the workers can't run out of files before it arrives.
    const METHODS: usize = 6;

    /// The file the update edits, which the batch analyzes first.
    const EDITED: &str = "F0.java";

    /// The text of workspace file `i`.
    fn text(i: usize) -> String {
        if i == 0 {
            return "class F0 {}\n".to_owned();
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
    /// as a background job, as a push publish does, whose first run holds
    /// its first report until a write cancels it.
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

    /// The diagnostics a batch that ran to the end found in [`EDITED`].
    struct Converged(usize);

    /// REQ-1300, REQ-8796: a batch whose client asks for 16 jobs takes its
    /// workers from the background budget, so at the edit the live handles
    /// stay within the budget and under the guard's limit, the guard stays
    /// idle, and the batch the edit cancelled runs again to the end on the
    /// edited text.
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
        let priority = crate::priority::PriorityLayer::for_jobs(Jobs::pool(JOBS));
        let first = edited.clone();
        let mut wire = Wire::serve_with_priority(priority, move |router| {
            router.request::<HeldBatch, _>(move |state, _| {
                let mapper = state.uri_mapper();
                let mut targets: Vec<Target> = state
                    .db
                    .workspace()
                    .into_iter()
                    .flat_map(|workspace| workspace.files(&state.db).iter().copied())
                    .map(|file| Target {
                        file,
                        views: state.vfs.ids_of(file),
                        uri: mapper.uri(file, state.vfs.file_path(file)),
                        version: None,
                        // The request names every file, as a pull does.
                        demand: Demand::Requested,
                    })
                    .collect();
                // No target is open, so the batch runs them in this order.
                targets.sort_by_key(|target| (target.uri.0 != first, target.file));
                let batch = Batch::new(state, targets);
                let (started, hold) = (started.clone(), hold.clone());
                // No later edit's own job redoes this one, so an edit
                // reruns it on the edited text.
                spawn_job(state, "held batch", Reruns::ALWAYS, move |db| {
                    let plan = batch.plan(db);
                    let reports = batch.diagnostics(db, &plan, |_, _| {
                        if hold.swap(false, Ordering::SeqCst) {
                            hold_until_cancelled(db, &started);
                        }
                    });
                    let edited = batch
                        .targets
                        .iter()
                        .position(|target| target.uri.0.ends_with(EDITED))
                        .map_or(0..0, |owner| plan.ranges[owner].clone());
                    Converged(reports[edited].iter().map(|r| r.diagnostics.len()).sum())
                });
                std::future::ready(Ok(Value::Null))
            });
            router.request::<Live, _>(|state, _| {
                let budget = state.background.as_ref();
                std::future::ready(Ok(json!({
                    "snapshots": state.db.outstanding_snapshots(),
                    "taken": budget.map(Budget::taken),
                    "slots": budget.map(Budget::slots),
                })))
            });
            on_job::<Converged>(router, |state, Converged(found)| {
                crate::window::log_info(&state.client, format!("held batch converged: {found}"));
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
            .expect("the batch holds its first report");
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
                "contentChanges": [{"text": "class F0 {\n"}]
            }),
        )
        .await;
        let converged = wire.until(converged).await;
        assert_ne!(
            converged["params"]["message"], "held batch converged: 0",
            "the rerun analyzed the edited text"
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
        let mut wire = Wire::serve_with_priority(priority, |router| {
            router.request::<Live, _>(|state, _| {
                let budget = state.background.as_ref();
                std::future::ready(Ok(json!({
                    "snapshots": state.db.outstanding_snapshots(),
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
