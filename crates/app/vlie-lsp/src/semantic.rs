// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic tokens, adapted from `vlie-ide-semantic-tokens` (SPC-0320).
//!
//! `full` and `range` encode the service's tokens as the protocol's
//! relative five-number groups. The last `full` result of each document is
//! kept with its id, so `full/delta` answers with one edit: what lies
//! between the longest common prefix and suffix of the old and new data
//! (REQ-8387).

use std::sync::Arc;
use std::time::Instant;

use async_lsp::{ErrorCode, ResponseError};
use futures::future::Either;
use gen_lsp_types::{
    SemanticToken, SemanticTokens, SemanticTokensDelta, SemanticTokensDeltaRequest,
    SemanticTokensDeltaResponse, SemanticTokensEdit, SemanticTokensRangeRequest,
    SemanticTokensRequest,
};

use vlie_lsp_editor_state::document::Document;
use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;
use crate::structure::Text;

pub use vlie_lsp_protocol::semantic_cache::{SemanticCache, options};

/// The tokens of `document` in `within`, or all of them, as the protocol's
/// relative groups. A token that crosses an edge of `within` is split into
/// its lines and keeps those intersecting it, so a block comment that starts above
/// the visible range still colors its visible lines (REQ-8546). With
/// `within`, only the tokens that share text with it are classified.
fn encode(
    db: &vlie_salsa::VlieDatabase,
    document: &Document,
    text: &Text,
    within: Option<rowan::TextRange>,
    multiline: bool,
) -> Vec<u32> {
    if within.is_some_and(|range| range.is_empty()) {
        return Vec::new();
    }
    let mut data = Vec::new();
    let (mut line, mut start) = (0u32, 0u32);
    let mut emit_piece = |piece: rowan::TextRange, kind: u32, modifiers: u32| {
        if let Some(w) = within
            && (piece.end() <= w.start() || w.end() <= piece.start())
        {
            return;
        }
        let range = text.range(piece);
        // A multi-line token's length counts its line breaks too.
        let length = text.units(piece);
        let delta_line = range.start.line - line;
        let delta_start = if delta_line == 0 {
            range.start.character - start
        } else {
            range.start.character
        };
        data.extend([delta_line, delta_start, length, kind, modifiers]);
        (line, start) = (range.start.line, range.start.character);
    };
    for token in vlie_ide_semantic_tokens::semantic_tokens(db, &document.syntax(), within) {
        let whole = within.is_none_or(|w| w.contains_range(token.range));
        let single_line = || {
            let slice = text.slice(token.range);
            !slice.is_empty() && !slice.contains(['\n', '\r'])
        };
        if (multiline && whole) || single_line() {
            emit_piece(token.range, token.kind as u32, token.modifiers);
        } else {
            for piece in text.line_pieces(token.range) {
                emit_piece(piece, token.kind as u32, token.modifiers);
            }
        }
    }
    data
}

fn groups(data: &[u32]) -> Vec<SemanticToken> {
    data.as_chunks::<5>()
        .0
        .iter()
        .map(|g| SemanticToken {
            delta_line: g[0],
            delta_start: g[1],
            length: g[2],
            token_type: g[3],
            token_modifiers_bitset: g[4],
        })
        .collect()
}

