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
use crate::router::Router;
use crate::server::ServerState;

/// The service records ordered byte ranges while rendering the signature.
/// LSP ParameterInformation.label offsets count UTF-16 code units within
/// that label, independently of the negotiated document position encoding.
fn parameters(label: &str, ranges: &[(u32, u32)], offsets: bool) -> Vec<ParameterInformation> {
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

/// The active parameter for one overload, including the last vararg
/// parameter when additional arguments belong to it (REQ-9878).
fn active_parameter(
    index: usize,
    count: usize,
    variadic: bool,
    null_active: bool,
) -> Option<ActiveParameter> {
    if count == 0 || (index >= count && !variadic) {
        return null_active.then_some(ActiveParameter::Null);
    }
    let active = u32::try_from(index.min(count - 1)).ok()?;
    Some(ActiveParameter::Int(active))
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
        let per_signature = negotiated.signature_active_parameter;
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
                let active = |signature: &vlie_service::signature::Signature| {
                    active_parameter(
                        help.active_parameter,
                        signature.parameters.len(),
                        signature.variadic,
                        null_active,
                    )
                };
                let global_active = if per_signature {
                    None
                } else {
                    help.signatures
                        .get(help.active_signature)
                        .or_else(|| help.signatures.first())
                        .and_then(active)
                };
                let signatures = help
                    .signatures
                    .into_iter()
                    .map(|signature| {
                        let active_parameter = if per_signature {
                            active(&signature)
                        } else {
                            None
                        };
                        let parameters =
                            parameters(&signature.label, &signature.parameters, offsets);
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
                    active_parameter: global_active,
                })
            },
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_offsets_count_in_utf16_units() {
        let label = "f(é😀: Int, b: Int)";
        let first = label.find(',').unwrap() as u32;
        let second = label.find("b: Int").unwrap() as u32;
        let end = label.find(')').unwrap() as u32;
        let ranges = [(2, first), (second, end)];
        let encoded = parameters(label, &ranges, true);
        assert_eq!(encoded[0].label, ParameterInformationLabel::Tuple((2, 10)));
        assert_eq!(encoded[1].label, ParameterInformationLabel::Tuple((12, 18)));
        let plain = parameters(label, &ranges, false);
        assert_eq!(
            plain[0].label,
            ParameterInformationLabel::String("é😀: Int".into())
        );
    }
}
