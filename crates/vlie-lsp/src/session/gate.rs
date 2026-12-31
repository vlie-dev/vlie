// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The write turn of a script's semantic gate and of its staged reads
//! (SPC-0350).
//!
//! Each analyzes proposed texts in the workspace's own database and puts
//! every input back before its turn ends. The writer handles nothing else
//! meanwhile, so no snapshot of the proposed revision leaves the turn and no
//! diagnostics computed on it are published. The gate's writes cancel the
//! snapshots other work reads. Because the inputs are the same afterwards,
//! a gate counts apart from the changes of the workspace, and the work it
//! cancelled runs again.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_vfs::Vfs;

use super::SessionError;
use crate::guard::Update;
use crate::server::ServerState;

/// Why a script took a write turn that left every input as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnCause {
    /// The semantic gate of a script's edits.
    Gate,
    /// A read of the edits a script has staged.
    StagedRead,
}

impl TurnCause {
    /// The turn as an error names it.
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Gate => "semantic gate",
            Self::StagedRead => "staged read",
        }
    }
}

/// What a semantic gate or a staged read borrows for its turn. It must restore every input it
/// changes, and drop every clone of the database, before it returns or
/// unwinds.
pub struct GateWorkspace<'a> {
    /// The writable database.
    pub db: &'a mut VlieDatabase,
    /// The workspace's file identities and texts.
    pub vfs: &'a Vfs,
    /// How the workspace places a created source.
    pub layout: &'a vlie_workspace::SourceLayout,
    /// The workspace's diagnostic configuration.
    pub config: DiagnosticsConfig,
}

/// The gate turns a workspace has had, and the [`GateMark`] of the snapshots
/// it hands out now.
#[derive(Default)]
pub(crate) struct GateTurns {
    count: u64,
    mark: GateMark,
}

impl GateTurns {
    /// A turn starts. Call it before the turn's first write, so work that
    /// write cancels finds its cause.
    fn begin(&mut self, cause: TurnCause) {
        self.count += 1;
        let settled = match cause {
            TurnCause::Gate => GATE,
            TurnCause::StagedRead => STAGED_READ,
        };
        std::mem::take(&mut self.mark)
            .0
            .store(settled, Ordering::Release);
    }

    /// A write other than a gate's cancels the snapshots handed out so far,
    /// so no later gate is what cancelled them.
    pub(crate) fn before_write(&mut self) {
        self.mark = GateMark::default();
    }

    pub(crate) fn count(&self) -> u64 {
        self.count
    }

    /// The mark of a snapshot taken in this turn of the writer.
    pub(crate) fn mark(&self) -> GateMark {
        self.mark.clone()
    }
}

const GATE: u8 = 1;
const STAGED_READ: u8 = 2;

/// Tells the work that reads a snapshot whether a gate or a staged read
/// cancelled it.
///
/// The snapshots taken between two writes share one mark. The write that
/// cancels them settles it, so what comes later doesn't change the answer.
/// Take it in the turn that takes the snapshot: a gate can start right after.
#[derive(Clone, Debug, Default)]
pub struct GateMark(Arc<AtomicU8>);

impl GateMark {
    /// The turn that cancelled the snapshot, if one did.
    pub fn cause(&self) -> Option<TurnCause> {
        match self.0.load(Ordering::Acquire) {
            GATE => Some(TurnCause::Gate),
            STAGED_READ => Some(TurnCause::StagedRead),
            _ => None,
        }
    }

    /// Why the snapshot was cancelled: [`SessionError::Gate`] for a gate,
    /// [`SessionError::StagedRead`] for a staged read, and
    /// [`SessionError::RevisionChanged`] for any other write.
    pub fn cancellation(&self) -> SessionError {
        match self.cause() {
            Some(TurnCause::Gate) => SessionError::Gate,
            Some(TurnCause::StagedRead) => SessionError::StagedRead,
            None => SessionError::RevisionChanged,
        }
    }
}

