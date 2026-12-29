// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The priority layer: interactive requests never wait behind background
//! ones (REQ-1300, ADR-8790).
//!
//! Background requests, the workspace-wide searches and diagnostic pulls,
//! take a permit from a pool smaller than the worker count before they run.
//! Every other request runs at once. So however many background requests are
//! in flight, a worker stays free for completion, hover or go-to-definition,
//! which the user waits on. The pool also bounds the database handles
//! background work holds (`budget`).

mod budget;
mod scope;

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, LspService, ResponseError};
use tokio::sync::Semaphore;
use tower::{Layer, Service};

pub(crate) use self::budget::{Budget, Workers};
use self::scope::with_background_pool;
pub(crate) use self::scope::{carry_background, claim_background_pool};

/// Whether a request with `method` runs in the background pool.
pub fn is_background(method: &str) -> bool {
    matches!(
        method,
        "textDocument/diagnostic"
            | "workspace/diagnostic"
            | "workspace/symbol"
            | "workspaceSymbol/resolve"
            | "textDocument/references"
            | "callHierarchy/incomingCalls"
            | "callHierarchy/outgoingCalls"
            | "typeHierarchy/supertypes"
            | "typeHierarchy/subtypes"
            | "textDocument/codeLens"
            | "workspace/willRenameFiles"
            | "workspace/executeCommand"
            | "vlie/textSearch"
    )
}

/// Construct the analysis scheduler using the LSP snapshot budget for its
/// background lane. Daemon sessions share the returned scheduler.
///
/// # Errors
/// Returns the error from starting the analysis pool.
pub fn scheduler(jobs: vlie_analysis::Jobs) -> std::io::Result<vlie_common::scheduler::Scheduler> {
    vlie_common::scheduler::Scheduler::new(jobs.threads(), Budget::slots_for_jobs(jobs))
}

/// Builds [`Priority`] layers sharing one background pool.
#[derive(Clone)]
pub struct PriorityLayer {
    budget: Budget,
}

impl PriorityLayer {
    /// A layer whose background pool holds `slots` permits, at least one.
    pub fn new(slots: usize) -> Self {
        PriorityLayer {
            budget: Budget::new(slots),
        }
    }

    /// A pool sized for `jobs`: one permit for each worker beside a batch's
    /// coordinator, `jobs - 1`, at most half the snapshot guard's limit of
    /// 16 live database snapshots, and at least one.
    pub fn for_jobs(jobs: vlie_analysis::Jobs) -> Self {
        PriorityLayer {
            budget: Budget::for_jobs(jobs),
        }
    }

    /// [`PriorityLayer::for_jobs`] at this machine's job count: `VLIE_JOBS`,
    /// as `vlie check` reads it, or the machine's parallelism (SPC-0880).
    pub fn for_this_machine() -> Self {
        let (jobs, _) = vlie_analysis::resolve_jobs(None, None);
        PriorityLayer::for_jobs(jobs)
    }

    /// Share the background admission budget of the analysis scheduler.
    pub fn shared(scheduler: &vlie_common::scheduler::Scheduler) -> Self {
        Self {
            budget: Budget::shared(scheduler),
        }
    }

    /// The background budget, which the server's snapshot jobs and their
    /// batches' workers share with the requests this layer admits.
    pub(crate) fn budget(&self) -> Budget {
        self.budget.clone()
    }
}

impl<S> Layer<S> for PriorityLayer {
    type Service = Priority<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Priority {
            inner,
            background: self.budget.pool(),
        }
    }
}

/// The priority layer over service `S`.
pub struct Priority<S> {
    inner: S,
    background: Arc<Semaphore>,
}

impl<S> Service<AnyRequest> for Priority<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = ResponseError;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, ResponseError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        if !is_background(&request.method) {
            return Box::pin(self.inner.call(request));
        }
        background_call(self.background.clone(), || self.inner.call(request))
    }
}

/// Dispatch an admitted background request with the executor's permit
/// scope, including a request whose handler waited for a file-operation
/// stage before it could run.
pub(crate) fn background_call<T, F>(
    pool: Arc<Semaphore>,
    dispatch: impl FnOnce() -> F,
) -> Pin<Box<dyn Future<Output = Result<T, ResponseError>> + Send>>
where
    F: Future<Output = Result<T, ResponseError>> + Send + 'static,
{
    let (future, claimed) = with_background_pool(pool.clone(), dispatch);
    if claimed {
        // The executor owns permit acquisition before taking a snapshot.
        return Box::pin(future);
    }
    Box::pin(async move {
        let _permit = pool.acquire_owned().await.ok();
        future.await
    })
}

