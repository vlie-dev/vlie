// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP formatting handlers (`SPC-0340`, `SPC-0260`, `REQ-1425`, `REQ-9831`,
//! `REQ-9859`, `REQ-9860`, `REQ-9972`).
//!
//! Full-document formatting, single- and multi-range formatting, on-type
//! indentation, and save-time formatting (`textDocument/willSaveWaitUntil`)
//! all delegate to protocol-agnostic `vlie-service` wrappers backed by
//! `vlie-formatter` and never read or write any CLI format cache (`REQ-1425`).

use gen_lsp_types::{
    DocumentFormattingRequest, DocumentOnTypeFormattingRequest, DocumentRangeFormattingRequest,
    DocumentRangesFormattingRequest, FormattingOptions, Range, TextEdit,
    WillSaveTextDocumentWaitUntilRequest,
};
use rowan::TextRange;
use vlie_service::formatting::{FormatOptions, IndentStyle};

use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;
use crate::structure::Text;

/// Converts LSP [`FormattingOptions`] into formatter [`FormatOptions`].
fn options_from_lsp(options: &FormattingOptions) -> FormatOptions {
    let indent_style = if options.insert_spaces {
        IndentStyle::Spaces
    } else {
        IndentStyle::Tabs
    };
    let indent_width = u8::try_from(options.tab_size.clamp(1, 16)).unwrap_or(4);
    FormatOptions {
        indent_style,
        indent_width,
        ..FormatOptions::default()
    }
}

/// Converts an LSP [`Range`] into a UTF-8 byte [`TextRange`] using the
/// negotiated position encoding.
fn byte_range(text: &Text, range: Range) -> TextRange {
    let start = text.offset(range.start);
    let end = text.offset(range.end).max(start);
    TextRange::new(start, end)
}

/// Register the formatting handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<DocumentFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let options = options_from_lsp(&params.options);
        on_document::<DocumentFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                // Library documents are read-only.
                document.workspace()?;
                let edit = vlie_service::format(db, &document.syntax(), &options);
                Some(
                    edit.map(|edit| TextEdit {
                        range: text.range(edit.range),
                        new_text: edit.new_text,
                    })
                    .into_iter()
                    .collect::<Vec<_>>(),
                )
            },
        )
    });

    router.request::<DocumentRangeFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let range = params.range;
        let options = options_from_lsp(&params.options);
        on_document::<DocumentRangeFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                document.workspace()?;
                let target = byte_range(text, range);
                let edit = vlie_service::format_range(db, &document.syntax(), target, &options);
                Some(
                    edit.map(|edit| TextEdit {
                        range: text.range(edit.range),
                        new_text: edit.new_text,
                    })
                    .into_iter()
                    .collect::<Vec<_>>(),
                )
            },
        )
    });

    router.request::<DocumentRangesFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let ranges = params.ranges;
        let options = options_from_lsp(&params.options);
        on_document::<DocumentRangesFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                document.workspace()?;
                let targets: Vec<_> = ranges
                    .iter()
                    .map(|&range| byte_range(text, range))
                    .collect();
                let edits = vlie_service::formatting::format_ranges(
                    db,
                    &document.syntax(),
                    &targets,
                    &options,
                )
                .into_iter()
                .map(|edit| TextEdit {
                    range: text.range(edit.range),
                    new_text: edit.new_text,
                })
                .collect();
                Some(edits)
            },
        )
    });

    router.request::<DocumentOnTypeFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let position = params.position;
        let typed = params.ch;
        let options = options_from_lsp(&params.options);
        on_document::<DocumentOnTypeFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                // A library document is read-only, so typing in it edits
                // nothing.
                document.workspace()?;
                let edit = vlie_service::on_type::indent_edit(
                    db,
                    &document.syntax(),
                    text.offset(position),
                    &typed,
                    &options,
                );
                Some(
                    edit.map(|(range, new_text)| TextEdit {
                        range: text.range(range),
                        new_text,
                    })
                    .into_iter()
                    .collect::<Vec<_>>(),
                )
            },
        )
    });

    router.request::<WillSaveTextDocumentWaitUntilRequest, _>(|state, params| {
        let enabled = state.settings.format_on_save;
        let uri = params.text_document.uri;
        let pending = enabled.then(|| {
            on_document::<WillSaveTextDocumentWaitUntilRequest, _, _>(
                state,
                &uri,
                None,
                move |db, document, text| {
                    document.workspace()?;
                    let edit =
                        vlie_service::format(db, &document.syntax(), &FormatOptions::default())?;
                    Some(vec![TextEdit {
                        range: text.range(edit.range),
                        new_text: edit.new_text,
                    }])
                },
            )
        });
        async move {
            match pending {
                Some(fut) => fut.await,
                None => Ok(None),
            }
        }
    });
}
