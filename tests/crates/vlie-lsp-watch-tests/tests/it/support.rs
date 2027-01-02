// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace on disk, its plans, and the editor that owns its watch.

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_lsp::router::Router;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::uri;
use vlie_lsp_watch::ConfigWatch;
use vlie_lsp_watch::session_watch::{
    DiskChanged, ScannerSnapshotRequested, TrustCheck, Watch, WatchReply,
};
use vlie_sync_dispatch::{BuildInputs, ProjectConfig, check_model};
use vlie_test_mocks::lsp::Wire;
use vlie_test_mocks::lsp_watch::MockWatchRuntime;
use vlie_vfs::RawFileEvent;
use vlie_workspace_extensions::ConfigNames;

/// How long a report from a thread of the watch can take before a test fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// A directory with a folder `app` in it, by canonical paths.
pub struct Project {
    pub base: PathBuf,
    pub root: PathBuf,
    _dir: tempfile::TempDir,
}

impl Project {
    /// The folders of the workspace, which is the one folder.
    pub fn roots(&self) -> Vec<PathBuf> {
        vec![self.root.clone()]
    }

    /// Write `text` at `path` below the base, with its directories.
    pub fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.base.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

/// An empty folder `app`.
pub fn project() -> Project {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("app");
    std::fs::create_dir(&root).unwrap();
    Project {
        base,
        root,
        _dir: dir,
    }
}

/// The inputs of a build of `root` whose model names `files`.
pub fn declaring(root: &Path, files: &[&Path]) -> Arc<BuildInputs> {
    let files: serde_json::Map<String, Value> = files
        .iter()
        .map(|file| (file.to_str().unwrap().to_owned(), json!("old")))
        .collect();
    let model: ProjectConfig = serde_json::from_value(json!({
        "version": 2, "build_system": "gradle", "modules": [], "build_files": files
    }))
    .unwrap();
    Arc::new(check_model(root, Some(&model)).1)
}

/// Extension configuration files of these names, none of which imports.
pub fn names(names: &[&str]) -> ConfigNames {
    ConfigNames::from_keywords(names.iter().map(|&name| (name.into(), None)).collect())
}

/// Coverage of the extension configuration named `files` and its imports.
pub fn extensions(files: &[&str], imports: &[PathBuf]) -> ConfigWatch {
    ConfigWatch::extensions(names(files), imports.iter().cloned().collect())
}

/// The patterns of `watchers` that aren't relative to a base.
pub fn globs(watchers: &[Value]) -> Vec<String> {
    watchers
        .iter()
        .filter_map(|watcher| watcher["globPattern"].as_str())
        .map(str::to_owned)
        .collect()
}

/// The watcher of `pattern` below `base`.
pub fn relative(base: &Path, pattern: &str) -> Value {
    json!({"globPattern": {"baseUri": uri::from_path(base).0, "pattern": pattern}})
}

/// What the watch reports to the main loop of its owner.
pub enum Event {
    Reply(WatchReply),
    Disk(DiskChanged),
    Snapshot(ScannerSnapshotRequested),
    Trust(TrustCheck),
}

/// An editor and the main loop of its connection.
pub struct Editor {
    pub client: Client,
    pub wire: Wire,
    events: UnboundedReceiver<Event>,
}

/// A registration request the editor has to answer.
pub struct Asked {
    pub id: Value,
    pub method: String,
    pub params: Value,
}

impl Asked {
    /// Whether the server asks to register, not to unregister.
    pub fn registers(&self) -> bool {
        self.method == "client/registerCapability"
    }

    /// The watchers a registration asks for.
    pub fn watchers(&self) -> Vec<Value> {
        assert!(self.registers(), "{}", self.method);
        self.params["registrations"][0]["registerOptions"]["watchers"]
            .as_array()
            .unwrap()
            .clone()
    }
}

fn deliver<E: Send + 'static>(
    router: &mut Router<()>,
    events: &UnboundedSender<Event>,
    wrap: fn(E) -> Event,
) {
    let events = events.clone();
    router.event::<E>(move |(), event| {
        let _ = events.send(wrap(event));
        ControlFlow::Continue(())
    });
}

