// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What delivery analyzes as the scope changes under work it already
//! planned (REQ-9907). The tests watch the diagnostic queries that run,
//! hold every background permit to keep jobs waiting, and hold a batch
//! between two units.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use vlie_lsp_tests::wire::ServeWire as _;

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use parking_lot::Mutex;
use salsa::plumbing::AsId;
use serde_json::{Value, json};
use tokio::sync::OwnedSemaphorePermit;
use vlie_analysis::DriverEvent;
use vlie_ide_diagnostic_reports::Demand;

use super::Wire;
use vlie_lsp_delivery::Target;
use vlie_lsp_protocol::router::Router;
use vlie_lsp_protocol::uri;
use vlie_lsp_scheduling::priority::Budget;
use vlie_lsp_scheduling::revisions::Reruns;
use vlie_lsp_session::delivery::{batch, delivered_views};
use vlie_lsp_session::executor::{on_job, spawn_resuming_job};
use vlie_lsp_tests::state::{Logs, log_queries};
use vlie_lsp_tests::wire::hold_until_cancelled;

const PUBLISH: &str = "textDocument/publishDiagnostics";

/// The files of the workspace: `:core` is in the working set, and `:web`,
/// whose sources two compilations share, is not.
const FILES: [&str; 3] = ["core/src/Core", "web/src/Web", "web/src/Sibling"];

