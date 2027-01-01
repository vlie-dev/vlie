// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coalesced feature refreshes and declaration comparisons.

use std::path::PathBuf;
use std::time::Duration;
use gen_lsp_types::{CodeLensRefreshRequest, DiagnosticRefreshRequest, FoldingRangeRefreshRequest, InlayHintRefreshRequest, InlineValueRefreshRequest, SemanticTokensRefreshRequest};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::uri_mapper::OpenDocument;
use vlie_salsa::VlieDatabase;
use crate::Mode;

/// The current editor inputs for declaration tracking and feature refresh.
pub struct RefreshView<'a> {
    pub db: &'a VlieDatabase,
    pub open: &'a FxHashMap<PathBuf, OpenDocument>,
    pub client: &'a Client,
    pub mode: Mode,
}

/// How long the dispatcher collects causes before it sends their refreshes.
const COALESCE: Duration = Duration::from_millis(50);

/// What can stale the answers of features the client already holds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    /// The availability level rose, so a feature that answers below
    /// `FullSemantic` answers with more than the client holds (REQ-1383).
    LevelReached,
    /// Indexing ended, after a start, a reload or a sync.
    Indexed,
    /// The inlay hint kinds the editor settings show changed (REQ-9937).
    InlayHintSettingsChanged,
    /// `.vlie.toml` changed, which sets the language versions every feature
    /// reads and every code's severity (REQ-9950).
    ConfigurationChanged,
    /// A file was created or deleted, or changed on disk.
    FilesChanged,
    /// A file's declarations changed, which changes the answers in the
    /// files that read them.
    DeclarationsChanged,
    /// An open document's text changed, which moves the names a debugger
    /// shows values for (REQ-9854).
    DocumentEdited,
    /// A panic left an open document's text unknown, so its pulled
    /// diagnostics are no longer answered (REQ-9942).
    DocumentPoisoned,
    /// A document outside the working set closed, so its pulled
    /// diagnostics no longer stand (REQ-9907).
    LeftWorkingSet,
    /// Collection installed changed usage counts or persisted handles after
    /// indexing, opening, closing, saving, or the edit debounce.
    UsagesCollected,
}

/// A feature with a refresh request.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Feature {
    /// Pulled diagnostics; a client that gets them pushed gets the fresh
    /// ones published instead.
    Diagnostics,
    SemanticTokens,
    FoldingRanges,
    /// Inlay hints, whose types and names other files declare and whose
    /// kinds the settings choose (REQ-9936).
    InlayHints,
    /// The variables a stopped debugger shows (REQ-9854).
    InlineValues,
    /// The reference and implementation counts, which an edit anywhere
    /// changes (REQ-9840).
    CodeLenses,
    /// The served library documents, refreshed one by one when their text
    /// changed (ADR-0448).
    LibraryContent,
}

impl Feature {
    /// Whether this connection can consume the refresh.
    pub fn supported(self, client: &Client, mode: Mode) -> bool {
        let negotiated = client.filter().negotiated();
        match self {
            Feature::Diagnostics => {
                mode == Mode::Pull
                    && negotiated.diagnostic_refresh
            }
            Feature::SemanticTokens => negotiated.semantic_refresh,
            Feature::FoldingRanges => negotiated.folding_refresh,
            Feature::InlayHints => negotiated.inlay_hint_refresh,
            Feature::CodeLenses => negotiated.code_lens_refresh,
            Feature::InlineValues => negotiated.inline_value_refresh,
            // The library owns its per-document capability and served set.
            Feature::LibraryContent => true,
        }
    }
}

impl Cause {
    /// The features this cause can stale.
    pub fn stales(self) -> &'static [Feature] {
        match self {
            // A file's report gains a stage and its tokens a classification
            // at each level. No other feature with a refresh answers
            // differently below `FullSemantic`, and reaching that level
            // ends with `Indexed`.
            Cause::LevelReached => &[Feature::Diagnostics, Feature::SemanticTokens],
            Cause::Indexed => &[
                Feature::Diagnostics,
                Feature::SemanticTokens,
                Feature::FoldingRanges,
                Feature::InlayHints,
                Feature::InlineValues,
                Feature::CodeLenses,
                Feature::LibraryContent,
            ],
            Cause::InlayHintSettingsChanged => &[Feature::InlayHints],
            Cause::ConfigurationChanged | Cause::FilesChanged | Cause::DeclarationsChanged => &[
                Feature::Diagnostics,
                Feature::SemanticTokens,
                Feature::InlayHints,
                Feature::InlineValues,
                Feature::CodeLenses,
            ],
            // A body edit adds or drops a use another file's count shows,
            // which collection counts after the debounce or save. Refreshing
            // lenses then avoids rerunning every visible lens on each keystroke.
            Cause::DocumentEdited => &[Feature::InlineValues],
            Cause::DocumentPoisoned | Cause::LeftWorkingSet => &[Feature::Diagnostics],
            Cause::UsagesCollected => &[Feature::CodeLenses],
        }
    }
}

