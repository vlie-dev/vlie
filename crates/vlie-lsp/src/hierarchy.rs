// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration, the type and call hierarchies and monikers, adapted from
//! `vlie-service` (ADR-0446).
//!
//! A hierarchy item's [`ResolveData`] carries its declaration's `SymbolId`,
//! so a later `supertypes` or `incomingCalls` resolves the symbol from the
//! item alone, in a workspace file or a library, on any text (ADR-0448,
//! ADR-0455, ADR-0456). An anonymous class has no name to resolve, so its
//! payload carries its selection's offset, which names it only while its
//! document's text is the one the item was made on. Every place converts
//! through one `Converter` per request (ADR-0462).

use async_lsp::ResponseError;
use futures::future::Either;
use gen_lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsRequest, CallHierarchyItem,
    CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsRequest, CallHierarchyPrepareRequest,
    Declaration, DeclarationRequest, DeclarationResponse, MonikerKind, MonikerRequest,
    TypeHierarchyItem, TypeHierarchyPrepareRequest, TypeHierarchySubtypesRequest,
    TypeHierarchySupertypesRequest, UniquenessLevel, Uri,
};
use serde_json::Value;
use vlie_salsa::VlieDatabase;
use vlie_service::symbol::SymbolId;
use vlie_service::{Destination, HierarchyItem};

use crate::convert::Converter;
use crate::document::Document;
use crate::executor::{on_document, on_snapshot};
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;
use crate::structure::symbol_kind;

/// The payload an item carries so a later request finds its symbol again
/// (ADR-0456): its `SymbolId`, or an anonymous class's selection in the
/// text of its document `uri`.
fn item_data(db: &VlieDatabase, item: &HierarchyItem, uri: &Uri) -> Option<Value> {
    let (text, focus) = match &item.target {
        Destination::Workspace(target) => (
            &**db.lookup_file(target.file)?.content(db),
            target.focus_range,
        ),
        Destination::Library(location) => (&*location.document.text, location.focus_range),
    };
    let payload = match &item.symbol {
        Some(symbol) => ResolveItem::Symbol {
            symbol: symbol.clone(),
        },
        None => ResolveItem::Anonymous {
            offset: focus.start().into(),
        },
    };
    ResolveData::new(uri, &vlie_common::ContentHash::of(text), payload).to_value()
}

fn type_item(
    cx: &mut Converter<'_>,
    db: &VlieDatabase,
    item: &HierarchyItem,
) -> Result<Option<TypeHierarchyItem>, ResponseError> {
    let Some(place) = cx.place(&item.target)? else {
        return Ok(None);
    };
    let data = item_data(db, item, &place.uri);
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
    db: &VlieDatabase,
    item: &HierarchyItem,
) -> Result<Option<CallHierarchyItem>, ResponseError> {
    let Some(place) = cx.place(&item.target)? else {
        return Ok(None);
    };
    let data = item_data(db, item, &place.uri);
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
        .filter_map(|t| vlie_service::type_item(db, t))
        .filter_map(|item| type_item(cx, db, &item).transpose())
        .collect()
}

