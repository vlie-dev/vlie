// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scope tree indexed by name, so a lookup reads the declarations of one
//! name instead of walking every scope between a use and the body's root.
//!
//! A Java block opens a scope at each local variable declaration (JLS 6.3),
//! so the scope tree of a body with `n` locals in a row is `n` scopes deep,
//! and a walk from each use to the root costs the body's size per use. The
//! index numbers the scopes in one depth-first walk, which makes each scope
//! an interval that holds exactly the intervals of the scopes it encloses,
//! and keeps, per name, the scopes declaring it in walk order. The nearest
//! scope declaring a name around a use is then found by a binary search over
//! that name's declarations alone, whatever the depth.

use la_arena::{Arena, RawIdx};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;

use crate::scopes::{ScopeData, ScopeIdx, ScopeKind};
use crate::{Binding, BindingId};

/// A scope's place in the depth-first walk: its own position and the
/// position of the last scope it encloses, so it encloses exactly the
/// scopes whose position falls between the two.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Span {
    first: u32,
    last: u32,
}

impl Span {
    /// Whether the scope this span numbers is the scope `inner` numbers or
    /// encloses it.
    fn holds(self, inner: Span) -> bool {
        self.first <= inner.first && inner.last <= self.last
    }
}

/// One scope among those a [`Nested`] list holds, with its payload.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Entry<T> {
    span: Span,
    item: T,
    /// The nearest entry of the same list whose scope encloses this one's.
    outer: Option<u32>,
}

/// Scopes in walk order, each linked to the nearest one of the list that
/// encloses it. Any two spans of a tree's walk either nest or are apart, so
/// the links form a forest that mirrors the scope tree restricted to the
/// list's scopes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Nested<T> {
    entries: Box<[Entry<T>]>,
    /// The active innermost entry at each change of the declaration stack.
    /// A single declaration needs only its interval.
    changes: Box<[(u32, Option<u32>)]>,
}

impl<T: Copy> Nested<T> {
    /// The list of `sorted`, whose spans come in walk order.
    fn from_sorted(sorted: Vec<(Span, T)>) -> Self {
        let mut open: Vec<u32> = Vec::new();
        let mut entries: Vec<Entry<T>> = Vec::with_capacity(sorted.len());
        let mut changes = Vec::new();
        let multiple = sorted.len() > 1;
        for (position, (span, item)) in sorted.into_iter().enumerate() {
            while let Some(&top) = open.last() {
                let prior = &entries[top as usize];
                if prior.span.holds(span) {
                    break;
                }
                open.pop();
                // The next entry starts later, so this successor fits.
                changes.push((prior.span.last + 1, prior.outer));
            }
            entries.push(Entry {
                span,
                item,
                outer: open.last().copied(),
            });
            // At most one entry per scope, so the arena's u32 bound applies.
            let index = position as u32;
            open.push(index);
            if multiple {
                changes.push((span.first, Some(index)));
            }
        }
        if multiple {
            for index in open.into_iter().rev() {
                let entry = &entries[index as usize];
                if let Some(after) = entry.span.last.checked_add(1) {
                    changes.push((after, entry.outer));
                }
            }
        }
        Self {
            entries: entries.into_boxed_slice(),
            changes: changes.into_boxed_slice(),
        }
    }

    /// The last change at or before the use already excludes every closed
    /// sibling, including an entire chain that ended at the same position.
    /// Each step outward is counted with the positions the search inspects.
    fn enclosing(&self, at: Span) -> impl Iterator<Item = T> + '_ {
        let mut probes = 0;
        let mut current = match self.entries.as_ref() {
            [] => None,
            [only] => {
                probes = 1;
                only.span.holds(at).then_some(0)
            }
            _ => {
                let end = self.changes.partition_point(|(pos, _)| {
                    probes += 1;
                    *pos <= at.first
                });
                self.changes[..end].last().and_then(|&(_, active)| active)
            }
        };
        crate::counters::SCOPE_PROBES.add(probes);
        std::iter::from_fn(move || {
            let entry = &self.entries[current? as usize];
            crate::counters::SCOPE_PROBES.incr();
            current = entry.outer;
            Some(entry.item)
        })
    }
}

/// A scope declaring a name, with the binding of the name it declares last.
type Declaration<'db> = (ScopeIdx<'db>, BindingId<'db>);

/// The scope tree of one body indexed for lookup by name, built with the
/// tree and kept beside it in [`crate::BodyScopes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScopeIndex<'db> {
    /// Each scope's span, by its arena index.
    spans: Box<[Span]>,
    /// For each binding name, the scopes that declare it, each with the one
    /// of its bindings of the name it declares last.
    names: FxHashMap<SmolStr, Nested<Declaration<'db>>>,
    /// The scopes of lambda bodies.
    lambdas: Nested<ScopeIdx<'db>>,
    /// The scopes that open a block of their own: all but the pattern
    /// scopes and the rest of a block after a declaration.
    blocks: Nested<ScopeIdx<'db>>,
}

