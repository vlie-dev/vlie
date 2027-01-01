// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use vlie_lsp_scheduling::superseding::Superseding;


#[test]
fn equivalent_library_uris_share_one_completion() {
    let tracker = Superseding::default();
    let first = tracker.begin(&Uri::from("vlie-lib:///jdk/Map%24Entry.java"));
    let second = tracker.begin(&Uri::from("vlie-lib:///jdk/Map$Entry.java"));
    assert!(first.cancel.is_cancelled());
    assert!(!second.cancel.is_cancelled());
    assert_eq!(tracker.in_flight(), 1);
    let omitted = tracker.begin(&Uri::from("vlie-lib:/jdk/Map%24Entry.java"));
    assert!(second.cancel.is_cancelled());
    assert!(!omitted.cancel.is_cancelled());
    assert_eq!(tracker.in_flight(), 1);
}

/// REQ-1355: `didClose` ends the document's tracked request and
/// forgets it, and the request ending afterwards removes nothing it no
/// longer owns, such as a request for the reopened document.
#[test]
fn did_close_ends_the_tracked_request() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Close.java");
    let mut closed = tracker.begin(&uri);
    assert_eq!(tracker.in_flight(), 1);
    tracker.did_close(&uri);
    assert!(closed.cancel.is_cancelled());
    assert!(closed.superseded.try_recv().is_ok());
    assert_eq!(tracker.in_flight(), 0);
    let reopened = tracker.begin(&uri);
    closed.done.finish();
    assert_eq!(tracker.in_flight(), 1);
    assert!(!reopened.cancel.is_cancelled());
}

/// REQ-1355: a second request for the same document supersedes the
/// first, and the first ending leaves the second tracked.
#[test]
fn a_newer_request_for_the_same_document_supersedes_the_first() {
    let tracker = Superseding::default();
    let uri = Uri::from("file:///comp/Twice.java");
    let other = Uri::from("file:///comp/Other.java");
    let mut first = tracker.begin(&uri);
    let unrelated = tracker.begin(&other);
    assert!(!first.cancel.is_cancelled());
    let second = tracker.begin(&uri);
    assert!(first.cancel.is_cancelled());
    assert!(first.superseded.try_recv().is_ok());
    assert!(!unrelated.cancel.is_cancelled());
    drop(first);
    assert_eq!(tracker.in_flight(), 2);
    assert!(!second.cancel.is_cancelled());
}
