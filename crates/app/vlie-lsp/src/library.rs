// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library content (ADR-0448, SPC-0280): the URI a location in a library or
//! JDK class is sent under, and `workspace/textDocumentContent`, which
//! serves its text.
//!
//! A client that declares `workspace.textDocumentContent` gets a
//! `vlie-lib:` URI and fetches the read-only text from the server. Any
//! other unconfined client gets the `file:` URI of a copy written under the user
//! cache directory. A confined attachment omits locations it cannot serve.

use std::ops::ControlFlow;

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{
    TextDocumentContent, TextDocumentContentOptions, TextDocumentContentRequest,
    TextDocumentContentResult, WorkspaceOptions,
};

use vlie_lsp_editor_state::library_documents::text_hash;
pub use vlie_lsp_editor_state::library_documents::{Served, extracted_root};
pub use vlie_lsp_protocol::library_uris::LibraryUris;

use crate::executor::on_snapshot_to_completion;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

/// Put the `vlie-lib` scheme in `workspace` for a client that fetches
/// content.
pub fn advertise(state: &ServerState, workspace: &mut WorkspaceOptions) {
    if declares_content(state) {
        workspace.text_document_content =
            Some(TextDocumentContent::Options(TextDocumentContentOptions {
                schemes: vec![uri::LIBRARY_SCHEME.to_owned()],
            }));
    }
}

/// Whether the client declares `workspace.textDocumentContent`, an object
/// whose presence is the declaration.
pub(crate) fn declares_content(state: &ServerState) -> bool {
    state.client.filter().negotiated().text_document_content
}

/// The client got `text` for the document at the path.
struct ContentServed(String, u64);

/// Register `workspace/textDocumentContent`.
pub fn register(router: &mut Router<ServerState>) {
    router
        .request::<TextDocumentContentRequest, _>(|state, params| {
            let client = state.client.clone();
            let path = uri::library_path(&params.uri);
            let found = path.clone().map(|path| {
                // A library URI is stable across a reload, while the
                // classpath can be empty until the new index is installed.
                on_snapshot_to_completion::<TextDocumentContentRequest, _, _, _>(state, move |_| {
                    let path = path.clone();
                    move |db| {
                        vlie_ide_declaration_rendering::library::library_document_at(db, &path)
                    }
                })
            });
            async move {
                let (Some(path), Some(found)) = (path, found) else {
                    return Err(ResponseError::new(
                        ErrorCode::INVALID_PARAMS,
                        format_args!("{} is not a {} URI", params.uri.0, uri::LIBRARY_SCHEME),
                    ));
                };
                let document = found.await?;
                match document {
                    Some(document) => {
                        let _ = client.emit(ContentServed(path, text_hash(&document.text)));
                        Ok(TextDocumentContentResult {
                            text: document.text.to_string(),
                        })
                    }
                    None => Err(ResponseError::new(
                        ErrorCode::INVALID_PARAMS,
                        format_args!("no library class on the classpath at {path}"),
                    )),
                }
            }
        })
        .event::<ContentServed>(|state, ContentServed(path, hash)| {
            state.library.serve(path, hash);
            ControlFlow::Continue(())
        });
}
