// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_type_model::graph::strongly_connected_components;

#[test]
fn a_component_comes_after_the_ones_it_leads_to() {
    // 0 and 1 form a cycle that leads to 2, which 3 names as well.
    let component = strongly_connected_components(&[vec![1], vec![0, 2], vec![2], vec![2]]);
    assert_eq!(component[0], component[1]);
    assert!(component[2] < component[0]);
    assert!(component[2] < component[3]);
    assert_ne!(component[0], component[3]);
    let no_nodes: &[Vec<usize>] = &[];
    assert!(strongly_connected_components(no_nodes).is_empty());
}

/// The definition, over every graph of up to four nodes: two nodes share a
/// component when each reaches the other, and a node's component is no
/// smaller than that of a node it reaches.
#[test]
fn every_small_graph_is_divided_by_mutual_reachability() {
    for n in 1..=4_usize {
        for edges in 0..1_u32 << (n * n) {
            let has = |a: usize, b: usize| edges >> (a * n + b) & 1 == 1;
            let depends: Vec<Vec<usize>> = (0..n)
                .map(|a| (0..n).filter(|&b| has(a, b)).collect())
                .collect();
            let mut reaches = [[false; 4]; 4];
            for (a, row) in reaches.iter_mut().enumerate().take(n) {
                for (b, reached) in row.iter_mut().enumerate().take(n) {
                    *reached = a == b || has(a, b);
                }
            }
            for via in 0..n {
                for a in 0..n {
                    for b in 0..n {
                        reaches[a][b] |= reaches[a][via] && reaches[via][b];
                    }
                }
            }
            let component = strongly_connected_components(&depends);
            for a in 0..n {
                for b in 0..n {
                    let mutual = reaches[a][b] && reaches[b][a];
                    assert_eq!(component[a] == component[b], mutual, "{depends:?}");
                    assert!(
                        !reaches[a][b] || component[b] <= component[a],
                        "{depends:?}"
                    );
                }
            }
            let used = component.iter().max().map_or(0, |max| max + 1);
            assert!((0..used).all(|c| component.contains(&c)), "{component:?}");
        }
    }
}

#[test]
fn an_edge_to_no_node_is_ignored() {
    let component = strongly_connected_components(&[vec![9, 1], vec![2, 0]]);
    assert_eq!(component, [0, 0]);
}

/// A long chain ends without recursion, with dependency ordering in
/// either input direction.
#[test]
fn a_long_chain_is_ordered_without_recursion() {
    let n = 200_000_usize;
    for reversed in [false, true] {
        let chain: Vec<Vec<usize>> = (0..n)
            .map(|i| {
                let next = if reversed {
                    i.checked_sub(1)
                } else {
                    Some(i + 1)
                };
                next.filter(|&next| next < n).into_iter().collect()
            })
            .collect();
        let component = strongly_connected_components(&chain);
        let (first, last) = if reversed { (0, n - 1) } else { (n - 1, 0) };
        assert_eq!((component[first], component[last]), (0, n - 1));
    }
}

/// The fully connected graph is exactly one component.
#[test]
fn a_complete_graph_is_one_component() {
    let n = 100;
    let all: Vec<Vec<usize>> = (0..n).map(|_| (0..n).collect()).collect();
    assert_eq!(strongly_connected_components(&all), vec![0; n]);
}

#[test]
fn breadth_first_reads_each_reachable_row_and_edge_once() {
    use std::cell::Cell;
    use vlie_type_model::graph::breadth_first;

    let graph = [vec![1, 2, 1], vec![3], vec![0, 3], vec![3], vec![4]];
    let rows = [const { Cell::new(0) }; 5];
    let reads = Cell::new(0);
    let walk = breadth_first(&0, |node| {
        rows[*node].set(rows[*node].get() + 1);
        graph[*node].iter().inspect(|_| reads.set(reads.get() + 1))
    });
    assert_eq!(walk.ordered, [(0, 0), (1, 1), (2, 1), (3, 2)]);
    assert_eq!(walk.distances.len(), 4);
    for (node, distance) in &walk.ordered {
        assert_eq!(walk.distances.get(node), Some(distance));
    }
    assert_eq!(rows.map(|row| row.get()), [1, 1, 1, 1, 0]);
    assert_eq!(reads.get(), 7);
}

#[test]
fn sibling_bound_indices_read_each_name_and_bound_once() {
    use std::cell::Cell;
    use vlie_type_model::graph::parameter_bound_indices;

    let parameters = [
        ("A", vec![]),
        ("B", vec!["A", "Absent"]),
        ("A", vec!["B"]),
        ("C", vec!["A", "B", "A"]),
    ];
    let names = Cell::new(0);
    let rows = Cell::new(0);
    let reads = Cell::new(0);
    let actual = parameter_bound_indices(
        &parameters,
        |parameter| {
            names.set(names.get() + 1);
            parameter.0
        },
        |parameter| {
            rows.set(rows.get() + 1);
            parameter
                .1
                .iter()
                .copied()
                .inspect(|_| reads.set(reads.get() + 1))
        },
    );
    assert_eq!(
        actual.iter().map(|row| row.as_ref()).collect::<Vec<_>>(),
        [&[][..], &[0], &[1], &[0, 1, 0]]
    );
    assert_eq!((names.get(), rows.get(), reads.get()), (4, 4, 6));
}
