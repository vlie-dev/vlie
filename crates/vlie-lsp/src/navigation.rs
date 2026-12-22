// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Navigation requests, adapted from `vlie-service`: go to definition,
//! type definition and implementation (SPC-0280), and find references
//! (SPC-0290).

use std::sync::Arc;

use async_lsp::ResponseError;
use gen_lsp_types::{
    BaseSymbolInformation, Definition, DefinitionRequest, DefinitionResponse,
    ImplementationRequest, ImplementationResponse, Location, LocationLink, Range,
    ReferencesRequest, SymbolTag, TypeDefinitionRequest, TypeDefinitionResponse, WorkspaceSymbol,
    WorkspaceSymbolLocation, WorkspaceSymbolRequest, WorkspaceSymbolResolveRequest,
    WorkspaceSymbolResponse,
};
use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use vlie_salsa::VlieDatabase;
use vlie_service::Destination;

use crate::bridge::Client;
use crate::convert::Converter;
use crate::document::Document;
use crate::executor::{on_document, on_snapshot};
use crate::router::Router;
use crate::server::{ServerState, UriMapper};

/// Targets as the client takes them: links from the name the request was
/// made on, with the whole declaration, for a client that declares
/// `linkSupport`, plain locations at the declared name otherwise.
/// Definition, type definition and implementation answer in this one shape.
enum Targets {
    Links(Vec<LocationLink>),
    Locations(Vec<Location>),
}

impl Targets {
    /// The client's form of `destinations`, or `None` for none.
    fn new(
        cx: &mut Converter<'_>,
        destinations: &[Destination],
        origin: Range,
        links: bool,
    ) -> Result<Option<Self>, ResponseError> {
        if destinations.is_empty() {
            return Ok(None);
        }
        Ok(Some(if links {
            Targets::Links(
                destinations
                    .iter()
                    .map(|d| cx.link(d, origin))
                    .collect::<Result<_, _>>()?,
            )
        } else {
            Targets::Locations(
                destinations
                    .iter()
                    .map(|d| cx.location(d))
                    .collect::<Result<_, _>>()?,
            )
        }))
    }
}

/// Register one go-to request: `R` answers `find` at the position, in the
/// response shape `into` builds, and `in_library` answers it in a library
/// document (ADR-0448).
fn go_to<R, F, T>(
    router: &mut Router<ServerState>,
    links: fn(&crate::capabilities::Negotiated) -> bool,
    find: F,
    in_library: LibraryFind,
    into: fn(Targets) -> T,
    params: fn(R::Params) -> gen_lsp_types::TextDocumentPositionParams,
) where
    R: gen_lsp_types::Request<Result = Option<T>>,
    R::Params: Send + 'static,
    T: Clone + Send + Sync + 'static,
    F: Fn(&VlieDatabase, vlie_salsa::SourceFile, rowan::TextSize) -> Vec<Destination>
        + Copy
        + Send
        + Sync
        + 'static,
{
    router.request::<R, _>(move |state, request| {
        let at = params(request);
        let links = links(state.client.filter().negotiated());
        let uris = state.uri_mapper();
        let answered = on_document::<R, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            move |db, document, text| {
                let offset = text.offset(at.position);
                // A link starts from the name the request was made on.
                let (found, name) = match document {
                    Document::Workspace(file) => (
                        find(db, *file, offset),
                        vlie_service::name_at(db, *file, offset),
                    ),
                    Document::Library(library) => (
                        in_library(db, library, offset),
                        vlie_service::library::library_symbol_at(db, library, offset)
                            .map(|(_, range)| range),
                    ),
                };
                let origin = text.range(name.unwrap_or(rowan::TextRange::empty(offset)));
                let mut cx = Converter::new(db, &uris, text.encoding);
                Ok(Targets::new(&mut cx, &found, origin, links)?.map(into))
            },
        );
        async move { answered.await? }
    });
}

/// A go-to request's answer in a library document.
type LibraryFind =
    fn(&VlieDatabase, &vlie_service::library::LibraryDocument, rowan::TextSize) -> Vec<Destination>;

