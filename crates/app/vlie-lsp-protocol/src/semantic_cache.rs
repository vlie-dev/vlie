// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic token result cache and capability legend (`SPC-0320`, `REQ-8387`).

use std::sync::Arc;

use gen_lsp_types::Uri;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};

/// Bound the history even when a client requests tokens without opening
/// documents, or names the same document under many URIs.
const MAX_RESULTS: usize = 128;
const MAX_WORDS: usize = 4_000_000;

/// A document's last `full` result: its id and its encoded data.
type LastResult = (u64, Arc<[u32]>);

/// The last `full` result sent for each document, by identity: a library
/// document's path, whichever way its `vlie-lib` URI spells the empty
/// authority, and any other document's URI.
#[derive(Clone, Default)]
pub struct SemanticCache {
    cache: Arc<Mutex<Results>>,
}

#[derive(Default)]
struct Results {
    by_document: FxHashMap<String, LastResult>,
    words: usize,
    next: u64,
}

impl Results {
    fn remove(&mut self, key: &str) {
        if let Some((_, data)) = self.by_document.remove(key) {
            self.words -= data.len();
        }
    }

    fn insert(&mut self, key: String, data: Arc<[u32]>) -> u64 {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        self.remove(&key);
        if data.len() > MAX_WORDS {
            return id;
        }
        while self.by_document.len() >= MAX_RESULTS || self.words + data.len() > MAX_WORDS {
            let Some(oldest) = self
                .by_document
                .iter()
                .min_by_key(|(_, (age, _))| *age)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.remove(&oldest);
        }
        self.words += data.len();
        self.by_document.insert(key, (id, data));
        id
    }
}

fn key(uri: &Uri) -> String {
    crate::uri::library_path(uri).unwrap_or_else(|| uri.0.clone())
}

impl SemanticCache {
    /// Stores the latest encoded full semantic token data for `uri` and returns
    /// its result identifier.
    pub fn store(&self, uri: &Uri, data: impl Into<Arc<[u32]>>) -> String {
        let data = data.into();
        self.cache.lock().insert(key(uri), data).to_string()
    }

    /// Returns the stored token data for `uri` when its identifier matches `id`.
    pub fn previous(&self, uri: &Uri, id: &str) -> Option<Arc<[u32]>> {
        let cache = self.cache.lock();
        let (stored, data) = cache.by_document.get(&key(uri))?;
        (stored.to_string() == id).then(|| data.clone())
    }

    /// Forget a closed document's result.
    pub fn forget(&self, uri: &Uri) {
        self.cache.lock().remove(&key(uri));
    }

    /// How many documents have a result kept.
    pub fn len(&self) -> usize {
        self.cache.lock().by_document.len()
    }

    /// Whether no cached results are currently held.
    pub fn is_empty(&self) -> bool {
        self.cache.lock().by_document.is_empty()
    }
}

/// The legend and the forms the server serves, for the `initialize` result
/// and a dynamic registration.
pub(crate) fn options() -> Value {
    json!({
        "legend": {
            "tokenTypes": vlie_ide_semantic_tokens::TOKEN_TYPES,
            "tokenModifiers": vlie_ide_semantic_tokens::TOKEN_MODIFIERS,
        },
        "full": {"delta": true},
        "range": true,
    })
}
