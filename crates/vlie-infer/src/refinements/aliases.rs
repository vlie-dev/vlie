// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Identity of the values carried by stable places.

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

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
    /// A write that breaks a relationship in this class since a prior flow.
    /// Needed at joins to distinguish surviving copies from independent new
    /// assignments to the same pair of places on both paths.
    writes: FxHashMap<NarrowTarget<'db>, usize>,
    /// Aliases detached only because a closure may write them. They no longer
    /// share a representative with their source, yet remain copies for the
    /// unstable-alias guard check until a direct write replaces them.
    closure_detached: FxHashSet<NarrowTarget<'db>>,
    next_order: usize,
}

impl<'db> Aliases<'db> {
    pub(super) fn is_empty(&self) -> bool {
        self.links.is_empty() && self.writes.is_empty() && self.closure_detached.is_empty()
    }

    /// A property read follows its longest aliased receiver prefix as well
    /// as any direct copy of the property itself.
    fn prefix_link(&self, place: &NarrowTarget<'db>) -> Option<(&NarrowTarget<'db>, &Alias<'db>)> {
        if let Some(entry) = self.links.get_key_value(place) {
            return Some(entry);
        }
        if place.path_len() == 0 {
            return None;
        }
        // Scan existing aliases rather than allocate every prefix of a
        // potentially very long property chain.
        self.links
            .iter()
            .filter(|(candidate, _)| place.is_within(candidate))
            .max_by_key(|(candidate, _)| candidate.path_len())
    }

    pub(super) fn representative(&self, place: &NarrowTarget<'db>) -> NarrowTarget<'db> {
        if self.links.is_empty() {
            return place.clone();
        }
        let mut current = place.clone();
        let mut seen = FxHashSet::default();
        let max_steps = self.links.len().saturating_mul(2).max(16);
        for _ in 0..max_steps {
            let Some((prefix, alias)) = self.prefix_link(&current) else {
                return current;
            };
            // Links built by `link` are acyclic. The guard also bounds
            // receiver-prefix chains during recovery and finally overlays.
            if !seen.insert(current.clone()) {
                return place.clone();
            }
            let Some(replacement) = current.replace_prefix(prefix, alias.representative.clone())
            else {
                return current;
            };
            current = replacement;
        }
        place.clone()
    }

    pub(super) fn is_alias(&self, place: &NarrowTarget<'db>) -> bool {
        self.prefix_link(place).is_some()
    }

    pub(super) fn is_alias_or_closure_detached(&self, place: &NarrowTarget<'db>) -> bool {
        self.is_alias(place)
            || self
                .closure_detached
                .iter()
                .any(|candidate| place.is_within(candidate))
    }

    pub(super) fn closure_detached(&self) -> impl Iterator<Item = &NarrowTarget<'db>> {
        self.closure_detached.iter()
    }

    pub(super) fn mark_closure_detached(&mut self, place: NarrowTarget<'db>) {
        self.closure_detached.insert(place);
    }

    /// Relate two places whose current values are known equal. The caller
    /// has already detached an assignment's previous value. If an earlier
    /// representative becomes a copy (for example during an overlay), move
    /// all of its descendants and copies to the new representative too.
    pub(super) fn link(
        &mut self,
        place: NarrowTarget<'db>,
        source: &NarrowTarget<'db>,
    ) -> SmallVec<[NarrowTarget<'db>; 1]> {
        let mut changed = SmallVec::new();
        let mut pending = vec![(place, source.clone())];
        let mut touched = Vec::new();
        let mut linked = FxHashSet::default();
        while let Some((place, source)) = pending.pop() {
            let place = self.representative(&place);
            let representative = self.representative(&source);
            if representative.is_within(&place)
                || place.is_within(&representative)
                || !linked.insert((place.clone(), representative.clone()))
            {
                continue;
            }
            // Re-key a property relationship of the old receiver as well
            // as any copy pointing at it. Otherwise a direct property alias
            // could hide the receiver's new representative.
            let descendants: Vec<_> = self
                .ordered()
                .into_iter()
                .filter_map(|(key, value)| {
                    let new = key.replace_prefix(&place, representative.clone())?;
                    Some((key.clone(), new, value.clone()))
                })
                .collect();
            for (key, _, _) in &descendants {
                self.links.remove(key);
            }
            for (key, alias) in &mut self.links {
                if let Some(replacement) = alias
                    .representative
                    .replace_prefix(&place, representative.clone())
                {
                    alias.representative = replacement;
                    touched.push(key.clone());
                }
            }
            self.closure_detached.remove(&place);
            self.links.insert(
                place.clone(),
                Alias {
                    representative: representative.clone(),
                    order: self.next_order,
                },
            );
            self.next_order += 1;
            changed.push(place.clone());
            touched.push(place.clone());
            // The pending list is a stack; consider old aliases in creation
            // order to preserve the same representative among equivalent copies.
            pending.extend(descendants.into_iter().rev().map(|(_, new, value)| {
                let value = value
                    .replace_prefix(&place, representative.clone())
                    .unwrap_or(value);
                (new, value)
            }));
        }
        self.normalize(touched);
        changed
    }

