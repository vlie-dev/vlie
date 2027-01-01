// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie/textSearch` (SPC-0270): the service's text search over a scope
//! the client chooses, as a custom request the `initialize` result lists
//! under `experimental.vlie.requests` (REQ-9958).

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{Location, LspRequestMethod, MessageDirection, Request, Uri};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use vlie_salsa::VlieDatabase;

use crate::convert::Converter;
use crate::executor::on_snapshot;
use crate::router::Router;
use crate::server::{ServerState, UriMapper};

/// The most matches a search returns when the client names no limit.
const DEFAULT_LIMIT: usize = 1000;

/// The most matches a search returns whatever limit the client names, so
/// one request can't make the server hold an unbounded answer.
const MAX_LIMIT: usize = 10_000;

/// `vlie/textSearch`: every match of a regular expression across a scope,
/// each as a location, at most the limit asked.
#[derive(Copy, Clone, Debug)]
pub struct TextSearchRequest;

impl Request for TextSearchRequest {
    type Params = TextSearchParams;
    type Result = Vec<Location>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("vlie/textSearch");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// The parameters of `vlie/textSearch`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextSearchParams {
    /// The regular expression, in the syntax of Rust's `regex` crate.
    pub pattern: String,
    /// The most matches to return, 1000 when absent and at most 10000.
    #[serde(default)]
    pub limit: Option<usize>,
    /// What to search, the workspace when absent.
    #[serde(default)]
    pub scope: ScopeParam,
}

/// The scope of `vlie/textSearch` as the client spells it: `"workspace"`,
/// `"workspaceAndDeps"` or `{"sourceRoot": "<uri>"}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScopeParam {
    /// The workspace's own files.
    #[default]
    Workspace,
    /// The workspace's files and the sources the classpath's archives
    /// carry.
    WorkspaceAndDeps,
    /// The workspace's files under the directory the `file:` URI names.
    SourceRoot(Uri),
}

impl ScopeParam {
    /// The service's scope, or `None` for a source root URI that names no
    /// directory.
    fn to_scope(&self) -> Option<vlie_ide_symbol_queries::SearchScope> {
        Some(match self {
            ScopeParam::Workspace => vlie_ide_symbol_queries::SearchScope::Workspace,
            ScopeParam::WorkspaceAndDeps => vlie_ide_symbol_queries::SearchScope::WorkspaceAndDeps,
            ScopeParam::SourceRoot(uri) => {
                let path = crate::uri::to_path(uri)?;
                // The workspace records files by canonical path.
                vlie_ide_symbol_queries::SearchScope::SourceRoot(
                    path.canonicalize().unwrap_or(path),
                )
            }
        })
    }
}

/// The matches of `params` on `db`, as locations.
fn search(
    db: &VlieDatabase,
    params: &TextSearchParams,
    uris: &UriMapper,
    encoding: crate::position::Encoding,
) -> Result<Vec<Location>, ResponseError> {
    let scope = params.scope.to_scope().ok_or_else(|| {
        ResponseError::new(
            ErrorCode::INVALID_PARAMS,
            "the source root isn't a file URI",
        )
    })?;
    let limit = params.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
    let found = vlie_ide_text_search::text_search::text_search(db, &params.pattern, limit, &scope)
        .map_err(|e| ResponseError::new(ErrorCode::INVALID_PARAMS, e.to_string()))?;
    let mut cx = Converter::new(db, uris, encoding);
    let mut locations = Vec::with_capacity(found.len());
    for found in &found.matches {
        locations.push(cx.range(found.file, found.range)?);
    }
    let mut documents = FxHashMap::default();
    for found in &found.library_matches {
        // Resolve an archive document once even if many matches name it.
        // A document the classpath no longer holds is left out.
        let document = documents.entry(found.document.as_str()).or_insert_with(|| {
            vlie_ide_declaration_rendering::library::library_document_at(db, &found.document)
        });
        if let Some(document) = document.as_ref()
            && let Some(location) = cx.library_range(document, found.range)?
        {
            locations.push(location);
        }
    }
    Ok(locations)
}

/// Register `vlie/textSearch`.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<TextSearchRequest, _>(|state, params| {
        let uris = state.uri_mapper();
        let encoding = state.encoding;
        let answered = on_snapshot::<TextSearchRequest, _, _>(state, Ok(Vec::new()), move |db| {
            search(db, &params, &uris, encoding)
        });
        async move { answered.await? }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_parses_from_its_wire_spelling() {
        let parse = |value: serde_json::Value| -> TextSearchParams {
            serde_json::from_value(value).unwrap()
        };
        let plain = parse(serde_json::json!({"pattern": "a"}));
        assert_eq!(plain.scope, ScopeParam::Workspace);
        assert_eq!(plain.limit, None);
        let deps = parse(serde_json::json!({"pattern": "a", "scope": "workspaceAndDeps"}));
        assert_eq!(deps.scope, ScopeParam::WorkspaceAndDeps);
        let root = parse(serde_json::json!({
            "pattern": "a", "scope": {"sourceRoot": "file:///w/src"}, "limit": 3
        }));
        assert_eq!(
            root.scope.to_scope(),
            Some(vlie_ide_symbol_queries::SearchScope::SourceRoot(
                "/w/src".into()
            ))
        );
        assert_eq!(root.limit, Some(3));
    }
}
