// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An in-process language-server connection for engine contract tests.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use vlie_lsp_session::session::{Isolation, SessionEndpoint, WorkspaceActor};
use vlie_lsp_protocol::text_source::TextSource;
use vlie_runtime::scheduler::Scheduler;
use vlie_salsa::CallCancellation;

/// How long an answer may take on a busy machine.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// An editor with some folders open, and its connection.
pub struct Editor {
    /// Session endpoint of this editor.
    pub endpoint: Arc<SessionEndpoint>,
    runtime: tokio::runtime::Runtime,
    input: DuplexStream,
    /// The version of the document the editor has open.
    version: u32,
    _state: tempfile::TempDir,
}

impl Editor {
    /// Opens `folders` and waits until the workspace is indexed and its
    /// background work ends, which would otherwise change the revision a
    /// staging run reads.
    pub fn open(folders: &[&Path]) -> Self {
        let editor = Self::connect(folders);
        if let Some(root) = folders.first() {
            settle(&editor.endpoint, root);
        }
        editor
    }

    /// Starts the editor connection and sends initialization. A test that
    /// holds background work back can release it before waiting for readiness.
    pub fn connect(folders: &[&Path]) -> Self {
        let runtime = tokio::runtime::Runtime::new().expect("the editor runtime starts");
        let state = tempfile::tempdir().expect("the fixture directory is writable");
        let (input, server_input) = tokio::io::duplex(1 << 16);
        let (server_output, mut output) = tokio::io::duplex(1 << 16);
        let endpoint = SessionEndpoint::new(|endpoint, _, _| {
            if endpoint.attached_actor().is_none() {
                endpoint.set_actor(WorkspaceActor::new().expect("the workspace actor starts"));
            }
            Ok(())
        });
        let (attached, handle) = (Arc::clone(&endpoint), runtime.handle().clone());
        let directory = state.path().to_path_buf();
        std::thread::Builder::new()
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn(move || {
                vlie_lsp::serve_scoped(
                    server_input,
                    server_output,
                    &vlie_lsp_protocol::logging::Scope::new(std::io::sink()),
                    &Scheduler::new(2, 1).expect("the fixture scheduler starts"),
                    &handle,
                    std::future::pending(),
                    |state| {
                        state.set_workspace_cache_dir(directory.join("cache"));
                        state.set_trust_config_dir(Some(directory));
                        attached.attach(state);
                    },
                )
            })
            .expect("the language server thread starts");
        // No test reads what the server says.
        runtime.spawn(async move {
            let mut buffer = [0; 1 << 12];
            while matches!(output.read(&mut buffer).await, Ok(1..)) {}
        });
        let mut editor = Self {
            endpoint,
            runtime,
            input,
            version: 0,
            _state: state,
        };
        let folders: Vec<_> = folders
            .iter()
            .map(|path| json!({"uri": vlie_lsp_protocol::uri::from_path(path), "name": "folder"}))
            .collect();
        editor.send(&json!({"id": 1, "method": "initialize", "params": {
            "processId": null, "capabilities": {}, "workspaceFolders": folders}}));
        editor.send(&json!({"method": "initialized", "params": {}}));
        editor
    }

    fn send(&mut self, message: &Value) {
        let mut message = message.clone();
        message["jsonrpc"] = json!("2.0");
        let body = message.to_string();
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        self.runtime
            .block_on(self.input.write_all(frame.as_bytes()))
            .expect("the editor writes its request");
    }

    /// Gives `file` the unsaved text `text`.
    pub fn edit(&mut self, file: &Path, text: &str) {
        self.version += 1;
        let (uri, version) = (vlie_lsp_protocol::uri::from_path(file), self.version);
        self.send(&if version == 1 {
            json!({"method": "textDocument/didOpen", "params": {"textDocument":
                {"uri": uri, "languageId": "java", "version": version, "text": text}}})
        } else {
            json!({"method": "textDocument/didChange", "params": {
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": [{"text": text}]}})
        });
    }

    /// Waits until the editor's own database has `text` for `file` and usage
    /// collection has settled. Its result can change the revision after the
    /// text arrives, so wait for both before starting a script.
    pub fn has_applied(&self, root: &Path, file: &Path, text: &str) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let endpoint = Arc::clone(&self.endpoint);
            let (send, receive) = mpsc::channel();
            let (root, file) = (root.to_path_buf(), file.to_path_buf());
            // A turn behind a write that waits for a snapshot never comes.
            std::thread::spawn(move || {
                let snapshot = endpoint.call(root, &Arc::default(), |state| {
                    let snapshot = state
                        .command_snapshot(TextSource::Overlay, None, Isolation::Shared)
                        .ok()?;
                    state.usage_collection_ready().then_some(snapshot)
                });
                let found = snapshot.ok().flatten().and_then(|snapshot| {
                    let id = snapshot
                        .vfs
                        .all_files()
                        .find(|&id| snapshot.vfs.file_path(id) == file)?;
                    let source = snapshot.db.lookup_file(id)?;
                    Some(source.content(&snapshot.db).to_string())
                });
                drop(send.send(found));
            });
            let found = receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("the editor's workspace takes the edit and settles usage collection");
            if found.as_deref() == Some(text) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The revision of the editor's database.
    pub fn revision(&self, root: &Path) -> u64 {
        self.endpoint
            .call(
                root.to_path_buf(),
                &Arc::<CallCancellation>::default(),
                |state| state.command_snapshot(TextSource::Overlay, None, Isolation::Shared),
            )
            .expect("the editor accepts the revision request")
            .expect("the revision is ready")
            .revision
    }
}

/// Waits until the editor's own background work ends, so only what a test
/// starts reads or changes the workspace.
pub fn settle(endpoint: &SessionEndpoint, root: &Path) {
    let mut quiet = 0;
    while quiet < 30 {
        // A call gets no turn until the editor has indexed its folder.
        let busy = endpoint.call(root.to_path_buf(), &Arc::default(), |state| {
            state.has_background_work()
        });
        quiet = if matches!(busy, Ok(false)) {
            quiet + 1
        } else {
            0
        };
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A folder with one saved Java file, and a budget no test passes.
pub fn folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().expect("the fixture directory is writable");
    let root = dir
        .path()
        .canonicalize()
        .expect("the fixture directory exists");
    let file = root.join("A.java");
    std::fs::write(&file, "class Saved {}").expect("the fixture source is writable");
    std::fs::write(
        root.join(".vlie.toml"),
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    )
    .expect("the fixture configuration is writable");
    (dir, root, file)
}