    /// Remapped representatives must themselves be roots of value classes.
    fn normalize(&mut self, mut touched: Vec<NarrowTarget<'db>>) {
        touched.sort_by_key(|place| self.links.get(place).map(|alias| alias.order));
        touched.dedup();
        for place in touched {
            let representative = self.representative(&place);
            if representative == place {
                self.links.remove(&place);
            } else if let Some(alias) = self.links.get_mut(&place) {
                alias.representative = representative;
            }
        }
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
    /// through a copied receiver. Return them in alias creation order.
    pub(super) fn places_for(
        &self,
        value: &NarrowTarget<'db>,
    ) -> impl Iterator<Item = NarrowTarget<'db>> + '_ {
        const MAX_ALIAS_PLACES: usize = 64;
        const MAX_ALIAS_PATH_LEN: usize = 16;
        if self.links.is_empty() {
            return smallvec::smallvec![value.clone()].into_iter();
        }
        let value = self.representative(value);
        let max_path_len = value.path_len().saturating_add(MAX_ALIAS_PATH_LEN);
        let mut places: SmallVec<[NarrowTarget<'db>; 1]> = smallvec::smallvec![value.clone()];
        let mut seen: FxHashSet<_> = places.iter().cloned().collect();
        let aliases = self.ordered();
        let mut next = 0;
        while let Some(current) = places.get(next).cloned() {
            next += 1;
            for &(place, representative) in &aliases {
                if places.len() >= MAX_ALIAS_PLACES {
                    return places.into_iter();
                }
                if let Some(name) = current.replace_prefix(representative, place.clone())
                    && name.path_len() <= max_path_len
                    && !seen.contains(&name)
                    && self.representative(&name) == value
                {
                    seen.insert(name.clone());
                    places.push(name);
                }
            }
        }
        places.into_iter()
    }

    pub(super) fn affects(&self, written: &NarrowTarget<'db>) -> bool {
        self.links.iter().any(|(place, alias)| {
            place.is_within(written) || alias.representative.is_within(written)
        }) || self
            .closure_detached
            .iter()
            .any(|place| place.is_within(written))
    }

    /// Detach `written` from its alias class because a closure may write it,
    /// while recording that it originated as an alias for guard stability.
    pub(super) fn detach_for_closure(
        &mut self,
        written: &NarrowTarget<'db>,
    ) -> FxHashMap<NarrowTarget<'db>, NarrowTarget<'db>> {
        let replacements = self.detach(written);
        self.closure_detached.insert(written.clone());
        replacements
    }

    /// Cut the written places out of their value classes. Each representative
    /// lost to the write is replaced by its oldest surviving copy.
    pub(super) fn detach(
        &mut self,
        written: &NarrowTarget<'db>,
    ) -> FxHashMap<NarrowTarget<'db>, NarrowTarget<'db>> {
        self.closure_detached
            .retain(|place| !place.is_within(written));
        self.writes.insert(written.clone(), self.next_order);
        self.next_order += 1;
        let mut replacements = FxHashMap::<NarrowTarget<'db>, NarrowTarget<'db>>::default();
        let mut candidates = self.ordered();
        // A surviving receiver copy also represents every stable property
        // of the old receiver. Move the receiver before its descendants.
        candidates.sort_by_key(|(_, representative)| representative.path_len());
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
                .max_by_key(|(old, _)| old.path_len())
                .and_then(|(old, new)| representative.replace_prefix(old, new.clone()))
                .unwrap_or_else(|| place.clone());
            replacements.insert(representative.clone(), new);
        }
        let old_links = std::mem::take(&mut self.links);
        let mut touched = Vec::new();
        for (place, mut alias) in old_links {
            let place = if place.is_within(written) {
                // The written slot itself loses its identity. A descendant
                // can still be read through a surviving receiver copy.
                let Some(new) = replacements
                    .iter()
                    .filter(|(old, _)| *old != &place && place.is_within(old))
                    .max_by_key(|(old, _)| old.path_len())
                    .and_then(|(old, new)| place.replace_prefix(old, new.clone()))
                else {
                    continue;
                };
                touched.push(new.clone());
                new
            } else {
                place
            };
            if let Some(replacement) = replacements.get(&alias.representative) {
                alias.representative = replacement.clone();
                touched.push(place.clone());
            }
            if place != alias.representative {
                self.links
                    .entry(place)
                    .and_modify(|existing| {
                        if alias.order < existing.order {
                            *existing = alias.clone();
                        }
                    })
                    .or_insert(alias);
            }
        }
        self.normalize(touched);
        replacements
    }

    fn last_write(&self, place: &NarrowTarget<'db>) -> Option<usize> {
        self.writes
            .iter()
            .filter_map(|(written, &version)| place.is_within(written).then_some(version))
            .max()
    }

    /// Keep directed aliases common to both paths, and rehome a surviving
    /// class of the common ancestor whose representative was written in one
    /// arm. Independent assignments from different sources in the two arms
    /// cannot establish a new alias between the values at the join.
    pub(super) fn join(&self, other: &Self, ancestor: Option<&Self>) -> Self {
        let mut joined = Self {
            next_order: self.next_order.max(other.next_order),
            writes: self.writes.clone(),
            ..Self::default()
        };
        for (place, &version) in &other.writes {
            joined
                .writes
                .entry(place.clone())
                .and_modify(|old| *old = (*old).max(version))
                .or_insert(version);
        }
        if let Some(ancestor) = ancestor {
            let mut candidates = FxHashSet::default();
            let mut groups = FxHashMap::default();
            let entries = ancestor.ordered();
            // The original representatives precede their surviving copies,
            // so changing a representative preserves the oldest copy.
            for place in entries
                .iter()
                .map(|(_, rep)| *rep)
                .chain(entries.iter().map(|(place, _)| *place))
            {
                if !candidates.insert(place.clone())
                    || self.last_write(place) != ancestor.last_write(place)
                    || other.last_write(place) != ancestor.last_write(place)
                {
                    continue;
                }
                let key = (
                    ancestor.representative(place),
                    self.representative(place),
                    other.representative(place),
                );
                let common = groups.entry(key).or_insert_with(|| place.clone());
                drop(joined.link(place.clone(), common));
            }
        }
        for (place, _) in self.ordered() {
            let representative = self.representative(place);
            if other.representative(place) == representative {
                drop(joined.link(place.clone(), &representative));
            }
        }
        for place in self
            .closure_detached
            .iter()
            .chain(other.closure_detached.iter())
        {
            if !joined.is_alias(place)
                && self.is_alias_or_closure_detached(place)
                && other.is_alias_or_closure_detached(place)
            {
                joined.closure_detached.insert(place.clone());
            }
        }
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rekey_property_alias_when_receiver_becomes_a_copy() {
        let local =
            |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
        let first = local(0);
        let second = local(1);
        let value = local(2);
        let first_property = NarrowTarget::qualified(first.clone(), ["property".into()]);
        let second_property = NarrowTarget::qualified(second.clone(), ["property".into()]);
        let mut aliases = Aliases::default();
        drop(aliases.link(first_property.clone(), &value));
        drop(aliases.link(first.clone(), &second));
        assert_eq!(aliases.representative(&first_property), value);
        assert_eq!(aliases.representative(&second_property), value);
        let names: Vec<_> = aliases.places_for(&value).collect();
        assert!(names.contains(&first_property));
        assert!(names.contains(&second_property));
        drop(aliases.detach(&second));
        assert_eq!(aliases.representative(&first_property), value);
        assert_ne!(aliases.representative(&second_property), value);
    }

    #[test]
    fn mutual_prefix_links_terminate_cleanly_in_representative_and_places_for() {
        let local =
            |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
        let a = local(0);
        let b = local(1);
        let a_y = NarrowTarget::qualified(a.clone(), ["y".into()]);
        let b_x = NarrowTarget::qualified(b.clone(), ["x".into()]);

        let mut aliases = Aliases::default();
        aliases.links.insert(
            a.clone(),
            Alias {
                representative: b_x,
                order: 0,
            },
        );
        aliases.links.insert(
            b.clone(),
            Alias {
                representative: a_y,
                order: 1,
            },
        );
        aliases.next_order = 2;

        // Expanding `a -> b.x -> a.y.x -> ...` must hit the cycle/step guard and return cleanly.
        assert_eq!(aliases.representative(&a), a);
        assert_eq!(aliases.representative(&b), b);
        let places: Vec<_> = aliases.places_for(&a).collect();
        assert!(places.contains(&a));
        assert!(places.len() <= 64);

        // Wide prefix chains must also respect the hard cap without combinatorial blowup.
        let mut wide = Aliases::default();
        let root = local(0);
        for i in 1..=20 {
            let alias = local(i);
            let target = NarrowTarget::qualified(root.clone(), ["p".into()]);
            wide.links.insert(
                alias,
                Alias {
                    representative: target,
                    order: i as usize,
                },
            );
        }
        wide.links.insert(
            NarrowTarget::qualified(root.clone(), ["q".into()]),
            Alias {
                representative: root.clone(),
                order: 0,
            },
        );
        wide.next_order = 21;
        let expanded: Vec<_> = wide.places_for(&root).collect();
        assert!(expanded.len() <= 64);
    }
}
