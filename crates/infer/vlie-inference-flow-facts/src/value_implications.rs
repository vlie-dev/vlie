// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the value of a local variable tells of other places.

use super::{NarrowTarget, NarrowingVec};

/// Facts implied by the value of a local variable at the current flow point.
///
/// Mirrors K2 dataflow implications: a Boolean `val` carries the condition
/// facts of its initializer (`on_true`/`on_false`), a `val` initialized from a
/// safe call, safe cast, or contract call carries its `on_not_null`/`on_null`
/// facts. Implications belong to the value represented by the place.
/// A write to an implicated target drops those facts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariableImplications<'db> {
    pub on_true: NarrowingVec<'db>,
    pub on_false: NarrowingVec<'db>,
    pub on_not_null: NarrowingVec<'db>,
    pub on_null: NarrowingVec<'db>,
}

impl<'db> VariableImplications<'db> {
    pub fn is_empty(&self) -> bool {
        self.outcomes().into_iter().all(Vec::is_empty)
    }

    fn outcomes(&self) -> [&NarrowingVec<'db>; 4] {
        [
            &self.on_true,
            &self.on_false,
            &self.on_not_null,
            &self.on_null,
        ]
    }

    fn outcomes_mut(&mut self) -> [&mut NarrowingVec<'db>; 4] {
        [
            &mut self.on_true,
            &mut self.on_false,
            &mut self.on_not_null,
            &mut self.on_null,
        ]
    }

    pub(crate) fn depends_on(&self, target: &NarrowTarget<'db>) -> bool {
        self.outcomes()
            .into_iter()
            .flatten()
            .any(|(place, _)| place.is_within(target))
    }

    /// Move each fact to the place `map` gives for its own, and drop the
    /// facts about a place it gives none for.
    pub(crate) fn map_targets(
        &mut self,
        map: &impl Fn(&NarrowTarget<'db>) -> Option<NarrowTarget<'db>>,
    ) {
        for facts in self.outcomes_mut() {
            facts.retain_mut(|(place, _)| {
                if let Some(mapped) = map(place) {
                    *place = mapped;
                    true
                } else {
                    false
                }
            });
        }
    }

    pub(crate) fn extend_from(&mut self, other: &Self) {
        for (facts, added) in self.outcomes_mut().into_iter().zip(other.outcomes()) {
            for fact in added {
                if !facts.contains(fact) {
                    facts.push(fact.clone());
                }
            }
        }
    }

    /// The facts `map` gives for the facts of each outcome.
    pub(crate) fn map_facts(&self, map: impl Fn(&NarrowingVec<'db>) -> NarrowingVec<'db>) -> Self {
        Self {
            on_true: map(&self.on_true),
            on_false: map(&self.on_false),
            on_not_null: map(&self.on_not_null),
            on_null: map(&self.on_null),
        }
    }

    /// The facts `join` keeps of those each outcome has here and in `other`.
    pub(crate) fn join(
        &self,
        other: &Self,
        join: impl Fn(&NarrowingVec<'db>, &NarrowingVec<'db>) -> NarrowingVec<'db>,
    ) -> Self {
        Self {
            on_true: join(&self.on_true, &other.on_true),
            on_false: join(&self.on_false, &other.on_false),
            on_not_null: join(&self.on_not_null, &other.on_not_null),
            on_null: join(&self.on_null, &other.on_null),
        }
    }
}
