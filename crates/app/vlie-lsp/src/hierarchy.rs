// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type and call hierarchies and monikers, adapted from
//! `vlie-ide-navigation-targets` (ADR-0446).
//!
//! A hierarchy item's [`ResolveData`] carries its declaration's `SymbolId`,
//! so a later `supertypes` or `incomingCalls` resolves the symbol from the
//! item alone, in a workspace file or a library, on any text (ADR-0448,
//! ADR-0455, ADR-0456). An anonymous class has no name to resolve, so its
//! payload carries its selection's offset, as do body-local callable items;
//! that offset names it only while its document's text is the one the item
//! was made on. Every place converts
//! through one `Converter` per request (ADR-0462).

use async_lsp::ResponseError;
use futures::future::Either;
use gen_lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsRequest, CallHierarchyItem,
    CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsRequest, CallHierarchyPrepareRequest,
    MonikerKind, MonikerRequest, TypeHierarchyItem, TypeHierarchyPrepareRequest,
    TypeHierarchySubtypesRequest, TypeHierarchySupertypesRequest, UniquenessLevel, Uri,
};
use serde_json::Value;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_ide_symbol_queries::{Destination, HierarchyItem};
use vlie_salsa::VlieDatabase;

use crate::convert::Converter;
use crate::executor::{on_document, on_snapshot};
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;
use crate::structure::symbol_kind;
use vlie_lsp_editor_state::document::Document;

/// The payload an item carries so a later request finds its symbol again
/// (ADR-0456): its `SymbolId`, or a local or anonymous class's selection in
/// the text of its document `uri`.
fn item_data(
    item: &HierarchyItem,
    uri: &Uri,
    hash: vlie_core::ContentHash,
    call: bool,
) -> Option<Value> {
    let focus = match &item.target {
        Destination::Workspace(target) => target.focus_range,
        Destination::Library(location) => location.focus_range,
    };
    let payload = match &item.symbol {
        Some(symbol) => ResolveItem::Symbol {
            symbol: symbol.clone(),
        },
        None if call => ResolveItem::BodyCall {
            offset: focus.start().into(),
            symbol_kind: item.kind,
        },
        None => ResolveItem::Anonymous {
            offset: focus.start().into(),
        },
    };
    ResolveData::new(uri, &hash, payload).to_value()
}

fn type_item(
    cx: &mut Converter<'_>,
    item: &HierarchyItem,
) -> Result<Option<TypeHierarchyItem>, ResponseError> {
    let Some(place) = cx.place(&item.target)? else {
        return Ok(None);
    };
    let data = cx
        .content_hash(&item.target)?
        .and_then(|hash| item_data(item, &place.uri, hash, false));
    Ok(Some(TypeHierarchyItem {
        name: item.name.to_string(),
        kind: symbol_kind(item.kind),
        tags: None,
        detail: (!item.detail.is_empty()).then(|| item.detail.to_string()),
        uri: place.uri,
        range: place.full,
        selection_range: place.selection,
        data,
    }))
}

fn call_item(
    cx: &mut Converter<'_>,
    item: &HierarchyItem,
) -> Result<Option<CallHierarchyItem>, ResponseError> {
    let Some(place) = cx.place(&item.target)? else {
        return Ok(None);
    };
    let data = cx
        .content_hash(&item.target)?
        .and_then(|hash| item_data(item, &place.uri, hash, true));
    Ok(Some(CallHierarchyItem {
        name: item.name.to_string(),
        kind: symbol_kind(item.kind),
        tags: None,
        detail: (!item.detail.is_empty()).then(|| item.detail.to_string()),
        uri: place.uri,
        range: place.full,
        selection_range: place.selection,
        data,
    }))
}

/// The symbol an item's payload names, or `None` for an anonymous class's
/// item or data that isn't a payload.
fn item_symbol(data: Option<&Value>) -> Option<SymbolId> {
    match ResolveData::from_value(data)?.item {
        ResolveItem::Symbol { symbol } => Some(symbol),
        _ => None,
    }
}

