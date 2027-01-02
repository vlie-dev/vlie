// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The strongly connected components of a directed graph, with a
//! fingerprint of all each one reaches. The pass over the graph visits each
//! node and each edge a fixed number of times and sorts nothing.

use rustc_hash::FxHashSet;
use xxhash_rust::xxh3::{Xxh3, xxh3_64_with_seed};

/// Count the dependency graph work done on the current thread.
#[cfg(feature = "test-utils")]
pub mod work_probe {
    use std::cell::RefCell;

    /// Actual graph construction, traversal, and fingerprint lookup work.
    #[derive(Debug, Default, PartialEq, Eq)]
    pub struct Work {
        /// Executions of the workspace declaration graph query.
        pub builds: usize,
        /// Visits to nodes while building or walking components.
        pub nodes: usize,
        /// Visits to edges while building or walking components.
        pub edges: usize,
        /// Direct fingerprint lookups.
        pub lookups: usize,
    }

    thread_local! {
        static WORK: RefCell<Work> = RefCell::new(Work::default());
    }

    pub(in crate::dependencies) fn record(f: impl FnOnce(&mut Work)) {
        WORK.with(|work| f(&mut work.borrow_mut()));
    }

    /// Take the counts and start a fresh record on this thread.
    pub fn take() -> Work {
        WORK.with(|work| std::mem::take(&mut *work.borrow_mut()))
    }
}

/// The most edges [`Condensation::reaches_all`] follows for one question.
/// The components a file's own names lead to are among the first it meets,
/// and one question must not cost a walk over the workspace.
const REACH_LIMIT: usize = 1 << 14;

/// A graph's strongly connected components. They are numbered so that a
/// component leads only to ones with lower numbers.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Condensation {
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
    pub fn of(successors: &[Vec<u32>], own: &[u64]) -> Self {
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
                #[cfg(feature = "test-utils")]
                work_probe::record(|work| work.nodes += 1);
                if at == 0 {
                    next += 1;
                    order[n] = next;
                    low[n] = next;
                    open.push(node);
                } else {
                    // The successor before this one has been walked.
                    #[cfg(feature = "test-utils")]
                    work_probe::record(|work| work.edges += 1);
                    let walked = successors[n][at - 1] as usize;
                    if out.component[walked] == OPEN {
                        low[n] = low[n].min(low[walked]);
                    }
                }
                if let Some(&successor) = successors[n].get(at) {
                    #[cfg(feature = "test-utils")]
                    work_probe::record(|work| work.edges += 1);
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
                    #[cfg(feature = "test-utils")]
                    work_probe::record(|work| work.nodes += open.len() - first);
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
            #[cfg(feature = "test-utils")]
            work_probe::record(|work| work.nodes += 1);
            self.component[member as usize] = id;
        }
        led_from.push(id);
        let mut hashes = Unordered::default();
        let mut reached = Unordered::default();
        let mut leads_to = Vec::new();
        for &member in members {
            #[cfg(feature = "test-utils")]
            work_probe::record(|work| work.nodes += 1);
            hashes.add(own[member as usize]);
            for &successor in &successors[member as usize] {
                #[cfg(feature = "test-utils")]
                work_probe::record(|work| work.edges += 1);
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

    /// Number of strongly connected components.
    pub fn component_count(&self) -> usize {
        self.fingerprints.len()
    }
    /// Component containing this node.
    pub fn component_of(&self, node: u32) -> u32 {
        self.component[node as usize]
    }
    /// The distinct outgoing component edges, in component order.
    pub fn outgoing_edges(&self) -> &[Box<[u32]>] {
        &self.leads_to
    }

    /// The fingerprint of all `node` reaches, itself included.
    pub fn fingerprint(&self, node: u32) -> u64 {
        #[cfg(feature = "test-utils")]
        work_probe::record(|work| work.lookups += 1);
        self.fingerprints[self.component_of(node) as usize]
    }

    /// Whether each component is reached from one of `nodes`.
    pub fn reach(&self, nodes: &[u32]) -> Vec<bool> {
        let mut reached = vec![false; self.component_count()];
        let mut queue: Vec<u32> = nodes.iter().map(|&n| self.component_of(n)).collect();
        while let Some(component) = queue.pop() {
            #[cfg(feature = "test-utils")]
            work_probe::record(|work| work.nodes += 1);
            if !std::mem::replace(&mut reached[component as usize], true) {
                let edges = &self.outgoing_edges()[component as usize];
                #[cfg(feature = "test-utils")]
                work_probe::record(|work| work.edges += edges.len());
                queue.extend(edges);
            }
        }
        reached
    }

    /// Whether every node of `targets` is reached from one of `starts` or is
    /// in a component `already` holds. The walk goes nearest first and
    /// answers no once it has followed `REACH_LIMIT` edges.
    pub fn reaches_all(
        &self,
        starts: impl IntoIterator<Item = u32>,
        targets: impl IntoIterator<Item = u32>,
        already: &[bool],
    ) -> bool {
        let mut missing: FxHashSet<u32> = targets
            .into_iter()
            .map(|n| self.component_of(n))
            .filter(|&c| !already[c as usize])
            .collect();
        // A component below every missing one leads to none of them.
        let Some(&lowest) = missing.iter().min() else {
            return true;
        };
        let mut seen: FxHashSet<u32> = FxHashSet::default();
        let mut queue: Vec<u32> = Vec::new();
        for start in starts {
            let component = self.component_of(start);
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
            #[cfg(feature = "test-utils")]
            work_probe::record(|work| work.nodes += 1);
            for &next in &self.outgoing_edges()[component as usize] {
                #[cfg(feature = "test-utils")]
                work_probe::record(|work| work.edges += 1);
                followed += 1;
                if followed > REACH_LIMIT {
                    return false;
                }
                if next >= lowest && seen.insert(next) {
                    if missing.remove(&next) && missing.is_empty() {
                        return true;
                    }
                    queue.push(next);
                }
            }
        }
        true
    }
}
