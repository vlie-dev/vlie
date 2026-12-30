// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Identity of the values carried by stable places.

use rustc_hash::{FxHashMap, FxHashSet};

use super::NarrowTarget;

#[derive(Clone, Debug)]
struct Alias<'db> {
    representative: NarrowTarget<'db>,
    order: usize,
}

/// The directed relation from copies to the oldest place holding their value.
/// Representatives have no entry in the relation.
#[derive(Clone, Debug, Default)]
pub(super) struct Aliases<'db> {
    links: FxHashMap<NarrowTarget<'db>, Alias<'db>>,
    next_order: usize,
}

impl<'db> Aliases<'db> {
    pub(super) fn representative(&self, place: &NarrowTarget<'db>) -> NarrowTarget<'db> {
        self.aliased_representative(place)
            .unwrap_or_else(|| place.clone())
    }

    /// The representative of a copy, including a qualified read of a copy.
    /// A place already representing its value can be used as it stands.
    pub(super) fn aliased_representative(
        &self,
        place: &NarrowTarget<'db>,
    ) -> Option<NarrowTarget<'db>> {
        if let Some(alias) = self.links.get(place) {
            return Some(alias.representative.clone());
        }
        if let NarrowTarget::Qualified { root, segments } = place {
            let root = NarrowTarget::from_root((**root).clone());
            // A stable property can itself have been copied. Prefer the
            // longest prefix, including the root local or receiver.
            for len in (0..segments.len()).rev() {
                let prefix = NarrowTarget::qualified(root.clone(), segments[..len].iter().cloned());
                if let Some(alias) = self.links.get(&prefix) {
                    return Some(NarrowTarget::qualified(
                        alias.representative.clone(),
                        segments[len..].iter().cloned(),
                    ));
                }
            }
        }
        None
    }

    pub(super) fn is_alias(&self, place: &NarrowTarget<'db>) -> bool {
        self.links.contains_key(place)
    }

    pub(super) fn link(&mut self, place: NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        let representative = self.representative(source);
        if place == representative {
            return;
        }
        if self
            .links
            .get(&place)
            .is_some_and(|alias| alias.representative == representative)
        {
            return;
        }
        // If a former representative becomes a copy during a finally overlay,
        // every existing copy must still point directly at the representative.
        for alias in self.links.values_mut() {
            if alias.representative.is_within(&place) {
                alias.representative = NarrowTarget::qualified(
                    representative.clone(),
                    alias.representative.segments()[place.segments().len()..]
                        .iter()
                        .cloned(),
                );
            }
        }
        self.links.insert(
            place,
            Alias {
                representative,
                order: self.next_order,
            },
        );
        self.next_order += 1;
    }

    pub(super) fn ordered(&self) -> Vec<(&NarrowTarget<'db>, &NarrowTarget<'db>)> {
        let mut entries: Vec<_> = self.links.iter().collect();
        entries.sort_by_key(|(_, alias)| alias.order);
        entries
            .into_iter()
            .map(|(place, alias)| (place, &alias.representative))
            .collect()
    }

    /// All current names for a represented value, including names reached
    /// through a copied receiver.
    pub(super) fn places_for(
        &self,
        value: &NarrowTarget<'db>,
    ) -> impl Iterator<Item = NarrowTarget<'db>> + '_ {
        let value = self.representative(value);
        std::iter::once(value.clone()).chain(self.links.iter().filter_map(move |(place, alias)| {
            if !value.is_within(&alias.representative) {
                return None;
            }
            Some(NarrowTarget::qualified(
                place.clone(),
                value.segments()[alias.representative.segments().len()..]
                    .iter()
                    .cloned(),
            ))
        }))
    }

    pub(super) fn affects(&self, written: &NarrowTarget<'db>) -> bool {
        self.links.iter().any(|(place, alias)| {
            place.is_within(written) || alias.representative.is_within(written)
        })
    }

    /// Cut the written places out of their value classes. Each representative
    /// lost to the write is replaced by its oldest surviving copy.
    pub(super) fn detach(
        &mut self,
        written: &NarrowTarget<'db>,
    ) -> FxHashMap<NarrowTarget<'db>, NarrowTarget<'db>> {
        let mut replacements: FxHashMap<NarrowTarget<'db>, NarrowTarget<'db>> =
            FxHashMap::default();
        let mut candidates = self.ordered();
        // A surviving receiver copy also represents every stable property
        // of the old receiver. Move the receiver before its descendants.
        candidates.sort_by_key(|(_, representative)| representative.segments().len());
        for (place, representative) in candidates {
            if !representative.is_within(written)
                || place.is_within(written)
                || replacements.contains_key(representative)
            {
                continue;
            }
            let new = replacements
                .iter()
                .filter(|(old, _)| representative.is_within(old))
                .max_by_key(|(old, _)| old.segments().len())
                .map_or_else(
                    || place.clone(),
                    |(old, new)| {
                        NarrowTarget::qualified(
                            new.clone(),
                            representative.segments()[old.segments().len()..]
                                .iter()
                                .cloned(),
                        )
                    },
                );
            replacements.insert(representative.clone(), new);
        }
        self.links.retain(|place, alias| {
            if place.is_within(written) {
                return false;
            }
            if let Some(replacement) = replacements.get(&alias.representative) {
                alias.representative = replacement.clone();
            }
            place != &alias.representative
        });
        replacements
    }

    /// Intersect the two equivalence relations. A value class on the joined
    /// path is identified by its representative on each incoming path.
    pub(super) fn join(&self, other: &Self) -> Self {
        let mut joined = Self::default();
        let mut places = FxHashSet::default();
        let mut groups = FxHashMap::default();
        let entries = self.ordered().into_iter().chain(other.ordered());
        for place in entries
            .clone()
            .map(|(_, rep)| rep)
            .chain(entries.map(|(place, _)| place))
        {
            if !places.insert(place.clone()) {
                continue;
            }
            let left = self.representative(place);
            let right = other.representative(place);
            let representative = groups.entry((left, right)).or_insert_with(|| place.clone());
            joined.link(place.clone(), representative);
        }
        joined
    }
}