impl ServerState {
    /// Lend the writable workspace to `gate` for this turn, if it still
    /// stands at `revision`, that of the [`CommandSnapshot`] the gate's
    /// transaction was made on.
    ///
    /// The turn changes no input for good, so it isn't a new revision: a
    /// later gate or analysis wave of `revision` goes ahead.
    ///
    /// [`CommandSnapshot`]: super::CommandSnapshot
    ///
    /// # Errors
    /// Returns [`SessionError::RevisionChanged`] when the workspace changed,
    /// and an error when it has no configuration yet or `gate` unwinds.
    pub fn gate_turn<T>(
        &mut self,
        revision: u64,
        gate: impl FnOnce(GateWorkspace<'_>) -> T,
    ) -> Result<T, SessionError> {
        self.write_turn(TurnCause::Gate, revision, gate)
    }

    /// The mark of a snapshot taken in this turn of the writer.
    pub fn gate_mark(&self) -> GateMark {
        self.workspace.gates.mark()
    }

    /// Lend the writable workspace to `read` for this turn, as
    /// [`gate_turn`](Self::gate_turn) does, for a script's read of the edits
    /// it has staged.
    ///
    /// # Errors
    /// As [`gate_turn`](Self::gate_turn).
    pub fn staged_read_turn<T>(
        &mut self,
        revision: u64,
        read: impl FnOnce(GateWorkspace<'_>) -> T,
    ) -> Result<T, SessionError> {
        self.write_turn(TurnCause::StagedRead, revision, read)
    }

    fn write_turn<T>(
        &mut self,
        cause: TurnCause,
        revision: u64,
        gate: impl FnOnce(GateWorkspace<'_>) -> T,
    ) -> Result<T, SessionError> {
        if self.workspace.db_mutations != revision {
            return Err(SessionError::RevisionChanged);
        }
        let config = self
            .workspace
            .db
            .diagnostics_config()
            .ok_or(SessionError::Unavailable)?;
        crate::idle::command_activity(self);
        // The guard drops queued snapshots, so the turn counts before it.
        self.workspace.gates.begin(cause);
        self.guard_snapshots(Update::Gate, Instant::now());
        let workspace = &mut self.workspace;
        // The gate restores its inputs on an unwind too, and nothing else it
        // captured is read again.
        vlie_common::isolation::catch(std::panic::AssertUnwindSafe(|| {
            gate(GateWorkspace {
                db: &mut workspace.db,
                vfs: &workspace.vfs,
                layout: &workspace.layout,
                config,
            })
        }))
        .map_err(|panic| SessionError::of_unwind(panic.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request, WorkspaceDiagnosticRequest};
    use salsa::Database as _;
    use serde_json::{Value, json};
    use vlie_salsa::{CallCancellation, Db as _, FileId};
    use vlie_workspace::{TemporarySource, with_temporary_sources};

    use super::*;
    use crate::cancellation::SERVER_CANCELLED;
    use crate::executor::SnapshotVersion;
    use crate::guard::tests::Wire;
    use crate::session::{Lender, SessionEndpoint};

    const SAVED: &str = "class A { int n = 1; }";
    const PROPOSED: &str = "class A { int n = \"\"; }";

    /// Installs [`PROPOSED`] in every file and gives what `analyze` finds there.
    fn propose<T>(
        workspace: GateWorkspace<'_>,
        analyze: impl FnOnce(&VlieDatabase, &[FileId]) -> T,
    ) -> T {
        let GateWorkspace {
            db, vfs, layout, ..
        } = workspace;
        let files: Vec<_> = vfs.all_files().collect();
        let changes: Vec<_> = files
            .iter()
            .filter_map(|&file| {
                Some(TemporarySource::Edit {
                    file,
                    path: db.lookup_file(file)?.path(db).clone(),
                    text: PROPOSED.into(),
                })
            })
            .collect();
        assert!(!changes.is_empty(), "the gate proposes no text");
        with_temporary_sources(db, vfs, layout, &changes, |db, _, _| analyze(db, &files)).unwrap()
    }

    fn text(db: &VlieDatabase, file: FileId) -> String {
        db.lookup_file(file).unwrap().content(db).to_string()
    }

    /// A server state on a folder with the one file `A.java`.
    fn indexed() -> (tempfile::TempDir, ServerState, FileId) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("A.java");
        std::fs::write(&path, SAVED).unwrap();
        let mut state = ServerState::for_test();
        state.roots.push(root.path().to_path_buf());
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        state.workspace.layout = report.layout;
        let config = DiagnosticsConfig::new(
            &state.workspace.db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        state.workspace.db.set_diagnostics_config(config);
        let file = state.workspace.vfs.lookup(&path).unwrap();
        (root, state, file)
    }

    /// REQ-0643: a gate reads the proposed text and leaves the saved one, at the
    /// revision a second gate or a check's next wave still finds.
    #[tokio::test]
    async fn a_gate_turn_leaves_the_workspace_at_its_revision() {
        let (_root, mut state, file) = indexed();
        let revision = state.workspace.db_mutations;
        let before = SnapshotVersion::current(&state);
        for _ in 0..2 {
            let read = state
                .gate_turn(revision, |workspace| {
                    propose(workspace, |db, _| text(db, file))
                })
                .unwrap();
            assert_eq!(read, PROPOSED);
            assert_eq!(text(&state.workspace.db, file), SAVED);
        }
        let after = SnapshotVersion::current(&state);
        assert_ne!(after, before);
        assert!(after.has_inputs_of(before));
        assert!(state.command_wave(revision).is_ok());
    }

    /// A transaction made on an older revision isn't tried on a newer one.
    #[tokio::test]
    async fn a_gate_of_an_older_revision_gets_no_turn() {
        let (_root, mut state, _) = indexed();
        let revision = state.workspace.db_mutations;
        state.before_db_mutation(Update::Document);
        let refused = state.gate_turn(revision, |_| panic!("the gate ran"));
        assert!(matches!(refused, Err(SessionError::RevisionChanged)));
        assert_eq!(state.workspace.gates.count(), 0);
    }

    /// A gate whose analysis panics leaves the writer usable and the texts as
    /// they were.
    #[tokio::test]
    async fn a_gate_that_panics_restores_the_workspace() {
        let (_root, mut state, file) = indexed();
        let revision = state.workspace.db_mutations;
        let failed = state.gate_turn(revision, |workspace| {
            propose(workspace, |_, _| panic!("analysis failed"))
        });
        assert!(matches!(failed, Err(SessionError::Failed)));
        assert_eq!(text(&state.workspace.db, file), SAVED);
        assert!(state.gate_turn(revision, |_| ()).is_ok());
    }

    /// A command names the gate only for the snapshot the gate cancelled, and
    /// not for one an edit cancelled first or one taken after the gate. The edits
    /// and gates that follow don't change the answer.
    #[tokio::test]
    async fn a_mark_names_what_cancelled_its_snapshot() {
        let (_root, mut state, _) = indexed();
        let gate = |state: &mut ServerState| {
            state
                .gate_turn(state.workspace.db_mutations, |_| ())
                .unwrap();
        };
        let gated = state.workspace.gates.mark();
        assert!(matches!(
            gated.cancellation(),
            SessionError::RevisionChanged
        ));
        gate(&mut state);
        let edited = state.workspace.gates.mark();
        state.before_db_mutation(Update::Document);
        let live = state.workspace.gates.mark();
        for _ in 0..2 {
            assert!(matches!(gated.cancellation(), SessionError::Gate));
            assert!(matches!(
                edited.cancellation(),
                SessionError::RevisionChanged
            ));
            gate(&mut state);
            assert!(matches!(live.cancellation(), SessionError::Gate));
            state.before_db_mutation(Update::Document);
        }
    }

    /// The mark of a check's next wave comes with its snapshot, so a gate that
    /// starts before the check reads either is still the cause.
    #[tokio::test]
    async fn a_gate_right_after_a_wave_is_what_cancelled_it() {
        let (_root, mut state, _) = indexed();
        let revision = state.workspace.db_mutations;
        state.gate_turn(revision, |_| ()).unwrap();
        let (snapshot, mark) = state.command_wave(revision).unwrap();
        assert!(matches!(mark.cancellation(), SessionError::RevisionChanged));
        drop(snapshot);
        state.gate_turn(revision, |_| ()).unwrap();
        assert!(matches!(mark.cancellation(), SessionError::Gate));
    }

    macro_rules! request {
        ($name:ident, $method:literal) => {
            enum $name {}

            impl Request for $name {
                type Params = Value;
                type Result = Value;
                const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom($method);
                const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
            }
        };
    }

    request!(Gate, "test/gate");
    request!(Read, "test/read");
    request!(Pull, "test/pull");

    /// A folder with `A.java`, and the parameters that open it.
    fn folder() -> (tempfile::TempDir, String, Value) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        std::fs::write(path.join("A.java"), SAVED).unwrap();
        let uri = crate::uri::from_path(&path.join("A.java")).to_string();
        let initialize = json!({
            "processId": null,
            "capabilities": {"textDocument": {"publishDiagnostics": {"versionSupport": true}}},
            "trace": "messages",
            "workspaceFolders": [{"uri": crate::uri::from_path(&path), "name": "folder"}]
        });
        (root, uri, initialize)
    }

    /// A gate cancels the requests that read the workspace. One the client can't
    /// be told to ask again runs again and answers from the saved text, and the
    /// other's error names the gate.
    #[tokio::test(flavor = "multi_thread")]
    async fn requests_a_gate_cancels_run_again_or_name_it() {
        requests_a_turn_cancels(TurnCause::Gate).await;
    }

    /// The same for the write turn of a script's staged read.
    #[tokio::test(flavor = "multi_thread")]
    async fn requests_a_staged_read_cancels_run_again_or_name_it() {
        requests_a_turn_cancels(TurnCause::StagedRead).await;
    }

    async fn requests_a_turn_cancels(cause: TurnCause) {
        let (_root, _, initialize) = folder();
        let runs = Arc::new(AtomicUsize::new(0));
        let (started, mut wait_started) = tokio::sync::mpsc::channel(4);
        let counted = Arc::clone(&runs);
        // The first two runs, one of each request, last until a write.
        let work = move |db: &VlieDatabase| {
            if counted.fetch_add(1, Ordering::SeqCst) < 2 {
                started.blocking_send(()).unwrap();
                loop {
                    db.unwind_if_revision_cancelled();
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            let files = db.workspace().unwrap().files(db);
            json!(files.iter().map(|&file| text(db, file)).collect::<Vec<_>>())
        };
        let mut wire = Wire::serve(move |router| {
            let (read, pull) = (work.clone(), work.clone());
            router
                .request::<Read, _>(move |state, _| {
                    crate::executor::request_snapshot::<Read, Value, _>(state, read.clone())
                })
                .request::<Pull, _>(move |state, _| {
                    crate::executor::request_snapshot::<WorkspaceDiagnosticRequest, Value, _>(
                        state,
                        pull.clone(),
                    )
                })
                .request::<Gate, _>(move |state, _| {
                    let revision = state.workspace.db_mutations;
                    let analyze = |workspace: GateWorkspace<'_>| propose(workspace, |_, _| ());
                    let turn = match cause {
                        TurnCause::Gate => state.gate_turn(revision, analyze),
                        TurnCause::StagedRead => state.staged_read_turn(revision, analyze),
                    };
                    std::future::ready(Ok(json!(turn.is_ok())))
                });
        });
        wire.initialize_ready(initialize).await;
        wire.wait_for_usage_collection().await;
        wire.send_request(1, "test/read", Value::Null).await;
        wire.send_request(2, "test/pull", Value::Null).await;
        for _ in 0..2 {
            wait_started.recv().await.unwrap();
        }
        wire.send_request(3, "test/gate", Value::Null).await;
        assert_eq!(wire.response(3).await["result"], json!(true));
        assert_eq!(wire.response(1).await["result"], json!([SAVED]));
        let pulled = wire.response(2).await;
        assert_eq!(pulled["error"]["code"], json!(SERVER_CANCELLED.0));
        let message = pulled["error"]["message"].as_str().unwrap();
        assert!(message.contains(cause.describe()), "{pulled}");
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    /// The server publishes nothing computed on a gate's proposed text: neither
    /// for the document whose publish the gate interrupts nor for an edit that
    /// waits for the gate's turn to end.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_gate_publishes_no_diagnostics_of_the_proposed_text() {
        let (_root, uri, initialize) = folder();
        let mut wire = Wire::serve(|router| {
            router.request::<Gate, _>(|state, _| {
                let revision = state.workspace.db_mutations;
                let turn = state.gate_turn(revision, |workspace| {
                    propose(workspace, |db, files| {
                        let units: Vec<_> =
                            files.iter().filter_map(|&id| db.lookup_file(id)).collect();
                        let reports = vlie_analysis::diagnostics_for(
                            db,
                            &units,
                            &vlie_analysis::Schedule::LongestFirst,
                            vlie_analysis::Jobs::Serial,
                        )
                        .unwrap();
                        // Longer than a publish waits for edits to pause.
                        std::thread::sleep(Duration::from_millis(500));
                        let findings = reports.iter().map(|report| {
                            vlie_service::diagnostics::report_view(
                                db,
                                report,
                                db.diagnostics_config(),
                            )
                            .count()
                        });
                        findings.sum::<usize>()
                    })
                });
                std::future::ready(Ok(json!(turn.unwrap())))
            });
        });
        wire.initialize_ready(initialize).await;
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": SAVED}}),
        )
        .await;
        wire.send_request(1, "test/gate", Value::Null).await;
        wire.notify(
            "textDocument/didChange",
            json!({"textDocument": {"uri": uri, "version": 2},
                "contentChanges": [{"text": format!("{SAVED}\n")}]}),
        )
        .await;
        let found = wire.response(1).await;
        assert_ne!(found["result"], json!(0), "the proposed text has an error");
        // The deliberate error of version 3 shows that publishing works, and
        // comes after everything the gate could have left behind.
        wire.notify(
            "textDocument/didChange",
            json!({"textDocument": {"uri": uri, "version": 3},
                "contentChanges": [{"text": "class A { int later = \"\"; }"}]}),
        )
        .await;
        let is_publish = |message: &Value| message["method"] == "textDocument/publishDiagnostics";
        let last = wire
            .until(|message| {
                is_publish(message)
                    && message["params"]["diagnostics"]
                        .as_array()
                        .is_some_and(|found| !found.is_empty())
            })
            .await;
        assert_eq!(last["params"]["version"], json!(3), "{last}");
    }

    /// A server on a folder, the endpoint attached to it and the canonical
    /// folder.
    async fn attached() -> (tempfile::TempDir, Wire, Arc<SessionEndpoint>, PathBuf) {
        let (root, _, initialize) = folder();
        let path = root.path().canonicalize().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let mut wire = Wire::serve(move |router| {
            router.request::<Gate, _>(move |state, _| {
                let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
                endpoint.attach(state);
                send.send(endpoint).unwrap();
                std::future::ready(Ok(json!(true)))
            });
        });
        wire.initialize_ready(initialize).await;
        wire.send_request(1, "test/gate", Value::Null).await;
        wire.response(1).await;
        (root, wire, receive.recv().unwrap(), path)
    }

    /// The turn lasts while the borrower reads what it lent, and ends without
    /// a loan when it lends nothing or the borrower unwinds.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_lent_value_holds_the_turn_until_it_is_returned() {
        let (_root, _wire, endpoint, root) = attached().await;
        tokio::task::spawn_blocking(move || {
            let call = Arc::<CallCancellation>::default();
            let returned = Arc::new(AtomicUsize::new(0));
            let seen = Arc::clone(&returned);
            let (turn, borrowed) = endpoint
                .lend(
                    root.clone(),
                    &call,
                    move |_, lender| {
                        lender.lend(7);
                        seen.load(Ordering::SeqCst)
                    },
                    |value| {
                        std::thread::sleep(Duration::from_millis(100));
                        returned.store(1, Ordering::SeqCst);
                        value + 1
                    },
                )
                .unwrap();
            assert_eq!((turn, borrowed), (1, Some(8)));

            let (turn, borrowed) = endpoint
                .lend(
                    root.clone(),
                    &call,
                    |_, _: Lender<()>| 3,
                    |()| panic!("nothing was lent"),
                )
                .unwrap();
            assert_eq!((turn, borrowed), (3, None::<()>));

            let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                endpoint.lend(
                    root.clone(),
                    &call,
                    |_, lender| lender.lend(()),
                    |()| -> () { panic!("the borrower fails") },
                )
            }));
            assert!(unwound.is_err());
            assert!(endpoint.call(root, &call, |_| ()).is_ok());
        })
        .await
        .unwrap();
    }

    /// A call cancelled while its turn waits for the writer stops waiting, and
    /// the turn never runs.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_loan_cancelled_before_its_turn_is_abandoned() {
        let (_root, _wire, endpoint, root) = attached().await;
        tokio::task::spawn_blocking(move || {
            let (release, released) = std::sync::mpsc::channel::<()>();
            let (held, holds) = std::sync::mpsc::channel();
            let writer = std::thread::spawn({
                let (endpoint, root) = (Arc::clone(&endpoint), root.clone());
                move || {
                    endpoint.call(root, &Arc::default(), move |_| {
                        held.send(()).unwrap();
                        let _ = released.recv();
                    })
                }
            });
            holds.recv().unwrap();
            let call = Arc::<CallCancellation>::default();
            call.cancel();
            let abandoned = endpoint.lend(
                root,
                &call,
                |_, _: Lender<()>| panic!("the turn ran"),
                |()| (),
            );
            assert!(matches!(abandoned, Err(SessionError::Cancelled)));
            drop(release);
            writer.join().unwrap().unwrap();
        })
        .await
        .unwrap();
    }
}