macro_rules! test_request {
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

test_request!(LogQueries, "test/logQueries");
test_request!(Analyzed, "test/analyzed");
test_request!(Hold, "test/hold");
test_request!(Release, "test/release");
test_request!(Idle, "test/idle");
test_request!(Views, "test/views");
test_request!(HeldBatch, "test/heldBatch");
test_request!(QueueTick, "test/queueTick");
test_request!(Reload, "test/reload");

/// What a held batch delivers when it runs to the end.
struct Delivered;

struct Workspace {
    directory: tempfile::TempDir,
    language: &'static str,
    wire: Wire,
    /// Signals that the held batch holds its first unit's report.
    holding: mpsc::Receiver<()>,
    id: i64,
}

impl Workspace {
    fn path(&self, file: &str) -> PathBuf {
        let extension = if self.language == "java" {
            "java"
        } else {
            "kt"
        };
        self.directory.path().join(format!("{file}.{extension}"))
    }

    fn uri(&self, file: &str) -> String {
        uri::from_path(&self.path(file)).0
    }

    fn text(&self, file: &str) -> String {
        let name = Path::new(file).file_name().unwrap().to_str().unwrap();
        if self.language == "java" {
            format!("class {name} {{ Absent field; }}")
        } else {
            format!("class {name}(val field: Absent)")
        }
    }

    fn select(&self, working_set: &[&str]) {
        let module = |id: &str, root: &str, compilations: &[&str]| {
            let compilations: Vec<_> = compilations
                .iter()
                .map(|name| json!({"name": name, "source_roots": [root], "scopes": ["compile"]}))
                .collect();
            json!({
                "id": id,
                "source_roots": [{"path": root, "kind": "source", "language": self.language}],
                "compilations": compilations,
            })
        };
        let model = json!({
            "version": 4,
            "build_system": "gradle",
            "working_set": working_set,
            "modules": [
                module(":core", "core/src", &["main"]),
                module(":web", "web/src", &["main", "test"]),
            ],
        });
        let directory = self.directory.path().join(".vlie");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("project.json"), model.to_string()).unwrap();
    }

    async fn start(language: &'static str, pull: bool, working_set: &[&str]) -> Workspace {
        let directory = tempfile::tempdir().unwrap();
        let (started, holding) = mpsc::channel();
        let logs: Arc<Mutex<Option<Logs>>> = Arc::default();
        let held: Arc<Mutex<Option<OwnedSemaphorePermit>>> = Arc::default();
        let wire = super::serve(move |router| routes(router, logs, held, started));
        let mut workspace = Workspace {
            directory,
            language,
            wire,
            holding,
            id: 0,
        };
        for file in FILES {
            let path = workspace.path(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, workspace.text(file)).unwrap();
        }
        workspace.select(working_set);
        let capabilities = if pull {
            json!({"textDocument": {"diagnostic": {}}})
        } else {
            json!({"textDocument": {"publishDiagnostics": {"versionSupport": true}}})
        };
        workspace
            .wire
            .initialize_ready(json!({
                "processId": null,
                "rootUri": uri::from_path(workspace.directory.path()).0,
                "capabilities": capabilities,
                "initializationOptions": {"jobs": 1},
                "trace": "messages"
            }))
            .await;
        workspace.wire.wait_for_usage_collection().await;
        workspace.settle().await;
        workspace
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.wire.send_request(self.id, method, params).await;
        self.wire.response(self.id).await
    }

    /// Wait until no job holds a permit or a snapshot.
    async fn settle(&mut self) {
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let idle = self.request("test/idle", Value::Null).await;
                if idle["result"] == json!(true) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the background jobs ended");
    }

    /// Hold every background permit, so that jobs wait to start.
    async fn hold(&mut self) {
        tokio::time::timeout(Duration::from_secs(60), async {
            while self.request("test/hold", Value::Null).await["result"] != json!(true) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("every permit is free in time");
    }

    /// How many views of each of [`FILES`] diagnostics queries ran for since
    /// the last call. A restarted run of a view counts once.
    async fn analyzed(&mut self) -> [u64; 3] {
        let files: Vec<_> = FILES.iter().map(|file| self.path(file)).collect();
        let counted = self.request("test/analyzed", json!(files)).await;
        serde_json::from_value(counted["result"].clone()).unwrap()
    }

    /// The number of views delivery admits for `file`, and of diagnostics
    /// its `Shown` report holds.
    async fn views(&mut self, file: &str) -> (u64, u64) {
        let uri = self.uri(file);
        let found = self.request("test/views", json!(uri)).await;
        serde_json::from_value(found["result"].clone()).unwrap()
    }

    async fn open(&mut self, file: &str, text: String) {
        let params = json!({"textDocument": {
            "uri": self.uri(file), "languageId": self.language, "version": 1, "text": text
        }});
        self.wire.notify("textDocument/didOpen", params).await;
    }

    async fn close(&mut self, file: &str) {
        let params = json!({"textDocument": {"uri": self.uri(file)}});
        self.wire.notify("textDocument/didClose", params).await;
    }

    async fn edit(&mut self, file: &str, version: i32, text: &str) {
        let params = json!({
            "textDocument": {"uri": self.uri(file), "version": version},
            "contentChanges": [{"text": text}]
        });
        self.wire.notify("textDocument/didChange", params).await;
    }

    async fn publish_of(&mut self, file: &str, matches: impl Fn(&Value) -> bool) -> Value {
        let uri = self.uri(file);
        self.wire
            .until(|message| {
                message["method"] == PUBLISH
                    && message["params"]["uri"] == uri
                    && matches(&message["params"])
            })
            .await
    }

    async fn pulled_files(&mut self) -> Vec<String> {
        let pulled = self
            .request("workspace/diagnostic", json!({"previousResultIds": []}))
            .await;
        let mut uris: Vec<_> = pulled["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["uri"].as_str().unwrap().to_owned())
            .filter(|uri| !uri.ends_with("project.json"))
            .collect();
        uris.sort();
        uris
    }
}

/// The handlers the tests drive the server with.
fn routes(
    router: &mut Router<vlie_lsp_session::server::ServerState>,
    logs: Arc<Mutex<Option<Logs>>>,
    held: Arc<Mutex<Option<OwnedSemaphorePermit>>>,
    started: mpsc::Sender<()>,
) {
    let installed = logs.clone();
    router.request::<LogQueries, _>(move |state, _| {
        *installed.lock() = Some(log_queries(state));
        std::future::ready(Ok(Value::Null))
    });
    router.request::<Analyzed, _>(move |state, paths: Value| {
        let paths: Vec<PathBuf> = serde_json::from_value(paths).unwrap();
        let ran = logs
            .lock()
            .as_ref()
            .and_then(|logs| logs.lock().replace(Vec::new()))
            .unwrap_or_default();
        let counts: Vec<usize> = paths
            .iter()
            .map(|path| {
                let file = state.workspace.vfs.lookup(path).unwrap();
                state
                    .workspace
                    .vfs
                    .ids_of(file)
                    .into_iter()
                    .filter_map(|id| state.workspace.db.lookup_file(id))
                    .filter(|source| {
                        let query = format!("semantic_diagnostics({:?})", source.as_id());
                        ran.iter().any(|event| event.contains(&query))
                    })
                    .count()
            })
            .collect();
        std::future::ready(Ok(json!(counts)))
    });
    let holding = held.clone();
    router.request::<Hold, _>(move |state, _| {
        let budget = state.background.as_ref().unwrap();
        let slots = u32::try_from(budget.slots()).unwrap();
        let permits = budget.pool().try_acquire_many_owned(slots).ok();
        let all = permits.is_some();
        if all {
            *holding.lock() = permits;
        }
        std::future::ready(Ok(json!(all)))
    });
    router.request::<Release, _>(move |_, _| {
        held.lock().take();
        std::future::ready(Ok(Value::Null))
    });
    router.request::<Idle, _>(|state, _| {
        let idle = state.background.as_ref().map(Budget::taken) == Some(0)
            && state.workspace.db.outstanding_snapshots() == 0;
        std::future::ready(Ok(json!(idle)))
    });
    router.request::<Views, _>(|state, uri: Value| {
        let uri = gen_lsp_types::Uri::from(uri.as_str().unwrap());
        let path = uri::to_path(&uri).unwrap();
        let file = state.workspace.vfs.lookup(&path).unwrap();
        let shown = vlie_lsp_session::server::shown_of(state, &uri).report(&state.workspace.db);
        let found = json!([delivered_views(state, file).len(), shown.items.len()]);
        std::future::ready(Ok(found))
    });
    on_job::<Delivered>(router, |state, Delivered| {
        vlie_lsp_session::window::log_info(&state.client, "held batch delivered".to_owned());
    });
    router.request::<HeldBatch, _>(move |state, _| {
        let mapper = state.uri_mapper();
        let targets = state
            .open
            .values()
            .map(|document| Target {
                file: document.file,
                views: state.workspace.vfs.ids_of(document.file),
                uri: mapper.uri(document.file, state.workspace.vfs.file_path(document.file)),
                version: Some(document.version),
                demand: Demand::Open,
            })
            .collect();
        let batch = batch(state, targets);
        let started = started.clone();
        spawn_resuming_job(state, "held", Reruns::AFTER_INTERNAL, move |snapshots| {
            let mut hold = true;
            batch.diagnostics_from(batch.admitted(snapshots)?, snapshots, |db, _, event| {
                if let DriverEvent::Finished(..) = event
                    && std::mem::take(&mut hold)
                {
                    let held = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                        hold_until_cancelled(db, &started);
                    }));
                    assert!(held.is_err(), "the close cancelled the round");
                }
            })?;
            Some(Delivered)
        });
        std::future::ready(Ok(Value::Null))
    });
    router.request::<QueueTick, _>(|state, _| {
        state.delivery.queue_closed(&state.open);
        vlie_lsp_session::delivery::push::tick(state);
        std::future::ready(Ok(Value::Null))
    });
    router.request::<Reload, _>(|state, _| {
        state.reload();
        std::future::ready(Ok(Value::Null))
    });
}