/// The items of the types `neighbours`.
fn type_items(
    cx: &mut Converter<'_>,
    db: &VlieDatabase,
    neighbours: Vec<vlie_salsa::TypeId<'_>>,
) -> Result<Vec<TypeHierarchyItem>, ResponseError> {
    neighbours
        .into_iter()
        .filter_map(|t| vlie_ide_navigation_targets::navigation_ext::type_item(db, t))
        .filter_map(|item| type_item(cx, &item).transpose())
        .collect()
}

/// The incoming calls as the client takes them, each call's ranges in its
/// caller's file, where a call is made.
fn incoming(
    cx: &mut Converter<'_>,
    calls: Vec<vlie_ide_navigation_targets::navigation_ext::Call>,
) -> Result<Vec<CallHierarchyIncomingCall>, ResponseError> {
    let mut incoming = Vec::new();
    for call in calls {
        let Some(from) = call_item(cx, &call.item)? else {
            continue;
        };
        let from_ranges = match &call.item.target {
            Destination::Workspace(caller) => {
                let (_, text) = cx.file(caller.file)?;
                call.from_ranges.iter().map(|r| text.range(*r)).collect()
            }
            // A library declaration makes no call the workspace sees.
            Destination::Library(_) => Vec::new(),
        };
        incoming.push(CallHierarchyIncomingCall { from, from_ranges });
    }
    Ok(incoming)
}

/// Send a call list through the request's partial result token when present.
fn stream_calls<T: serde::Serialize>(
    stream: Option<&crate::partial::PartialSender>,
    mut calls: Option<Vec<T>>,
) -> Result<Option<Vec<T>>, ResponseError> {
    if let (Some(stream), Some(calls)) = (stream, &mut calls) {
        vlie_lsp_delivery::stream_partial(stream, calls)?;
        calls.clear();
    }
    Ok(calls)
}

/// Answer a request on an item's symbol from a snapshot, through `work`, or
/// `None` once the declaration is gone.
fn on_symbol<R, T, F>(
    state: &mut ServerState,
    symbol: SymbolId,
    work: F,
) -> impl Future<Output = Result<Option<T>, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: gen_lsp_types::Request,
    T: Send + 'static,
    F: for<'db> Fn(
            &'db VlieDatabase,
            vlie_declaration_index::ClassViewKey<'db>,
            vlie_hir_queries::DefKind<'db>,
        ) -> Result<Option<T>, ResponseError>
        + Send
        + Sync
        + 'static,
{
    let answered = on_snapshot::<R, _, _>(state, Ok(None), move |db| {
        match (symbol.view(db), symbol.resolve(db)) {
            (Some(view), Some(symbol)) => work(db, view, symbol),
            _ => Ok(None),
        }
    });
    async move { answered.await? }
}

/// Resolve a call hierarchy item in its archive or workspace view. Members
/// of local and anonymous classes have only a text-relative identity.
fn on_call<R, T, F>(
    state: &mut ServerState,
    item: &CallHierarchyItem,
    work: F,
) -> impl Future<Output = Result<Option<T>, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: gen_lsp_types::Request,
    T: Clone + Send + Sync + 'static,
    F: for<'db> Fn(
            &'db VlieDatabase,
            vlie_declaration_index::ClassViewKey<'db>,
            vlie_hir_queries::DefKind<'db>,
        ) -> Result<Option<T>, ResponseError>
        + Send
        + Sync
        + 'static,
{
    if let Some(symbol) = item_symbol(item.data.as_ref()) {
        return Either::Left(on_symbol::<R, _, _>(state, symbol, work));
    }
    let data = ResolveData::from_value(item.data.as_ref());
    let uri = item.uri.clone();
    let expected_uri = uri.clone();
    let answered = on_document::<R, _, _>(state, &uri, Ok(None), move |db, document, _| {
        let (Some(data), Some(file)) = (data.as_ref(), document.workspace()) else {
            return Ok(None);
        };
        let ResolveItem::BodyCall {
            offset,
            symbol_kind,
        } = &data.item
        else {
            return Ok(None);
        };
        if data.document() != expected_uri || !data.is_current(file.content(db)) {
            return Ok(None);
        }
        let Some(symbol) = vlie_ide_navigation_targets::navigation_ext::body_callable_at(
            db,
            file,
            (*offset).into(),
            *symbol_kind,
        ) else {
            return Ok(None);
        };
        work(
            db,
            vlie_ide_symbol_queries::navigation::symbol_view(db, file),
            symbol,
        )
    });
    Either::Right(async move { answered.await? })
}