/// The dispatcher's state: the features waiting for their refresh, and
/// each tracked open file's declarations at the last refresh check.
#[derive(Default)]
pub struct Refresh {
    pending: Vec<Feature>,
    scheduled: bool,
    /// Each tracked open document's declaration hash at the last check.
    declarations: FxHashMap<FileId, vlie_ide_invalidation::DeclarationHash>,
    /// Files edited since the last declaration refresh check.
    pending_declarations: FxHashSet<FileId>,
}

impl Refresh {
    /// Features already queued for the current refresh window.
    pub fn pending(&self) -> &[Feature] {
        &self.pending
    }

    /// Declaration comparisons still awaiting the refresh window.
    pub fn pending_declarations(&self) -> &FxHashSet<FileId> {
        &self.pending_declarations
    }

    /// Forget declaration hashes and pending comparisons when a new file
    /// table renumbers the files, since an old ID can name another file.
    pub fn forget_declarations(&mut self) {
        self.declarations.clear();
        self.pending_declarations.clear();
    }

    fn queue(&mut self, cause: Cause) {
        for &feature in cause.stales() {
            if !self.pending.contains(&feature) {
                self.pending.push(feature);
            }
        }
    }

    /// Whether any feature waits for its refresh.
    #[cfg(feature = "test-utils")]
    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty() || !self.pending_declarations.is_empty()
    }

    /// Take the features waiting as sent, as the dispatcher leaves them
    /// once the collection window ends.
    #[cfg(feature = "test-utils")]
    pub fn settle(&mut self) {
        self.pending.clear();
        self.pending_declarations.clear();
    }

    /// Whether any open file's declaration hash is kept.
    #[cfg(feature = "test-utils")]
    pub fn tracks_declarations(&self) -> bool {
        !self.declarations.is_empty()
    }
}

/// The collection window ended.
pub struct RefreshDue;

/// A cause raised where the server state is out of reach, to [`request`] on
/// the main loop.
pub struct Requested(pub Cause);

/// Record that `cause` happened; its refreshes go out when the collection
/// window ends.
pub fn request(refresh: &mut Refresh, client: &Client, cause: Cause) {
    refresh.queue(cause);
    if refresh.scheduled {
        return;
    }
    refresh.scheduled = true;
    let client = client.clone();
    vlie_runtime::context::spawn(async move {
        tokio::time::sleep(COALESCE).await;
        let _ = client.emit(RefreshDue);
    });
}

/// Whether declaration changes in this open file can refresh this client.
fn tracks(view: &RefreshView<'_>, file: FileId) -> bool {
    Cause::DeclarationsChanged
        .stales()
        .iter()
        .any(|feature| feature.supported(view.client, view.mode))
        && view.open.values().any(|document| document.file == file)
}

fn declaration_hash(
    db: &VlieDatabase,
    file: FileId,
) -> Option<vlie_ide_invalidation::DeclarationHash> {
    let source = db.lookup_file(file)?;
    Some(vlie_ide_invalidation::file_declaration_hash(
        db,
        source,
    ))
}

/// Record the initial declaration hash on open, when declaration-related
/// refreshes are supported. A duplicate open keeps the prior baseline
/// and queues a comparison, so it cannot hide an edit still in the window.
pub fn document_opened(refresh: &mut Refresh, view: &RefreshView<'_>, file: FileId) {
    if tracks(view, file)
        && !refresh.declarations.contains_key(&file)
        && !refresh.pending_declarations.contains(&file)
        && let Some(hash) = declaration_hash(view.db, file)
    {
        refresh.declarations.insert(file, hash);
        request(refresh, view.client, Cause::DocumentEdited);
        return;
    }
    document_changed(refresh, view, file);
}

