// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use gen_lsp_types::Uri;
use vlie_lsp_protocol::semantic_cache::SemanticCache;

// The protocol cache bounds retained token history at four million words.
const MAX_WORDS: usize = 4_000_000;

#[test]
fn token_results_keep_a_bounded_history() {
    let cache = SemanticCache::default();
    let first = Uri::from("file:///First.java");
    let first_id = cache.store(&first, vec![0, 0, 1, 0, 0]);
    let retained = Uri::from("file:///Retained.kt");
    for n in 0..127 {
        let uri = Uri::from(format!("file:///Other{n}.java").as_str());
        cache.store(&uri, vec![0, 0, 1, 0, 0]);
    }
    let retained_id = cache.store(&retained, vec![0, 0, 1, 0, 0]);
    assert_eq!(cache.len(), 128);
    assert!(cache.previous(&first, &first_id).is_none());
    assert!(cache.previous(&retained, &retained_id).is_some());

    let newer = cache.store(&retained, vec![0, 0, 2, 0, 0]);
    assert_eq!(cache.len(), 128);
    assert!(cache.previous(&retained, &retained_id).is_none());
    assert!(cache.previous(&retained, &newer).is_some());
    cache.forget(&retained);
    assert_eq!(cache.len(), 127);
    assert!(cache.previous(&retained, &newer).is_none());
}

#[test]
fn token_results_keep_a_bounded_word_count() {
    let cache = SemanticCache::default();
    let first = Uri::from("file:///Large.java");
    let next = Uri::from("file:///Large.kt");
    let full: Arc<[u32]> = vec![0; MAX_WORDS].into();
    let first_id = cache.store(&first, full);
    let next_id = cache.store(&next, vec![0, 0, 1, 0, 0]);
    assert!(cache.previous(&first, &first_id).is_none());
    assert!(cache.previous(&next, &next_id).is_some());

    let oversized = cache.store(&next, vec![0; MAX_WORDS + 5]);
    assert!(cache.previous(&next, &oversized).is_none());
    assert_eq!(cache.len(), 0);
}
