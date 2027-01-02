// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference and lens handlers on a real request and retry loop, with a
//! deterministic cancellation of their first snapshot.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use salsa::{Database, Durability, Event, EventKind};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_core::Language;
use vlie_salsa::{AvailabilityLevel, Db, VfsChange, VlieDatabase, Workspace, apply_vfs_changes};
use vlie_vfs::{FileLanguage, Vfs};

use super::Wire;
use vlie_lsp_protocol::router::Router;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::server::{OpenDocument, ServerState};

/// The first Salsa cancellation checkpoint of an armed request waits until
/// the main loop sets the old revision's cancellation flag. The checkpoint
/// then observes the flag instead of relying on the speed of either thread.
#[derive(Default)]
struct Gate {
    entered: Mutex<Option<oneshot::Sender<()>>>,
    cancelled: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn arm(&self) -> oneshot::Receiver<()> {
        let (entered, waiting) = oneshot::channel();
        *self.cancelled.lock() = false;
        *self.entered.lock() = Some(entered);
        waiting
    }

    fn event(&self, event: &Event) {
        match event.kind {
            EventKind::WillCheckCancellation => {
                // The bare router has no background jobs. Only an analysis
                // worker can claim the gate, never a main-loop input read.
                if std::thread::current()
                    .name()
                    .is_some_and(|name| name.starts_with("vlie-analysis-"))
                    && let Some(entered) = self.entered.lock().take()
                {
                    let _ = entered.send(());
                    let mut cancelled = self.cancelled.lock();
                    let waited = self.changed.wait_while_for(
                        &mut cancelled,
                        |cancelled| !*cancelled,
                        Duration::from_secs(30),
                    );
                    assert!(!waited.timed_out(), "the revision was not cancelled");
                }
            }
            EventKind::DidSetCancellationFlag => {
                *self.cancelled.lock() = true;
                self.changed.notify_all();
            }
            _ => {}
        }
    }
}

#[derive(Copy, Clone, Debug)]
enum Change {
    Internal,
    Reload,
    CancelledReload,
}

/// A model change gives the target a different file id on reload and adds a
/// use in both cases. Both the old file id and the old reference count are
/// distinguishable from the rebuilt answer.
fn install(state: &mut ServerState, root: &Path, rebuilt: bool) {
    let target = ("Target.java", "class Target {}");
    let user = (
        "User.java",
        if rebuilt {
            "class User { Target a; Target b; }"
        } else {
            "class User { Target a; }"
        },
    );
    // Swap file ids on reload. The old URI mapper would name the new
    // User.java as Target.java, whose document the client has open.
    let files = if rebuilt {
        [user, target]
    } else {
        [target, user]
    };
    let mut ids = Vec::new();
    let mut changes = Vec::new();
    for (name, text) in files {
        let path = root.join(name);
        let id = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
        if name == "Target.java" {
            state.workspace.vfs.set_overlay(id, text.to_owned());
            state.open.insert(
                path.clone(),
                OpenDocument {
                    file: id,
                    version: 1,
                },
            );
        }
        ids.push(id);
        changes.push(VfsChange::create(
            id,
            text.into(),
            Language::Java,
            path.to_string_lossy().as_ref().into(),
            Durability::LOW,
        ));
    }
    let db = &mut state.workspace.db;
    apply_vfs_changes(db, &changes);
    let workspace = Workspace::new(db, ids.into());
    db.set_workspace(workspace);
    db.set_availability(AvailabilityLevel::FullSemantic);
}

struct Replace {
    change: Change,
    root: std::path::PathBuf,
}

fn replace(state: &mut ServerState, Replace { change, root }: Replace) {
    state.internal_change();
    match change {
        Change::Internal => {
            state.before_db_mutation(Update::Disk);
            let id = state.workspace.vfs.lookup(&root.join("User.java")).unwrap();
            apply_vfs_changes(
                &mut state.workspace.db,
                &[VfsChange::modify(
                    id,
                    "class User { Target a; Target b; }".into(),
                    Durability::LOW,
                )],
            );
        }
        Change::Reload | Change::CancelledReload => {
            let old = state
                .workspace
                .vfs
                .lookup(&root.join("Target.java"))
                .unwrap();
            state.before_db_mutation(Update::Reload);
            state.workspace.db.trigger_cancellation();
            state.workspace.rebuilds.reloaded();
            state.workspace.db = VlieDatabase::new();
            state.workspace.vfs = Vfs::new();
            state.open.clear();
            if matches!(change, Change::CancelledReload) {
                vlie_lsp_session::executor::indexing_failed(
                    state,
                    async_lsp::ErrorCode::REQUEST_FAILED,
                    "workspace indexing was cancelled".to_owned(),
                );
                return;
            }
            install(state, &root, true);
            assert_ne!(
                state.workspace.vfs.lookup(&root.join("Target.java")),
                Some(old)
            );
            vlie_lsp_session::executor::indexed(state);
        }
    }
}

