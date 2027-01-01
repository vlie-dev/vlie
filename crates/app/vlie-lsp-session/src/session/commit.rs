// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Versioned, connection-owned editor edits for daemon transactions.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gen_lsp_types::{
    ApplyWorkspaceEditParams, ApplyWorkspaceEditRequest, DocumentChange, Edit,
    OptionalVersionedTextDocumentIdentifier, TextDocumentEdit, TextDocumentIdentifier, TextEdit,
    WorkspaceEdit,
};
use vlie_parse_queries::LineIndex;

use crate::bridge::Client;
use crate::position::PositionCodec;
use crate::server::WorkspaceData;

use super::overlays::Document;

/// One editor's open document as captured at a workspace revision.
#[derive(Clone)]
pub struct OpenBuffer {
    /// Canonical path of the file.
    pub path: PathBuf,
    /// Text read from this connection.
    pub text: Arc<str>,
    /// Identity of the connection holding the document.
    pub owner: u64,
    /// The version reported by the editor.
    pub version: i32,
    /// Description of the session for transaction failures.
    pub session: String,
    document: Document,
    stamp: u64,
    client: Client,
}

/// Bound an unanswered editor request so a commit cannot wait forever.
const EDIT_ANSWER_BOUND: Duration = Duration::from_secs(5);

/// Why a client's versioned workspace edit failed.
#[derive(Debug, thiserror::Error)]
#[error("{session}: {kind}")]
pub struct ApplyFailure {
    session: String,
    #[source]
    kind: ApplyFailureKind,
    /// The number of preceding document edits applied by an aborting client.
    pub applied_prefix: usize,
}

#[derive(Debug, thiserror::Error)]
enum ApplyFailureKind {
    #[error("cannot receive this versioned edit")]
    Unsupported,
    #[error("rejected the edit: {0}")]
    Rejected(String),
    #[error("rejected edit without applied prefix: {0}; some edits may remain")]
    UnspecifiedRejection(String),
    #[error("could not confirm the edit; some edits may still land")]
    Transport(#[source] async_lsp::Error),
    #[error("did not answer the edit in time; the edit may still land in this session")]
    Timeout,
}

impl OpenBuffer {
    /// Whether this is the same open buffer at the same workspace revision.
    pub fn same_revision(&self, other: &Self) -> bool {
        self.owner == other.owner
            && self.path == other.path
            && self.stamp == other.stamp
            && self.version == other.version
            && self.text == other.text
    }

    /// Whether this client can receive a versioned workspace edit.
    pub fn supports_versioned_edit(&self) -> bool {
        let negotiated = self.client.filter().negotiated();
        negotiated.apply_edit && negotiated.document_changes
    }

    /// Send one versioned edit for the given documents of the same connection.
    /// The caller must release all database snapshots before awaiting the editor.
    /// # Errors
    /// Returns the session's rejection, transport failure, or timeout.
    pub async fn apply(edits: &[(Self, String)]) -> Result<(), ApplyFailure> {
        let Some((first, _)) = edits.first() else {
            return Ok(());
        };
        if edits
            .iter()
            .any(|(buffer, _)| buffer.owner != first.owner || !buffer.supports_versioned_edit())
        {
            return Err(ApplyFailure {
                session: first.session.clone(),
                kind: ApplyFailureKind::Unsupported,
                applied_prefix: 0,
            });
        }
        let changes = edits
            .iter()
            .map(|(buffer, text)| {
                let lines = LineIndex::new(&buffer.text);
                let codec = PositionCodec::new(buffer.document.encoding, &buffer.text, &lines);
                DocumentChange::TextDocumentEdit(TextDocumentEdit {
                    text_document: OptionalVersionedTextDocumentIdentifier {
                        version: Some(buffer.version),
                        text_document_identifier: TextDocumentIdentifier {
                            uri: buffer.document.uri.clone(),
                        },
                    },
                    edits: vec![Edit::TextEdit(TextEdit {
                        range: codec.range(0, buffer.text.len() as u32),
                        new_text: text.clone(),
                    })],
                })
            })
            .collect();
        let request = first
            .client
            .request::<ApplyWorkspaceEditRequest>(ApplyWorkspaceEditParams {
                label: Some("Vlie transaction".to_owned()),
                edit: WorkspaceEdit::new(None, Some(changes), None),
                metadata: None,
            });
        let answer = tokio::time::timeout(EDIT_ANSWER_BOUND, request).await;
        let failure = |kind, applied_prefix| ApplyFailure {
            session: first.session.clone(),
            kind,
            applied_prefix,
        };
        match answer {
            Ok(Ok(reply)) if reply.applied => Ok(()),
            Ok(Ok(reply)) => {
                let reason = reply.failure_reason.unwrap_or_default();
                if first.client.filter().negotiated().aborts_workspace_edit {
                    match reply.failed_change {
                        Some(index) => Err(failure(
                            ApplyFailureKind::Rejected(reason),
                            (index as usize).min(edits.len()),
                        )),
                        None => Err(failure(ApplyFailureKind::UnspecifiedRejection(reason), 0)),
                    }
                } else {
                    Err(failure(ApplyFailureKind::Rejected(reason), 0))
                }
            }
            Ok(Err(error)) => Err(failure(ApplyFailureKind::Transport(error), 0)),
            Err(_) => Err(failure(ApplyFailureKind::Timeout, 0)),
        }
    }
}

impl WorkspaceData {
    pub fn commit_buffers(&self) -> Vec<OpenBuffer> {
        self.commit_buffers_named(&self.session_names())
    }

    pub(super) fn commit_buffers_named(
        &self,
        names: &rustc_hash::FxHashMap<u64, String>,
    ) -> Vec<OpenBuffer> {
        let mut buffers: Vec<_> = self
            .overlays
            .documents()
            .filter_map(|(owner, path, buffer)| {
                let client = self.clients.get(&owner)?;
                Some(OpenBuffer {
                    path: path.to_path_buf(),
                    text: buffer.text.clone(),
                    owner,
                    version: buffer.document.version,
                    session: names.get(&owner)?.clone(),
                    document: buffer.document.clone(),
                    stamp: buffer.changed,
                    client: client.client.clone(),
                })
            })
            .collect();
        buffers.sort_by(|a, b| (&a.owner, &a.path).cmp(&(&b.owner, &b.path)));
        buffers
    }
}