impl<S> LspService for Priority<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
{
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.notify(notification)
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.emit(event)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use async_lsp::ErrorCode;
    use gen_lsp_types::{
        DocumentDiagnosticReport, DocumentDiagnosticRequest, FullDocumentDiagnosticReport,
        LspRequestMethod, MessageDirection, RelatedFullDocumentDiagnosticReport, Request,
        WorkspaceSymbolRequest, WorkspaceSymbolResponse,
    };
    use parking_lot::Mutex;
    use salsa::Database;
    use serde_json::{Value, json};
    use tokio::sync::oneshot;
    use vlie_salsa::VlieDatabase;

    use super::*;
    use crate::cancellation::SERVER_CANCELLED;
    use crate::executor::{
        Reruns, on_each_job, on_job, request_snapshot, spawn_disk_job, spawn_job,
    };
    use crate::guard::tests::Wire;
    use crate::router::Router;
    use crate::server::ServerState;

    /// How long a test waits for held work to reach its thread.
    const ENTERED_WITHIN: Duration = Duration::from_secs(10);

    /// How long held work holds its thread at most, so a test whose release
    /// never comes fails instead of hanging.
    const HELD_AT_MOST: Duration = Duration::from_secs(30);

    /// The live snapshot count, answered on the main loop.
    enum OutstandingSnapshots {}

    impl Request for OutstandingSnapshots {
        type Params = Value;
        type Result = usize;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/outstandingSnapshots");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// Spawn a snapshot job, as a diagnostic push does, that holds its
    /// thread when `params.hold` is true and counts its run otherwise.
    enum SpawnJob {}

    impl Request for SpawnJob {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/spawnJob");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// Spawn a disk job, as indexing does, that holds its thread.
    enum SpawnDiskJob {}

    impl Request for SpawnDiskJob {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/spawnDiskJob");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// Bump the internal-change count, as a project reload does.
    enum InternalChange {}

    impl Request for InternalChange {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/internalChange");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// A finished test job.
    struct JobDone;

    /// The analysis-thread side of a gate: work that holds its thread until
    /// the test releases it, and a count of the work that ran unheld.
    struct Gate {
        entered: Mutex<Option<oneshot::Sender<()>>>,
        release: Mutex<mpsc::Receiver<()>>,
        unheld: Arc<AtomicUsize>,
    }

    impl Gate {
        /// Signal the test, once, and hold until it releases the gate. The
        /// sender is taken, so a second holder signals nothing, and the
        /// test's wait for it fails.
        fn hold(&self) {
            if let Some(entered) = self.lock_entered().take() {
                let _ = entered.send(());
            }
            let release = self.release.lock();
            let _ = release.recv_timeout(HELD_AT_MOST);
        }

        fn lock_entered(&self) -> parking_lot::MutexGuard<'_, Option<oneshot::Sender<()>>> {
            // A single `Option::take`; a poisoned lock exposes no partial update.
            self.entered.lock()
        }