/// REQ-9907: work that waits to start when an excluded file closes, a push
/// publish, a warm-up, a document pull and a workspace pull, never analyzes
/// it.
#[tokio::test(flavor = "multi_thread")]
async fn deferred_work_leaves_a_closed_excluded_file_alone() {
    for (language, pull) in [("java", false), ("java", true), ("kotlin", true)] {
        let mut workspace = Workspace::start(language, pull, &[":core"]).await;
        workspace.request("test/logQueries", Value::Null).await;
        workspace.hold().await;
        let web = workspace.text(FILES[1]);
        workspace.open(FILES[1], web.clone()).await;
        if pull {
            let document = json!({"textDocument": {"uri": workspace.uri(FILES[1])}});
            workspace
                .wire
                .send_request(100, "textDocument/diagnostic", document)
                .await;
            workspace
                .wire
                .send_request(
                    101,
                    "workspace/diagnostic",
                    json!({"previousResultIds": []}),
                )
                .await;
        }
        workspace.close(FILES[1]).await;
        workspace.request("test/release", Value::Null).await;
        if pull {
            let document = workspace.wire.response(100).await;
            assert_eq!(document["result"]["items"], json!([]), "{document}");
            let pulled = workspace.wire.response(101).await;
            assert_eq!(pulled["error"]["code"], -32802, "{pulled}");
        }
        workspace.settle().await;
        assert_eq!(workspace.analyzed().await, [0, 0, 0], "{language} {pull}");

        // Opened again and left open, both of its views are analyzed.
        workspace.open(FILES[1], web).await;
        workspace.settle().await;
        let [_, web, sibling] = workspace.analyzed().await;
        assert_eq!((web, sibling), (2, 0), "{language} {pull}");
    }
}

