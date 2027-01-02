// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request, WorkspaceDiagnosticRequest};
use salsa::Database as _;
use serde_json::{Value, json};
use vlie_core::logical_path;
use vlie_lsp_scheduling::session_error::SessionError;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::session::{GateWorkspace, Lender, SessionEndpoint};
use vlie_salsa::{CallCancellation, Db as _, DiagnosticsConfig, FileId, VlieDatabase};
use vlie_vfs::Vfs;
use vlie_workspace::{TemporarySource, with_temporary_sources};

use crate::support::wire::{ServeWire as _, Wire};

const SAVED: &str = "class A { int n = 1; }";
const PROPOSED: &str = "class A { int n = \"\"; }";

/// Installs [`PROPOSED`] in every file and gives what `analyze` finds there.
fn propose<T>(
    workspace: &GateWorkspace<'_>,
    analyze: impl FnOnce(&VlieDatabase, &[FileId]) -> T,
) -> T {
    let GateWorkspace {
        db, vfs, layout, ..
    } = *workspace;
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
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(db);
    with_temporary_sources(&mut draft, vfs, layout, &changes, |db, _, _| {
        analyze(db, &files)
    })
    .unwrap()
}

fn text(db: &VlieDatabase, file: FileId) -> String {
    db.lookup_file(file).unwrap().content(db).to_string()
}

/// A server state on a folder with the one file `A.java`.
fn indexed() -> (tempfile::TempDir, ServerState, FileId) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    std::fs::write(&path, SAVED).unwrap();
    let mut state = crate::support::state::closed_state();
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
    let before = state.snapshot_version();
    for _ in 0..2 {
        let read = state
            .gate_turn(revision, |workspace| {
                propose(&workspace, |db, _| text(db, file))
            })
            .unwrap();
        assert_eq!(read, PROPOSED);
        assert_eq!(text(&state.workspace.db, file), SAVED);
    }
    let after = state.snapshot_version();
    assert_eq!(after, before);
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
    assert_eq!(state.workspace.db_mutations, revision + 1);
}

/// A gate whose analysis panics leaves the writer usable and the texts as
/// they were.
#[tokio::test]
async fn a_gate_that_panics_restores_the_workspace() {
    let (_root, mut state, file) = indexed();
    let revision = state.workspace.db_mutations;
    let failed = state.gate_turn(revision, |workspace| {
        propose(&workspace, |_, _| panic!("analysis failed"))
    });
    assert!(matches!(failed, Err(SessionError::Failed)));
    assert_eq!(text(&state.workspace.db, file), SAVED);
    assert!(state.gate_turn(revision, |_| ()).is_ok());
}

/// A draft does not advance the editor revision; a real document write does.
#[tokio::test]
async fn a_gate_keeps_the_revision_and_a_real_write_advances_it() {
    let (_root, mut state, file) = indexed();
    for _ in 0..2 {
        let revision = state.workspace.db_mutations;
        let before = state.snapshot_version();
        let snapshot = state.snapshot();
        state
            .gate_turn(revision, |workspace| propose(&workspace, |_, _| ()))
            .unwrap();
        snapshot.unwind_if_revision_cancelled();
        assert_eq!(state.snapshot_version(), before);
        drop(snapshot);
        let saved = text(&state.workspace.db, file);
        let edited: Arc<str> = format!("{saved} ").into();
        state.set_text(file, &edited, salsa::Durability::LOW);
        assert_eq!(state.workspace.db_mutations, revision + 1);
        assert!(matches!(
            state.command_wave(revision),
            Err(SessionError::RevisionChanged)
        ));
    }
}

/// The next wave retains its own saved texts and remains usable while a
/// semantic gate analyzes proposed text in its independent draft.
#[tokio::test]
async fn a_gate_right_after_a_wave_keeps_the_wave_live() {
    let (_root, mut state, file) = indexed();
    let revision = state.workspace.db_mutations;
    state.gate_turn(revision, |_| ()).unwrap();
    let snapshot = state.command_wave(revision).unwrap();
    let proposed = state
        .gate_turn(revision, |workspace| {
            propose(&workspace, |db, _| text(db, file))
        })
        .unwrap();
    assert_eq!(proposed, PROPOSED);
    snapshot.unwind_if_revision_cancelled();
    assert_eq!(text(&snapshot, file), SAVED);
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
    let uri = vlie_lsp_protocol::uri::from_path(&path.join("A.java")).to_string();
    let initialize = json!({
        "processId": null,
        "capabilities": {"textDocument": {"publishDiagnostics": {"versionSupport": true}}},
        "trace": "messages",
        "workspaceFolders": [{"uri": vlie_lsp_protocol::uri::from_path(&path), "name": "folder"}]
    });
    (root, uri, initialize)
}

