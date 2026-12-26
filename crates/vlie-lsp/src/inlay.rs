// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints, adapted from `vlie_service::inlay_hints` (SPC-0860,
//! ADR-0466).
//!
//! `textDocument/inlayHint` lists the hints in the requested range of the
//! kinds the settings choose, each with its label parts and a
//! [`ResolveData`] naming the declaration each part shows.
//! `inlayHint/resolve` fills each named part's location and the tooltip. A
//! client that can't resolve the tooltip or a part's location gets both in
//! the list (REQ-9938).

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{InlayHint, InlayHintRequest, InlayHintResolveRequest, Uri};
use serde_json::{Value, json};
use vlie_common::Language;
use vlie_salsa::VlieDatabase;
use vlie_service::inlay_hints::{HintKind, InlayHint as Hint, resolve_hint};
use vlie_service::symbol::SymbolId;

use crate::convert::Converter;
use crate::executor::{on_document, on_snapshot};
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

/// The language whose documentation a hint in the document `uri` shows.
fn language_of(uri: &Uri) -> Language {
    let path = uri.0.as_str();
    if path.ends_with(".kt") || path.ends_with(".kts") {
        Language::Kotlin
    } else {
        Language::Java
    }
}

/// `hint` with what resolving it adds: each named part's location and the
/// tooltip.
fn resolved(
    db: &VlieDatabase,
    cx: &mut Converter<'_>,
    mut hint: Value,
    parts: &[Option<SymbolId>],
    language: Language,
) -> Value {
    let found = resolve_hint(db, parts, language);
    if let Some(labels) = hint["label"].as_array_mut() {
        for (label, destination) in labels.iter_mut().zip(&found.destinations) {
            let location = destination
                .as_ref()
                .and_then(|d| cx.location(d).ok().flatten())
                .and_then(|l| serde_json::to_value(l).ok());
            if let Some(location) = location {
                label["location"] = location;
            }
        }
    }
    if let Some(tooltip) = found.tooltip {
        hint["tooltip"] = json!({"kind": "markdown", "value": tooltip});
    }
    hint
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
                let hash = vlie_common::ContentHash::of(content);
                let language = file.language(db);
                let mut cx = Converter::new(db, &uris, text.encoding);
                let hints = vlie_service::inlay_hints::inlay_hints(db, file, requested, kinds)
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
                        let labels: Vec<Value> = hint
                            .parts
                            .iter()
                            .map(|part| json!({"value": part.text}))
                            .collect();
                        // LSP has no kind for a lambda's result.
                        let (kind, padding_left, padding_right) = match hint.kind {
                            HintKind::Type => (Some(1), false, false),
                            HintKind::Parameter => (Some(2), false, true),
                            // Apart from the `{` before it and from an `it`
                            // hint or the code after it.
                            HintKind::Receiver => (Some(1), true, true),
                            HintKind::Return => (None, false, true),
                        };
                        let mut value = json!({
                            "position": text.range(rowan::TextRange::empty(hint.offset)).start,
                            "label": labels,
                            "paddingLeft": padding_left,
                            "paddingRight": padding_right,
                            "data": data.to_value()?,
                        });
                        if let Some(kind) = kind {
                            value["kind"] = json!(kind);
                        }
                        if eager {
                            value = resolved(db, &mut cx, value, &parts, language);
                        }
                        serde_json::from_value::<InlayHint>(value).ok()
                    })
                    .collect::<Vec<_>>();
                Some(hints)
            },
        )
    });

    router.request::<InlayHintResolveRequest, _>(|state, hint| {
        let data = ResolveData::from_value(hint.data.as_ref());
        let uris = state.uri_mapper();
        let encoding = state.encoding;
        let original = hint.clone();
        let Some(ResolveData {
            item: ResolveItem::InlayHint { parts },
            ..
        }) = data.clone()
        else {
            // A hint whose data names no parts comes back as it was sent.
            return futures::future::Either::Left(async move { Ok(original) });
        };
        let language = data.map_or(Language::Java, |d| language_of(&d.document()));
        let answered =
            on_snapshot::<InlayHintResolveRequest, _, _>(state, Ok(original), move |db| {
                let mut cx = Converter::new(db, &uris, encoding);
                let value = serde_json::to_value(&hint)
                    .map_err(|e| ResponseError::new(ErrorCode::INTERNAL_ERROR, e))?;
                serde_json::from_value::<InlayHint>(resolved(db, &mut cx, value, &parts, language))
                    .map_err(|e| ResponseError::new(ErrorCode::INTERNAL_ERROR, e))
            });
        futures::future::Either::Right(async move { answered.await? })
    });
}
