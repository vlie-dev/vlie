// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The state delivery reads, built by hand in place of a session.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gen_lsp_types::Uri;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use vlie_core::{FileId, Language};
use vlie_lsp_delivery::refresh::RefreshView;
use vlie_lsp_delivery::{Mode, WorkingSetView};
use vlie_lsp_editor_state::working_set::WorkingSets;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::diagnostics::{FileReport, result_id};
use vlie_lsp_protocol::uri_mapper::OpenDocument;
use vlie_salsa::{AvailabilityLevel, VfsChange, VlieDatabase};
use vlie_test_mocks::lsp::Wire;
use vlie_vfs::{FileLanguage, Vfs};

pub const PUBLISH: &str = "textDocument/publishDiagnostics";

/// An editor at the other end of a wire, with the events of type `E` that
/// the client's owner sends its own main loop.
pub fn editor<E: Send + 'static>() -> (Client, Wire, UnboundedReceiver<E>) {
    let (sender, events) = unbounded_channel();
    let mut router = async_lsp::router::Router::new(sender);
    router.event::<E>(|sender, event| {
        let _ = sender.send(event);
        ControlFlow::Continue(())
    });
    let (client, wire) = Wire::capture_with(router);
    (client, wire, events)
}

/// The client of a session that ended, which takes nothing.
pub fn gone() -> Client {
    Client::closed(Arc::default())
}

/// Every message the server sent before this call, in order.
pub async fn sent(client: &Client, wire: &mut Wire) -> Vec<Value> {
    vlie_lsp_protocol::window_log::log_info(client, "barrier");
    wire.until(|message| message["params"]["message"] == "barrier")
        .await;
    let sent = wire.seen().to_vec();
    wire.forget_seen();
    sent
}

/// The published URI, version and number of diagnostics of each publish
/// among the messages sent before this call.
pub async fn publishes(client: &Client, wire: &mut Wire) -> Vec<(String, Option<i64>, usize)> {
    sent(client, wire)
        .await
        .iter()
        .filter(|message| message["method"] == PUBLISH)
        .map(|message| {
            let params = &message["params"];
            (
                params["uri"].as_str().unwrap().to_owned(),
                params["version"].as_i64(),
                params["diagnostics"].as_array().unwrap().len(),
            )
        })
        .collect()
}

/// A report of `n` default diagnostics.
pub fn report(n: usize) -> FileReport {
    let items = vec![gen_lsp_types::Diagnostic::default(); n];
    let result_id = result_id(&items);
    FileReport {
        items,
        sources: Vec::new(),
        partial: false,
        result_id,
    }
}

/// The files, open documents and working sets of a session.
pub struct Workspace {
    pub db: VlieDatabase,
    pub vfs: Vfs,
    pub open: FxHashMap<PathBuf, OpenDocument>,
    pub sets: WorkingSets,
}

impl Workspace {
    /// An empty workspace, analyzed in full.
    pub fn new() -> Self {
        let mut db = VlieDatabase::new();
        db.set_availability(AvailabilityLevel::FullSemantic);
        Self::over(db)
    }

    /// An empty workspace over `db`.
    pub fn over(db: VlieDatabase) -> Self {
        Self {
            db,
            vfs: Vfs::new(),
            open: FxHashMap::default(),
            sets: WorkingSets::default(),
        }
    }

    /// A file the workspace knows by path and the database doesn't hold.
    pub fn name(&mut self, path: &str) -> FileId {
        let language = if path.ends_with(".java") {
            FileLanguage::Java
        } else {
            FileLanguage::Kotlin
        };
        self.vfs.intern_file(path, language)
    }

    /// A file holding `text`.
    pub fn add(&mut self, path: &str, text: &str) -> FileId {
        let file = self.name(path);
        self.load(file, path, text);
        file
    }

    /// Another compilation's view of `file`, holding `text`.
    pub fn add_view(&mut self, file: FileId, path: &str, text: &str) -> FileId {
        let view = self.vfs.add_view(file);
        self.load(view, path, text);
        view
    }

    fn load(&mut self, file: FileId, path: &str, text: &str) {
        let language = if path.ends_with(".java") {
            Language::Java
        } else {
            Language::Kotlin
        };
        let created = VfsChange::create(
            file,
            text.into(),
            language,
            path.into(),
            salsa::Durability::LOW,
        );
        vlie_salsa::apply_vfs_changes(&mut self.db, &[created]);
    }

    /// Give `file` other text.
    pub fn edit(&mut self, file: FileId, text: &str) {
        edit(&mut self.db, file, text);
    }

    /// Open `file` in the editor at `version`, or move it to that version.
    pub fn open(&mut self, file: FileId, version: i32) {
        let path = self.vfs.file_path(file).to_owned();
        self.open.insert(path, OpenDocument { file, version });
    }

    /// Close `file` in the editor.
    pub fn close(&mut self, file: FileId) {
        self.open.retain(|_, document| document.file != file);
    }

    /// Restrict the folder `/w` to one module, which only `inside` are in.
    pub fn restrict(&mut self, inside: &[FileId]) {
        let config: vlie_sync_dispatch::ProjectConfig = serde_json::from_value(json!({
            "version": 4,
            "build_system": "gradle",
            "working_set": [":core"],
            "modules": [{"id": ":core", "source_roots": []}],
        }))
        .unwrap();
        let modules = inside
            .iter()
            .map(|&file| (file, Some(":core".into())))
            .collect();
        self.sets.clear();
        self.sets.push(
            "/w".into(),
            vlie_workspace::WorkingSet::from_config(&config),
            vlie_workspace::RootModules::from_map(modules),
            vlie_workspace::SourceLayout::default(),
        );
    }

    pub fn view(&self) -> WorkingSetView<'_> {
        WorkingSetView {
            sets: &self.sets,
            db: &self.db,
            vfs: &self.vfs,
        }
    }

    pub fn refresh_view<'a>(&'a self, client: &'a Client, mode: Mode) -> RefreshView<'a> {
        RefreshView {
            db: &self.db,
            open: &self.open,
            client,
            mode,
        }
    }
}

/// Give `file` of `db` other text.
pub fn edit(db: &mut VlieDatabase, file: FileId, text: &str) {
    let modified = VfsChange::modify(file, text.into(), salsa::Durability::LOW);
    vlie_salsa::apply_vfs_changes(db, &[modified]);
}

/// The URI of the file at `path`.
pub fn uri(path: &str) -> Uri {
    vlie_lsp_protocol::uri::from_path(Path::new(path))
}

/// The default diagnostic settings of a folder with `baseline`.
pub fn with_baseline(
    db: &mut VlieDatabase,
    baseline: vlie_salsa::Baseline,
) -> vlie_salsa::DiagnosticsConfig {
    let config = vlie_salsa::DiagnosticsConfig::new(
        db,
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    salsa::Setter::to(config.set_baseline(db), Some(Arc::new(baseline)));
    config
}
