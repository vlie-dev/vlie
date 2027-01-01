// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_completion::{CompletionItem, CompletionKind};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_lsp_protocol::recency::{Boosts, Recency};

fn boost_of(boosts: &Boosts, symbol: Option<&SymbolId>) -> i32 {
    let mut items = [CompletionItem {
        label: "candidate".into(),
        kind: CompletionKind::Class,
        detail: None,
        snippet: None,
        import: None,
        insert: None,
        deprecated: false,
        target: None,
        symbol: symbol.cloned(),
        remove: None,
        stub: None,
        score: 0,
    }];
    boosts.apply(&mut items);
    items[0].score
}

fn symbol(name: &str) -> SymbolId {
    SymbolId {
        key: name.into(),
        archive: None,
        usage: None,
    }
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

#[test]
fn accepting_again_moves_a_symbol_to_the_front() {
    let mut recency = Recency::default();
    recency.accept(symbol("p/A"));
    recency.accept(symbol("p/B"));
    recency.accept(symbol("p/A"));
    assert_eq!(recency.remembered_count(), 2);
    assert_eq!(boost_of(&recency.boosts(), Some(&symbol("p/A"))), 25);
}
