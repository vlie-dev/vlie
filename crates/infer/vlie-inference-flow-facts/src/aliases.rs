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
///
/// Only an assignment to a variable makes a copy, so a copy is a place
/// without a path, and a place read through a copy has the representative of
/// its root. A representative never starts at a copy, so one step finds it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Aliases<'db> {
    links: FxHashMap<NarrowTarget<'db>, Alias<'db>>,
    /// A write that breaks a relationship in this class since a prior flow.
    /// Needed at joins to distinguish surviving copies from independent new
    /// assignments to the same pair of places on both paths.
    writes: FxHashMap<NarrowTarget<'db>, usize>,
    /// Copies detached only because a closure may write them. They no longer
    /// share a representative with their source, yet remain copies for the
    /// unstable-alias guard check until a direct write replaces them.
    closure_detached: FxHashSet<NarrowTarget<'db>>,
    next_order: usize,
}

/// The place without a path that `place` is read through.
fn root_of<'db>(place: &NarrowTarget<'db>) -> NarrowTarget<'db> {
    NarrowTarget::from_root(place.root())
}

impl<'db> Aliases<'db> {
    pub(crate) fn is_empty(&self) -> bool {
        self.links.is_empty() && self.writes.is_empty() && self.closure_detached.is_empty()
    }

    /// The oldest place that holds the value `place` reads.
    pub(crate) fn representative(&self, place: &NarrowTarget<'db>) -> NarrowTarget<'db> {
        if self.links.is_empty() {
            return place.clone();
        }
        let root = root_of(place);
        self.links
            .get(&root)
            .and_then(|alias| place.replace_prefix(&root, alias.representative.clone()))
            .unwrap_or_else(|| place.clone())
    }

    /// Whether `place` is a copy or is read through one.
    pub(crate) fn is_alias(&self, place: &NarrowTarget<'db>) -> bool {
        self.links.contains_key(&root_of(place))
    }

    pub(crate) fn is_alias_or_closure_detached(&self, place: &NarrowTarget<'db>) -> bool {
        self.is_alias(place) || self.closure_detached.contains(&root_of(place))
    }

    pub(crate) fn closure_detached(&self) -> impl Iterator<Item = &NarrowTarget<'db>> {
        self.closure_detached.iter()
    }

    pub(crate) fn mark_closure_detached(&mut self, place: NarrowTarget<'db>) {
        self.closure_detached.insert(place);
    }

