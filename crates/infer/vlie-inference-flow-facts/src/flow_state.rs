// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts in force at one flow point, kept under the representative of
//! each value.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::Db;

use super::aliases::Aliases;
use super::{NarrowTarget, Narrowing, NarrowingVec, VariableImplications, cmp_narrow_target, join};

/// The narrowings, value identities and implications of one flow point. Each
/// map is shared until a flow changes it.
#[derive(Clone, Default)]
pub(crate) struct FlowFacts<'db> {
    pub(crate) narrowings: Arc<FxHashMap<NarrowTarget<'db>, SmallVec<[Narrowing<'db>; 2]>>>,
    /// Directed value identity, shared by type facts and implications.
    pub(crate) aliases: Arc<Aliases<'db>>,
    /// Value-derived implications attached to local bindings.
    implications: Arc<FxHashMap<NarrowTarget<'db>, VariableImplications<'db>>>,
}

impl<'db> FlowFacts<'db> {
    /// The narrowings of the value `target` holds.
    pub(crate) fn narrowings_of(&self, target: &NarrowTarget<'db>) -> &[Narrowing<'db>] {
        self.narrowings
            .get(&self.aliases.representative(target))
            .map_or(&[], SmallVec::as_slice)
    }

    /// The implications of the value `place` holds.
    pub(crate) fn implications_of(
        &self,
        place: &NarrowTarget<'db>,
    ) -> Option<&VariableImplications<'db>> {
        self.implications.get(&self.aliases.representative(place))
    }

    /// Every narrowing with the place it is about.
    pub(crate) fn facts(&self) -> impl Iterator<Item = (NarrowTarget<'db>, Narrowing<'db>)> + '_ {
        self.narrowings
            .iter()
            .flat_map(|(target, facts)| facts.iter().map(|fact| (target.clone(), fact.clone())))
    }

    /// Value identity in creation order.
    pub(crate) fn value_aliases(&self) -> vlie_hir_queries::ValueAliases<'db> {
        self.aliases
            .ordered()
            .into_iter()
            .map(|(place, representative)| (place.clone(), representative.clone()))
            .collect()
    }

    pub(crate) fn clear_targets(&mut self, targets: &FxHashSet<NarrowTarget<'db>>) {
        for target in targets {
            self.clear_target(target);
        }
    }

    /// Drop the facts about `target` and about every place read through it:
    /// a write to `a` changes what `a.b` reads and invalidates stored local
    /// implications referencing `a` or its members. The facts about a value
    /// that a surviving copy still holds move to that copy.
    pub(crate) fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        // A write to a local replaces its value. A write through an alias
        // changes the property of the object shared with its representative.
        let written = if target.path_len() == 0 {
            target.clone()
        } else {
            self.aliases.representative(target)
        };
        let replacements = if self.aliases.affects(&written) {
            Arc::make_mut(&mut self.aliases).detach(&written)
        } else {
            FxHashMap::default()
        };
        // A copy had no facts of its own, so no two places move to one.
        let survivor = |place: &NarrowTarget<'db>| {
            if !place.is_within(&written) {
                return Some(place.clone());
            }
            replacements
                .iter()
                .find_map(|(old, new)| place.replace_prefix(old, new.clone()))
        };
        if self
            .narrowings
            .keys()
            .any(|place| place.is_within(&written))
        {
            self.narrowings = Arc::new(
                self.narrowings
                    .iter()
                    .filter_map(|(place, facts)| Some((survivor(place)?, facts.clone())))
                    .collect(),
            );
        }
        self.move_implications(&written, survivor);
    }

    /// Move the implications of `written`, and those about it, to the place
    /// `survivor` gives, or drop them if it gives none.
    fn move_implications(
        &mut self,
        written: &NarrowTarget<'db>,
        survivor: impl Fn(&NarrowTarget<'db>) -> Option<NarrowTarget<'db>>,
    ) {
        if !self
            .implications
            .iter()
            .any(|(place, implied)| place.is_within(written) || implied.depends_on(written))
        {
            return;
        }
        self.implications = Arc::new(
            self.implications
                .iter()
                .filter_map(|(place, implied)| {
                    let place = survivor(place)?;
                    let mut implied = implied.clone();
                    implied.map_targets(&survivor);
                    (!implied.is_empty()).then_some((place, implied))
                })
                .collect(),
        );
    }

    /// Account for a write to the local `target` that a closure may make at
    /// any time. The local keeps the facts about its own value for the
    /// capture stability check, apart from the value it was a copy of. What
    /// is read through it, and what its value implies, can be stale.
    pub(crate) fn clear_dependent_targets(&mut self, target: &NarrowTarget<'db>) {
        debug_assert_eq!(target.path_len(), 0, "a closure captures a local");
        if self.aliases.is_alias(target) {
            let facts = self
                .narrowings
                .get(&self.aliases.representative(target))
                .cloned();
            Arc::make_mut(&mut self.aliases).detach_for_closure(target);
            if let Some(facts) = facts {
                Arc::make_mut(&mut self.narrowings).insert(target.clone(), facts);
            }
        }
        let read_through = |place: &NarrowTarget<'db>| place != target && place.is_within(target);
        if self.narrowings.keys().any(read_through) {
            Arc::make_mut(&mut self.narrowings).retain(|place, _| !read_through(place));
        }
        self.move_implications(target, |place| {
            (!place.is_within(target)).then(|| place.clone())
        });
    }

    /// Record a narrowing on the representative of a place.
    pub(crate) fn push_fact(&mut self, target: &NarrowTarget<'db>, fact: Narrowing<'db>) {
        let target = self.aliases.representative(target);
        let facts = Arc::make_mut(&mut self.narrowings)
            .entry(target)
            .or_default();
        if !facts.contains(&fact) {
            facts.push(fact);
        }
    }

    /// Add the implications of the value `place` holds.
    pub(crate) fn push_implications(
        &mut self,
        place: &NarrowTarget<'db>,
        mut implied: VariableImplications<'db>,
    ) {
        implied.map_targets(&|target| Some(self.aliases.representative(target)));
        Arc::make_mut(&mut self.implications)
            .entry(self.aliases.representative(place))
            .or_default()
            .extend_from(&implied);
    }

    /// Record that `target` now holds the value `source` does.
    pub(crate) fn link(
        &mut self,
        db: &'db dyn Db,
        target: &NarrowTarget<'db>,
        source: &NarrowTarget<'db>,
    ) {
        debug_assert_eq!(target.path_len(), 0, "only a local becomes a copy");
        let Some(representative) = self.aliases.new_representative(target, source) else {
            return;
        };
        Arc::make_mut(&mut self.aliases).link(target.clone(), representative);
        let moved = |place: &NarrowTarget<'db>| place.is_within(target);
        for place in ordered_places(db, self.narrowings.keys().filter(|place| moved(place))) {
            if let Some(facts) = Arc::make_mut(&mut self.narrowings).remove(&place) {
                for fact in facts {
                    self.push_fact(&place, fact);
                }
            }
        }
        for place in ordered_places(db, self.implications.keys().filter(|place| moved(place))) {
            if let Some(implied) = Arc::make_mut(&mut self.implications).remove(&place) {
                self.push_implications(&place, implied);
            }
        }
        if self
            .implications
            .values()
            .any(|implied| implied.depends_on(target))
        {
            for implied in Arc::make_mut(&mut self.implications).values_mut() {
                implied.map_targets(&|place| Some(self.aliases.representative(place)));
            }
        }
    }

    /// Add everything that holds in `other`, a later flow that ran after
    /// this one.
    pub(crate) fn overlay(&mut self, db: &'db dyn Db, other: &FlowFacts<'db>) {
        for (place, representative) in other.aliases.ordered() {
            self.link(db, place, representative);
        }
        for place in other.aliases.closure_detached() {
            Arc::make_mut(&mut self.aliases).mark_closure_detached(place.clone());
        }
        for target in ordered_places(db, other.narrowings.keys()) {
            for fact in &other.narrowings[&target] {
                self.push_fact(&target, fact.clone());
            }
        }
        for place in ordered_places(db, other.implications.keys()) {
            self.push_implications(&place, other.implications[&place].clone());
        }
    }

    /// The facts that hold on both of two paths, retaining surviving alias
    /// classes from their nearest common ancestor.
    pub(crate) fn join(
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        left: &FlowFacts<'db>,
        right: &FlowFacts<'db>,
        ancestor: Option<&FlowFacts<'db>>,
    ) -> FlowFacts<'db> {
        let same_aliases = Arc::ptr_eq(&left.aliases, &right.aliases);
        if same_aliases
            && Arc::ptr_eq(&left.narrowings, &right.narrowings)
            && Arc::ptr_eq(&left.implications, &right.implications)
        {
            return left.clone();
        }
        let aliases = if same_aliases {
            Arc::clone(&left.aliases)
        } else {
            let ancestor = ancestor.map(|facts| facts.aliases.as_ref());
            Arc::new(left.aliases.join(&right.aliases, ancestor))
        };
        let mut narrowings = FxHashMap::default();
        let mut implications = FxHashMap::default();
        let places: FxHashSet<_> = left.named_places().chain(right.named_places()).collect();
        let mut seen = FxHashSet::default();
        for place in ordered_places(db, &places) {
            let key = aliases.representative(&place);
            if !seen.insert(key.clone()) {
                continue;
            }
            let common = join::join_narrowings(
                db,
                view,
                left.narrowings_of(&place),
                right.narrowings_of(&place),
            );
            if !common.is_empty() {
                narrowings.insert(key.clone(), common);
            }
            if let (Some(left_implied), Some(right_implied)) =
                (left.implications_of(&place), right.implications_of(&place))
            {
                let joined = left.renamed_implications(left_implied, &aliases).join(
                    &right.renamed_implications(right_implied, &aliases),
                    |left, right| join::common_facts_with(db, view, left, right),
                );
                if !joined.is_empty() {
                    implications.insert(key, joined);
                }
            }
        }
        FlowFacts {
            narrowings: Arc::new(narrowings),
            aliases,
            implications: Arc::new(implications),
        }
    }

    /// Every name of a value this point knows something about.
    fn named_places(&self) -> impl Iterator<Item = NarrowTarget<'db>> + '_ {
        self.narrowings
            .keys()
            .chain(self.implications.keys())
            .flat_map(|place| self.aliases.places_for(place))
            .chain(
                self.aliases
                    .ordered()
                    .into_iter()
                    .map(|(place, _)| place.clone()),
            )
    }

    /// The facts of `implied` about every name its places have here, each
    /// under the representative that `aliases` gives the name.
    fn renamed_implications(
        &self,
        implied: &VariableImplications<'db>,
        aliases: &Aliases<'db>,
    ) -> VariableImplications<'db> {
        implied.map_facts(|facts| {
            let mut renamed = NarrowingVec::new();
            for (place, fact) in facts {
                for name in self.aliases.places_for(place) {
                    let entry = (aliases.representative(&name), fact.clone());
                    if !renamed.contains(&entry) {
                        renamed.push(entry);
                    }
                }
            }
            renamed
        })
    }
}

/// The given places in the stable order of published facts.
fn ordered_places<'a, 'db: 'a>(
    db: &'db dyn Db,
    places: impl IntoIterator<Item = &'a NarrowTarget<'db>>,
) -> Vec<NarrowTarget<'db>> {
    let mut places: Vec<_> = places.into_iter().cloned().collect();
    places.sort_by(|a, b| cmp_narrow_target(db, a, b));
    places
}