        fn ran_unheld(&self) {
            self.unheld.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// The test side of a [`Gate`].
    struct Held {
        entered: Option<oneshot::Receiver<()>>,
        release: mpsc::SyncSender<()>,
        unheld: Arc<AtomicUsize>,
    }

    impl Held {
        /// Wait until the held work reached its thread.
        async fn entered(&mut self) {
            let entered = self.entered.take().expect("a gate is entered once");
            tokio::time::timeout(ENTERED_WITHIN, entered)
                .await
                .expect("the held work reaches its thread")
                .expect("the held work signals");
        }

        /// Release the held work. The channel holds one release, so a
        /// second release fails the test.
        fn release(&self) {
            self.release.try_send(()).expect("a gate is released once");
        }

        fn unheld(&self) -> usize {
            self.unheld.load(Ordering::SeqCst)
        }
    }

    fn gate() -> (Arc<Gate>, Held) {
        let (entered, wait_entered) = oneshot::channel();
        let (release, wait_release) = mpsc::sync_channel(1);
        let unheld = Arc::new(AtomicUsize::new(0));
        let gate = Gate {
            entered: Mutex::new(Some(entered)),
            release: Mutex::new(wait_release),
            unheld: unheld.clone(),
        };
        let held = Held {
            entered: Some(wait_entered),
            release,
            unheld,
        };
        (Arc::new(gate), held)
    }

    /// Register `workspace/symbol`, a background request, so the query
    /// `hold` holds its thread at `gate` and any other counts its run, and
    /// [`OutstandingSnapshots`].
    fn register_search(router: &mut Router<ServerState>, gate: Arc<Gate>) {
        router
            .request::<OutstandingSnapshots, _>(|state, _| {
                std::future::ready(Ok(state.workspace.db.outstanding_snapshots()))
            })
            .request::<WorkspaceSymbolRequest, _>(move |state, params| {
                let gate = gate.clone();
                request_snapshot::<WorkspaceSymbolRequest, _, _>(state, move |_| {
                    if params.query == "hold" {
                        gate.hold();
                    } else {
                        gate.ran_unheld();
                    }
                    Some(WorkspaceSymbolResponse::WorkspaceSymbolList(Vec::new()))
                })
            });
    }

    fn position_of(text: &str, needle: &str) -> Value {
        position_at(text, text.find(needle).expect("needle in test source"))
    }

    fn position_after(text: &str, needle: &str) -> Value {
        let offset = text.find(needle).expect("needle in test source") + needle.len();
        position_at(text, offset)
    }

    fn position_at(text: &str, offset: usize) -> Value {
        let line = text[..offset].matches('\n').count();
        let character = offset - text[..offset].rfind('\n').map_or(0, |n| n + 1);
        json!({"line": line, "character": character})
    }

    async fn open(wire: &mut Wire, uri: &str, language: &str, text: &str) {
        let document = json!({"uri": uri, "languageId": language, "version": 1, "text": text});
        wire.notify("textDocument/didOpen", json!({"textDocument": document}))
            .await;
    }

    fn offers(answer: &Value, label: &str) -> bool {
        answer["result"]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["label"] == label))
    }

    fn code(answer: &Value) -> &Value {
        &answer["error"]["code"]
    }

    /// Send completion just past `typed`, and hover and definition on
    /// `member;`, for `uri`, from request `id` on, and assert each answers,
    /// the completion offering `member`.
    async fn interactive_requests_answer(
        wire: &mut Wire,
        id: i64,
        (uri, text): (&str, &str),
        (typed, member): (&str, &str),
    ) {
        let document = json!({"uri": uri});
        let completing = json!({"textDocument": document, "position": position_after(text, typed)});
        wire.send_request(id, "textDocument/completion", completing)
            .await;
        let used = position_of(text, &format!("{member};"));
        for (offset, method) in [(1, "textDocument/hover"), (2, "textDocument/definition")] {
            let params = json!({"textDocument": document, "position": used});
            wire.send_request(id + offset, method, params).await;
        }
        let completion = wire.response(id).await;
        assert!(offers(&completion, member), "{uri}: {completion}");
        for offset in [1, 2] {
            let answer = wire.response(id + offset).await;
            assert!(!answer["result"].is_null(), "{uri}: {answer}");
        }
    }

    /// Initialize a session and wait until indexing and the usage
    /// collection after it end. Each lands as an internal change, which
    /// answers a request running or queued then `ContentModified`
    /// (REQ-9817), and the collection takes a background permit.
    async fn initialize_settled(wire: &mut Wire) {
        wire.initialize_full(json!({})).await;
        wire.wait_for_usage_collection().await;
    }

    #[test]
    fn interactive_requests_are_not_background() {
        for method in [
            "textDocument/completion",
            "textDocument/hover",
            "textDocument/definition",
        ] {
            assert!(!is_background(method), "{method}");
        }
        assert!(is_background("workspace/symbol"));
    }