/// Register the hierarchy and moniker handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<TypeHierarchyPrepareRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let uris = state.uri_mapper();
        let prepared = on_document::<TypeHierarchyPrepareRequest, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            move |db, document, text| {
                let offset = text.offset(at.position);
                let tid = match document {
                    Document::Workspace(file) => {
                        vlie_ide_symbol_queries::type_at(db, *file, offset)
                    }
                    Document::Library(library) => {
                        match vlie_ide_declaration_rendering::library::library_symbol_at(
                            db, library, offset,
                        ) {
                            Some((vlie_hir_queries::DefKind::Type(tid), _)) => Some(tid),
                            _ => None,
                        }
                    }
                };
                let Some(item) = tid.and_then(|tid| {
                    vlie_ide_navigation_targets::navigation_ext::type_item(db, tid)
                }) else {
                    return Ok(None);
                };
                let mut cx = Converter::new(db, &uris, text.encoding);
                Ok(type_item(&mut cx, &item)?.map(|item| vec![item]))
            },
        );
        async move { prepared.await? }
    });

    router.request::<TypeHierarchySupertypesRequest, _>(|state, params| {
        type_neighbours::<TypeHierarchySupertypesRequest>(state, params.item, true)
    });
    router.request::<TypeHierarchySubtypesRequest, _>(|state, params| {
        type_neighbours::<TypeHierarchySubtypesRequest>(state, params.item, false)
    });

    router.request::<CallHierarchyPrepareRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let uris = state.uri_mapper();
        let prepared = on_document::<CallHierarchyPrepareRequest, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            move |db, document, text| {
                let offset = text.offset(at.position);
                let (symbols, view) = match document {
                    Document::Workspace(file) => (
                        vlie_ide_symbol_queries::callables_at(db, *file, offset),
                        vlie_ide_symbol_queries::navigation::symbol_view(db, *file),
                    ),
                    Document::Library(library) => {
                        let Some(view) =
                            vlie_ide_declaration_rendering::library::document_view(db, library)
                        else {
                            return Ok(None);
                        };
                        let symbol = vlie_ide_declaration_rendering::library::library_symbol_at(
                            db, library, offset,
                        )
                        .map(|(symbol, _)| symbol)
                        .filter(|symbol| {
                            matches!(
                                symbol,
                                vlie_hir_queries::DefKind::Function(_)
                                    | vlie_hir_queries::DefKind::Constructor(_)
                            )
                        });
                        (symbol.into_iter().collect(), view)
                    }
                };
                let mut cx = Converter::new(db, &uris, text.encoding);
                let items = symbols
                    .iter()
                    .filter_map(|symbol| {
                        vlie_ide_navigation_targets::navigation_ext::callable_item_in(
                            db, view, symbol,
                        )
                    })
                    .filter_map(|item| call_item(&mut cx, &item).transpose())
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((!items.is_empty()).then_some(items))
            },
        );
        async move { prepared.await? }
    });

    router.request::<CallHierarchyIncomingCallsRequest, _>(|state, params| {
        let item = params.item;
        let uris = state.uri_mapper();
        let encoding = state.encoding;
        let stream = params
            .partial_result_params
            .partial_result_token
            .and_then(|token| state.client().partial_sender(token));
        let answered = on_call::<CallHierarchyIncomingCallsRequest, _, _>(
            state,
            &item,
            move |db, view, symbol| {
                let calls = vlie_ide_navigation_targets::navigation_ext::incoming_calls_in(
                    db, view, &symbol,
                );
                let mut cx = Converter::new(db, &uris, encoding);
                incoming(&mut cx, calls).map(Some)
            },
        );
        async move { stream_calls(stream.as_ref(), answered.await?) }
    });

    router.request::<CallHierarchyOutgoingCallsRequest, _>(|state, params| {
        let item = params.item;
        let uris = state.uri_mapper();
        let encoding = state.encoding;
        let stream = params
            .partial_result_params
            .partial_result_token
            .and_then(|token| state.client().partial_sender(token));
        let answered = on_call::<CallHierarchyOutgoingCallsRequest, _, _>(
            state,
            &item,
            move |db, view, symbol| {
                let Some(own) = vlie_ide_navigation_targets::navigation_ext::callable_item_in(
                    db, view, &symbol,
                ) else {
                    return Ok(None);
                };
                let mut cx = Converter::new(db, &uris, encoding);
                // The calls are made in the item's own declaration.
                let Destination::Workspace(caller) = own.target else {
                    return Ok(Some(Vec::new()));
                };
                let calls =
                    vlie_ide_navigation_targets::navigation_ext::outgoing_calls(db, &symbol);
                let mut outgoing = Vec::new();
                for call in calls {
                    let Some(to) = call_item(&mut cx, &call.item)? else {
                        continue;
                    };
                    let (_, text) = cx.file(caller.file)?;
                    let from_ranges = call.from_ranges.iter().map(|r| text.range(*r)).collect();
                    outgoing.push(CallHierarchyOutgoingCall { to, from_ranges });
                }
                Ok(Some(outgoing))
            },
        );
        async move { stream_calls(stream.as_ref(), answered.await?) }
    });

    router.request::<MonikerRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        on_document::<MonikerRequest, _, _>(
            state,
            &at.text_document.uri,
            None,
            move |db, document, text| {
                let offset = text.offset(at.position);
                let found = match document {
                    Document::Workspace(file) => {
                        vlie_ide_symbol_queries::moniker(db, *file, offset)?
                    }
                    Document::Library(library) => {
                        vlie_ide_navigation_targets::navigation_ext::library_moniker(
                            db, library, offset,
                        )?
                    }
                };
                Some(vec![gen_lsp_types::Moniker {
                    scheme: vlie_ide_symbol_queries::MONIKER_SCHEME.to_owned(),
                    identifier: found.identifier,
                    unique: match found.unique {
                        vlie_ide_symbol_queries::MonikerUnique::Global => UniquenessLevel::Scheme,
                        vlie_ide_symbol_queries::MonikerUnique::Document => {
                            UniquenessLevel::Document
                        }
                    },
                    kind: Some(match found.kind {
                        vlie_ide_symbol_queries::MonikerKind::Export => MonikerKind::Export,
                        vlie_ide_symbol_queries::MonikerKind::Import => MonikerKind::Import,
                    }),
                }])
            },
        )
    });
}