/// The one edit that turns `old` into `new`, by whole five-number groups.
fn edit(old: &[u32], new: &[u32]) -> Vec<SemanticTokensEdit> {
    let (old_groups, new_groups) = (old.as_chunks::<5>().0, new.as_chunks::<5>().0);
    let common = old_groups
        .iter()
        .zip(new_groups)
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = old_groups[common..]
        .iter()
        .rev()
        .zip(new_groups[common..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        * 5;
    let prefix = common * 5;
    let deleted = old.len() - prefix - suffix;
    let inserted = &new[prefix..new.len() - suffix];
    if deleted == 0 && inserted.is_empty() {
        return Vec::new();
    }
    vec![SemanticTokensEdit {
        start: u32::try_from(prefix).unwrap_or(u32::MAX),
        delete_count: u32::try_from(deleted).unwrap_or(u32::MAX),
        data: (!inserted.is_empty()).then(|| inserted.to_vec()),
    }]
}

fn multiline(state: &ServerState) -> bool {
    state.client.filter().negotiated().semantic_multiline_tokens
}

fn unsupported_format(state: &ServerState) -> Option<ResponseError> {
    state
        .client
        .filter()
        .negotiated()
        .semantic_format_unsupported
        .then(|| {
            ResponseError::new(
                ErrorCode::REQUEST_FAILED,
                "the client declares no supported semantic token format",
            )
        })
}

/// Register the semantic token handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<SemanticTokensRequest, _>(|state, params| {
        if let Some(error) = unsupported_format(state) {
            return Either::Left(std::future::ready(Err(error)));
        }
        let uri = params.text_document.uri;
        let cache = state.semantic.clone();
        let multiline = multiline(state);
        let key = uri.clone();
        Either::Right(on_document::<SemanticTokensRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                let started = Instant::now();
                let data: Arc<[u32]> = encode(db, document, text, None, multiline).into();
                let micros = started.elapsed().as_micros();
                let result_id = cache.store(&key, data.clone());
                // The computation alone, without the wait for the request or
                // the protocol, which `bench lsp` reads by result id (REQ-8385).
                tracing::debug!("semantic tokens {result_id} computed in {micros} us");
                Some(SemanticTokens {
                    result_id: Some(result_id),
                    data: groups(&data),
                })
            },
        ))
    });

    router.request::<SemanticTokensDeltaRequest, _>(|state, params| {
        if let Some(error) = unsupported_format(state) {
            return Either::Left(std::future::ready(Err(error)));
        }
        let uri = params.text_document.uri;
        let previous_id = params.previous_result_id;
        let cache = state.semantic.clone();
        let multiline = multiline(state);
        let key = uri.clone();
        Either::Right(on_document::<SemanticTokensDeltaRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                let data: Arc<[u32]> = encode(db, document, text, None, multiline).into();
                let previous = cache.previous(&key, &previous_id);
                let result_id = cache.store(&key, data.clone());
                Some(match previous {
                    Some(old) => {
                        SemanticTokensDeltaResponse::SemanticTokensDelta(SemanticTokensDelta {
                            result_id: Some(result_id),
                            edits: edit(&old, &data),
                        })
                    }
                    // An id the server no longer holds gets the whole result.
                    None => SemanticTokensDeltaResponse::SemanticTokens(SemanticTokens {
                        result_id: Some(result_id),
                        data: groups(&data),
                    }),
                })
            },
        ))
    });

    router.request::<SemanticTokensRangeRequest, _>(|state, params| {
        if let Some(error) = unsupported_format(state) {
            return Either::Left(std::future::ready(Err(error)));
        }
        let uri = params.text_document.uri;
        let range = params.range;
        let multiline = multiline(state);
        Either::Right(on_document::<SemanticTokensRangeRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                let (start, end) = (text.offset(range.start), text.offset(range.end));
                let within = rowan::TextRange::new(start.min(end), start.max(end));
                let data = encode(db, document, text, Some(within), multiline);
                Some(SemanticTokens {
                    result_id: None,
                    data: groups(&data),
                })
            },
        ))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delta_replaces_only_the_changed_groups() {
        let old = [0, 0, 5, 2, 1, 1, 2, 3, 11, 0, 0, 4, 3, 7, 0];
        let new = [0, 0, 5, 2, 1, 1, 2, 4, 11, 0, 0, 4, 3, 7, 0];
        assert_eq!(
            edit(&old, &new),
            [SemanticTokensEdit {
                start: 5,
                delete_count: 5,
                data: Some(vec![1, 2, 4, 11, 0]),
            }]
        );
        assert!(edit(&old, &old).is_empty());
        // A group appended at the end deletes nothing.
        let longer: Vec<u32> = old.iter().copied().chain([1, 0, 2, 7, 0]).collect();
        assert_eq!(
            edit(&old, &longer),
            [SemanticTokensEdit {
                start: 15,
                delete_count: 0,
                data: Some(vec![1, 0, 2, 7, 0]),
            }]
        );
    }
}