    /// REQ-1300, REQ-9930: while a background request holds the only
    /// permit, a queued background request clones no snapshot and runs no
    /// work, Java and Kotlin completion, hover and definition answer at
    /// once, and once the permit frees, the queued requests run, a
    /// `Reruns::NEVER` diagnostic pull included.
    #[tokio::test(flavor = "multi_thread")]
    async fn interactive_requests_answer_while_the_background_budget_is_spent() {
        let (search, held) = gate();
        let mut wire = Wire::serve_with_priority(&PriorityLayer::new(1), move |router| {
            register_search(router, search);
        });
        let capabilities = json!({"textDocument": {"diagnostic": {}}});
        wire.initialize_full(capabilities).await;
        let java = (
            "file:///priority/A.java",
            "class A { int alpha; void f() { int x = alpha; int y = al; } }\n",
        );
        let kotlin = (
            "file:///priority/B.kt",
            "class B { val beta = 1; fun g() { val x = beta; val y = be } }\n",
        );
        open(&mut wire, java.0, "java", java.1).await;
        open(&mut wire, kotlin.0, "kotlin", kotlin.1).await;
        wire.wait_for_usage_collection().await;

        let mut held = held;
        wire.send_request(1, "workspace/symbol", json!({"query": "hold"}))
            .await;
        held.entered().await;
        wire.send_request(2, "workspace/symbol", json!({"query": "queued"}))
            .await;
        let pull = json!({"textDocument": {"uri": java.0}});
        wire.send_request(3, "textDocument/diagnostic", pull).await;

        interactive_requests_answer(&mut wire, 10, java, ("= al", "alpha")).await;
        interactive_requests_answer(&mut wire, 20, kotlin, ("= be", "beta")).await;

        wire.send_request(30, "test/outstandingSnapshots", Value::Null)
            .await;
        let snapshots = wire.response(30).await;
        assert_eq!(
            snapshots["result"],
            json!(1),
            "only the holder: {snapshots}"
        );
        assert_eq!(held.unheld(), 0, "the queued search waits for the permit");

        held.release();
        let first = wire.response(1).await;
        assert!(first.get("error").is_none(), "{first}");
        let second = wire.response(2).await;
        assert!(second.get("error").is_none(), "{second}");
        assert_eq!(held.unheld(), 1);
        let pulled = wire.response(3).await;
        assert_eq!(
            pulled["result"]["kind"], "full",
            "the deferred pull runs: {pulled}"
        );
    }

    /// REQ-1300, REQ-1299: a client cancelling a background request whose
    /// thread is running answers `-32800 RequestCancelled` at once, but the
    /// thread keeps the permit until its work exits, so the next background
    /// request waits rather than running beside it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_running_request_keeps_its_permit_until_its_thread_exits() {
        let (search, mut held) = gate();
        let mut wire = Wire::serve_with_priority(&PriorityLayer::new(1), move |router| {
            register_search(router, search);
        });
        initialize_settled(&mut wire).await;

        wire.send_request(1, "workspace/symbol", json!({"query": "hold"}))
            .await;
        held.entered().await;
        wire.notify("$/cancelRequest", json!({"id": 1})).await;
        let cancelled = wire.response(1).await;
        assert_eq!(
            code(&cancelled),
            &json!(ErrorCode::REQUEST_CANCELLED.0),
            "{cancelled}"
        );

        wire.send_request(2, "workspace/symbol", json!({"query": "next"}))
            .await;
        wire.send_request(3, "test/outstandingSnapshots", Value::Null)
            .await;
        let snapshots = wire.response(3).await;
        assert_eq!(
            snapshots["result"],
            json!(1),
            "the next search took none: {snapshots}"
        );
        assert_eq!(
            held.unheld(),
            0,
            "the next search waits for the cancelled thread"
        );

        held.release();
        let next = wire.response(2).await;
        assert!(next.get("error").is_none(), "{next}");
        assert_eq!(held.unheld(), 1);
    }

