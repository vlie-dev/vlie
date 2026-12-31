// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A fixed-width bit set that shares structure, used for dataflow states.
//!
//! A dataflow solver keeps an entry and an exit state for every block, and a
//! body has as many blocks and as many locals as it has statements, so a
//! state of one bit per local costs the body's size per block and the body's
//! size squared in all. Neighboring blocks' states differ in a few locals,
//! though. This set is a tree of 64-bit words, eight children to a node,
//! whose subtrees are shared between the sets cloned from one another and
//! whose subtree of equal bits is a single node. A clone, the empty set and
//! the full set cost one node; an insert or a removal copies the path to one
//! word; and an intersection, a union or a comparison skips every subtree
//! the two sets share or that one of them settles, so it costs the paths
//! where they differ. A subtree of an intersection or a union that holds the
//! bits of either operand's is that operand's, so a merge that changes
//! nothing keeps what the states around it share. The work those operations do is counted as
//! `flow_state_words`.
//!
//! The representation is canonical: a node whose bits are all equal is
//! always the single node for them, so two sets hold the same bits exactly
//! when their trees are equal.

use std::cell::Cell;
use std::sync::Arc;

/// Bits of a word, the tree's leaf.
const WORD_BITS: usize = 64;
/// Children of an interior node, as a power of two.
const FANOUT_SHIFT: u32 = 3;
/// Children of an interior node.
const FANOUT: usize = 1 << FANOUT_SHIFT;

thread_local! {
    /// The nodes this thread's set operations visited since the last
    /// [`take_work`].
    static WORK: Cell<u64> = const { Cell::new(0) };
}

/// Count `nodes` visited by a set operation.
fn visited(nodes: u64) {
    WORK.with(|work| work.set(work.get() + nodes));
}

/// The nodes this thread's set operations visited since the last call, which
/// a pass adds to its counter once instead of once per operation.
pub(crate) fn take_work() -> u64 {
    WORK.with(|work| work.replace(0))
}

/// One subtree: all its bits clear or all set, a word of the bottom level
/// that holds both, or an interior node that holds both.
#[derive(Clone, Debug)]
enum Node {
    Uniform(bool),
    Word(u64),
    /// The children of an interior node. A child that starts at or past the
    /// set's width is always `Uniform(false)`.
    Inner(Arc<[Node; FANOUT]>),
}