impl Editor {
    /// An editor that can't watch files for the server.
    pub fn new() -> Self {
        Self::declaring(json!({}))
    }

    /// An editor that registers watchers, in the absolute form.
    pub fn registering() -> Self {
        Self::declaring(json!({
            "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
        }))
    }

    /// An editor with these client capabilities.
    pub fn declaring(capabilities: Value) -> Self {
        let (sender, events) = unbounded_channel();
        let mut router = Router::new(());
        deliver(&mut router, &sender, Event::Reply);
        deliver(&mut router, &sender, Event::Disk);
        deliver(&mut router, &sender, Event::Snapshot);
        deliver(&mut router, &sender, Event::Trust);
        let (client, wire) = Wire::capture_with(router);
        client.filter().set_client(capabilities);
        Editor {
            client,
            wire,
            events,
        }
    }

    /// The next registration or removal the server asks for.
    pub async fn asked(&mut self) -> Asked {
        let message = self.wire.next().await;
        let method = message["method"].as_str().unwrap_or_default().to_owned();
        assert!(method.ends_with("registerCapability"), "{message}");
        Asked {
            id: message["id"].clone(),
            method,
            params: message["params"].clone(),
        }
    }

    /// Accept `asked`, and take the reply it makes on the main loop.
    pub async fn accept(&mut self, asked: &Asked) -> WatchReply {
        self.wire
            .send(json!({"jsonrpc": "2.0", "id": asked.id, "result": null}))
            .await;
        self.reply().await
    }

    /// Refuse `asked`, and take the reply it makes on the main loop.
    pub async fn refuse(&mut self, asked: &Asked) -> WatchReply {
        self.wire
            .send(json!({"jsonrpc": "2.0", "id": asked.id,
                "error": {"code": -32803, "message": "not now"}}))
            .await;
        self.reply().await
    }

    /// The next reply to a registration operation.
    pub async fn reply(&mut self) -> WatchReply {
        loop {
            if let Event::Reply(reply) = self.event().await {
                return reply;
            }
        }
    }

    /// The severity and text of the next message, a line of the log.
    pub async fn logged(&mut self) -> (Value, String) {
        let message = self.wire.next().await;
        assert_eq!(message["method"], "window/logMessage", "{message}");
        let text = message["params"]["message"].as_str().unwrap().to_owned();
        (message["params"]["type"].clone(), text)
    }

    /// Assert that the server has sent nothing the test didn't read.
    pub async fn sent_nothing(&mut self) {
        // What the tasks of the runtime have left to send goes first.
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        vlie_lsp_protocol::window_log::log_info(&self.client, "nothing before this");
        assert_eq!(self.logged().await.1, "nothing before this");
    }

    /// The next event of the main loop.
    pub async fn event(&mut self) -> Event {
        tokio::time::timeout(PATIENCE, self.events.recv())
            .await
            .expect("the watch reports nothing")
            .expect("the main loop runs")
    }

    /// The event that waits for the main loop now.
    pub fn waiting(&mut self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// The batches the watch reports up to the first that names `path`, as
    /// one list.
    pub async fn reported(&mut self, path: &Path) -> Vec<RawFileEvent> {
        let mut seen = Vec::new();
        loop {
            if let Event::Disk(changed) = self.event().await {
                seen.extend(changed.events);
                if seen.iter().any(|event| event.path == path) {
                    return seen;
                }
            }
        }
    }

    /// The next request of the scanner for what the VFS holds.
    pub async fn snapshot(&mut self) -> ScannerSnapshotRequested {
        loop {
            if let Event::Snapshot(requested) = self.event().await {
                return requested;
            }
        }
    }
}

/// A watch backed by the deterministic in-memory [`MockWatchRuntime`].
pub fn mock_watch() -> (Watch, Arc<MockWatchRuntime>) {
    let runtime = Arc::new(MockWatchRuntime::new());
    let watch = Watch::with_runtime(
        Arc::clone(&runtime) as Arc<dyn vlie_lsp_watch::session_watch::WatchRuntime>
    );
    (watch, runtime)
}

/// The paths of `events`.
pub fn paths(events: &[RawFileEvent]) -> BTreeSet<&Path> {
    events.iter().map(|event| event.path.as_path()).collect()
}