    /// REQ-1300: snapshot jobs, such as diagnostic pushes, share the
    /// background budget with background requests, so with a job holding
    /// one permit and a disk job, such as indexing, holding the other,
    /// a queued job and a queued background request wait while
    /// Java completion, hover and definition answer at once.
    #[tokio::test(flavor = "multi_thread")]
    async fn interactive_requests_answer_while_jobs_and_a_disk_job_run() {
        for external in [false, true] {
            let finished = Arc::new(tokio::sync::Notify::new());
            let queued_job = finished.clone();
            let (job, mut held_job) = gate();
            let (disk, mut held_disk) = gate();
            let (search, held_search) = gate();
            let mut wire = Wire::serve_with_scheduler(
                vlie_common::scheduler::Scheduler::new(3, if external { 1 } else { 2 }).unwrap(),
                move |router| {
                    register_search(router, search);
                    on_job::<JobDone>(router, move |_, _| queued_job.notify_one());
                    on_each_job::<()>(router, |_, _| {});
                    router
                        .request::<SpawnJob, _>(move |state, params| {
                            let job = job.clone();
                            let hold = params["hold"] == json!(true);
                            spawn_job(state, "test job", Reruns::AFTER_INTERNAL, move |_| {
                                if hold {
                                    job.hold();
                                } else {
                                    job.ran_unheld();
                                }
                                JobDone
                            });
                            std::future::ready(Ok(Value::Null))
                        })
                        .request::<SpawnDiskJob, _>(move |state, _| {
                            let disk = disk.clone();
                            if external {
                                crate::executor::spawn_external_job(
                                    state,
                                    "test external build",
                                    move || disk.hold(),
                                    |_| (),
                                );
                            } else {
                                spawn_disk_job(state, "test disk job", move || disk.hold(), |_| ());
                            }
                            std::future::ready(Ok(Value::Null))
                        });
                },
            );
            initialize_settled(&mut wire).await;
            let java = (
                "file:///priority/Jobs.java",
                "class Jobs { int alpha; void f() { int x = alpha; int y = al; } }\n",
            );
            open(&mut wire, java.0, "java", java.1).await;
            wire.wait_for_usage_collection().await;

            wire.send_request(1, "test/spawnJob", json!({"hold": true}))
                .await;
            assert!(wire.response(1).await.get("error").is_none());
            held_job.entered().await;
            wire.send_request(2, "test/spawnDiskJob", Value::Null).await;
            assert!(wire.response(2).await.get("error").is_none());
            held_disk.entered().await;
            wire.send_request(3, "test/spawnJob", json!({"hold": false}))
                .await;
            assert!(wire.response(3).await.get("error").is_none());
            wire.send_request(4, "workspace/symbol", json!({"query": "queued"}))
                .await;

            interactive_requests_answer(&mut wire, 10, java, ("= al", "alpha")).await;
            wire.send_request(20, "test/outstandingSnapshots", Value::Null)
                .await;
            let snapshots = wire.response(20).await;
            assert_eq!(
                snapshots["result"],
                json!(1),
                "only the held job: {snapshots}"
            );
            assert_eq!(held_job.unheld(), 0, "the queued job waits for the permit");
            assert_eq!(
                held_search.unheld(),
                0,
                "the queued search waits for the permit"
            );

            if !external {
                held_disk.release();
            }
            held_job.release();
            // The job and search race to acquire the permit. Wait for both.
            let searched = wire.response(4).await;
            assert!(searched.get("error").is_none(), "{searched}");
            tokio::time::timeout(ENTERED_WITHIN, finished.notified())
                .await
                .expect("the latest job delivered its result");
            assert_eq!(held_job.unheld(), 1);
            assert_eq!(held_search.unheld(), 1);
            // Build waits never consume the only analysis permit. Both queued
            // jobs complete while the external tool is still held.
            if external {
                held_disk.release();
            }
        }
    }

    /// REQ-1300, REQ-9816, REQ-9818: queued background requests hold no
    /// snapshot, so an edit lands without waiting on them; once the permit
    /// frees, both queued requests start on the edited text. Only the pull
    /// that already held a snapshot answers `-32802 ServerCancelled`.
    #[tokio::test(flavor = "multi_thread")]
    async fn queued_requests_never_hold_up_an_edit_and_keep_their_rerun_policy() {
        let (entered, wait_entered) = oneshot::channel();
        let entered = Mutex::new(Some(entered));
        let hold_uri = "file:///priority/Hold.java";
        let mut wire = Wire::serve_with_priority(&PriorityLayer::new(1), move |router| {
            register_search(router, gate().0);
            router.request::<DocumentDiagnosticRequest, _>(move |state, params| {
                // Only the pull of `hold_uri` holds, and only once.
                let entered = (params.text_document.uri.0 == hold_uri)
                    .then(|| entered.lock().take())
                    .flatten();
                let entered = Arc::new(Mutex::new(entered));
                request_snapshot::<DocumentDiagnosticRequest, _, _>(
                    state,
                    move |db: &VlieDatabase| {
                        let entered = entered.lock().take();
                        if let Some(entered) = entered {
                            let _ = entered.send(());
                            let deadline = Instant::now() + HELD_AT_MOST;
                            while Instant::now() < deadline {
                                db.unwind_if_revision_cancelled();
                                std::thread::sleep(Duration::from_millis(1));
                            }
                        }
                        empty_report()
                    },
                )
            });
        });
        let capabilities = json!({"textDocument": {"diagnostic": {}}});
        wire.initialize_full(capabilities).await;
        let edited = "file:///priority/Edit.java";
        open(&mut wire, hold_uri, "java", "class Hold {}\n").await;
        open(&mut wire, edited, "java", "class OldName {}\n").await;
        wire.wait_for_usage_collection().await;

        let pull = |uri: &str| json!({"textDocument": {"uri": uri}});
        wire.send_request(1, "textDocument/diagnostic", pull(hold_uri))
            .await;
        tokio::time::timeout(ENTERED_WITHIN, wait_entered)
            .await
            .expect("the held pull reaches its thread")
            .expect("the held pull signals");
        wire.send_request(2, "textDocument/codeLens", pull(edited))
            .await;
        wire.send_request(3, "textDocument/diagnostic", pull(edited))
            .await;
        wire.send_request(4, "test/outstandingSnapshots", Value::Null)
            .await;
        let snapshots = wire.response(4).await;
        assert_eq!(snapshots["result"], json!(1), "{snapshots}");

        let change = json!({
            "textDocument": {"uri": edited, "version": 2},
            "contentChanges": [{"text": "class NewName {\n    void added() {}\n}\n"}],
        });
        wire.notify("textDocument/didChange", change).await;

        let first = wire.response(1).await;
        assert_eq!(code(&first), &json!(SERVER_CANCELLED.0), "{first}");
        let lenses = wire.response(2).await;
        let count = lenses["result"].as_array().map(Vec::len);
        assert_eq!(
            count,
            Some(2),
            "the queued lens request runs on the edit: {lenses}"
        );
        let queued = wire.response(3).await;
        assert_eq!(
            queued["result"]["kind"], "full",
            "an unstarted pull must run after the edit: {queued}"
        );
    }