/// REQ-9817: exercise the registered handlers and their real loopback
/// retries, including the document-to-completion helper used by both lens
/// handlers. Each request and change gets a fresh workspace.
#[tokio::test(flavor = "multi_thread")]
async fn document_requests_retry_across_model_changes() {
    for change in [Change::Internal, Change::Reload, Change::CancelledReload] {
        for method in [
            "textDocument/references",
            "textDocument/codeLens",
            "codeLens/resolve",
        ] {
            let root = tempfile::tempdir().unwrap();
            let canonical_root = Vfs::canonical_path(root.path());
            let target = vlie_lsp_protocol::uri::from_path(&canonical_root.join("Target.java"));
            let user = vlie_lsp_protocol::uri::from_path(&canonical_root.join("User.java"));
            let initial_root = canonical_root.clone();
            let resolves = method == "codeLens/resolve";
            let gate = Arc::new(Gate::default());
            let observed = gate.clone();
            let (client_io, server_io) = tokio::io::duplex(1 << 16);
            let (server_read, server_write) = tokio::io::split(server_io);
            let (session, client) = vlie_lsp_protocol::transport::Session::new(move |client| {
                let filter = client.filter().clone();
                if resolves {
                    filter.set_client(json!({"textDocument": {"codeLens": {
                        "resolveSupport": {"properties": ["command"]}
                    }}}));
                }
                let mut state = ServerState::new(client);
                state.workspace.db = VlieDatabase::with_event_hook(move |event: salsa::Event| {
                    observed.event(&event);
                });
                install(&mut state, &initial_root, false);
                let mut router = Router::new(state, filter);
                vlie_lsp_session::executor::register(&mut router);
                vlie_lsp::navigation::register(&mut router);
                vlie_lsp::lenses::register(&mut router);
                router.event::<Replace>(|state, change| {
                    replace(state, change);
                    ControlFlow::Continue(())
                });
                router
            });
            let scheduler = vlie_runtime::scheduler::Scheduler::new(1, 1).unwrap();
            let loop_task = tokio::spawn(async move {
                let _ = scheduler
                    .scope(
                        vlie_runtime::scheduler::Lane::Interactive,
                        session.run(
                            futures::io::BufReader::new(server_read.compat()),
                            server_write.compat_write(),
                        ),
                    )
                    .await;
            });
            let mut wire = Wire::over(client_io);
            let document = json!({"textDocument": {"uri": target}});
            let params = match method {
                "textDocument/references" => {
                    json!({"textDocument": {"uri": target}, "position": {"line": 0, "character": 6}, "context": {"includeDeclaration": false}})
                }
                "codeLens/resolve" => {
                    wire.send_request(1, "textDocument/codeLens", document.clone())
                        .await;
                    let listed = wire.response(1).await;
                    let lens = listed["result"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|lens| lens["data"]["item"]["counts"] == "references")
                        .expect("a reference lens")
                        .clone();
                    assert!(lens["command"].is_null(), "{lens}");
                    wire.send_request(3, "codeLens/resolve", lens.clone()).await;
                    let resolved = wire.response(3).await;
                    assert_eq!(resolved["result"]["command"]["title"], "1 reference");
                    lens
                }
                _ => document,
            };
            let entered = gate.arm();
            wire.send_request(2, method, params).await;
            tokio::time::timeout(Duration::from_secs(30), entered)
                .await
                .expect("request started")
                .unwrap();
            client
                .emit(Replace {
                    change,
                    root: canonical_root,
                })
                .unwrap();
            let result = wire.response(2).await;
            if matches!(change, Change::CancelledReload) {
                assert!(result.get("result").is_none(), "{method}: {result}");
                assert_eq!(result["error"]["code"], -32803, "{method}: {result}");
                drop(wire);
                loop_task.abort();
                continue;
            }
            assert!(
                result.get("error").is_none(),
                "{method} {change:?}: {result}"
            );
            let locations = match method {
                "textDocument/references" => &result["result"],
                "textDocument/codeLens" => {
                    &reference_lens(&result["result"], "2 references")["command"]["arguments"][2]
                }
                _ => {
                    assert_eq!(
                        result["result"]["command"]["title"], "2 references",
                        "{change:?}: {result}"
                    );
                    &result["result"]["command"]["arguments"][2]
                }
            };
            assert_eq!(
                locations,
                &json!([
                    {"uri": user, "range": {"start": {"line": 0, "character": 13}, "end": {"line": 0, "character": 19}}},
                    {"uri": user, "range": {"start": {"line": 0, "character": 23}, "end": {"line": 0, "character": 29}}}
                ]),
                "{method} {change:?}: {result}"
            );
            drop(wire);
            loop_task.abort();
        }
    }
}

fn reference_lens<'a>(lenses: &'a Value, title: &str) -> &'a Value {
    lenses
        .as_array()
        .unwrap()
        .iter()
        .find(|lens| lens["command"]["title"] == title)
        .unwrap_or_else(|| panic!("missing {title}: {lenses}"))
}