impl Node {
    /// Whether the two nodes are equal without entering either: two uniform
    /// nodes or words of equal bits, or one interior node both sets hold.
    fn shares(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Uniform(a), Self::Uniform(b)) => a == b,
            (Self::Word(a), Self::Word(b)) => a == b,
            (Self::Inner(a), Self::Inner(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// The bits a node at `level` covers: a word at level 0. Saturates at
/// `usize::MAX` if `level` exceeds the addressable bit width.
fn span(level: u32) -> usize {
    FANOUT_SHIFT
        .checked_mul(level)
        .and_then(|shift| shift.checked_add(WORD_BITS.trailing_zeros()))
        .filter(|&total| total < usize::BITS)
        .map_or(usize::MAX, |total| 1usize << total)
}

/// Where a node of a set of `len` bits stands: its level and first bit.
#[derive(Copy, Clone)]
struct Place {
    level: u32,
    start: usize,
    len: usize,
}

impl Place {
    /// The place of child `i` of an interior node here.
    fn child(self, i: usize) -> Self {
        let level = self.level - 1;
        Self {
            level,
            start: self.start.saturating_add(i.saturating_mul(span(level))),
            len: self.len,
        }
    }

    /// Whether child `i` of an interior node here holds any bit of the set.
    fn has_child(self, i: usize) -> bool {
        self.child(i).start < self.len
    }

    /// The bits of the set a word here holds.
    fn word_mask(self) -> u64 {
        match self.len - self.start {
            n if n >= WORD_BITS => u64::MAX,
            n => (1u64 << n) - 1,
        }
    }

    /// The node holding `value` in every bit here, one level down from a
    /// uniform node being split.
    fn split(self, value: bool) -> Node {
        if self.level == 0 {
            return Node::Word(if value { self.word_mask() } else { 0 });
        }
        let children = std::array::from_fn(|i| Node::Uniform(value && self.has_child(i)));
        Node::Inner(Arc::new(children))
    }

    /// `node` in canonical form: a word or an interior node whose bits are
    /// all equal becomes the uniform node for them.
    fn normalize(self, node: &mut Node) {
        let uniform = match node {
            Node::Uniform(_) => return,
            Node::Word(word) if *word == 0 => false,
            Node::Word(word) if *word == self.word_mask() => true,
            Node::Word(_) => return,
            Node::Inner(children) => {
                let Node::Uniform(first) = children[0] else {
                    return;
                };
                let all = (1..FANOUT)
                    .filter(|&i| self.has_child(i))
                    .all(|i| matches!(children[i], Node::Uniform(b) if b == first));
                if !all {
                    return;
                }
                first
            }
        };
        *node = Node::Uniform(uniform);
    }
}

/// How two sets combine.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Combine {
    Intersect,
    Union,
}

impl Combine {
    /// The bit value that settles the result whichever the other bit is:
    /// clear for an intersection, set for a union.
    fn absorbing(self) -> bool {
        self == Self::Union
    }
}

/// A fixed-capacity set of bit indices `0..len`.
#[derive(Clone)]
pub struct BitSet {
    root: Node,
    len: usize,
    /// The level of the root, the least whose node covers `len` bits.
    height: u32,
}

impl BitSet {
    /// A set of `len` bits, all clear (`∅` — the union identity).
    pub fn new_empty(len: usize) -> Self {
        Self::uniform(len, false)
    }

    /// A set of `len` bits, all set (the universe — the intersection identity).
    pub fn new_full(len: usize) -> Self {
        Self::uniform(len, len > 0)
    }

    fn uniform(len: usize, value: bool) -> Self {
        let mut height = 0;
        let mut cap = WORD_BITS;
        while cap < len {
            height += 1;
            match cap.checked_mul(FANOUT) {
                Some(next) => cap = next,
                None => break,
            }
        }
        Self {
            root: Node::Uniform(value),
            len,
            height,
        }
    }

    fn place(&self) -> Place {
        Place {
            level: self.height,
            start: 0,
            len: self.len,
        }
    }

    /// Whether bit `idx` is set. Returns `false` if `idx >= len` (`REQ-2726`).
    pub fn contains(&self, idx: usize) -> bool {
        if idx >= self.len {
            return false;
        }
        self.find(idx).0
    }

    /// The value of bit `idx`, with the nodes on the path to it.
    fn find(&self, idx: usize) -> (bool, u64) {
        let mut node = &self.root;
        let mut place = self.place();
        let mut path = 0;
        loop {
            path += 1;
            match node {
                Node::Uniform(value) => return (*value, path),
                Node::Word(word) => return ((word >> (idx - place.start)) & 1 != 0, path),
                Node::Inner(children) => {
                    let i = (idx - place.start) / span(place.level - 1);
                    place = place.child(i);
                    node = &children[i];
                }
            }
        }
    }

    /// Set bit `idx`. Out-of-range indices are a no-op (`REQ-2726`).
    pub fn insert(&mut self, idx: usize) {
        self.set(idx, true);
    }

    /// Clear bit `idx`. Out-of-range indices are a no-op (`REQ-2726`).
    pub fn remove(&mut self, idx: usize) {
        self.set(idx, false);
    }

    /// Set bit `idx` to `value`. A bit that holds it already leaves the set
    /// as it is, sharing what it shared. Out-of-range indices are a no-op.
    fn set(&mut self, idx: usize, value: bool) {
        if idx >= self.len {
            return;
        }
        let (current, path) = self.find(idx);
        if current == value {
            visited(path);
            return;
        }
        let place = self.place();
        visited(path + set_in(&mut self.root, place, idx, value));
    }

    /// Whether the two sets are equal at their roots, which sets cloned from
    /// one another and not changed since are. Sets that share no root can
    /// still hold the same bits, which [`PartialEq`] tells.
    pub fn shares(&self, other: &BitSet) -> bool {
        visited(1);
        self.len == other.len && self.root.shares(&other.root)
    }

    /// In-place intersection (`self &= other`).
    pub fn intersect_with(&mut self, other: &BitSet) {
        self.combine(other, Combine::Intersect);
    }

    /// In-place union (`self |= other`).
    pub fn union_with(&mut self, other: &BitSet) {
        self.combine(other, Combine::Union);
    }

    fn combine(&mut self, other: &BitSet, how: Combine) {
        if self.len != other.len {
            // Total fallback for mismatched widths (`REQ-2726`): operate over
            // indices in `0..self.len` without assuming matching tree heights.
            match how {
                Combine::Intersect => {
                    let to_clear: Vec<usize> =
                        self.iter_set().filter(|&i| !other.contains(i)).collect();
                    for i in to_clear {
                        self.remove(i);
                    }
                }
                Combine::Union => {
                    for i in other.iter_set() {
                        if i >= self.len {
                            break;
                        }
                        self.insert(i);
                    }
                }
            }
            return;
        }
        let place = self.place();
        visited(combine_in(&mut self.root, &other.root, place, how));
    }

    /// Iterate the indices of all set bits in ascending order.
    pub fn iter_set(&self) -> impl Iterator<Item = usize> + '_ {
        let mut out = Vec::new();
        collect_set(&self.root, self.place(), &mut out);
        out.into_iter()
    }
}

/// Set bit `idx` of the subtree `node` at `place`, which holds the other
/// value, to `value`, answering the nodes visited.
fn set_in(node: &mut Node, place: Place, idx: usize, value: bool) -> u64 {
    if let Node::Uniform(current) = *node {
        *node = place.split(current);
    }
    let visits = match node {
        Node::Word(word) => {
            let bit = 1u64 << (idx - place.start);
            if value {
                *word |= bit;
            } else {
                *word &= !bit;
            }
            1
        }
        Node::Inner(children) => {
            let i = (idx - place.start) / span(place.level - 1);
            1 + set_in(&mut Arc::make_mut(children)[i], place.child(i), idx, value)
        }
        Node::Uniform(_) => 1,
    };
    place.normalize(node);
    visits
}

/// Combine `other` into the subtree `node` at `place`, answering the nodes
/// visited. A subtree the two share, or one an absorbing or identity node
/// settles, is never entered, and a result equal to either operand shares it.
fn combine_in(node: &mut Node, other: &Node, place: Place, how: Combine) -> u64 {
    match (&*node, other) {
        (Node::Uniform(value), _) if *value == how.absorbing() => return 1,
        (_, Node::Uniform(value)) if *value != how.absorbing() => return 1,
        (Node::Uniform(_), _) | (_, Node::Uniform(_)) => {
            *node = other.clone();
            return 1;
        }
        (Node::Inner(mine), Node::Inner(theirs)) if Arc::ptr_eq(mine, theirs) => return 1,
        _ => {}
    }
    let visits = match (&mut *node, other) {
        (Node::Word(mine), Node::Word(theirs)) => {
            match how {
                Combine::Intersect => *mine &= theirs,
                Combine::Union => *mine |= theirs,
            }
            1
        }
        (Node::Inner(mine), Node::Inner(theirs)) => {
            let mut children = (**mine).clone();
            let (mut is_mine, mut is_theirs) = (true, true);
            let mut visits = 1;
            for i in (0..FANOUT).filter(|&i| place.has_child(i)) {
                visits += combine_in(&mut children[i], &theirs[i], place.child(i), how);
                is_mine &= children[i].shares(&mine[i]);
                is_theirs &= children[i].shares(&theirs[i]);
            }
            if is_mine {
                return visits;
            }
            if is_theirs {
                *node = other.clone();
                return visits;
            }
            *mine = Arc::new(children);
            visits
        }
        // The nodes of one level are words at level 0 and interior nodes
        // above it, and the uniform cases returned above.
        _ => 1,
    };
    place.normalize(node);
    visits
}

/// Whether the subtrees `a` and `b` hold the same bits, counting the nodes
/// visited into `visits`.
fn same(a: &Node, b: &Node, visits: &mut u64) -> bool {
    *visits += 1;
    match (a, b) {
        (Node::Uniform(x), Node::Uniform(y)) => x == y,
        (Node::Word(x), Node::Word(y)) => x == y,
        (Node::Inner(x), Node::Inner(y)) => {
            Arc::ptr_eq(x, y) || x.iter().zip(y.iter()).all(|(x, y)| same(x, y, visits))
        }
        _ => false,
    }
}

/// Push the set bits of the subtree `node` at `place` onto `out`.
fn collect_set(node: &Node, place: Place, out: &mut Vec<usize>) {
    match node {
        Node::Uniform(false) => {}
        Node::Uniform(true) => {
            let end = place.start.saturating_add(span(place.level)).min(place.len);
            out.extend(place.start..end);
        }
        Node::Word(word) => {
            let mut bits = *word;
            while bits != 0 {
                let b = bits.trailing_zeros() as usize;
                out.push(place.start + b);
                bits &= bits - 1;
            }
        }
        Node::Inner(children) => {
            for (i, child) in children.iter().enumerate() {
                if place.has_child(i) {
                    collect_set(child, place.child(i), out);
                }
            }
        }
    }
}

/// Exact: it compares the width and the whole canonical tree, as a derive
/// would. It is written by hand to count the nodes it visits, since a solver
/// compares states at every block visit and `flow_state_words` has to show
/// what that costs.
impl PartialEq for BitSet {
    fn eq(&self, other: &Self) -> bool {
        let mut visits = 0;
        let equal = self.len == other.len && same(&self.root, &other.root, &mut visits);
        visited(visits);
        equal
    }
}

impl Eq for BitSet {}

impl std::fmt::Debug for BitSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.iter_set()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The widths that put the root at each level and a partial word or
    /// node at the end.
    const WIDTHS: &[usize] = &[0, 1, 63, 64, 65, 511, 512, 513, 4097, 40_000];