/// REQ-9907: opening an excluded file admits every view of it, and nothing
/// else of its module, until it closes.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_excluded_file_admits_its_views_and_no_sibling() {
    for language in ["java", "kotlin"] {
        let mut workspace = Workspace::start(language, true, &[":core"]).await;
        let (core, web) = (workspace.uri(FILES[0]), workspace.uri(FILES[1]));
        workspace.request("test/logQueries", Value::Null).await;
        assert_eq!(workspace.views(FILES[1]).await, (0, 0), "{language}");

        workspace.open(FILES[1], workspace.text(FILES[1])).await;
        workspace.settle().await;
        assert_eq!(workspace.pulled_files().await, [core.clone(), web]);
        let (views, shown) = workspace.views(FILES[1]).await;
        assert_eq!((views, shown > 0), (2, true), "{language}");
        assert_eq!(workspace.views(FILES[2]).await, (0, 0), "{language}");
        assert_eq!(workspace.analyzed().await, [1, 2, 0], "{language}");

        workspace.close(FILES[1]).await;
        assert_eq!(workspace.views(FILES[1]).await, (0, 0), "{language}");
        assert_eq!(workspace.pulled_files().await, [core]);
        assert_eq!(workspace.analyzed().await[1..], [0, 0], "{language}");
    }
}

/// REQ-9907: a batch the close of an excluded file cancels doesn't go on to
/// analyze that file on the newer revision.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_round_drops_a_closed_excluded_file() {
    let mut workspace = Workspace::start("java", false, &[":core"]).await;
    workspace.request("test/logQueries", Value::Null).await;
    // Unsaved text, which the close writes over with the text on disk.
    workspace
        .open(FILES[1], "class Web { Unsaved field; }".to_owned())
        .await;
    workspace.open(FILES[0], workspace.text(FILES[0])).await;
    workspace.settle().await;
    workspace.request("test/heldBatch", Value::Null).await;
    workspace
        .holding
        .recv_timeout(Duration::from_secs(60))
        .expect("the batch holds its first report");
    workspace.analyzed().await;

    workspace.close(FILES[1]).await;
    workspace.settle().await;
    assert_eq!(workspace.analyzed().await[1..], [0, 0]);
    assert!(
        !workspace
            .wire
            .seen()
            .iter()
            .any(|m| m["params"]["message"] == "held batch delivered"),
        "the batch planned with the closed file ended"
    );
}

/// REQ-9907: a reload that narrows the working set clears the closed files
/// it leaves out, and neither a queued recheck nor a waiting publish brings
/// them back.
#[tokio::test(flavor = "multi_thread")]
async fn a_push_reload_drops_queued_rechecks_of_excluded_files() {
    let mut workspace = Workspace::start("java", false, &[]).await;
    let nonempty = |params: &Value| params["diagnostics"] != json!([]);
    let empty = |params: &Value| params["diagnostics"] == json!([]);
    workspace.open(FILES[1], workspace.text(FILES[1])).await;
    workspace.publish_of(FILES[1], nonempty).await;
    workspace.close(FILES[1]).await;
    workspace.publish_of(FILES[1], empty).await;
    workspace.open(FILES[0], workspace.text(FILES[0])).await;
    // The closed file is rechecked, and so holds a report again.
    workspace.publish_of(FILES[1], nonempty).await;
    workspace.settle().await;

    workspace.hold().await;
    workspace.request("test/queueTick", Value::Null).await;
    workspace.edit(FILES[0], 2, "class Core {}").await;
    workspace.select(&[":core"]);
    workspace.request("test/reload", Value::Null).await;
    workspace.request("test/release", Value::Null).await;
    workspace.publish_of(FILES[1], empty).await;
    // Were this version never published, the next one, with the text of the
    // first, would repeat its report and be left out.
    workspace
        .publish_of(FILES[0], |params| params["version"] == 2)
        .await;

    let core = workspace.text(FILES[0]);
    workspace.edit(FILES[0], 3, &core).await;
    workspace
        .publish_of(FILES[0], |params| params["version"] == 3)
        .await;
    workspace.settle().await;
    let web = workspace.uri(FILES[1]);
    assert!(
        !workspace
            .wire
            .seen()
            .iter()
            .any(|m| m["method"] == PUBLISH && m["params"]["uri"] == web),
        "{:?}",
        workspace.wire.seen()
    );
}
