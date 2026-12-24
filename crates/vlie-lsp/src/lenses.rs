// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code lenses, adapted from `vlie_service::lenses` (SPC-0268, ADR-0447).
//!
//! `textDocument/codeLens` lists one lens per counted declaration with its
//! range and a [`ResolveData`] naming the declaration, and
//! `codeLens/resolve` counts it and gives it its command, which opens the
//! counted places in the client's references view. A moved or deleted
//! declaration makes its listed lens stale (REQ-9942). A client that doesn't
//! resolve a lens's command gets the counts in the list (REQ-9839).

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{CodeLens, CodeLensRequest, CodeLensResolveRequest, Uri};
use serde_json::{Value, json};
use vlie_salsa::VlieDatabase;
use vlie_service::lenses::{LensKind, code_lenses, lens_targets, library_code_lenses};
use vlie_service::symbol::SymbolId;

use crate::convert::Converter;
use crate::document::Document;
use crate::executor::{available, on_document};
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

/// The command a lens runs: the client's references view, opened at the
/// lens on the counted places.
pub const SHOW_REFERENCES: &str = "vlie.showReferences";

/// `lens` with its count and command (REQ-9841).
fn counted(
    db: &VlieDatabase,
    cx: &mut Converter<'_>,
    mut lens: Value,
    uri: &Uri,
    symbol: &SymbolId,
    kind: LensKind,
) -> Value {
    // The count is the places the command opens; one the converter can't
    // name, such as a file gone since the usages were stored, is left out
    // of both and logged, so the lens never counts what it can't show.
    let locations: Vec<Value> = lens_targets(db, symbol, kind)
        .into_iter()
        .filter_map(|(file, range)| match cx.range(file, range) {
            Ok(location) => serde_json::to_value(location).ok(),
            Err(e) => {
                tracing::warn!("a lens left out a location it can't name: {e:?}");
                None
            }
        })
        .collect();
    let count = locations.len();
    let (noun, tooltip) = match kind {
        LensKind::References => (
            if count == 1 {
                "reference"
            } else {
                "references"
            },
            "Show the places that use this declaration",
        ),
        LensKind::Implementations => (
            if count == 1 {
                "implementation"
            } else {
                "implementations"
            },
            "Show the declarations that implement or override this one",
        ),
    };
    lens["command"] = json!({
        "title": format!("{count} {noun}"),
        "command": SHOW_REFERENCES,
        "tooltip": tooltip,
        "arguments": [uri.0.as_str(), lens["range"]["start"].clone(), locations],
    });
    lens
}

/// Whether the client resolves a lens's command itself.
fn resolves_commands(state: &ServerState) -> bool {
    state.client.filter().negotiated().code_lens_resolve_command
}

/// Register the code lens handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<CodeLensRequest, _>(|state, params| {
        let uri = params.text_document.uri.clone();
        let eager = !resolves_commands(state);
        let uris = state.uri_mapper();
        on_document::<CodeLensRequest, _, _>(
            state,
            &params.text_document.uri,
            None,
            move |db, document, text| {
                let (hash, lenses) = match document {
                    Document::Workspace(file) => (
                        vlie_common::ContentHash::of(file.content(db)),
                        code_lenses(db, *file),
                    ),
                    Document::Library(library) => (
                        vlie_common::ContentHash::of(&library.text),
                        library_code_lenses(db, library),
                    ),
                };
                let mut cx = Converter::new(db, &uris, text.encoding);
                let lenses = lenses
                    .into_iter()
                    .filter_map(|lens| {
                        let data = ResolveData::new(
                            &uri,
                            &hash,
                            ResolveItem::Lens {
                                symbol: lens.symbol.clone(),
                                counts: lens.kind,
                            },
                        );
                        let mut value = json!({
                            "range": text.range(lens.range),
                            "data": data.to_value()?,
                        });
                        if eager {
                            value = counted(db, &mut cx, value, &uri, &lens.symbol, lens.kind);
                        }
                        serde_json::from_value::<CodeLens>(value).ok()
                    })
                    .collect::<Vec<_>>();
                Some(lenses)
            },
        )
    });

    router.request::<CodeLensResolveRequest, _>(|state, lens| {
        let data = ResolveData::from_value(lens.data.as_ref())
            .filter(|data| matches!(data.item, ResolveItem::Lens { .. }));
        let Some(data) = data.filter(|_| available::<CodeLensResolveRequest>(state)) else {
            return futures::future::Either::Left(async move { Ok(lens) });
        };
        let uris = state.uri_mapper();
        let answered = on_document::<CodeLensResolveRequest, _, _>(
            state,
            &data.document(),
            None,
            move |db, document, text| {
                let ResolveItem::Lens {
                    symbol,
                    counts: kind,
                } = &data.item
                else {
                    return None;
                };
                let content = match document {
                    Document::Workspace(file) => file.content(db),
                    Document::Library(library) => &library.text,
                };
                if !data.is_current(content) {
                    symbol.resolve(db)?;
                    let current = match document {
                        Document::Workspace(file) => code_lenses(db, *file),
                        Document::Library(library) => library_code_lenses(db, library),
                    };
                    if !current.into_iter().any(|current| {
                        current.symbol == *symbol && text.range(current.range) == lens.range
                    }) {
                        return None;
                    }
                }
                let mut cx = Converter::new(db, &uris, text.encoding);
                let uri = data.document();
                Some(
                    serde_json::to_value(&lens)
                        .and_then(|value| {
                            serde_json::from_value::<CodeLens>(counted(
                                db, &mut cx, value, &uri, symbol, *kind,
                            ))
                        })
                        .map_err(|e| ResponseError::new(ErrorCode::INTERNAL_ERROR, e)),
                )
            },
        );
        futures::future::Either::Right(async move {
            answered.await?.ok_or_else(|| {
                ResponseError::new(
                    ErrorCode::CONTENT_MODIFIED,
                    "the code lens declaration is no longer at its listed range",
                )
            })?
        })
    });
}