/// The supertypes or the subtypes of the type `item` names.
fn type_neighbours<R: gen_lsp_types::Request>(
    state: &mut ServerState,
    item: TypeHierarchyItem,
    up: bool,
) -> impl Future<Output = Result<Option<Vec<TypeHierarchyItem>>, ResponseError>> + Send + 'static + use<R>
{
    let uris = state.uri_mapper();
    let encoding = state.encoding;
    let neighbours = move |db: &VlieDatabase, tid: vlie_salsa::TypeId<'_>| {
        let neighbours = if up {
            vlie_ide_symbol_queries::supertypes(db, tid)
        } else {
            vlie_ide_symbol_queries::subtypes(db, tid)
        };
        let mut cx = Converter::new(db, &uris, encoding);
        type_items(&mut cx, db, neighbours).map(Some)
    };
    if let Some(symbol) = item_symbol(item.data.as_ref()) {
        return Either::Left(on_symbol::<R, _, _>(
            state,
            symbol,
            move |db, _view, symbol| {
                let vlie_hir_queries::DefKind::Type(tid) = symbol else {
                    return Ok(None);
                };
                neighbours(db, tid)
            },
        ));
    }
    // A local or anonymous class, found again at what its item selects, while
    // its document's text is the one the item was made on.
    let data = ResolveData::from_value(item.data.as_ref());
    let uri = item.uri;
    let answered = on_document::<R, _, _>(state, &uri, Ok(None), move |db, document, _| {
        // Such a class is declared in a workspace body only.
        let (Some(data), Some(file)) = (data.as_ref(), document.workspace()) else {
            return Ok(None);
        };
        let ResolveItem::Anonymous { offset } = &data.item else {
            return Ok(None);
        };
        if !data.is_current(file.content(db)) {
            return Ok(None);
        }
        match vlie_ide_symbol_queries::body_class_at(db, file, (*offset).into()) {
            Some(tid) => neighbours(db, tid),
            None => Ok(None),
        }
    });
    Either::Right(async move { answered.await? })
}