impl<'db> ScopeIndex<'db> {
    /// Index `scopes`, whose bindings `bindings` holds.
    pub(crate) fn new(scopes: &Arena<ScopeData<'db>>, bindings: &Arena<Binding<'db>>) -> Self {
        let walk = walk_order(scopes);
        let mut names: FxHashMap<SmolStr, Vec<(Span, Declaration<'db>)>> = FxHashMap::default();
        let mut lambdas = Vec::new();
        let mut blocks = Vec::new();
        for &scope in &walk.order {
            let data = &scopes[scope];
            let span = walk.spans[index_of(scope)];
            let mut declared = FxHashSet::default();
            // The binding declared last shadows an earlier one of its name
            // in the same scope, as a redeclaration in a Kotlin block does.
            for &binding in data.bindings.iter().rev() {
                // A scope's bindings are allocated in the body's own arena.
                let name = &bindings[binding].name;
                if data.bindings.len() > 1 && !declared.insert(name) {
                    continue;
                }
                names
                    .entry(name.clone())
                    .or_default()
                    .push((span, (scope, binding)));
            }
            if data.kind == ScopeKind::Lambda {
                lambdas.push((span, scope));
            }
            if !data.declaration_continuation
                && !matches!(data.kind, ScopeKind::Pattern | ScopeKind::Declaration)
            {
                blocks.push((span, scope));
            }
        }
        Self {
            spans: walk.spans.into_boxed_slice(),
            names: names
                .into_iter()
                .map(|(name, declarations)| (name, Nested::from_sorted(declarations)))
                .collect(),
            lambdas: Nested::from_sorted(lambdas),
            blocks: Nested::from_sorted(blocks),
        }
    }

    /// The scopes that are `scope` or enclose it and declare `name`, nearest
    /// first, each with the binding of the name it declares last. The index must
    /// come from this body.
    pub(crate) fn bindings_named(
        &self,
        scope: ScopeIdx<'db>,
        name: &str,
    ) -> impl Iterator<Item = (ScopeIdx<'db>, BindingId<'db>)> + '_ {
        let span = self.spans.get(index_of(scope)).copied();
        span.zip(self.names.get(name))
            .into_iter()
            .flat_map(|(span, declarations)| declarations.enclosing(span))
    }

    /// The lambda scopes that are `scope` or enclose it, nearest first. The
    /// index must come from this body.
    pub(crate) fn lambda_scopes(
        &self,
        scope: ScopeIdx<'db>,
    ) -> impl Iterator<Item = ScopeIdx<'db>> + '_ {
        self.enclosing_in(&self.lambdas, scope)
    }

    /// The nearest scope that is `scope` or encloses it and opens a block of
    /// its own. The index must come from this body.
    pub(crate) fn block_scope(&self, scope: ScopeIdx<'db>) -> Option<ScopeIdx<'db>> {
        self.enclosing_in(&self.blocks, scope).next()
    }

    /// The scopes of `list` that are `scope` or enclose it, nearest first.
    fn enclosing_in<'a>(
        &'a self,
        list: &'a Nested<ScopeIdx<'db>>,
        scope: ScopeIdx<'db>,
    ) -> impl Iterator<Item = ScopeIdx<'db>> + 'a {
        self.spans
            .get(index_of(scope))
            .copied()
            .into_iter()
            .flat_map(|span| list.enclosing(span))
    }

    /// Whether `outer` is `scope` or encloses it.
    pub(crate) fn encloses(&self, outer: ScopeIdx<'db>, scope: ScopeIdx<'db>) -> bool {
        match (
            self.spans.get(index_of(outer)),
            self.spans.get(index_of(scope)),
        ) {
            (Some(outer), Some(scope)) => outer.holds(*scope),
            _ => false,
        }
    }
}

/// A scope's arena index as a position in a per-scope table.
fn index_of(scope: ScopeIdx<'_>) -> usize {
    u32::from(scope.into_raw()) as usize
}

/// The scope at arena position `index`.
fn scope_at<'db>(index: usize) -> ScopeIdx<'db> {
    // Positions come from enumerating the arena, whose length fits `u32`.
    ScopeIdx::from_raw(RawIdx::from(index as u32))
}

/// The depth-first walk of a scope tree: the scopes in walk order and each
/// scope's span.
struct Walk<'db> {
    order: Vec<ScopeIdx<'db>>,
    spans: Vec<Span>,
}