/// The workspace implementations of the type or method named in a library
/// document.
fn library_implementations(
    db: &VlieDatabase,
    document: &vlie_service::library::LibraryDocument,
    offset: rowan::TextSize,
) -> Vec<Destination> {
    vlie_service::library::library_symbol_at(db, document, offset)
        // A library document belongs to no compilation.
        .map(|(symbol, _)| vlie_service::implementations(db, vlie_def::ClassViewKey::POOL, &symbol))
        .unwrap_or_default()
        .into_iter()
        .map(Destination::Workspace)
        .collect()
}

/// Where a references request's locations go: into its result, or, when
/// the request carries a partial result token, to the client through
/// `$/progress` one searched file at a time, the result then being empty
/// (REQ-9827).
struct ReferenceSink<'a> {
    cx: Converter<'a>,
    partial: Option<Partial>,
    found: Vec<Location>,
    failed: Option<ResponseError>,
}

impl<'a> ReferenceSink<'a> {
    fn new(cx: Converter<'a>, partial: Option<Partial>) -> Self {
        Self {
            cx,
            partial,
            found: Vec::new(),
            failed: None,
        }
    }

    /// Take one file's references.
    fn workspace(&mut self, batch: &[vlie_service::Reference]) {
        let converted: Result<Vec<Location>, ResponseError> = batch
            .iter()
            .map(|reference| self.cx.range(reference.file, reference.range))
            .collect();
        match converted {
            Ok(locations) => self.take(locations),
            Err(error) => {
                self.failed.get_or_insert(error);
            }
        }
    }

    /// Take a library declaration.
    fn library(&mut self, destination: &Destination) {
        match self.cx.location(destination) {
            Ok(location) => self.take(vec![location]),
            Err(error) => {
                self.failed.get_or_insert(error);
            }
        }
    }

    fn take(&mut self, locations: Vec<Location>) {
        match &self.partial {
            Some(partial) => partial.send(locations),
            None => self.found.extend(locations),
        }
    }

    /// The request's result: every location, or none once they streamed.
    fn finish(self) -> Result<Vec<Location>, ResponseError> {
        match self.failed {
            Some(error) => Err(error),
            None => Ok(self.found),
        }
    }
}

/// The client and token a references request streams its locations under,
/// with the locations sent so far: a search a change cancels runs again on
/// the newer snapshot, and the rerun sends only what the client hasn't had.
#[derive(Clone)]
struct Partial {
    client: Client,
    token: gen_lsp_types::ProgressToken,
    sent: Arc<Mutex<FxHashSet<Location>>>,
}

impl Partial {
    fn send(&self, mut locations: Vec<Location>) {
        {
            let mut sent = self.sent.lock();
            locations.retain(|location| sent.insert(location.clone()));
        }
        if !locations.is_empty() {
            crate::delivery::stream_partial(&self.client, &self.token, &locations);
        }
    }
}

/// The workspace declarations matching `query`, searched over the
/// workspace's own files, each located at its name, as definition locates
/// it, so a client never needs `workspaceSymbol/resolve` to fill one in.
fn workspace_symbols(
    db: &VlieDatabase,
    query: &str,
    uris: &UriMapper,
    encoding: crate::position::Encoding,
) -> Result<Vec<WorkspaceSymbol>, ResponseError> {
    let mut cx = Converter::new(db, uris, encoding);
    vlie_service::workspace_symbols(db, query, &vlie_service::SearchScope::Workspace)
        .into_iter()
        // The workspace scope searches no classpath class.
        .filter_map(|found| match found {
            vlie_service::FoundSymbol::Workspace(symbol) => Some(symbol),
            vlie_service::FoundSymbol::Library(_) => None,
        })
        .map(|symbol| {
            Ok(WorkspaceSymbol {
                location: WorkspaceSymbolLocation::Location(
                    cx.range(symbol.file, symbol.selection_range)?,
                ),
                data: None,
                base_symbol_information: BaseSymbolInformation {
                    name: symbol.name.to_string(),
                    kind: crate::structure::symbol_kind(symbol.kind),
                    tags: symbol.deprecated.then(|| vec![SymbolTag::Deprecated]),
                    container_name: (!symbol.container.is_empty())
                        .then(|| symbol.container.to_string()),
                },
            })
        })
        .collect()
}

