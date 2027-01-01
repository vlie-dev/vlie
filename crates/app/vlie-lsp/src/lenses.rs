// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code lenses, adapted from `vlie_ide_decorations::lenses` (SPC-0268, ADR-0447).
//!
//! `textDocument/codeLens` lists one lens per counted declaration with its
//! range and a [`ResolveData`](crate::resolve::ResolveData) naming the declaration, and
//! `codeLens/resolve` counts it and gives it its command, which opens the
//! counted places in the client's references view. A moved or deleted
//! declaration makes its listed lens stale (REQ-9942). A client that doesn't
//! resolve a lens's command gets the counts in the list (REQ-9839).

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{CodeLens, CodeLensRequest, CodeLensResolveRequest, Command, Location, Uri};
use serde_json::json;
use vlie_ide_decorations::lenses::{
    LensKind, code_lenses, lens_targets_shared, library_code_lenses,
};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::VlieDatabase;

use crate::convert::Converter;
use crate::executor::{available, on_document_to_completion};
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;
use vlie_lsp_editor_state::document::Document;

/// The command a lens runs: the client's references view, opened at the
/// lens on the counted places.
pub const SHOW_REFERENCES: &str = "vlie.showReferences";

/// `lens` with its count and command (REQ-9841).
fn counted(
    db: &VlieDatabase,
    cx: &mut Converter<'_>,
    mut lens: CodeLens,
    uri: &Uri,
    symbol: &SymbolId,
    kind: LensKind,
) -> CodeLens {
    // The count is the places the command opens; one the converter can't
    // name, such as a file gone since the usages were stored, is left out
    // of both and logged, so the lens never counts what it can't show.
    let locations: Vec<Location> = lens_targets_shared(db, symbol, kind)
        .iter()
        .filter_map(|&(file, range)| match cx.range(file, range) {
            Ok(location) => Some(location),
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
    lens.command = Some(Command {
        title: format!("{count} {noun}"),
        command: SHOW_REFERENCES.into(),
        tooltip: Some(tooltip.into()),
        arguments: Some(vec![json!(uri), json!(lens.range.start), json!(locations)]),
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
        on_document_to_completion::<CodeLensRequest, _, _>(
            state,
            &params.text_document.uri,
            None,
            move |db, document, text, uris| {
                let (hash, lenses) = match document {
                    Document::Workspace(file) => (
                        vlie_core::ContentHash::of(file.content(db)),
                        code_lenses(db, *file),
                    ),
                    Document::Library(library) => (
                        vlie_core::ContentHash::of(&library.text),
                        library_code_lenses(db, library),
                    ),
                };
                let mut cx = Converter::new(db, uris, text.encoding);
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
                        let mut value = CodeLens {
                            range: text.range(lens.range),
                            command: None,
                            data: Some(data.to_value()?),
                        };
                        if eager {
                            value = counted(db, &mut cx, value, &uri, &lens.symbol, lens.kind);
                        }
                        Some(value)
                    })
                    .collect::<Vec<_>>();
                Some(lenses)
            },
        )
    });

    router.request::<CodeLensResolveRequest, _>(|state, lens| {
        let data = ResolveData::from_value(lens.data.as_ref())
            .filter(|data| matches!(data.item, ResolveItem::Lens { .. }));
        let Some(data) = data.filter(|_| {
            available::<CodeLensResolveRequest>(state)
                && resolves_commands(state)
                && lens.command.is_none()
        }) else {
            return futures::future::Either::Left(async move { Ok(lens) });
        };
        let answered = on_document_to_completion::<CodeLensResolveRequest, _, _>(
            state,
            &data.document(),
            None,
            move |db, document, text, uris| {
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
                        current.symbol == *symbol
                            && current.kind == *kind
                            && text.range(current.range) == lens.range
                    }) {
                        return None;
                    }
                }
                let mut cx = Converter::new(db, uris, text.encoding);
                let uri = data.document();
                Some(counted(db, &mut cx, lens.clone(), &uri, symbol, *kind))
            },
        );
        futures::future::Either::Right(async move {
            answered.await?.ok_or_else(|| {
                ResponseError::new(
                    ErrorCode::CONTENT_MODIFIED,
                    "the code lens is no longer offered at its listed range",
                )
            })
        })
    });
}
