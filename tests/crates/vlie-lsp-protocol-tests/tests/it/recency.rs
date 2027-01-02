// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The boost of the completions a session accepted.

use vlie_ide_completion::{CompletionItem, CompletionKind};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_lsp_protocol::recency::{Boosts, Recency};

/// How many symbols a session remembers.
const CAPACITY: usize = 200;

fn symbol(name: &str) -> SymbolId {
    SymbolId {
        key: name.into(),
        archive: None,
        usage: None,
    }
}

fn item(label: &str, score: i32, symbol: Option<SymbolId>) -> CompletionItem {
    CompletionItem {
        label: label.into(),
        kind: CompletionKind::Class,
        detail: None,
        snippet: None,
        import: None,
        insert: None,
        deprecated: false,
        target: None,
        symbol,
        remove: None,
        stub: None,
        score,
    }
}

fn boost_of(boosts: &Boosts, symbol: Option<&SymbolId>) -> i32 {
    let mut items = [item("candidate", 0, symbol.cloned())];
    boosts.apply(&mut items);
    assert_eq!(boosts.of(symbol), items[0].score);
    items[0].score
}

/// A session that accepted `p/S0` to `p/S<count - 1>`, in that order.
fn accepted(count: usize) -> Recency {
    let mut recency = Recency::default();
    for n in 0..count {
        recency.accept(symbol(&format!("p/S{n}")));
    }
    recency
}

#[test]
fn the_latest_accept_gets_the_full_boost() {
    let mut recency = Recency::default();
    recency.accept(symbol("p/A"));
    recency.accept(symbol("p/B"));
    let boosts = recency.boosts();
    assert_eq!(boost_of(&boosts, Some(&symbol("p/B"))), 25);
    assert_eq!(boost_of(&boosts, Some(&symbol("p/A"))), 25);
    assert_eq!(boost_of(&boosts, Some(&symbol("p/C"))), 0);
    assert_eq!(boost_of(&boosts, None), 0);
}

/// The boost falls by one for every eight symbols accepted since: 25 times
/// the part of the 200 places left, rounded up.
#[test]
fn the_boost_decays_with_the_rank() {
    let boosts = accepted(CAPACITY).boosts();
    for (rank, boost) in [
        (0, 25),
        (1, 25),
        (7, 25),
        (8, 24),
        (15, 24),
        (16, 23),
        (100, 13),
        (191, 2),
        (192, 1),
        (199, 1),
    ] {
        let name = format!("p/S{}", CAPACITY - 1 - rank);
        assert_eq!(boost_of(&boosts, Some(&symbol(&name))), boost, "{rank}");
    }
}

/// A symbol accepted again is the latest, and it takes the place it had from
/// no other: the one behind it keeps its rank.
#[test]
fn accepting_again_moves_a_symbol_to_the_front() {
    let mut recency = accepted(9);
    assert_eq!(boost_of(&recency.boosts(), Some(&symbol("p/S0"))), 24);
    recency.accept(symbol("p/S0"));
    let boosts = recency.boosts();
    assert_eq!(boost_of(&boosts, Some(&symbol("p/S0"))), 25);
    assert_eq!(boost_of(&boosts, Some(&symbol("p/S1"))), 24);
    assert_eq!(boost_of(&boosts, Some(&symbol("p/S2"))), 25);
}

/// The list holds 200 symbols. One more takes out the oldest, and one that is
/// there already takes out none.
#[test]
fn the_oldest_is_evicted_beyond_capacity() {
    let mut recency = accepted(CAPACITY);
    assert_eq!(boost_of(&recency.boosts(), Some(&symbol("p/S0"))), 1);
    recency.accept(symbol("p/S5"));
    assert_eq!(boost_of(&recency.boosts(), Some(&symbol("p/S0"))), 1);
    recency.accept(symbol("p/New"));
    let boosts = recency.boosts();
    assert_eq!(boost_of(&boosts, Some(&symbol("p/S0"))), 0);
    assert_eq!(boost_of(&boosts, Some(&symbol("p/S1"))), 1);
    assert_eq!(boost_of(&boosts, Some(&symbol("p/New"))), 25);
}

/// The same key in another archive is another class.
#[test]
fn a_boost_is_for_the_whole_identity() {
    let in_archive = |archive: &str| SymbolId {
        archive: Some(archive.into()),
        ..symbol("p/A")
    };
    let mut recency = Recency::default();
    recency.accept(in_archive("0a1b"));
    let boosts = recency.boosts();
    assert_eq!(boost_of(&boosts, Some(&in_archive("0a1b"))), 25);
    assert_eq!(boost_of(&boosts, Some(&in_archive("2c3d"))), 0);
    assert_eq!(boost_of(&boosts, Some(&symbol("p/A"))), 0);
}

/// The boosts are added to the scores and the list is ranked anew: by score,
/// then by label, and equals stay in their order.
#[test]
fn boosted_items_are_ranked_again() {
    let mut recency = Recency::default();
    recency.accept(symbol("p/Old"));
    let mut items = [
        item("top", 100, None),
        item("b", 75, None),
        item("same", 60, Some(symbol("p/First"))),
        item("same", 60, Some(symbol("p/Second"))),
        item("a", 50, Some(symbol("p/Old"))),
    ];
    recency.boosts().apply(&mut items);
    let ranked = items.each_ref().map(|item| {
        let key = item.symbol.as_ref().map_or("", |symbol| &symbol.key);
        (item.label.as_str(), item.score, key)
    });
    assert_eq!(
        ranked,
        [
            ("top", 100, ""),
            ("a", 75, "p/Old"),
            ("b", 75, ""),
            ("same", 60, "p/First"),
            ("same", 60, "p/Second"),
        ]
    );
}

/// Before the first accept the order the service gave stands, whatever it is.
#[test]
fn a_session_without_accepts_leaves_the_list_alone() {
    let mut items = [item("b", 1, None), item("a", 1, None), item("c", 9, None)];
    Recency::default().boosts().apply(&mut items);
    assert_eq!(
        items.each_ref().map(|item| item.label.as_str()),
        ["b", "a", "c"]
    );
}

/// A request's copy stays as it was while the session accepts more.
#[test]
fn boosts_are_a_copy_of_their_time() {
    let mut recency = accepted(1);
    let boosts = recency.boosts();
    recency.accept(symbol("p/New"));
    assert_eq!(boost_of(&boosts, Some(&symbol("p/New"))), 0);
}
