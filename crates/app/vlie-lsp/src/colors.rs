// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document colors, adapted from `vlie_ide_decorations::colors` (SPC-0286).
//!
//! `textDocument/documentColor` answers with the color of each Compose or
//! Android color call with constant arguments (REQ-9844), and
//! `textDocument/colorPresentation` with the edit that writes a picked
//! color into that call in its own form (REQ-9845).

use gen_lsp_types::{
    ColorInformation, ColorPresentation, ColorPresentationRequest, DocumentColorRequest,
};

use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;

/// Register the color handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<DocumentColorRequest, _>(|state, params| {
        on_document::<DocumentColorRequest, _, _>(
            state,
            &params.text_document.uri,
            Vec::new(),
            move |db, document, text| {
                let Some(file) = document.workspace() else {
                    return Vec::new();
                };
                vlie_ide_decorations::colors::document_colors(db, file)
                    .into_iter()
                    .map(|color| {
                        let [red, green, blue, alpha] = color.rgba.map(|v| v as f32);
                        ColorInformation::new(
                            text.range(color.call),
                            gen_lsp_types::Color::new(red, green, blue, alpha),
                        )
                    })
                    .collect()
            },
        )
    });

    router.request::<ColorPresentationRequest, _>(|state, params| {
        let range = params.range;
        let picked = params.color;
        on_document::<ColorPresentationRequest, _, _>(
            state,
            &params.text_document.uri,
            Vec::new(),
            move |db, document, text| {
                let Some(file) = document.workspace() else {
                    return Vec::new();
                };
                // A range whose end comes before its start is the client's
                // to send; it names the same text either way round.
                let (start, end) = (text.offset(range.start), text.offset(range.end));
                let call = rowan::TextRange::new(start.min(end), start.max(end));
                let rgba = [
                    f64::from(picked.red),
                    f64::from(picked.green),
                    f64::from(picked.blue),
                    f64::from(picked.alpha),
                ];
                vlie_ide_decorations::colors::color_presentation(db, file, call, rgba)
                    .map(|(arguments, new_text, label)| ColorPresentation {
                        label,
                        text_edit: Some(gen_lsp_types::TextEdit::new(
                            text.range(arguments),
                            new_text,
                        )),
                        additional_text_edits: None,
                    })
                    .into_iter()
                    .collect()
            },
        )
    });
}