/// The incoming calls as the client takes them, each call's ranges in its
/// caller's file, where a call is made.
fn incoming(
    cx: &mut Converter<'_>,
    db: &VlieDatabase,
    calls: Vec<vlie_service::Call>,
) -> Result<Vec<CallHierarchyIncomingCall>, ResponseError> {
    let mut incoming = Vec::new();
    for call in calls {
        let Some(from) = call_item(cx, db, &call.item)? else {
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
            vlie_def::ClassViewKey<'db>,
            vlie_service::DefKind<'db>,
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

/// Register the hierarchy, declaration and moniker handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<DeclarationRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let uris = state.uri_mapper();
        let answered = on_document::<DeclarationRequest, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            move |db, document, text| {
                let offset = text.offset(at.position);
                let found = match document {
                    Document::Workspace(file) => vlie_service::declaration(db, *file, offset),
                    Document::Library(library) => {
                        vlie_service::library::library_definition(db, library, offset)
                    }
                };
                let mut cx = Converter::new(db, &uris, text.encoding);
                let locations = found
                    .iter()
                    .filter_map(|t| cx.location(t).transpose())
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(
                    (!locations.is_empty()).then_some(DeclarationResponse::Declaration(
                        Declaration::LocationList(locations),
                    )),
                )
            },
        );
        async move { answered.await? }
    });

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
                    Document::Workspace(file) => vlie_service::type_at(db, *file, offset),
                    Document::Library(library) => {
                        match vlie_service::library::library_symbol_at(db, library, offset) {
                            Some((vlie_service::DefKind::Type(tid), _)) => Some(tid),
                            _ => None,
                        }
                    }
                };
                let Some(item) = tid.and_then(|tid| vlie_service::type_item(db, tid)) else {
                    return Ok(None);
                };
                let mut cx = Converter::new(db, &uris, text.encoding);
                Ok(type_item(&mut cx, db, &item)?.map(|item| vec![item]))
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
                        vlie_service::callables_at(db, *file, offset),
                        vlie_service::navigation::symbol_view(db, *file),
                    ),
                    Document::Library(library) => {
                        let Some(view) = vlie_service::library::document_view(db, library) else {
                            return Ok(None);
                        };
                        let symbol = vlie_service::library::library_symbol_at(db, library, offset)
                            .map(|(symbol, _)| symbol)
                            .filter(|symbol| {
                                matches!(
                                    symbol,
                                    vlie_service::DefKind::Function(_)
                                        | vlie_service::DefKind::Constructor(_)
                                )
                            });
                        (symbol.into_iter().collect(), view)
                    }
                };
                let mut cx = Converter::new(db, &uris, text.encoding);
                let items = symbols
                    .iter()
                    .filter_map(|symbol| {
                        vlie_service::hierarchy::callable_item_in(db, view, symbol)
                    })
                    .filter_map(|item| call_item(&mut cx, db, &item).transpose())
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
        let Some(symbol) = item_symbol(item.data.as_ref()) else {
            return Either::Right(std::future::ready(Ok(None)));
        };
        let token = params.partial_result_params.partial_result_token;
        let client = state.client().clone();
        let answered = on_symbol::<CallHierarchyIncomingCallsRequest, _, _>(
            state,
            symbol,
            move |db, view, symbol| {
                let calls = vlie_service::hierarchy::incoming_calls_in(db, view, &symbol);
                let mut cx = Converter::new(db, &uris, encoding);
                incoming(&mut cx, db, calls).map(Some)
            },
        );
        Either::Left(async move {
            match (&token, answered.await?) {
                (Some(token), Some(calls)) => {
                    crate::delivery::stream_partial(&client, token, &calls);
                    Ok(Some(Vec::new()))
                }
                (_, calls) => Ok(calls),
            }
        })
    });

    router.request::<CallHierarchyOutgoingCallsRequest, _>(|state, params| {
        let item = params.item;
        let uris = state.uri_mapper();
        let encoding = state.encoding;
        let Some(symbol) = item_symbol(item.data.as_ref()) else {
            return Either::Right(std::future::ready(Ok(None)));
        };
        Either::Left(on_symbol::<CallHierarchyOutgoingCallsRequest, _, _>(
            state,
            symbol,
            move |db, view, symbol| {
                let Some(own) = vlie_service::hierarchy::callable_item_in(db, view, &symbol) else {
                    return Ok(None);
                };
                let mut cx = Converter::new(db, &uris, encoding);
                // The calls are made in the item's own declaration.
                let Destination::Workspace(caller) = own.target else {
                    return Ok(Some(Vec::new()));
                };
                let calls = vlie_service::outgoing_calls(db, &symbol);
                let mut outgoing = Vec::new();
                for call in calls {
                    let Some(to) = call_item(&mut cx, db, &call.item)? else {
                        continue;
                    };
                    let (_, text) = cx.file(caller.file)?;
                    let from_ranges = call.from_ranges.iter().map(|r| text.range(*r)).collect();
                    outgoing.push(CallHierarchyOutgoingCall { to, from_ranges });
                }
                Ok(Some(outgoing))
            },
        ))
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
                    Document::Workspace(file) => vlie_service::moniker(db, *file, offset)?,
                    Document::Library(library) => {
                        vlie_service::moniker::library_moniker(db, library, offset)?
                    }
                };
                Some(vec![gen_lsp_types::Moniker {
                    scheme: vlie_service::MONIKER_SCHEME.to_owned(),
                    identifier: found.identifier,
                    unique: match found.unique {
                        vlie_service::MonikerUnique::Global => UniquenessLevel::Scheme,
                        vlie_service::MonikerUnique::Document => UniquenessLevel::Document,
                    },
                    kind: Some(match found.kind {
                        vlie_service::MonikerKind::Export => MonikerKind::Export,
                        vlie_service::MonikerKind::Import => MonikerKind::Import,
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
            vlie_service::supertypes(db, tid)
        } else {
            vlie_service::subtypes(db, tid)
        };
        let mut cx = Converter::new(db, &uris, encoding);
        type_items(&mut cx, db, neighbours).map(Some)
    };
    if let Some(symbol) = item_symbol(item.data.as_ref()) {
        return Either::Left(on_symbol::<R, _, _>(
            state,
            symbol,
            move |db, _view, symbol| {
                let vlie_service::DefKind::Type(tid) = symbol else {
                    return Ok(None);
                };
                neighbours(db, tid)
            },
        ));
    }
    // An anonymous class, found again at the `new` expression its item
    // selects, while its document's text is the one the item was made on.
    let data = ResolveData::from_value(item.data.as_ref());
    let uri = item.uri;
    let answered = on_document::<R, _, _>(state, &uri, Ok(None), move |db, document, _| {
        // An anonymous class is declared in a workspace body only.
        let (Some(data), Some(file)) = (data.as_ref(), document.workspace()) else {
            return Ok(None);
        };
        let ResolveItem::Anonymous { offset } = &data.item else {
            return Ok(None);
        };
        if !data.is_current(file.content(db)) {
            return Ok(None);
        }
        match vlie_service::anonymous_at(db, file, (*offset).into()) {
            Some(tid) => neighbours(db, tid),
            None => Ok(None),
        }
    });
    Either::Right(async move { answered.await? })
}