    /// The representative that `place` gets once it is known to hold the
    /// value of `source`, or `None` when that adds nothing. A value that is
    /// read through `place` itself can't name it.
    pub(crate) fn new_representative(
        &self,
        place: &NarrowTarget<'db>,
        source: &NarrowTarget<'db>,
    ) -> Option<NarrowTarget<'db>> {
        let representative = self.representative(source);
        (!representative.is_within(place) && self.representative(place) != representative)
            .then_some(representative)
    }

    /// Make the variable `place` a copy of `representative`, which
    /// [`Self::new_representative`] gave for it. The copies of `place` and
    /// of what is read through it follow it.
    pub(crate) fn link(&mut self, place: NarrowTarget<'db>, representative: NarrowTarget<'db>) {
        for alias in self.links.values_mut() {
            if let Some(moved) = alias
                .representative
                .replace_prefix(&place, representative.clone())
            {
                alias.representative = moved;
            }
        }
        self.closure_detached.remove(&place);
        let order = self.take_order();
        self.links.insert(
            place,
            Alias {
                representative,
                order,
            },
        );
    }

    fn take_order(&mut self) -> usize {
        let order = self.next_order;
        self.next_order += 1;
        order
    }

    /// Each copy with its representative, in creation order.
    pub(crate) fn ordered(&self) -> Vec<(&NarrowTarget<'db>, &NarrowTarget<'db>)> {
        let mut entries: Vec<_> = self.links.iter().collect();
        entries.sort_by_key(|(_, alias)| alias.order);
        entries
            .into_iter()
            .map(|(place, alias)| (place, &alias.representative))
            .collect()
    }

    /// All current names for a represented value, including names reached
    /// through a copied receiver: its representative, then the names through
    /// copies in creation order.
    pub(crate) fn places_for(&self, value: &NarrowTarget<'db>) -> Vec<NarrowTarget<'db>> {
        let value = self.representative(value);
        let mut copies: Vec<_> = self
            .links
            .iter()
            .filter_map(|(place, alias)| {
                let name = value.replace_prefix(&alias.representative, place.clone())?;
                Some((alias.order, name))
            })
            .collect();
        copies.sort_by_key(|(order, _)| *order);
        std::iter::once(value)
            .chain(copies.into_iter().map(|(_, name)| name))
            .collect()
    }

    /// Whether a write to `written` changes the relation.
    pub(crate) fn affects(&self, written: &NarrowTarget<'db>) -> bool {
        self.links.contains_key(written)
            || self.closure_detached.contains(written)
            || self
                .links
                .values()
                .any(|alias| alias.representative.is_within(written))
    }

    /// Detach the copy `written` from its alias class because a closure may
    /// write it, while recording that it originated as an alias for guard
    /// stability.
    pub(crate) fn detach_for_closure(&mut self, written: &NarrowTarget<'db>) {
        self.detach(written);
        self.closure_detached.insert(written.clone());
    }

    /// Cut `written`, a variable or the representative of a property, out of
    /// its value class. Each representative lost to the write is replaced by
    /// its oldest surviving copy. Gives the places that replace others,
    /// where no replaced place is read through another one.
    pub(crate) fn detach(
        &mut self,
        written: &NarrowTarget<'db>,
    ) -> FxHashMap<NarrowTarget<'db>, NarrowTarget<'db>> {
        self.closure_detached.remove(written);
        self.links.remove(written);
        let order = self.take_order();
        self.writes.insert(written.clone(), order);
        let mut copies: Vec<_> = self
            .ordered()
            .into_iter()
            .filter(|(_, representative)| representative.is_within(written))
            .map(|(place, representative)| (place.clone(), representative.clone()))
            .collect();
        // A surviving receiver copy also represents every stable property
        // of the old receiver. Move the receiver before its descendants.
        copies.sort_by_key(|(_, representative)| representative.path_len());
        let mut replacements = FxHashMap::<NarrowTarget<'db>, NarrowTarget<'db>>::default();
        for (place, representative) in copies {
            let survivor = replacements
                .iter()
                .find_map(|(old, new)| representative.replace_prefix(old, new.clone()));
            if let Some(survivor) = survivor {
                self.links
                    .entry(place)
                    .and_modify(|alias| alias.representative = survivor);
            } else {
                self.links.remove(&place);
                replacements.insert(representative, place);
            }
        }
        replacements
    }

    fn last_write(&self, place: &NarrowTarget<'db>) -> Option<usize> {
        self.writes
            .iter()
            .filter_map(|(written, &version)| place.is_within(written).then_some(version))
            .max()
    }

    /// Link `place` to `source` if that isn't known yet.
    fn relate(&mut self, place: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        if let Some(representative) = self.new_representative(place, source) {
            self.link(place.clone(), representative);
        }
    }

    /// Keep directed aliases common to both paths, and rehome a surviving
    /// class of the common ancestor whose representative was written in one
    /// arm. Independent assignments from different sources in the two arms
    /// cannot establish a new alias between the values at the join.
    pub(crate) fn join(&self, other: &Self, ancestor: Option<&Self>) -> Self {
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
            let unwritten = |place: &NarrowTarget<'db>| {
                let before = ancestor.last_write(place);
                self.last_write(place) == before && other.last_write(place) == before
            };
            let mut groups = FxHashMap::default();
            let entries = ancestor.ordered();
            // The original representatives precede their surviving copies,
            // so changing a representative preserves the oldest copy.
            let representatives = entries.iter().map(|(_, representative)| *representative);
            let copies = entries.iter().map(|(place, _)| *place);
            for place in representatives
                .chain(copies)
                .filter(|place| unwritten(place))
            {
                let key = (
                    ancestor.representative(place),
                    self.representative(place),
                    other.representative(place),
                );
                let common = groups.entry(key).or_insert(place);
                joined.relate(place, common);
            }
        }
        for (place, representative) in self.ordered() {
            if other.representative(place) == *representative {
                joined.relate(place, representative);
            }
        }
        for place in self.closure_detached.iter().chain(&other.closure_detached) {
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
