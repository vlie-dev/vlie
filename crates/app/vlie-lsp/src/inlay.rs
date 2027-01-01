// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints, adapted from `vlie_ide_decorations::inlay_hints` (SPC-0860,
//! ADR-0466).
//!
//! `textDocument/inlayHint` lists the hints in the requested range of the
//! kinds the settings choose, each with its label parts and a
//! [`ResolveData`] naming the declaration each part shows.
//! `inlayHint/resolve` fills each named part's location and the tooltip. A
//! client that can't resolve the tooltip or a part's location gets both in
//! the list (REQ-9938).

use gen_lsp_types::{
    InlayHint, InlayHintKind, InlayHintLabelPart, InlayHintRequest, InlayHintResolveRequest, Label,
    Location, MarkupContent, MarkupKind, Tooltip, Uri,
};
use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::VlieDatabase;
use {
    vlie_ide_decorations::inlay_hints::InlayHint as Hint,
    vlie_ide_decorations::inlay_hints::{HintKind, resolve_hint},
};

use crate::convert::Converter;
use crate::executor::{on_document, on_snapshot};
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

/// The language whose documentation a hint in the document `uri` shows.
fn language_of(uri: &Uri) -> Option<Language> {
    let path = crate::uri::to_path(uri)?;
    let language = crate::document::language_of(&path);
    (language != Language::Unknown).then_some(language)
}

/// A resolved list of label identities, in the requesting client's
/// coordinates. Eager hints that name the same declarations share this
/// result for the life of the request.
struct ResolvedLabels {
    locations: Vec<Option<Location>>,
    tooltip: Option<Tooltip>,
}

impl ResolvedLabels {
    fn new(
        db: &VlieDatabase,
        cx: &mut Converter<'_>,
        parts: &[Option<SymbolId>],
        language: Language,
    ) -> Self {
        let found = resolve_hint(db, parts, language);
        Self {
            locations: found
                .destinations
                .iter()
                .map(|destination| {
                    destination
                        .as_ref()
                        .and_then(|d| cx.location(d).ok().flatten())
                })
                .collect(),
            tooltip: found.tooltip.map(|value| {
                Tooltip::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                })
            }),
        }
    }

    fn apply(&self, hint: &mut InlayHint) {
        // Each protocol hint owns its location and tooltip, even when
        // several hints share the result of resolving the same identities.
        if let Label::InlayHintLabelPartList(labels) = &mut hint.label {
            for (label, location) in labels.iter_mut().zip(&self.locations) {
                if let Some(location) = location {
                    label.location = Some(location.clone());
                }
            }
        }
        if let Some(tooltip) = &self.tooltip {
            hint.tooltip = Some(tooltip.clone());
        }
    }
}

