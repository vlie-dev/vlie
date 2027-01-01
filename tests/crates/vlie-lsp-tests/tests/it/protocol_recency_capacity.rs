// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_lsp_protocol::recency::Recency;

const CAPACITY: usize = 200;

fn symbol(name: &str) -> SymbolId {
    SymbolId {
        key: name.into(),
        archive: None,
        usage: None,
    }
}

#[test]
fn the_oldest_is_evicted_beyond_capacity() {
    let mut recency = Recency::default();
    for n in 0..=CAPACITY {
        recency.accept(symbol(&format!("p/S{n}")));
    }
    assert_eq!(recency.remembered_count(), CAPACITY);
    let boosts = recency.boosts();
    assert!(!recency.ranked().any(|seen| seen == &symbol("p/S0")));
    assert_eq!(recency.ranked().next_back(), Some(&symbol("p/S1")));
    assert_eq!(boosts.of(Some(&symbol("p/S0"))), 0);
    assert_eq!(boosts.of(Some(&symbol("p/S1"))), 1);
    assert_eq!(boosts.of(Some(&symbol(&format!("p/S{CAPACITY}")))), 25);
}
