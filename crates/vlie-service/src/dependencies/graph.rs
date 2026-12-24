// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The strongly connected components of a directed graph, with a
//! fingerprint of all each one reaches. The pass over the graph visits each
//! node and each edge a fixed number of times and sorts nothing.

use rustc_hash::FxHashSet;
use xxhash_rust::xxh3::{Xxh3, xxh3_64_with_seed};

/// The most edges [`Condensation::reaches_all`] follows for one question.
/// The components a file's own names lead to are among the first it meets,
/// and one question must not cost a walk over the workspace.
const REACH_LIMIT: usize = 1 << 14;

/// A graph's strongly connected components. They are numbered so that a
/// component leads only to ones with lower numbers.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Condensation {
    /// The component of each node.
    component: Vec<u32>,
    /// Each component's fingerprint, of all it reaches.
    fingerprints: Vec<u64>,
    /// The other components each one leads to, each once.
    leads_to: Vec<Box<[u32]>>,
}

/// A fingerprint of several hashes that is the same in any order, so what
/// it joins needs no sort. Equal hashes at two places count twice.
#[derive(Default)]
pub(super) struct Unordered {
    count: u64,
    sum: u64,
}

impl Unordered {
    pub(super) fn add(&mut self, hash: u64) {
        self.count += 1;
        self.sum = self
            .sum
            .wrapping_add(xxh3_64_with_seed(&hash.to_le_bytes(), 1));
    }

    pub(super) fn update(&self, hasher: &mut Xxh3) {
        hasher.update(&self.count.to_le_bytes());
        hasher.update(&self.sum.to_le_bytes());
    }
}

impl Condensation {
    /// Condense the graph of `successors`, whose nodes have the hashes
    /// `own`, by Tarjan's algorithm. A component's fingerprint joins its
    /// nodes' hashes with the fingerprints of the components it leads to.
    /// The walk keeps its path on the heap, since a workspace sets its
    /// depth.
    pub(super) fn of(successors: &[Vec<u32>], own: &[u64]) -> Self {
        const UNSEEN: u32 = 0;
        const OPEN: u32 = u32::MAX;
        let mut out = Condensation {
            component: vec![OPEN; successors.len()],
            ..Condensation::default()
        };
        let mut order = vec![UNSEEN; successors.len()];
        let mut low = order.clone();
        let mut next = UNSEEN;
        let mut open: Vec<u32> = Vec::new();
        let mut path: Vec<(u32, usize)> = Vec::new();
        // The last component found to lead to each one, which keeps
        // `leads_to` free of repeats without a sort.
        let mut led_from: Vec<u32> = Vec::new();
        for start in 0..successors.len() as u32 {
            if order[start as usize] != UNSEEN {
                continue;
            }
            path.push((start, 0));
            while let Some((node, at)) = path.pop() {
                let n = node as usize;
                if at == 0 {
                    next += 1;
                    order[n] = next;
                    low[n] = next;
                    open.push(node);
                } else {
                    // The successor before this one has been walked.
                    let walked = successors[n][at - 1] as usize;
                    if out.component[walked] == OPEN {
                        low[n] = low[n].min(low[walked]);
                    }
                }
                if let Some(&successor) = successors[n].get(at) {
                    path.push((node, at + 1));
                    if order[successor as usize] == UNSEEN {
                        path.push((successor, 0));
                    }
                    continue;
                }
                if low[n] == order[n] {
                    // `node` was the first of its component, whose nodes all
                    // follow it on the open stack.
                    let first = open.iter().rposition(|&m| m == node).unwrap_or(0);
                    out.close(&open[first..], successors, own, &mut led_from);
                    open.truncate(first);
                }
            }
        }
        out
    }

    /// Add the component of `members`, whose other successors all have
    /// theirs.
    fn close(
        &mut self,
        members: &[u32],
        successors: &[Vec<u32>],
        own: &[u64],
        led_from: &mut Vec<u32>,
    ) {
        let id = self.fingerprints.len() as u32;
        for &member in members {
            self.component[member as usize] = id;
        }
        led_from.push(id);
        let mut hashes = Unordered::default();
        let mut reached = Unordered::default();
        let mut leads_to = Vec::new();
        for &member in members {
            hashes.add(own[member as usize]);
            for &successor in &successors[member as usize] {
                let to = self.component[successor as usize];
                if std::mem::replace(&mut led_from[to as usize], id) != id {
                    leads_to.push(to);
                    reached.add(self.fingerprints[to as usize]);
                }
            }
        }
        let mut hasher = Xxh3::new();
        hashes.update(&mut hasher);
        reached.update(&mut hasher);
        self.fingerprints.push(hasher.digest());
        self.leads_to.push(leads_to.into());
    }

    /// The fingerprint of all `node` reaches, itself included.
    pub(super) fn fingerprint(&self, node: u32) -> u64 {
        self.fingerprints[self.component[node as usize] as usize]
    }

    /// Whether each component is reached from one of `nodes`.
    pub(super) fn reach(&self, nodes: &[u32]) -> Vec<bool> {
        let mut reached = vec![false; self.fingerprints.len()];
        let mut queue: Vec<u32> = nodes.iter().map(|&n| self.component[n as usize]).collect();
        while let Some(component) = queue.pop() {
            if !std::mem::replace(&mut reached[component as usize], true) {
                queue.extend(&self.leads_to[component as usize]);
            }
        }
        reached
    }

