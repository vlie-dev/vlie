// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic tokens, adapted from `vlie-service` (SPC-0320).
//!
//! `full` and `range` encode the service's tokens as the protocol's
//! relative five-number groups. The last `full` result of each document is
//! kept with its id, so `full/delta` answers with one edit: what lies
//! between the longest common prefix and suffix of the old and new data
//! (REQ-8387).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use gen_lsp_types::{
    SemanticToken, SemanticTokens, SemanticTokensDelta, SemanticTokensDeltaRequest,
    SemanticTokensDeltaResponse, SemanticTokensEdit, SemanticTokensRangeRequest,
    SemanticTokensRequest, Uri,
};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};

use crate::document::Document;
use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;
use crate::structure::Text;

/// A document's last `full` result: its id and its encoded data.
type LastResult = (String, Vec<u32>);

/// The last `full` result sent for each document, by identity: a library
/// document's path, whichever way its `vlie-lib` URI spells the empty
/// authority, and any other document's URI.
#[derive(Clone, Default)]
pub struct SemanticCache {
    results: Arc<Mutex<FxHashMap<String, LastResult>>>,
    next: Arc<AtomicU64>,
}

/// The key of the document `uri` names.
fn key(uri: &Uri) -> String {
    crate::uri::library_path(uri).unwrap_or_else(|| uri.0.clone())
}

impl SemanticCache {
    pub(crate) fn store(&self, uri: &Uri, data: Vec<u32>) -> String {
        let id = self.next.fetch_add(1, Ordering::Relaxed).to_string();
        self.results.lock().insert(key(uri), (id.clone(), data));
        id
    }

    fn previous(&self, uri: &Uri, id: &str) -> Option<Vec<u32>> {
        let results = self.results.lock();
        let (stored, data) = results.get(&key(uri))?;
        (stored == id).then(|| data.clone())
    }

    /// Forget a closed document's result.
    pub fn forget(&self, uri: &Uri) {
        self.results.lock().remove(&key(uri));
    }

    /// How many documents have a result kept.
    pub(crate) fn len(&self) -> usize {
        self.results.lock().len()
    }
}

/// The legend and the forms the server serves, for the `initialize` result
/// and a dynamic registration.
pub fn options() -> Value {
    json!({
        "legend": {
            "tokenTypes": vlie_service::TOKEN_TYPES,
            "tokenModifiers": vlie_service::TOKEN_MODIFIERS,
        },
        "full": {"delta": true},
        "range": true,
    })
}

/// The tokens of `document` in `within`, or all of them, as the protocol's
/// relative groups. A token that crosses an edge of `within` is split into
/// its lines and keeps those inside, so a block comment that starts above
/// the visible range still colors its visible lines (REQ-8546). With
/// `within`, only the tokens that share text with it are classified.
fn encode(
    db: &vlie_salsa::VlieDatabase,
    document: &Document,
    text: &Text,
    within: Option<rowan::TextRange>,
    multiline: bool,
) -> Vec<u32> {
    let mut data = Vec::new();
    let (mut line, mut start) = (0u32, 0u32);
    for token in vlie_service::semantic_tokens(db, &document.syntax(), within) {
        let whole = within.is_none_or(|w| w.contains_range(token.range));
        let pieces = if multiline && whole {
            vec![token.range]
        } else {
            text.line_pieces(token.range)
        };
        let inside = pieces
            .into_iter()
            .filter(|piece| within.is_none_or(|w| w.contains_range(*piece)));
        for piece in inside {
            let range = text.range(piece);
            let length = if range.start.line == range.end.line {
                range.end.character - range.start.character
            } else {
                // A multi-line token's length counts its own text.
                u32::from(piece.len())
            };
            let delta_line = range.start.line - line;
            let delta_start = if delta_line == 0 {
                range.start.character - start
            } else {
                range.start.character
            };
            data.extend([
                delta_line,
                delta_start,
                length,
                token.kind as u32,
                token.modifiers,
            ]);
            (line, start) = (range.start.line, range.start.character);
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

/// Register the semantic token handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<SemanticTokensRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let cache = state.semantic.clone();
        let multiline = multiline(state);
        let key = uri.clone();
        on_document::<SemanticTokensRequest, _, _>(state, &uri, None, move |db, document, text| {
            let started = Instant::now();
            let data = encode(db, document, text, None, multiline);
            let micros = started.elapsed().as_micros();
            let result_id = cache.store(&key, data.clone());
            // The computation alone, without the wait for the request or
            // the protocol, which `bench lsp` reads by result id (REQ-8385).
            tracing::debug!("semantic tokens {result_id} computed in {micros} us");
            Some(SemanticTokens {
                result_id: Some(result_id),
                data: groups(&data),
            })
        })
    });

    router.request::<SemanticTokensDeltaRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let previous_id = params.previous_result_id;
        let cache = state.semantic.clone();
        let multiline = multiline(state);
        let key = uri.clone();
        on_document::<SemanticTokensDeltaRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                let data = encode(db, document, text, None, multiline);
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
        )
    });

    router.request::<SemanticTokensRangeRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let range = params.range;
        let multiline = multiline(state);
        on_document::<SemanticTokensRangeRequest, _, _>(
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
        )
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