/// A semantic gate leaves both in-flight workspace readers live. Each
/// returns the saved text exactly once without a rerun.
#[tokio::test(flavor = "multi_thread")]
async fn requests_beside_a_gate_complete_once() {
    requests_beside_a_draft(DraftKind::Gate).await;
}

/// The same isolation applies to a staged read of another script.
#[tokio::test(flavor = "multi_thread")]
async fn requests_beside_a_staged_read_complete_once() {
    requests_beside_a_draft(DraftKind::StagedRead).await;
}

#[derive(Clone, Copy)]
enum DraftKind {
    Gate,
    StagedRead,
}

async fn requests_beside_a_draft(cause: DraftKind) {
    let (_root, _, initialize) = folder();
    let runs = Arc::new(AtomicUsize::new(0));
    let release = Arc::new((parking_lot::Mutex::new(false), parking_lot::Condvar::new()));
    let (started, mut wait_started) = tokio::sync::mpsc::channel(4);
    let counted = Arc::clone(&runs);
    let wait = Arc::clone(&release);
    let work = move |db: &VlieDatabase| {
        counted.fetch_add(1, Ordering::SeqCst);
        started.blocking_send(()).unwrap();
        let (ready, wake) = &*wait;
        wake.wait_while(&mut ready.lock(), |done| !*done);
        db.unwind_if_revision_cancelled();
        let files = db.workspace().unwrap().files(db);
        json!(files.iter().map(|&file| text(db, file)).collect::<Vec<_>>())
    };
    let mut wire = Wire::serve(move |router| {
        let (read, pull) = (work.clone(), work.clone());
        router
            .request::<Read, _>(move |state, _| {
                vlie_lsp_session::executor::on_snapshot::<Read, Value, _>(
                    state,
                    Value::Null,
                    read.clone(),
                )
            })
            .request::<Pull, _>(move |state, _| {
                vlie_lsp_session::executor::on_snapshot::<WorkspaceDiagnosticRequest, Value, _>(
                    state,
                    Value::Null,
                    pull.clone(),
                )
            })
            .request::<Gate, _>(move |state, _| {
                let revision = state.workspace.db_mutations;
                let analyze = |workspace: GateWorkspace<'_>| propose(&workspace, |_, _| ());
                let turn = match cause {
                    DraftKind::Gate => state.gate_turn(revision, analyze),
                    DraftKind::StagedRead => state.staged_read_turn(revision, analyze),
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
    let gate = wire.response(3).await;
    let (ready, wake) = &*release;
    *ready.lock() = true;
    wake.notify_all();
    assert_eq!(gate["result"], json!(true));
    assert_eq!(wire.response(1).await["result"], json!([SAVED]));
    assert_eq!(wire.response(2).await["result"], json!([SAVED]));
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

/// The server publishes nothing computed on a semantic draft, including
/// when a real editor change queues while the draft is being analyzed.
#[tokio::test(flavor = "multi_thread")]
async fn a_gate_publishes_no_diagnostics_of_the_proposed_text() {
    let (_root, uri, initialize) = folder();
    let mut wire = Wire::serve(|router| {
        router.request::<Gate, _>(|state, _| {
            let revision = state.workspace.db_mutations;
            let turn = state.gate_turn(revision, |workspace| {
                propose(&workspace, |db, files| {
                    let units: Vec<_> = files.iter().filter_map(|&id| db.lookup_file(id)).collect();
                    let reports = vlie_analysis::diagnostics_for(
                        db,
                        &units,
                        &vlie_analysis::Schedule::LongestFirst,
                        vlie_analysis::Jobs::Serial,
                    )
                    .unwrap();
                    let findings = reports.iter().map(|report| {
                        vlie_ide_diagnostic_reports::report_view(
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

/// `gate_turn` and `staged_read_turn` refuse admission with `Unavailable` when
/// `DiagnosticsConfig` has not been installed yet, refuse stale revisions with
/// `RevisionChanged`, and isolate temporary `Create`, `Edit`, and `Delete`
/// sources both on normal completion and on panic.
#[test]
fn gate_and_staged_read_enforce_preconditions_and_isolate_temporary_creates_and_deletes() {
    let mut unconfigured = crate::support::state::closed_state();
    assert!(matches!(
        unconfigured.gate_turn(0, |_| ()),
        Err(SessionError::Unavailable)
    ));
    assert!(matches!(
        unconfigured.staged_read_turn(0, |_| ()),
        Err(SessionError::Unavailable)
    ));

    let root = tempfile::tempdir().unwrap();
    let path_a = root.path().join("A.java");
    let path_c = root.path().join("C.java");
    std::fs::write(&path_a, SAVED).unwrap();
    std::fs::write(&path_c, "class C {}").unwrap();
    let mut state = crate::support::state::closed_state();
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

    let file_a = state.workspace.vfs.lookup(&path_a).unwrap();
    let file_c = state.workspace.vfs.lookup(&path_c).unwrap();
    let created_path = Vfs::canonical_path(&root.path().join("B.java"));
    let created_logical = logical_path(&created_path);
    let rev = state.workspace.db_mutations;
    let snap_ver = state.snapshot_version();

    for should_panic in [false, true] {
        let logical_b = created_logical.clone();
        let outcome = state.staged_read_turn(rev, |ws| {
            let mut draft = vlie_salsa::AnalysisDraft::from_workspace(ws.db);
            let changes = [
                TemporarySource::Create {
                    path: logical_b.clone(),
                    text: "class B { static int two() { return 2; } }".into(),
                    file: None,
                },
                TemporarySource::Edit {
                    file: file_a,
                    path: ws.db.lookup_file(file_a).unwrap().path(ws.db).clone(),
                    text: "class A { int n = B.two(); }".into(),
                },
                TemporarySource::Delete(file_c),
            ];
            with_temporary_sources(&mut draft, ws.vfs, ws.layout, &changes, |db, _, _| {
                let members = db.workspace().unwrap().files(db);
                assert!(!members.contains(&file_c));
                assert_eq!(members.len(), 2);
                assert_eq!(text(db, file_a), "class A { int n = B.two(); }");
                assert!(!should_panic, "staged read panic");
                members.len()
            })
            .unwrap()
        });
        if should_panic {
            assert!(matches!(outcome, Err(SessionError::Failed)));
        } else {
            assert_eq!(outcome.unwrap(), 2);
        }
        // Authoritative workspace db, VFS, and revision must be 100% unchanged!
        assert_eq!(state.snapshot_version(), snap_ver);
        assert_eq!(text(&state.workspace.db, file_a), SAVED);
        assert_eq!(text(&state.workspace.db, file_c), "class C {}");
        assert!(state.workspace.vfs.lookup(&created_path).is_none());
        assert_eq!(
            state
                .workspace
                .db
                .workspace()
                .unwrap()
                .files(&state.workspace.db)
                .len(),
            2
        );
    }

    state.before_db_mutation(Update::DocumentEdit);
    assert!(matches!(
        state.staged_read_turn(rev, |_| ()),
        Err(SessionError::RevisionChanged)
    ));
}

/// While a `SessionEndpoint::lend` turn holds a `GateWorkspace` draft on the
/// writer, concurrent LSP requests and notifications defer behind the held
/// writer turn and run cleanly on the restored workspace once released.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_requests_defer_while_gate_loan_is_held_and_see_restored_inputs() {
    let (root_dir, uri, initialize) = folder();
    let canonical_root = root_dir.path().canonicalize().unwrap();
    let file_path = canonical_root.join("A.java");
    let (ep_tx, ep_rx) = std::sync::mpsc::channel();
    let mut wire = Wire::serve(move |router| {
        let ep_tx = ep_tx.clone();
        router
            .request::<Gate, _>(move |state, _| {
                let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
                endpoint.attach(state);
                ep_tx.send(endpoint).unwrap();
                std::future::ready(Ok(json!(true)))
            })
            .request::<Read, _>(move |state, _| {
                let file = state.workspace.vfs.lookup(&file_path).unwrap();
                let content = text(&state.workspace.db, file);
                std::future::ready(Ok(json!(content)))
            });
    });
    wire.initialize_ready(initialize).await;
    wire.wait_for_usage_collection().await;
    wire.send_request(1, "test/gate", Value::Null).await;
    wire.response(1).await;
    let endpoint = ep_rx.recv().unwrap();

    let (loan_ready_tx, loan_ready_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let loan_active = Arc::new(AtomicBool::new(false));
    let loan_flag = Arc::clone(&loan_active);

    let holder = tokio::task::spawn_blocking(move || {
        endpoint
            .lend(
                canonical_root,
                &Arc::default(),
                move |state, lender| {
                    let rev = state.workspace.db_mutations;
                    state
                        .gate_turn(rev, |ws| {
                            propose(&ws, |db, files| {
                                loan_flag.store(true, Ordering::Release);
                                lender.lend(text(db, files[0]));
                                loan_flag.store(false, Ordering::Release);
                            });
                        })
                        .unwrap();
                },
                move |draft_text| {
                    loan_ready_tx.send(draft_text).unwrap();
                    release_rx.recv().unwrap();
                },
            )
            .unwrap();
    });

    assert_eq!(loan_ready_rx.await.unwrap(), PROPOSED);

    // Queue an editor open + read request while the gate holds the writer turn.
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "java",
                "version": 1,
                "text": "class A { int after_gate = 7; }"
            }
        }),
    )
    .await;
    wire.send_request(2, "test/read", Value::Null).await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(loan_active.load(Ordering::Acquire));

    release_tx.send(()).unwrap();
    holder.await.unwrap();
    assert_eq!(
        wire.response(2).await["result"],
        json!("class A { int after_gate = 7; }")
    );
}