    /// An empty full diagnostic report.
    fn empty_report() -> DocumentDiagnosticReport {
        DocumentDiagnosticReport::RelatedFullDocumentDiagnosticReport(
            RelatedFullDocumentDiagnosticReport {
                related_documents: None,
                full_document_diagnostic_report: FullDocumentDiagnosticReport {
                    result_id: None,
                    items: Vec::new(),
                },
            },
        )
    }

    /// REQ-1299, REQ-1300: a client cancelling a background request still
    /// waiting for the permit answers `-32800 RequestCancelled` at once, and
    /// the request never runs.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_queued_request_never_runs() {
        let (search, mut held) = gate();
        let mut wire = Wire::serve_with_priority(&PriorityLayer::new(1), move |router| {
            register_search(router, search);
        });
        initialize_settled(&mut wire).await;
        wire.send_request(1, "workspace/symbol", json!({"query": "hold"}))
            .await;
        held.entered().await;

        wire.send_request(2, "workspace/symbol", json!({"query": "queued"}))
            .await;
        wire.notify("$/cancelRequest", json!({"id": 2})).await;
        let cancelled = wire.response(2).await;
        assert_eq!(
            code(&cancelled),
            &json!(ErrorCode::REQUEST_CANCELLED.0),
            "{cancelled}"
        );

        held.release();
        let first = wire.response(1).await;
        assert!(first.get("error").is_none(), "{first}");
        assert_eq!(held.unheld(), 0, "the cancelled request never ran");
    }

    /// REQ-1300, REQ-9817: an internal change, such as a project reload,
    /// while a `Reruns::AFTER_EDITS` request waits for the permit makes it
    /// answer `-32801 ContentModified` without running on stale file ids.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_internal_change_while_a_request_waits_answers_content_modified() {
        let (search, mut held) = gate();
        let mut wire = Wire::serve_with_priority(&PriorityLayer::new(1), move |router| {
            register_search(router, search);
            router.request::<InternalChange, _>(|state, _| {
                state.internal_change();
                std::future::ready(Ok(Value::Null))
            });
        });
        initialize_settled(&mut wire).await;
        wire.send_request(1, "workspace/symbol", json!({"query": "hold"}))
            .await;
        held.entered().await;

        wire.send_request(2, "workspace/symbol", json!({"query": "queued"}))
            .await;
        wire.send_request(3, "test/internalChange", Value::Null)
            .await;
        assert!(wire.response(3).await.get("error").is_none());

        held.release();
        let first = wire.response(1).await;
        assert!(first.get("error").is_none(), "{first}");
        let second = wire.response(2).await;
        assert_eq!(
            code(&second),
            &json!(ErrorCode::CONTENT_MODIFIED.0),
            "{second}"
        );
        assert_eq!(held.unheld(), 0, "the stale request never ran");
    }
}
