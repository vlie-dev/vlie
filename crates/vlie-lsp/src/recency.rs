// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Session recency of accepted completions (SPC-0300, REQ-1348).
//!
//! A bounded most-recent-first list of the symbols the user accepted in this
//! session. It lives in `ServerState`, outside Salsa: accepting a completion
//! writes nothing to the database, so no memoized query is invalidated while
//! the user types. The boost it gives is applied after
//! `vlie_service::completion` has scored and cut its list.

use std::collections::VecDeque;

use rustc_hash::FxHashMap;
use vlie_service::symbol::SymbolId;

/// How many accepted symbols the session remembers.
pub const CAPACITY: usize = 200;

/// The largest boost, which the most recently accepted symbol gets.
const MAX_BOOST: i32 = 25;

/// The command an accepted completion item reports back through.
pub const ACCEPTED: &str = "vlie.completion.accepted";

/// The accepted symbols, most recent first.
#[derive(Debug, Default)]
pub struct Recency {
    ranked: VecDeque<SymbolId>,
}

impl Recency {
    /// Record an accepted symbol as the most recent, evicting the oldest
    /// beyond [`CAPACITY`].
    pub fn accept(&mut self, symbol: SymbolId) {
        if let Some(at) = self.ranked.iter().position(|seen| *seen == symbol) {
            self.ranked.remove(at);
        }
        self.ranked.push_front(symbol);
        self.ranked.truncate(CAPACITY);
    }

    /// How many symbols are remembered.
    pub fn len(&self) -> usize {
        self.ranked.len()
    }

    /// Whether no symbol is remembered.
    pub fn is_empty(&self) -> bool {
        self.ranked.is_empty()
    }

    /// The score each remembered symbol gains, `25 * (1 - rank / 200)`
    /// rounded up, so every remembered symbol gains at least one, where the most recent has rank 0. An owned copy a
    /// request carries to its snapshot thread.
    pub fn boosts(&self) -> Boosts {
        let capacity = i32::try_from(CAPACITY).unwrap_or(i32::MAX);
        let by_symbol = self
            .ranked
            .iter()
            .enumerate()
            .map(|(rank, symbol)| {
                let rank = i32::try_from(rank).unwrap_or(capacity);
                (
                    symbol.clone(),
                    (MAX_BOOST * (capacity - rank) + capacity - 1) / capacity,
                )
            })
            .collect();
        Boosts { by_symbol }
    }
}

/// A copy of the session's boosts, read without the state.
#[derive(Clone, Debug, Default)]
pub struct Boosts {
    by_symbol: FxHashMap<SymbolId, i32>,
}

impl Boosts {
    /// The boost of a symbol, zero when it was not accepted.
    pub fn of(&self, symbol: Option<&SymbolId>) -> i32 {
        symbol
            .and_then(|symbol| self.by_symbol.get(symbol))
            .copied()
            .unwrap_or(0)
    }

    /// Add the boosts to the scores and put the list in rank order again.
    pub fn apply(&self, items: &mut [vlie_service::CompletionItem]) {
        if self.by_symbol.is_empty() {
            return;
        }
        for item in items.iter_mut() {
            item.score += self.of(item.symbol.as_ref());
        }
        items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(boosts.of(Some(&symbol("p/B"))), 25);
        assert_eq!(boosts.of(Some(&symbol("p/A"))), 25);
        assert_eq!(boosts.of(Some(&symbol("p/C"))), 0);
        assert_eq!(boosts.of(None), 0);
    }

    #[test]
    fn accepting_again_moves_a_symbol_to_the_front() {
        let mut recency = Recency::default();
        recency.accept(symbol("p/A"));
        recency.accept(symbol("p/B"));
        recency.accept(symbol("p/A"));
        assert_eq!(recency.len(), 2);
        assert_eq!(recency.boosts().of(Some(&symbol("p/A"))), 25);
    }

    #[test]
    fn the_oldest_is_evicted_beyond_capacity() {
        let mut recency = Recency::default();
        for n in 0..=CAPACITY {
            recency.accept(symbol(&format!("p/S{n}")));
        }
        assert_eq!(recency.len(), CAPACITY);
        let boosts = recency.boosts();
        assert!(!recency.ranked.contains(&symbol("p/S0")));
        assert_eq!(recency.ranked.back(), Some(&symbol("p/S1")));
        assert_eq!(boosts.of(Some(&symbol("p/S0"))), 0);
        assert_eq!(boosts.of(Some(&symbol("p/S1"))), 1);
        assert_eq!(boosts.of(Some(&symbol(&format!("p/S{CAPACITY}")))), 25);
    }
}
