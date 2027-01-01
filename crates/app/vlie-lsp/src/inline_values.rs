// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inline values, adapted from `vlie_ide_decorations::inline_values` (SPC-0284).
//!
//! `textDocument/inlineValue` answers with a variable lookup for each name
//! the service finds, which the debugger evaluates in the stopped frame; the
//! server evaluates nothing (REQ-9853).

use gen_lsp_types::{InlineValue, InlineValueRequest};

use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;

/// Register the inline value handler.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<InlineValueRequest, _>(|state, params| {
        let range = params.range;
        let stopped = params.context.stopped_location;
        on_document::<InlineValueRequest, _, _>(
            state,
            &params.text_document.uri,
            None,
            move |db, document, text| {
                // A library document has no frame a debugger stops in.
                let Some(file) = document.workspace() else {
                    return Some(Vec::new());
                };
                let span = |r: gen_lsp_types::Range| {
                    let (start, end) = (text.offset(r.start), text.offset(r.end));
                    rowan::TextRange::new(start.min(end), start.max(end))
                };
                let lookups = vlie_ide_decorations::inline_values::inline_values(
                    db,
                    file,
                    span(range),
                    span(stopped),
                )
                .into_iter()
                .map(|lookup| {
                    InlineValue::VariableLookup(gen_lsp_types::InlineValueVariableLookup::new(
                        text.range(lookup.range),
                        Some(lookup.name.to_string()),
                        true,
                    ))
                })
                .collect();
                Some(lookups)
            },
        )
    });
}