/// Walk `scopes` depth first from each scope without a parent, with an
/// explicit stack, since a body's scope tree is as deep as its source is
/// long. A scope that no walk reaches, which only a parent cycle leaves,
/// starts a walk of its own, so every scope gets a span.
fn walk_order<'db>(scopes: &Arena<ScopeData<'db>>) -> Walk<'db> {
    let count = scopes.len();
    let mut children: Vec<SmallVec<[u32; 2]>> = vec![SmallVec::new(); count];
    let mut starts = Vec::new();
    for (scope, data) in scopes.iter() {
        match data.parent.map(index_of).filter(|&parent| parent < count) {
            Some(parent) => children[parent].push(u32::from(scope.into_raw())),
            None => starts.push(index_of(scope)),
        }
    }
    starts.extend(0..count);

    enum Step {
        Enter(usize),
        Leave(usize),
    }
    let mut spans = vec![Span { first: 0, last: 0 }; count];
    let mut visited = vec![false; count];
    let mut order = Vec::with_capacity(count);
    let mut stack = Vec::new();
    for start in starts {
        stack.push(Step::Enter(start));
        while let Some(step) = stack.pop() {
            match step {
                Step::Enter(scope) => {
                    if visited[scope] {
                        continue;
                    }
                    visited[scope] = true;
                    // At most `count` scopes are numbered, which fits `u32`.
                    spans[scope].first = order.len() as u32;
                    order.push(scope_at(scope));
                    stack.push(Step::Leave(scope));
                    stack.extend(
                        children[scope]
                            .iter()
                            .rev()
                            .map(|&child| Step::Enter(child as usize)),
                    );
                }
                Step::Leave(scope) => {
                    spans[scope].last = (order.len() - 1) as u32;
                }
            }
        }
    }
    Walk { order, spans }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scopes::ScopeKind;

    fn scope<'db>(parent: Option<ScopeIdx<'db>>, bindings: &[BindingId<'db>]) -> ScopeData<'db> {
        ScopeData {
            parent,
            kind: ScopeKind::Block,
            bindings: bindings.iter().copied().collect(),
            introduced_by: None,
            declaration_continuation: false,
        }
    }

    fn binding<'db>(bindings: &mut Arena<Binding<'db>>, name: &str) -> BindingId<'db> {
        bindings.alloc(Binding {
            name: SmolStr::new(name),
            is_mutable: false,
            annotations: Box::new([]),
        })
    }

    /// A use finds the nearest declaration of its name around it, and only
    /// those: a sibling's declaration is never in scope (JLS 6.3).
    #[test]
    fn nearest_enclosing_declaration_wins_and_siblings_are_apart() {
        let mut bindings = Arena::new();
        let outer_x = binding(&mut bindings, "x");
        let inner_x = binding(&mut bindings, "x");
        let sibling_y = binding(&mut bindings, "y");
        let mut scopes = Arena::new();
        let root = scopes.alloc(scope(None, &[outer_x]));
        let left = scopes.alloc(scope(Some(root), &[sibling_y]));
        let right = scopes.alloc(scope(Some(root), &[inner_x]));
        let deep = scopes.alloc(scope(Some(right), &[]));
        let index = ScopeIndex::new(&scopes, &bindings);

        let found = |at, name| -> Vec<BindingId<'_>> {
            index.bindings_named(at, name).map(|(_, b)| b).collect()
        };
        assert_eq!(found(deep, "x"), [inner_x, outer_x]);
        assert_eq!(found(left, "x"), [outer_x]);
        assert_eq!(found(deep, "y"), []);
        assert_eq!(found(left, "y"), [sibling_y]);
        assert_eq!(found(root, "z"), []);
    }

    /// The last of two same-named bindings of one scope is the one found.
    #[test]
    fn later_binding_of_one_scope_shadows_an_earlier_one() {
        let mut bindings = Arena::new();
        let first = binding(&mut bindings, "it");
        let second = binding(&mut bindings, "it");
        let mut scopes = Arena::new();
        let root = scopes.alloc(scope(None, &[first, second]));
        let index = ScopeIndex::new(&scopes, &bindings);
        let found: Vec<_> = index.bindings_named(root, "it").collect();
        assert_eq!(found, [(root, second)]);
    }

    /// A child allocated before the parent it was moved under, as lowering
    /// does for a switch group's locals, is still found inside that parent.
    #[test]
    fn reparented_scope_is_enclosed_by_its_new_parent() {
        let mut bindings = Arena::new();
        let a = binding(&mut bindings, "a");
        let mut scopes = Arena::new();
        let root = scopes.alloc(scope(None, &[]));
        let child = scopes.alloc(scope(Some(root), &[]));
        let parent = scopes.alloc(scope(Some(root), &[a]));
        scopes[child].parent = Some(parent);
        let index = ScopeIndex::new(&scopes, &bindings);
        assert!(index.encloses(parent, child));
        assert!(!index.encloses(child, parent));
        assert_eq!(
            index.bindings_named(child, "a").collect::<Vec<_>>(),
            [(parent, a)]
        );
    }

    /// A chain of declarations as deep as a long Java block finds every
    /// name, and a name declared after a use's scope is not in scope there.
    #[test]
    fn deep_declaration_chain_resolves_every_name() {
        const DEPTH: usize = 10_000;
        let mut bindings = Arena::new();
        let mut scopes = Arena::new();
        let mut parent = scopes.alloc(scope(None, &[]));
        let mut chain = Vec::new();
        for i in 0..DEPTH {
            let b = binding(&mut bindings, &format!("x{i}"));
            parent = scopes.alloc(scope(Some(parent), &[b]));
            chain.push((parent, b));
        }
        let index = ScopeIndex::new(&scopes, &bindings);
        let (deepest, _) = chain[DEPTH - 1];
        for (i, &(declaring, b)) in chain.iter().enumerate() {
            let name = format!("x{i}");
            assert_eq!(
                index.bindings_named(deepest, &name).collect::<Vec<_>>(),
                [(declaring, b)],
                "name: {name}"
            );
        }
        let (middle, _) = chain[DEPTH / 2];
        let later = format!("x{}", DEPTH / 2 + 1);
        assert_eq!(index.bindings_named(middle, &later).count(), 0);
    }

    /// A raw index is meaningful only with its own body's arena (REQ-9107).
    #[test]
    fn overlapping_indices_are_relative_to_their_own_tree() {
        let mut bindings = Arena::new();
        let a = binding(&mut bindings, "a");
        let b = binding(&mut bindings, "b");
        let mut left = Arena::new();
        let mut right = Arena::new();
        let l = left.alloc(scope(None, &[a]));
        let r = right.alloc(scope(None, &[b]));
        assert_eq!(l, r);
        let left = ScopeIndex::new(&left, &bindings);
        let right = ScopeIndex::new(&right, &bindings);
        assert_eq!(left.bindings_named(l, "a").next(), Some((l, a)));
        assert_eq!(right.bindings_named(r, "b").next(), Some((r, b)));
        assert_eq!(right.bindings_named(r, "a").next(), None);
    }

    #[test]
    fn out_of_bounds_scope_finds_nothing() {
        let mut bindings = Arena::new();
        let a = binding(&mut bindings, "a");
        let mut scopes = Arena::new();
        scopes.alloc(scope(None, &[a]));
        let index = ScopeIndex::new(&scopes, &bindings);
        let foreign = scope_at(7);
        assert_eq!(index.bindings_named(foreign, "a").count(), 0);
        assert_eq!(index.lambda_scopes(foreign).count(), 0);
        assert_eq!(index.block_scope(foreign), None);
    }

    /// The lambdas around a scope are found past any chain of declarations
    /// between them, nearest first, and the nearest block past the pattern
    /// and declaration scopes inside it.
    #[test]
    fn lambdas_and_blocks_are_found_past_the_scopes_between() {
        const DEPTH: usize = 1_000;
        let bindings = Arena::new();
        let mut scopes = Arena::new();
        let kinded = |parent, kind| ScopeData {
            kind,
            ..scope(Some(parent), &[])
        };
        let root = scopes.alloc(scope(None, &[]));
        let outer = scopes.alloc(kinded(root, ScopeKind::Lambda));
        let mut parent = outer;
        for _ in 0..DEPTH {
            parent = scopes.alloc(kinded(parent, ScopeKind::Declaration));
        }
        let inner = scopes.alloc(kinded(parent, ScopeKind::Lambda));
        let block = scopes.alloc(kinded(inner, ScopeKind::Block));
        let continuation = scopes.alloc(ScopeData {
            declaration_continuation: true,
            ..kinded(block, ScopeKind::Block)
        });
        let mut deepest = continuation;
        for _ in 0..DEPTH {
            deepest = scopes.alloc(kinded(deepest, ScopeKind::Pattern));
        }
        let index = ScopeIndex::new(&scopes, &bindings);
        assert_eq!(
            index.lambda_scopes(deepest).collect::<Vec<_>>(),
            [inner, outer]
        );
        assert_eq!(index.lambda_scopes(parent).collect::<Vec<_>>(), [outer]);
        assert_eq!(index.lambda_scopes(root).count(), 0);
        assert_eq!(index.block_scope(deepest), Some(block));
        assert_eq!(index.block_scope(continuation), Some(block));
        assert_eq!(index.block_scope(parent), Some(outer));
    }
}