    /// A deterministic sequence of indices below `len`.
    fn indices(len: usize, count: usize, seed: u64) -> Vec<usize> {
        let mut state = seed;
        (0..count)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) as usize % len
            })
            .collect()
    }

    #[test]
    fn an_operation_that_changes_nothing_keeps_what_is_shared() {
        for &len in WIDTHS.iter().filter(|&&len| len > 1) {
            let mut small = BitSet::new_empty(len);
            small.insert(0);
            let mut large = small.clone();
            large.insert(len - 1);
            for (a, b) in [(&small, &large), (&large, &small)] {
                let mut union = a.clone();
                union.union_with(b);
                assert!(union.shares(&large), "union at {len}");
                let mut meet = a.clone();
                meet.intersect_with(b);
                assert!(meet.shares(&small), "intersection at {len}");
            }
            assert!(!small.shares(&large), "different sets at {len}");
            let mut unchanged = small.clone();
            unchanged.insert(0);
            unchanged.remove(len - 1);
            assert!(
                unchanged.shares(&small),
                "setting a bit to its value at {len}"
            );
        }
    }

    #[test]
    fn a_set_holds_the_bits_a_reference_set_holds_through_every_operation() {
        for &len in WIDTHS.iter().filter(|&&len| len > 0) {
            let mut set = BitSet::new_empty(len);
            let mut other = BitSet::new_full(len);
            let mut reference = vec![false; len];
            let mut reference_other = vec![true; len];
            for (step, idx) in indices(len, 400, len as u64).into_iter().enumerate() {
                match step % 5 {
                    0 | 1 => {
                        set.insert(idx);
                        reference[idx] = true;
                    }
                    2 => {
                        other.remove(idx);
                        reference_other[idx] = false;
                    }
                    3 => {
                        let mut joined = set.clone();
                        joined.union_with(&other);
                        let expected: Vec<bool> = reference
                            .iter()
                            .zip(&reference_other)
                            .map(|(a, b)| *a || *b)
                            .collect();
                        assert_eq!(joined.iter_set().collect::<Vec<_>>(), set_bits(&expected));
                    }
                    _ => {
                        set.intersect_with(&other);
                        for (a, b) in reference.iter_mut().zip(&reference_other) {
                            *a = *a && *b;
                        }
                    }
                }
                assert_eq!(
                    set.contains(idx),
                    reference[idx],
                    "width {len}, step {step}"
                );
            }
            assert_eq!(set.iter_set().collect::<Vec<_>>(), set_bits(&reference));
            assert_eq!(
                other.iter_set().collect::<Vec<_>>(),
                set_bits(&reference_other)
            );
        }
    }

    fn set_bits(bits: &[bool]) -> Vec<usize> {
        bits.iter()
            .enumerate()
            .filter_map(|(i, b)| b.then_some(i))
            .collect()
    }

    #[test]
    fn sets_of_the_same_bits_are_equal_however_they_were_built() {
        for &len in WIDTHS {
            let mut filled = BitSet::new_empty(len);
            for idx in 0..len {
                filled.insert(idx);
            }
            assert_eq!(filled, BitSet::new_full(len), "width {len}");
            let mut emptied = BitSet::new_full(len);
            for idx in (0..len).rev() {
                emptied.remove(idx);
            }
            assert_eq!(emptied, BitSet::new_empty(len), "width {len}");
            if len > 1 {
                let mut one = BitSet::new_full(len);
                one.remove(len - 1);
                let mut two = BitSet::new_empty(len);
                for idx in 0..len - 1 {
                    two.insert(idx);
                }
                assert_eq!(one, two, "width {len}");
                assert_ne!(one, BitSet::new_full(len), "width {len}");
            }
        }
    }

    #[test]
    fn sets_that_differ_in_one_bit_or_in_width_are_unequal() {
        for &len in WIDTHS.iter().filter(|&&len| len > 0) {
            let mut base = BitSet::new_empty(len);
            for idx in indices(len, 64, 11) {
                base.insert(idx);
            }
            for idx in indices(len, 200, 13).into_iter().chain([0, len - 1]) {
                let mut flipped = base.clone();
                flipped.set(idx, !base.contains(idx));
                assert_ne!(flipped, base, "width {len}, bit {idx}");
                flipped.set(idx, base.contains(idx));
                assert_eq!(flipped, base, "width {len}, bit {idx}");
            }
            assert_ne!(BitSet::new_empty(len), BitSet::new_empty(len + 1));
            assert_ne!(BitSet::new_full(len), BitSet::new_full(len + 1));
        }
    }

    #[test]
    fn combining_sets_cloned_from_one_another_visits_only_where_they_differ() {
        let len = 1 << 20;
        let mut base = BitSet::new_empty(len);
        for idx in indices(len, 64, 7) {
            base.insert(idx);
        }
        let mut left = base.clone();
        let mut right = base.clone();
        left.insert(5);
        right.insert(len - 5);
        take_work();
        left.intersect_with(&right);
        let depth = u64::from(base.height) + 1;
        assert!(take_work() <= 4 * depth * FANOUT as u64);
        assert!(!left.contains(5) && !left.contains(len - 5));
    }

    #[test]
    fn a_set_with_no_bits_is_the_same_empty_or_full() {
        assert_eq!(BitSet::new_empty(0), BitSet::new_full(0));
        assert_eq!(BitSet::new_full(0).iter_set().count(), 0);
    }
}
