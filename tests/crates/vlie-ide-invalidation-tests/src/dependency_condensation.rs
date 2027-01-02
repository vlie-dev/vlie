// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_invalidation::dependencies::graph::{Condensation, work_probe};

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
    let none = vec![false; condensed.component_count()];
    for from in 0..10 {
        let reached = reach(&successors, from);
        let shared = condensed.reach(&[from]);
        for to in 0..10 {
            let expected = reached.contains(&to);
            assert_eq!(condensed.reaches_all([from], [to], &none), expected);
            assert!(!expected || condensed.reaches_all([], [to], &shared));
            assert_eq!(shared[condensed.component_of(to) as usize], expected);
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
    let none = vec![false; after.component_count()];
    work_probe::take();
    assert!(after.reaches_all([0], [1000], &none));
    let nearby = work_probe::take();
    assert_eq!(nearby.nodes, 1000);
    assert_eq!(nearby.edges, 1000);
    assert!(!after.reaches_all([0], [DEPTH - 1], &none));
    let distant = work_probe::take();
    assert_eq!(distant.edges, (1 << 14) + 1);
    assert_eq!(distant.nodes, distant.edges);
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
    assert_eq!(condensed.outgoing_edges(), [Box::from([]), Box::from([0])]);
}

#[test]
fn every_three_node_graph_preserves_reachability_and_components() {
    const NODES: u32 = 3;
    for mask in 0..(1 << (NODES * NODES)) {
        let successors: Vec<Vec<u32>> = (0..NODES)
            .map(|from| {
                (0..NODES)
                    .filter(|to| mask & (1 << (from * NODES + to)) != 0)
                    .collect()
            })
            .collect();
        let condensed = Condensation::of(&successors, &[5, 6, 7]);
        let none = vec![false; condensed.component_count()];
        for from in 0..NODES {
            let reachable = reach(&successors, from);
            let shared = condensed.reach(&[from]);
            for to in 0..NODES {
                let expected = reachable.contains(&to);
                assert_eq!(
                    condensed.reaches_all([from], [to], &none),
                    expected,
                    "mask {mask}, {from}->{to}"
                );
                assert_eq!(shared[condensed.component_of(to) as usize], expected);
                let same_component = expected && reach(&successors, to).contains(&from);
                assert_eq!(
                    condensed.component_of(from) == condensed.component_of(to),
                    same_component
                );
            }
        }
        for (from, edges) in condensed.outgoing_edges().iter().enumerate() {
            assert!(edges.iter().all(|&target| target < from as u32));
            let mut unique = edges.to_vec();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), edges.len());
        }
    }
}

#[test]
fn empty_graph_and_already_covered_targets_need_no_walk() {
    let empty = Condensation::of(&[], &[]);
    assert_eq!(empty.component_count(), 0);
    assert!(empty.outgoing_edges().is_empty());
    assert!(empty.reach(&[]).is_empty());
    assert!(empty.reaches_all([], [], &[]));

    let disconnected = Condensation::of(&graph(&[&[], &[]]), &[7, 7]);
    let none = vec![false; disconnected.component_count()];
    let both = disconnected.reach(&[0, 0, 1]);
    assert_eq!(both, [true, true]);
    assert!(disconnected.reaches_all([], [0, 1], &both));
    assert!(!disconnected.reaches_all([], [0], &none));
    assert!(disconnected.reaches_all([0, 1], [1, 0, 1], &none));
    assert!(!disconnected.reaches_all([1, 1], [0, 1], &none));
}

#[test]
fn a_wide_component_stops_as_soon_as_the_last_target_is_reached() {
    let width = (1 << 14) + 1;
    let mut successors = vec![Vec::new(); width + 1];
    successors[0] = (1..=width as u32).collect();
    let condensed = Condensation::of(&successors, &vec![0; width + 1]);
    let none = vec![false; condensed.component_count()];
    work_probe::take();
    assert!(condensed.reaches_all([0], [1], &none));
    assert_eq!(work_probe::take().edges, 1);
    assert!(!condensed.reaches_all([0], [width as u32], &none));
}
