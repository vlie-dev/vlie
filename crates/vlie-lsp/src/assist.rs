// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Hover and signature help, adapted from `vlie-service` (SPC-0310).

use gen_lsp_types::{
    ActiveParameter, Contents, Documentation, Hover, HoverRequest, MarkupContent, MarkupKind,
    ParameterInformation, ParameterInformationLabel, SignatureHelp, SignatureHelpRequest,
    SignatureInformation,
};

use crate::document::Document;
use crate::executor::on_document;
use crate::position::Encoding;
use crate::router::Router;
use crate::server::ServerState;

/// `text[..byte]`'s length in the negotiated encoding's code units, the
/// unit a parameter's label offsets count in.
fn units(text: &str, byte: u32, encoding: Encoding) -> u32 {
    let prefix = text.get(..byte as usize).unwrap_or(text);
    let count = match encoding {
        Encoding::Utf8 => prefix.len(),
        Encoding::Utf16 => prefix.encode_utf16().count(),
        Encoding::Utf32 => prefix.chars().count(),
    };
    u32::try_from(count).unwrap_or(u32::MAX)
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
        let shown = |found: vlie_service::HoverResult, text: &crate::structure::Text| Hover {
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
                        let uri = |destination: &vlie_service::Destination| {
                            crate::structure::destination_uri(&mut cell.borrow_mut(), destination)
                        };
                        vlie_service::hover_linked(db, *file, offset, Some(&uri))?
                    }
                    Document::Library(library) => {
                        vlie_service::library::library_hover(db, library, offset)?
                    }
                };
                Some(shown(found, text))
            },
        )
    });

    router.request::<SignatureHelpRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let negotiated = state.client.filter().negotiated();
        let null_active = negotiated.signature_null_active_parameter;
        let offsets = negotiated.signature_label_offsets;
        on_document::<SignatureHelpRequest, _, _>(
            state,
            &at.text_document.uri,
            None,
            move |db, document, text| {
                // A library document's body isn't analyzed, and its text is
                // read-only, so it has no call to help with.
                let file = document.workspace()?;
                let help = vlie_service::signature_help(db, file, text.offset(at.position))?;
                let active = u32::try_from(help.active_parameter).unwrap_or(u32::MAX);
                let signatures = help
                    .signatures
                    .into_iter()
                    .map(|signature| {
                        let parameters = signature
                            .parameters
                            .iter()
                            .map(|&(start, end)| ParameterInformation {
                                label: if offsets {
                                    ParameterInformationLabel::Tuple((
                                        units(&signature.label, start, text.encoding),
                                        units(&signature.label, end, text.encoding),
                                    ))
                                } else {
                                    ParameterInformationLabel::String(
                                        signature.label[start as usize..end as usize].to_owned(),
                                    )
                                },
                                documentation: None,
                            })
                            .collect::<Vec<_>>();
                        // Past the last parameter of a signature with no
                        // vararg, no parameter is active (REQ-9878).
                        let past_the_end =
                            help.active_parameter >= parameters.len() && !signature.variadic;
                        let active_parameter = match (past_the_end, null_active) {
                            (false, _) => {
                                let last = parameters.len().saturating_sub(1);
                                Some(ActiveParameter::Int(
                                    u32::try_from(help.active_parameter.min(last))
                                        .unwrap_or(active),
                                ))
                            }
                            (true, true) => Some(ActiveParameter::Null),
                            (true, false) => None,
                        };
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
                Some(SignatureHelp {
                    signatures,
                    active_signature: u32::try_from(help.active_signature).ok(),
                    active_parameter: None,
                })
            },
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_offsets_count_in_the_negotiated_unit() {
        let label = "f(é: Int)";
        let end = label.find(')').unwrap() as u32;
        assert_eq!(units(label, end, Encoding::Utf8), 9);
        assert_eq!(units(label, end, Encoding::Utf16), 8);
        assert_eq!(units(label, end, Encoding::Utf32), 8);
    }
}
