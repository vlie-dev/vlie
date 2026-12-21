// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The debug requests a plugin offers as views of the running server
//! (ADR-0469, SPC-0260): a document's syntax tree and item tree as text
//! (REQ-9957), and the server's pipeline, cache and query figures
//! (REQ-8260). Each is a custom request, listed in the `initialize` result
//! under `experimental.vlie.requests` (REQ-9958).

use std::collections::BTreeMap;

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request, TextDocumentIdentifier};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;

/// The parameters of a request about one document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentParams {
    /// The document.
    pub text_document: TextDocumentIdentifier,
}

/// `vlie/syntaxTree`: the document's full syntax tree as indented text, one
/// node or token a line with its kind and byte range and each token's text,
/// or `null` for a document the server doesn't hold.
#[derive(Copy, Clone, Debug)]
pub struct SyntaxTreeRequest;

impl Request for SyntaxTreeRequest {
    type Params = DocumentParams;
    type Result = Option<String>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("vlie/syntaxTree");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// `vlie/itemTree`: the document's item tree, the declarations indexing
/// extracts, as indented text, or `null` for a document the server doesn't
/// hold.
#[derive(Copy, Clone, Debug)]
pub struct ItemTreeRequest;

impl Request for ItemTreeRequest {
    type Params = DocumentParams;
    type Result = Option<String>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("vlie/itemTree");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// `vlie/metrics`: the server's pipeline, cache and query figures, for a
/// status view.
#[derive(Copy, Clone, Debug)]
pub struct MetricsRequest;

impl Request for MetricsRequest {
    type Params = Option<Value>;
    type Result = Metrics;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("vlie/metrics");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// What `vlie/metrics` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    /// The availability level the database reached, such as `FullSemantic`.
    pub availability: String,
    /// The files the server's file table holds.
    pub files: usize,
    /// The documents the client has open.
    pub open_documents: usize,
    /// The documents whose last semantic tokens the server keeps for a delta.
    pub semantic_token_documents: usize,
    /// The `vlie-lib` documents the client fetched and hasn't closed; a
    /// client that fetches no content gets extracted copies, which aren't
    /// counted.
    pub library_documents: usize,
    /// Every analysis work counter, by name: how many times each phase's
    /// work ran in this process.
    pub work_counts: BTreeMap<String, u64>,
    /// Each analysis phase's self time in milliseconds, or `None` unless
    /// `VLIE_PHASES` turned the phase spans on, because they cost two clock
    /// reads a span and stay off by default (REQ-8261).
    pub phase_times_ms: Option<BTreeMap<String, f64>>,
}

/// The methods of every custom request the server answers, as the
/// `initialize` result lists them (REQ-9958).
pub const CUSTOM_REQUESTS: [&str; 4] = [
    SyntaxTreeRequest::METHOD.as_str(),
    ItemTreeRequest::METHOD.as_str(),
    MetricsRequest::METHOD.as_str(),
    crate::text_search::TextSearchRequest::METHOD.as_str(),
];

/// The `experimental` server capability that lists [`CUSTOM_REQUESTS`].
pub fn experimental() -> Value {
    json!({"vlie": {"requests": CUSTOM_REQUESTS}})
}

fn metrics(state: &ServerState) -> Metrics {
    let phase_times_ms = vlie_common::phase_spans::is_enabled().then(|| {
        vlie_common::phase_spans::phase_times()
            .into_iter()
            .map(|(phase, time)| (phase.name().to_owned(), time.as_secs_f64() * 1000.0))
            .collect()
    });
    Metrics {
        availability: format!("{:?}", state.db.availability()),
        files: state.vfs.file_count(),
        open_documents: state.open.len(),
        semantic_token_documents: state.semantic.len(),
        library_documents: state.library.len(),
        work_counts: vlie_analysis::counters::work_counts()
            .into_iter()
            .map(|count| (count.name.to_owned(), count.value))
            .collect(),
        phase_times_ms,
    }
}

/// Register the debug requests.
pub fn register(router: &mut Router<ServerState>) {
    router
        .request::<SyntaxTreeRequest, _>(|state, params| {
            on_document::<SyntaxTreeRequest, _, _>(
                state,
                &params.text_document.uri,
                None,
                |db, document, _| Some(format!("{:#?}", document.syntax().root(db))),
            )
        })
        .request::<ItemTreeRequest, _>(|state, params| {
            on_document::<ItemTreeRequest, _, _>(
                state,
                &params.text_document.uri,
                None,
                |db, document, _| Some(format!("{:#?}", document.syntax().declarations(db).0)),
            )
        })
        .request::<MetricsRequest, _>(|state, _| std::future::ready(Ok(metrics(state))));
}
