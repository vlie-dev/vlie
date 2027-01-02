// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use std::sync::Arc;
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

/// A result answers to its own id alone: a wrong or malformed one, or another
/// document's, gives the client no base for a delta.
#[test]
fn a_result_answers_only_to_its_id() {
    let cache = SemanticCache::default();
    assert!(cache.is_empty());
    let (java, kotlin) = (Uri::from("file:///A.java"), Uri::from("file:///B.kt"));
    let first = cache.store(&java, vec![0, 0, 1, 0, 0]);
    let second = cache.store(&kotlin, vec![0, 0, 2, 0, 0]);
    assert!(!cache.is_empty());
    assert_ne!(first, second);
    let words = cache.previous(&java, &first).unwrap();
    assert_eq!(*words, [0, 0, 1, 0, 0]);
    for id in [second.as_str(), "", " 0", "+0", "x"] {
        assert!(cache.previous(&java, id).is_none(), "{id:?}");
    }
    assert!(
        cache
            .previous(&Uri::from("file:///C.java"), &first)
            .is_none()
    );
}

/// The same words sent again are a new result with a new id.
#[test]
fn every_result_has_an_id_of_its_own() {
    let cache = SemanticCache::default();
    let uri = Uri::from("file:///A.java");
    let first = cache.store(&uri, vec![0, 0, 1, 0, 0]);
    let second = cache.store(&uri, vec![0, 0, 1, 0, 0]);
    assert_ne!(first, second);
    cache.forget(&uri);
    let third = cache.store(&uri, vec![0, 0, 1, 0, 0]);
    assert!(third != first && third != second);
}

/// A library document has two spellings of its URI, and one result.
#[test]
fn both_spellings_of_a_library_uri_share_a_result() {
    let cache = SemanticCache::default();
    let long = Uri::from("vlie-lib:///0a1b/java/util/Map%24Entry.java");
    let short = Uri::from("vlie-lib:/0a1b/java/util/Map%24Entry.java");
    let id = cache.store(&long, vec![0, 0, 1, 0, 0]);
    assert!(cache.previous(&short, &id).is_some());
    cache.forget(&short);
    assert!(cache.previous(&long, &id).is_none());
    assert!(cache.is_empty());
}

/// A new result makes its document the youngest, so the next one to go is the
/// document whose last result is the oldest.
#[test]
fn a_new_result_renews_its_document() {
    let cache = SemanticCache::default();
    let uri = |n: usize| Uri(format!("file:///File{n}.java"));
    let mut ids: Vec<String> = (0..128)
        .map(|n| cache.store(&uri(n), vec![0, 0, 1, 0, 0]))
        .collect();
    ids[0] = cache.store(&uri(0), vec![0, 0, 2, 0, 0]);
    cache.store(&uri(128), vec![0, 0, 1, 0, 0]);
    assert!(cache.previous(&uri(0), &ids[0]).is_some());
    assert!(cache.previous(&uri(1), &ids[1]).is_none());
    assert!(cache.previous(&uri(2), &ids[2]).is_some());
}

/// The words of all results count together: as many as the limit stay, one
/// more takes out the oldest, and replaced or forgotten ones are free.
#[test]
fn the_word_limit_counts_the_results_that_are_kept() {
    let cache = SemanticCache::default();
    let words = |count: usize| -> Arc<[u32]> { vec![0; count].into() };
    let [a, b, c] = ["file:///A.java", "file:///B.java", "file:///C.java"].map(Uri::from);
    cache.store(&a, words(MAX_WORDS - 5));
    cache.store(&b, words(5));
    assert_eq!(cache.len(), 2, "at the limit");
    let replaced = cache.store(&b, words(5));
    assert_eq!(cache.len(), 2, "a replaced result frees its words");
    cache.forget(&a);
    cache.forget(&a);
    let large = cache.store(&a, words(MAX_WORDS - 5));
    assert_eq!(cache.len(), 2, "a forgotten result frees its words");
    let last = cache.store(&c, words(1));
    assert!(cache.previous(&b, &replaced).is_none(), "past the limit");
    assert!(cache.previous(&a, &large).is_some());
    assert!(cache.previous(&c, &last).is_some());
}

/// The handlers' clones read and write one history.
#[test]
fn a_clone_shares_the_history() {
    let cache = SemanticCache::default();
    let uri = Uri::from("file:///A.java");
    let clone = cache.clone();
    let id = clone.store(&uri, vec![0, 0, 1, 0, 0]);
    assert!(cache.previous(&uri, &id).is_some());
    assert!(clone.previous(&uri, &id).is_some());
}