/// Register the navigation handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<WorkspaceSymbolRequest, _>(|state, params| {
        let uris = state.uri_mapper();
        let encoding = state.encoding;
        let token = params.partial_result_params.partial_result_token.clone();
        let client = state.client().clone();
        let answered =
            on_snapshot::<WorkspaceSymbolRequest, _, _>(state, Ok(Vec::new()), move |db| {
                workspace_symbols(db, &params.query, &uris, encoding)
            });
        let (waiting, streams) = (client.clone(), token.is_some());
        let answered = async move {
            let mut found = answered.await??;
            if let Some(token) = &token {
                crate::delivery::stream_partial(&client, token, &found);
                found.clear();
            }
            Ok(Some(WorkspaceSymbolResponse::WorkspaceSymbolList(found)))
        };
        crate::delivery::after_partial_results(waiting, streams, answered)
    });
    // Every symbol already carries its full location.
    router.request::<WorkspaceSymbolResolveRequest, _>(|_, symbol| async move { Ok(symbol) });
    router.request::<ReferencesRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let include_declaration = params.context.include_declaration;
        let uris = state.uri_mapper();
        let partial = params
            .partial_result_params
            .partial_result_token
            .map(|token| Partial {
                client: state.client().clone(),
                token,
                sent: Arc::default(),
            });
        let (waiting, streams) = (state.client().clone(), partial.is_some());
        let answered = on_document::<ReferencesRequest, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            move |db, document, text| {
                let offset = text.offset(at.position);
                let mut out =
                    ReferenceSink::new(Converter::new(db, &uris, text.encoding), partial.clone());
                let symbol = match document {
                    Document::Workspace(file) => {
                        let Some(symbol) = vlie_service::symbol_at(db, *file, offset) else {
                            return Ok(None);
                        };
                        vlie_service::find_references_by_file(
                            db,
                            &symbol,
                            include_declaration,
                            &mut |batch| out.workspace(batch),
                        );
                        return out.finish().map(Some);
                    }
                    Document::Library(library) => {
                        let Some((symbol, _)) =
                            vlie_service::library::library_symbol_at(db, library, offset)
                        else {
                            return Ok(None);
                        };
                        symbol
                    }
                };
                // The declaration is in a library document, which find
                // references doesn't search.
                if include_declaration
                    && let Some(location) =
                        vlie_service::library::library_location(db, None, &symbol)
                {
                    out.library(&Destination::Library(location));
                }
                vlie_service::find_references_by_file(db, &symbol, false, &mut |batch| {
                    out.workspace(batch);
                });
                out.finish().map(Some)
            },
        );
        crate::delivery::after_partial_results(waiting, streams, async move { answered.await? })
    });
    go_to::<DefinitionRequest, _, _>(
        router,
        |n| n.definition_links,
        |db, file, offset| vlie_service::definition(db, file, offset),
        |db, document, offset| vlie_service::library::library_definition(db, document, offset),
        |targets| match targets {
            Targets::Links(links) => DefinitionResponse::DefinitionLinkList(links),
            Targets::Locations(l) => DefinitionResponse::Definition(Definition::LocationList(l)),
        },
        |p| p.text_document_position_params,
    );
    go_to::<TypeDefinitionRequest, _, _>(
        router,
        |n| n.type_definition_links,
        |db, file, offset| vlie_service::type_definition(db, file, offset),
        |db, document, offset| vlie_service::library::library_type_definition(db, document, offset),
        |targets| match targets {
            Targets::Links(links) => TypeDefinitionResponse::DefinitionLinkList(links),
            Targets::Locations(l) => {
                TypeDefinitionResponse::Definition(Definition::LocationList(l))
            }
        },
        |p| p.text_document_position_params,
    );
    go_to::<ImplementationRequest, _, _>(
        router,
        |n| n.implementation_links,
        |db, file, offset| {
            vlie_service::implementation(db, file, offset)
                .into_iter()
                .map(Destination::Workspace)
                .collect()
        },
        library_implementations,
        |targets| match targets {
            Targets::Links(links) => ImplementationResponse::DefinitionLinkList(links),
            Targets::Locations(l) => {
                ImplementationResponse::Definition(Definition::LocationList(l))
            }
        },
        |p| p.text_document_position_params,
    );
}