    /// Whether every node of `targets` is reached from one of `starts` or is
    /// in a component `already` holds. The walk goes nearest first and
    /// answers no once it has followed [`REACH_LIMIT`] edges.
    pub(super) fn reaches_all(
        &self,
        starts: impl IntoIterator<Item = u32>,
        targets: impl IntoIterator<Item = u32>,
        already: &[bool],
    ) -> bool {
        let mut missing: FxHashSet<u32> = targets
            .into_iter()
            .map(|n| self.component[n as usize])
            .filter(|&c| !already[c as usize])
            .collect();
        // A component below every missing one leads to none of them.
        let Some(&lowest) = missing.iter().min() else {
            return true;
        };
        let mut seen: FxHashSet<u32> = FxHashSet::default();
        let mut queue: Vec<u32> = Vec::new();
        for start in starts {
            let component = self.component[start as usize];
            if component >= lowest && seen.insert(component) {
                missing.remove(&component);
                queue.push(component);
            }
        }
        let (mut at, mut followed) = (0, 0);
        while !missing.is_empty() {
            let Some(&component) = queue.get(at) else {
                return false;
            };
            at += 1;
            for &next in &self.leads_to[component as usize] {
                followed += 1;
                if followed > REACH_LIMIT {
                    return false;
                }
                if next >= lowest && seen.insert(next) {
                    missing.remove(&next);
                    queue.push(next);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(edges: &[&[u32]]) -> Vec<Vec<u32>> {
        edges.iter().map(|&e| e.into()).collect()
    }

    fn mixed() -> Vec<Vec<u32>> {
        graph(&[
            &[1, 2],
            &[3],
            &[3, 2, 3],
            &[4],
            &[5, 1],
            &[],
            &[0, 7],
            &[6, 8],
            &[8],
            &[],
        ])
    }

    /// Every node each node reaches, itself included, by a walk of its own.
    fn reach(successors: &[Vec<u32>], from: u32) -> Vec<u32> {
        let mut seen = vec![from];
        let mut at = 0;
        while let Some(&node) = seen.get(at) {
            for &next in &successors[node as usize] {
                if !seen.contains(&next) {
                    seen.push(next);
                }
            }
            at += 1;
        }
        seen
    }

    /// Changing one node's hash changes the fingerprints of exactly the
    /// nodes that reach it, through cycles, shared successors and self
    /// edges.
    #[test]
    fn a_fingerprint_follows_exactly_what_a_node_reaches() {
        let successors = mixed();
        let own: Vec<u64> = (100..110).collect();
        let before = Condensation::of(&successors, &own);
        for changed in 0..successors.len() {
            let mut own = own.clone();
            own[changed] = 7;
            let after = Condensation::of(&successors, &own);
            for node in 0..successors.len() as u32 {
                assert_eq!(
                    before.fingerprint(node) != after.fingerprint(node),
                    reach(&successors, node).contains(&(changed as u32)),
                    "node {node} after a change to {changed}"
                );
            }
        }
    }

    /// A fingerprint doesn't follow the order the edges and nodes come in,
    /// which a file's number in the workspace decides.
    #[test]
    fn a_fingerprint_is_the_same_in_any_order() {
        let forward = Condensation::of(&graph(&[&[1, 2, 3], &[0], &[], &[]]), &[1, 2, 3, 4]);
        let renumbered = Condensation::of(&graph(&[&[], &[3], &[], &[2, 0, 1]]), &[4, 2, 3, 1]);
        assert_eq!(forward.fingerprint(0), renumbered.fingerprint(3));
    }

    #[test]
    fn reaching_agrees_with_a_walk_from_each_node() {
        let successors = mixed();
        let condensed = Condensation::of(&successors, &[0; 10]);
        let none = vec![false; condensed.fingerprints.len()];
        for from in 0..10 {
            let reached = reach(&successors, from);
            let shared = condensed.reach(&[from]);
            for to in 0..10 {
                let expected = reached.contains(&to);
                assert_eq!(condensed.reaches_all([from], [to], &none), expected);
                assert!(!expected || condensed.reaches_all([], [to], &shared));
                assert_eq!(shared[condensed.component[to as usize] as usize], expected);
            }
        }
    }

    /// A supertype chain as long as a workspace can hold is walked on the
    /// heap (REQ-9889), and a question about its far end gives up instead of
    /// walking all of it.
    #[test]
    fn a_deep_chain_uses_no_stack_and_no_unbounded_walk() {
        const DEPTH: u32 = 200_000;
        let successors: Vec<Vec<u32>> = (1..=DEPTH)
            .map(|next| (next < DEPTH).then_some(next).into_iter().collect())
            .collect();
        let mut own = vec![1; successors.len()];
        let before = Condensation::of(&successors, &own);
        own[DEPTH as usize - 1] = 2;
        let after = Condensation::of(&successors, &own);
        assert_ne!(after.fingerprint(0), before.fingerprint(0));
        let none = vec![false; after.fingerprints.len()];
        assert!(after.reaches_all([0], [1000], &none));
        assert!(!after.reaches_all([0], [DEPTH - 1], &none));
    }

    /// Repeated edges between two components are kept once, so the
    /// condensation is never larger than the graph.
    #[test]
    fn a_condensation_keeps_each_edge_once() {
        const HALF: u32 = 500;
        // Two cycles, and an edge from each node of one to each of the other.
        let successors: Vec<Vec<u32>> = (0..2 * HALF)
            .map(|n| {
                if n < HALF {
                    std::iter::once((n + 1) % HALF)
                        .chain(HALF..2 * HALF)
                        .collect()
                } else {
                    vec![HALF + (n + 1) % HALF]
                }
            })
            .collect();
        let condensed = Condensation::of(&successors, &vec![0; 2 * HALF as usize]);
        assert_eq!(condensed.leads_to, [Box::from([]), Box::from([0])]);
    }
}