/// Register the inlay hint handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<InlayHintRequest, _>(|state, params| {
        let uri = params.text_document.uri.clone();
        let range = params.range;
        let kinds = state.settings.inlay_hints;
        let negotiated = state.client.filter().negotiated();
        let eager =
            !(negotiated.inlay_hint_resolve_tooltip && negotiated.inlay_hint_resolve_location);
        let uris = state.uri_mapper();
        on_document::<InlayHintRequest, _, _>(
            state,
            &params.text_document.uri,
            None,
            move |db, document, text| {
                // A library document's types are its declarations, which
                // show their types already.
                let Some(file) = document.workspace() else {
                    return Some(Vec::new());
                };
                let start = text.offset(range.start);
                let end = text.offset(range.end);
                let requested = rowan::TextRange::new(start.min(end), start.max(end));
                let content = file.content(db);
                let hash = vlie_core::ContentHash::of(content);
                let language = file.language(db);
                let mut cx = Converter::new(db, &uris, text.encoding);
                let mut resolved = FxHashMap::default();
                let hints =
                    vlie_ide_decorations::inlay_hints::inlay_hints(db, file, requested, kinds)
                        .into_iter()
                        .filter_map(|hint: Hint| {
                            let parts: Vec<Option<SymbolId>> =
                                hint.parts.iter().map(|p| p.names.clone()).collect();
                            let data = ResolveData::new(
                                &uri,
                                &hash,
                                ResolveItem::InlayHint {
                                    parts: parts.clone(),
                                },
                            );
                            let labels: Vec<InlayHintLabelPart> = hint
                                .parts
                                .into_iter()
                                .map(|part| InlayHintLabelPart::new(part.text, None, None, None))
                                .collect();
                            // LSP has no kind for a lambda's result.
                            let (kind, padding_left, padding_right) = match hint.kind {
                                HintKind::Type => (Some(InlayHintKind::Type), false, false),
                                HintKind::Parameter => {
                                    (Some(InlayHintKind::Parameter), false, true)
                                }
                                // Apart from the `{` before it and from an `it`
                                // hint or the code after it.
                                HintKind::Receiver => (Some(InlayHintKind::Type), true, true),
                                HintKind::Return => (None, false, true),
                            };
                            let mut value = InlayHint {
                                position: text.range(rowan::TextRange::empty(hint.offset)).start,
                                label: Label::InlayHintLabelPartList(labels),
                                kind,
                                text_edits: None,
                                tooltip: None,
                                padding_left: Some(padding_left),
                                padding_right: Some(padding_right),
                                data: Some(data.to_value()?),
                            };
                            if eager {
                                resolved
                                    .entry(parts)
                                    .or_insert_with_key(|parts| {
                                        ResolvedLabels::new(db, &mut cx, parts, language)
                                    })
                                    .apply(&mut value);
                            }
                            Some(value)
                        })
                        .collect::<Vec<_>>();
                Some(hints)
            },
        )
    });

    router.request::<InlayHintResolveRequest, _>(|state, hint| {
        let uris = state.uri_mapper();
        let encoding = state.encoding;
        let negotiated = state.client.filter().negotiated();
        if !(negotiated.inlay_hint_resolve_tooltip && negotiated.inlay_hint_resolve_location) {
            return futures::future::Either::Left(std::future::ready(Ok(hint)));
        }
        let Some(data) = ResolveData::from_value(hint.data.as_ref()) else {
            // A hint whose data names no parts comes back as it was sent.
            return futures::future::Either::Left(std::future::ready(Ok(hint)));
        };
        let Some(language) = language_of(&data.document()) else {
            return futures::future::Either::Left(std::future::ready(Ok(hint)));
        };
        let ResolveItem::InlayHint { parts } = data.item else {
            return futures::future::Either::Left(std::future::ready(Ok(hint)));
        };
        if !matches!(&hint.label, Label::InlayHintLabelPartList(labels) if labels.len() == parts.len()) {
            return futures::future::Either::Left(std::future::ready(Ok(hint)));
        }
        // Every snapshot retry starts with the same original client hint.
        let original = hint.clone();
        let answered = on_snapshot::<InlayHintResolveRequest, _, _>(state, original, move |db| {
            let mut cx = Converter::new(db, &uris, encoding);
            let mut answer = hint.clone();
            ResolvedLabels::new(db, &mut cx, &parts, language).apply(&mut answer);
            answer
        });
        futures::future::Either::Right(answered)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_file_uri_uses_document_language() {
        assert_eq!(
            language_of(&Uri("file:///w/A%2Ekt".into())),
            Some(Language::Kotlin)
        );
        assert_eq!(
            language_of(&Uri("file:///w/a.kts".into())),
            Some(Language::KotlinScript)
        );
        assert_eq!(
            language_of(&Uri("file:///w/A.java".into())),
            Some(Language::Java)
        );
        assert_eq!(language_of(&Uri("file:///w/A.txt".into())), None);
        assert_eq!(language_of(&Uri("vlie-lib:///A.java".into())), None);
    }
}