/// `file` changed: its own inline values are stale. A supported
/// declaration refresh checks the latest text when the collection window
/// ends, so editing a body does no synchronous declaration hashing.
pub fn document_changed(refresh: &mut Refresh, view: &RefreshView<'_>, file: FileId) {
    if view.db.lookup_file(file).is_none() {
        return;
    }
    if tracks(view, file) {
        refresh.pending_declarations.insert(file);
    }
    request(refresh, view.client, Cause::DocumentEdited);
}

/// `file` closed, so its declarations are read from disk again.
pub fn document_closed(refresh: &mut Refresh, view: &RefreshView<'_>, file: FileId) {
    let previous = refresh.declarations.remove(&file);
    if refresh.pending_declarations.remove(&file)
        && let Some(hash) = declaration_hash(view.db, file)
        && previous != Some(hash)
    {
        // A save followed by a close within the window may leave a new
        // declaration on disk. Preserve its refresh before forgetting the
        // file, while a reverted edit still compares equal.
        request(refresh, view.client, Cause::DeclarationsChanged);
    }
}

/// Compare each dirty open file once at the end of the window, alongside
/// the other queued causes. An absent baseline after renumbering needs a
/// refresh since the connection's last observed declarations are unknown.
/// Settle the refresh collection window and return the stale features.
pub fn take_due(refresh: &mut Refresh, view: &RefreshView<'_>) -> Vec<Feature> {
    refresh.scheduled = false;
    for file in std::mem::take(&mut refresh.pending_declarations) {
        if tracks(view, file)
            && let Some(hash) = declaration_hash(view.db, file)
            && refresh.declarations.insert(file, hash) != Some(hash)
        {
            refresh.queue(Cause::DeclarationsChanged);
        }
    }
    std::mem::take(&mut refresh.pending)
}

/// Send a refresh for a feature with an ordinary protocol refresh request.
pub fn send_feature(client: Client, feature: Feature) {
    match feature {
        Feature::Diagnostics => {
            vlie_runtime::context::spawn(async move {
                let _ = client.request::<DiagnosticRefreshRequest>(()).await;
            });
        }
        Feature::SemanticTokens => {
            vlie_runtime::context::spawn(async move {
                let _ = client.request::<SemanticTokensRefreshRequest>(()).await;
            });
        }
        Feature::FoldingRanges => {
            vlie_runtime::context::spawn(async move {
                let _ = client.request::<FoldingRangeRefreshRequest>(()).await;
            });
        }
        Feature::InlayHints => {
            vlie_runtime::context::spawn(async move {
                let _ = client.request::<InlayHintRefreshRequest>(()).await;
            });
        }
        Feature::CodeLenses => {
            vlie_runtime::context::spawn(async move {
                let _ = client.request::<CodeLensRefreshRequest>(()).await;
            });
        }
        Feature::InlineValues => {
            vlie_runtime::context::spawn(async move {
                let _ = client.request::<InlineValueRefreshRequest>(()).await;
            });
        }
        Feature::LibraryContent => {}
    }
}
/// Returns the paths of served library documents whose current rendered text
/// hash differs from the hash previously served to the client.
pub fn changed_library_documents(
    db: &vlie_salsa::VlieDatabase,
    served: &[(String, u64)],
) -> Vec<String> {
    served
        .iter()
        .filter_map(|(path, hash)| {
            let document = vlie_ide_declaration_rendering::library::library_document_at(db, path)?;
            let now = vlie_lsp_editor_state::library_documents::text_hash(&document.text);
            (now != *hash).then(|| path.clone())
        })
        .collect()
}

pub fn ask_to_refetch_library(client: &Client, served: &vlie_lsp_editor_state::library_documents::Served, changed: Vec<String>) {
    let changed: Vec<_> = changed
        .into_iter()
        .filter(|path| served.contains_key(path))
        .collect();
    if changed.is_empty() {
        return;
    }
    let client = client.clone();
    vlie_runtime::context::spawn(async move {
        for path in &changed {
            let params = gen_lsp_types::TextDocumentContentRefreshParams {
                uri: vlie_lsp_protocol::uri::library(path),
            };
            if let Err(e) = client
                .request::<gen_lsp_types::TextDocumentContentRefreshRequest>(params)
                .await
            {
                tracing::debug!("the client refused a library content refresh: {e}");
            }
        }
    });
}

