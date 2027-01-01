// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Hover and signature help, adapted from `vlie-ide-declaration-rendering` and `vlie-ide-signature` (SPC-0310).

use gen_lsp_types::{
    ActiveParameter, Contents, Documentation, Hover, HoverRequest, MarkupContent, MarkupKind,
    ParameterInformation, ParameterInformationLabel, SignatureHelp, SignatureHelpRequest,
    SignatureInformation,
};

use crate::capabilities::Negotiated;
use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;
use vlie_lsp_editor_state::document::Document;

/// The service records ordered byte ranges while rendering the signature.
/// LSP ParameterInformation.label offsets count UTF-16 code units within
/// that label, independently of the negotiated document position encoding.
pub fn parameters(label: &str, ranges: &[(u32, u32)], offsets: bool) -> Vec<ParameterInformation> {
    let mut previous_byte = 0;
    let mut previous_unit = 0u32;
    let units = |text: &str| u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX);
    ranges
        .iter()
        .map(|&(start, end)| {
            let (start, end) = (start as usize, end as usize);
            let parameter = label.get(start..end).unwrap_or_default();
            let label = if offsets {
                let start_unit = if let Some(gap) = label.get(previous_byte..start) {
                    previous_unit.saturating_add(units(gap))
                } else {
                    units(label.get(..start).unwrap_or_default())
                };
                let end_unit = start_unit.saturating_add(units(parameter));
                previous_byte = end;
                previous_unit = end_unit;
                ParameterInformationLabel::Tuple((start_unit, end_unit))
            } else {
                ParameterInformationLabel::String(parameter.to_owned())
            };
            ParameterInformation {
                label,
                documentation: None,
            }
        })
        .collect()
}

fn markdown(value: String) -> MarkupContent {
    MarkupContent {
        kind: MarkupKind::Markdown,
        value,
    }
}

/// Register the hover and signature help handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<HoverRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let position = at.position;
        let shown = |found: vlie_ide_declaration_rendering::HoverResult,
                     text: &crate::structure::Text| Hover {
            contents: Contents::MarkupContent(markdown(found.markdown)),
            range: Some(text.range(found.range)),
        };
        let uris = state.uri_mapper();
        on_document::<HoverRequest, _, _>(
            state,
            &at.text_document.uri,
            None,
            move |db, document, text| {
                let offset = text.offset(position);
                let found = match document {
                    Document::Workspace(file) => {
                        let mut converter =
                            crate::convert::Converter::new(db, &uris, text.encoding);
                        let cell = std::cell::RefCell::new(&mut converter);
                        let uri = |destination: &vlie_ide_symbol_queries::Destination| {
                            crate::structure::destination_uri(&mut cell.borrow_mut(), destination)
                        };
                        vlie_ide_declaration_rendering::hover_linked(db, *file, offset, Some(&uri))?
                    }
                    Document::Library(library) => {
                        vlie_ide_declaration_rendering::library::library_hover(db, library, offset)?
                    }
                };
                Some(shown(found, text))
            },
        )
    });

    router.request::<SignatureHelpRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let negotiated = state.client.filter().negotiated().clone();
        on_document::<SignatureHelpRequest, _, _>(
            state,
            &at.text_document.uri,
            None,
            move |db, document, text| {
                // A library document's body isn't analyzed, and its text is
                // read-only, so it has no call to help with.
                let file = document.workspace()?;
                let help = vlie_ide_signature::signature_help(db, file, text.offset(at.position))?;
                Some(signature_help(help, &negotiated))
            },
        )
    });
}

/// `help` as a client with the capabilities `negotiated` reads it.
pub fn signature_help(
    help: vlie_ide_signature::SignatureHelp,
    negotiated: &Negotiated,
) -> SignatureHelp {
    let per_signature = negotiated.signature_active_parameter;
    let null_active = negotiated.signature_null_active_parameter;
    let offsets = negotiated.signature_label_offsets;
    // A client that reads each signature's own needs no other.
    let global_active = if per_signature {
        None
    } else {
        help.signatures
            .get(help.active_signature)
            .or_else(|| help.signatures.first())
            .and_then(|signature| active_parameter(signature, null_active))
    };
    let signatures = help
        .signatures
        .into_iter()
        .map(|signature| {
            let active_parameter = if per_signature {
                active_parameter(&signature, null_active)
            } else {
                None
            };
            let parameters = parameters(&signature.label, &signature.parameters, offsets);
            SignatureInformation {
                label: signature.label,
                documentation: signature
                    .documentation
                    .map(|d| Documentation::MarkupContent(markdown(d))),
                parameters: Some(parameters),
                active_parameter,
            }
        })
        .collect();
    SignatureHelp {
        signatures,
        active_signature: u32::try_from(help.active_signature).ok(),
        active_parameter: global_active,
    }
}

/// The active parameter for one overload, including the last vararg
/// parameter when additional arguments belong to it (REQ-9878). The service
/// maps the argument at the cursor to it. Where no parameter takes that
/// argument none is active, which `null` says to a client that takes it.
fn active_parameter(
    signature: &vlie_ide_signature::Signature,
    null_active: bool,
) -> Option<ActiveParameter> {
    let Some(index) = signature.active_parameter else {
        return null_active.then_some(ActiveParameter::Null);
    };
    let active = u32::try_from(index).ok()?;
    Some(ActiveParameter::Int(active))
}
