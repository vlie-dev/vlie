// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Navigation requests, adapted from `vlie-ide-navigation-targets`: go to definition,
//! declaration, type definition and implementation (SPC-0280), and find references
//! (SPC-0290).

use std::sync::Arc;

use async_lsp::ResponseError;
use gen_lsp_types::{
    BaseSymbolInformation, Declaration, DeclarationRequest, DeclarationResponse, Definition,
    DefinitionRequest, DefinitionResponse, ImplementationRequest, ImplementationResponse, Location,
    LocationLink, Range, ReferencesRequest, SymbolTag, TypeDefinitionRequest,
    TypeDefinitionResponse, WorkspaceSymbol, WorkspaceSymbolLocation, WorkspaceSymbolRequest,
    WorkspaceSymbolResolveRequest, WorkspaceSymbolResponse,
};
use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use vlie_ide_symbol_queries::Destination;
use vlie_salsa::VlieDatabase;

use crate::convert::Converter;
use vlie_lsp_editor_state::document::Document;
use crate::executor::{on_document, on_snapshot, on_snapshot_to_completion};
use crate::partial::PartialSender;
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
        if links {
            let links = destinations
                .iter()
                .filter_map(|d| cx.link(d, origin).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            Ok((!links.is_empty()).then_some(Targets::Links(links)))
        } else {
            let locations = destinations
                .iter()
                .filter_map(|d| cx.location(d).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            Ok((!locations.is_empty()).then_some(Targets::Locations(locations)))
        }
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
                        vlie_ide_symbol_queries::name_at(db, *file, offset),
                    ),
                    Document::Library(library) => (
                        in_library(db, library, offset),
                        vlie_ide_declaration_rendering::library::library_symbol_at(
                            db, library, offset,
                        )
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
type LibraryFind = fn(
    &VlieDatabase,
    &vlie_ide_declaration_rendering::library::LibraryDocument,
    rowan::TextSize,
) -> Vec<Destination>;

/// The workspace implementations of the type or method named in a library
/// document.
fn library_implementations(
    db: &VlieDatabase,
    document: &vlie_ide_declaration_rendering::library::LibraryDocument,
    offset: rowan::TextSize,
) -> Vec<Destination> {
    vlie_ide_declaration_rendering::library::library_implementations(db, document, offset)
}

/// Where a references request's locations go: into its result, or, when
/// the request carries a partial result token, to the client through
/// `$/progress` one searched file at a time, the result then being empty
/// (REQ-9827).
struct ReferenceSink<'a> {
    cx: Converter<'a>,
    partial: Option<Partial>,
    found: Vec<Location>,
    current: FxHashSet<Location>,
    failed: Option<ResponseError>,
}

impl<'a> ReferenceSink<'a> {
    fn new(cx: Converter<'a>, partial: Option<Partial>) -> Self {
        Self {
            cx,
            partial,
            found: Vec::new(),
            current: FxHashSet::default(),
            failed: None,
        }
    }

    /// Take one file's references.
    fn workspace(&mut self, batch: &[vlie_ide_symbol_queries::Reference]) {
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
            Ok(Some(location)) => self.take(vec![location]),
            Ok(None) => {}
            Err(error) => {
                self.failed.get_or_insert(error);
            }
        }
    }

    fn take(&mut self, locations: Vec<Location>) {
        match &self.partial {
            Some(partial) => {
                self.current.extend(locations.iter().cloned());
                if let Err(error) = partial.send(locations) {
                    self.failed.get_or_insert(error);
                }
            }
            None => self.found.extend(locations),
        }
    }

    /// The request's result: every location, or none once they streamed.
    fn finish(self) -> Result<Vec<Location>, ResponseError> {
        if let Some(partial) = &self.partial
            && !partial.sent.lock().is_subset(&self.current)
        {
            // Partial results cannot be retracted. A retry may add results,
            // but must reject a batch from a superseded project or text.
            return Err(ResponseError::new(
                async_lsp::ErrorCode::CONTENT_MODIFIED,
                "the project changed the references already streamed",
            ));
        }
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
    sender: PartialSender,
    sent: Arc<Mutex<FxHashSet<Location>>>,
}

impl Partial {
    fn send(&self, mut locations: Vec<Location>) -> Result<(), ResponseError> {
        {
            let mut sent = self.sent.lock();
            locations.retain(|location| sent.insert(location.clone()));
        }
        if !locations.is_empty() {
            crate::delivery::stream_partial(&self.sender, &locations)?;
        }
        Ok(())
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
    vlie_ide_symbol_search::workspace_symbols::workspace_symbols(
        db,
        query,
        &vlie_ide_symbol_queries::SearchScope::Workspace,
    )
    .into_iter()
    // The workspace scope searches no classpath class.
    .filter_map(|found| match found {
        vlie_ide_symbol_search::workspace_symbols::FoundSymbol::Workspace(symbol) => Some(symbol),
        vlie_ide_symbol_search::workspace_symbols::FoundSymbol::Library(_) => None,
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
        let stream = params
            .partial_result_params
            .partial_result_token
            .and_then(|token| state.client().partial_sender(token));
        let answered =
            on_snapshot::<WorkspaceSymbolRequest, _, _>(state, Ok(Vec::new()), move |db| {
                workspace_symbols(db, &params.query, &uris, encoding)
            });
        async move {
            let mut found = answered.await??;
            if let Some(stream) = &stream {
                crate::delivery::stream_partial(stream, &found)?;
                found.clear();
            }
            Ok(Some(WorkspaceSymbolResponse::WorkspaceSymbolList(found)))
        }
    });
    // Every symbol already carries its full location.
    router.request::<WorkspaceSymbolResolveRequest, _>(|_, symbol| async move { Ok(symbol) });
    router.request::<ReferencesRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let include_declaration = params.context.include_declaration;
        let partial = params
            .partial_result_params
            .partial_result_token
            .and_then(|token| state.client().partial_sender(token))
            .map(|sender| Partial {
                sender,
                sent: Arc::default(),
            });
        let answered =
            on_snapshot_to_completion::<ReferencesRequest, _, _, _>(state, move |state| {
                let located = crate::document::locate(state, &at.text_document.uri);
                let encoding = state.encoding;
                let uris = state.uri_mapper();
                let partial = partial.clone();
                move |db| {
                    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
                        return Err(ResponseError::new(
                            async_lsp::ErrorCode::REQUEST_FAILED,
                            "workspace indexing is still in progress",
                        ));
                    }
                    let mut out = ReferenceSink::new(Converter::new(db, &uris, encoding), partial);
                    let Some(document) = Document::resolve(db, &located) else {
                        return out.finish().map(|_| None);
                    };
                    let text = document.text(db, encoding);
                    let offset = text.offset(at.position);
                    let (symbol, view) = match &document {
                        Document::Workspace(file) => {
                            let symbols = vlie_ide_symbol_queries::symbols_at(db, *file, offset);
                            if symbols.is_empty() {
                                return out.finish().map(|_| None);
                            }
                            vlie_ide_symbol_queries::find_references_by_file_in(
                                db,
                                vlie_ide_symbol_queries::navigation::symbol_view(db, *file),
                                &symbols,
                                include_declaration,
                                &mut |batch| out.workspace(batch),
                            );
                            return out.finish().map(Some);
                        }
                        Document::Library(library) => {
                            let Some((symbol, _)) =
                                vlie_ide_declaration_rendering::library::library_symbol_at(
                                    db, library, offset,
                                )
                            else {
                                return out.finish().map(|_| None);
                            };
                            let Some(view) =
                                vlie_ide_declaration_rendering::library::document_view(db, library)
                            else {
                                return out.finish().map(|_| None);
                            };
                            if include_declaration {
                                for location in
                                    vlie_ide_declaration_rendering::library::library_definition(
                                        db, library, offset,
                                    )
                                {
                                    out.library(&location);
                                }
                            }
                            (symbol, view)
                        }
                    };
                    vlie_ide_symbol_queries::find_references_by_file_in(
                        db,
                        view,
                        std::slice::from_ref(&symbol),
                        false,
                        &mut |batch| out.workspace(batch),
                    );
                    out.finish().map(Some)
                }
            });
        async move { answered.await? }
    });
    go_to::<DefinitionRequest, _, _>(
        router,
        |n| n.definition_links,
        vlie_ide_navigation_targets::navigation_ext::definition,
        |db, document, offset| {
            vlie_ide_declaration_rendering::library::library_definition(db, document, offset)
        },
        |targets| match targets {
            Targets::Links(links) => DefinitionResponse::DefinitionLinkList(links),
            Targets::Locations(l) => DefinitionResponse::Definition(Definition::LocationList(l)),
        },
        |p| p.text_document_position_params,
    );
    go_to::<DeclarationRequest, _, _>(
        router,
        |n| n.declaration_links,
        vlie_ide_navigation_targets::navigation_ext::declaration,
        |db, document, offset| {
            vlie_ide_declaration_rendering::library::library_definition(db, document, offset)
        },
        |targets| match targets {
            Targets::Links(links) => DeclarationResponse::DeclarationLinkList(links),
            Targets::Locations(locations) => {
                DeclarationResponse::Declaration(Declaration::LocationList(locations))
            }
        },
        |p| p.text_document_position_params,
    );
    go_to::<TypeDefinitionRequest, _, _>(
        router,
        |n| n.type_definition_links,
        vlie_ide_navigation_targets::navigation_ext::type_definition,
        |db, document, offset| {
            vlie_ide_declaration_rendering::library::library_type_definition(db, document, offset)
        },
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
            vlie_ide_symbol_queries::implementation(db, file, offset)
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

#[cfg(test)]
mod reference_retry_tests {
    use super::*;

    #[test]
    fn retry_rejects_locations_absent_from_the_completed_answer() {
        let state = vlie_lsp_tests::state::closed_state();
        let db = VlieDatabase::new();
        let uris = state.uri_mapper();
        let location = Location {
            uri: gen_lsp_types::Uri("file:///Target.java".into()),
            range: Range::default(),
        };
        let token = gen_lsp_types::ProgressToken::String("references".into());
        let _guard = state
            .client()
            .partials()
            .register(token.clone(), "textDocument/references")
            .unwrap();
        let partial = Partial {
            sender: state.client().partial_sender(token).unwrap(),
            sent: Arc::default(),
        };
        partial.sent.lock().insert(location.clone());
        let sink = || {
            ReferenceSink::new(
                Converter::new(&db, &uris, state.encoding),
                Some(partial.clone()),
            )
        };
        let changed = sink().finish().unwrap_err();
        assert_eq!(changed.code, async_lsp::ErrorCode::CONTENT_MODIFIED);
        let mut unchanged = sink();
        unchanged.current.insert(location);
        assert_eq!(unchanged.finish().unwrap(), Vec::<Location>::new());
    }
}
