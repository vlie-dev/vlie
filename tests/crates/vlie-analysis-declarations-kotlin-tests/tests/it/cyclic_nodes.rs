// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The walk over declarations that each have at most one successor.

use vlie_analysis_declarations_kotlin::semantic::cyclic_nodes;

/// The marked nodes of the graph `edges`, in order.
fn marked(edges: &[Option<usize>]) -> Vec<usize> {
    cyclic_nodes(edges.len(), |index| edges[index])
        .into_iter()
        .enumerate()
        .filter_map(|(index, cyclic)| cyclic.then_some(index))
        .collect()
}

#[test]
fn a_graph_with_no_cycle_marks_nothing() {
    for edges in [
        &[][..],
        &[None],
        &[Some(1), None],
        // Two chains that share a tail.
        &[Some(2), Some(2), Some(3), None],
    ] {
        assert_eq!(marked(edges), [0; 0], "edges: {edges:?}");
    }
}

#[test]
fn a_node_that_follows_itself_is_a_cycle() {
    assert_eq!(marked(&[None, Some(1)]), [1]);
}

#[test]
fn the_way_into_a_cycle_is_marked_with_it() {
    // 0 -> 1 -> 2 <-> 3, and 4 enters through the finished node 1.
    let edges = [Some(1), Some(2), Some(3), Some(2), Some(1), None];
    assert_eq!(marked(&edges), [0, 1, 2, 3, 4]);
}

#[test]
fn separate_cycles_are_each_marked() {
    let edges = [Some(1), Some(0), None, Some(4), Some(3), Some(2)];
    assert_eq!(marked(&edges), [0, 1, 3, 4]);
}

/// A walk that began again at each node would ask about the tail of a
/// chain once for every node before it.
#[test]
fn each_successor_is_asked_for_once() {
    // 0 -> 1 -> 2 <-> 3, and a second way in.
    let edges = [Some(1), Some(2), Some(3), Some(2), Some(0)];
    let mut asked = vec![0; edges.len()];
    cyclic_nodes(edges.len(), |index| {
        asked[index] += 1;
        edges[index]
    });
    assert_eq!(asked, [1; 5]);
}

#[test]
fn long_chains_and_the_cycles_they_enter_are_walked_without_recursion() {
    const LENGTH: usize = 100_000;
    let mut edges: Vec<_> = (1..LENGTH).map(Some).collect();
    edges.push(None);
    assert_eq!(marked(&edges), [0; 0]);

    edges[LENGTH - 1] = Some(LENGTH / 2);
    edges.push(Some(LENGTH - 1));
    edges.push(None);
    edges.push(Some(LENGTH + 1));
    let into_cycle: Vec<_> = (0..=LENGTH).collect();
    assert_eq!(marked(&edges), into_cycle);
}

/// Every graph of up to five nodes, against the definition: the chain of a
/// marked node reaches a node whose own chain returns to it.
#[test]
fn every_small_graph_is_marked_as_defined() {
    for count in 0..=5_usize {
        for code in 0..(count + 1).pow(count as u32) {
            let edges: Vec<Option<usize>> = (0..count)
                .map(|node| (code / (count + 1).pow(node as u32) % (count + 1)).checked_sub(1))
                .collect();
            let chain = |node| std::iter::successors(edges[node], |&next| edges[next]).take(count);
            let returns = |node| chain(node).any(|next| next == node);
            let expected: Vec<_> = (0..count)
                .filter(|&node| returns(node) || chain(node).any(returns))
                .collect();
            assert_eq!(marked(&edges), expected, "{edges:?}");
        }
    }
}

#[test]
#[should_panic(expected = "index out of bounds")]
fn a_successor_outside_the_graph_is_refused() {
    cyclic_nodes(2, |_| Some(2));
}
