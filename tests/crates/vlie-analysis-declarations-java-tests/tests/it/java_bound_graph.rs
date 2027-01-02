// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use vlie_analysis_declarations_java::redeclaration::bound_cycle_roots;

#[test]
fn bound_cycle_walk_visits_each_edge_once() {
    let size = 10_000;
    let mut edges: Vec<Vec<usize>> = (1..size).map(|next| vec![next]).collect();
    edges.push(vec![size - 2]);
    let vertices = vec![Cell::new(0); size];
    let edge_reads = vec![Cell::new(0); size];
    assert_eq!(
        bound_cycle_roots(size, |index| {
            vertices[index].set(vertices[index].get() + 1);
            let reads = &edge_reads[index];
            edges[index]
                .iter()
                .copied()
                .inspect(move |_| reads.set(reads.get() + 1))
        }),
        [(0, size - 2)]
    );
    assert!(vertices.iter().all(|count| count.get() == 1));
    assert!(edge_reads.iter().all(|count| count.get() == 1));
}

fn cycles(edges: &[&[usize]]) -> Vec<(usize, usize)> {
    bound_cycle_roots(edges.len(), |index| edges[index].iter().copied())
}

#[test]
fn bound_graph_acyclic_edges_and_diamonds_do_not_report_cycles() {
    assert_eq!(cycles(&[]), []);
    assert_eq!(cycles(&[&[]]), []);
    assert_eq!(cycles(&[&[1, 2], &[3], &[3], &[]]), []);
    assert_eq!(cycles(&[&[1, 1], &[]]), []);
}

#[test]
fn bound_graph_records_first_back_edge_and_independent_roots() {
    assert_eq!(cycles(&[&[0]]), [(0, 0)]);
    assert_eq!(cycles(&[&[1], &[0], &[3], &[2]]), [(0, 0), (2, 2)]);
    assert_eq!(cycles(&[&[1, 2], &[1], &[2]]), [(0, 1)]);
    assert_eq!(cycles(&[&[1], &[1], &[1]]), [(0, 1)]);
}

#[test]
fn bound_graph_does_not_read_settled_vertices_again() {
    let edges: &[&[usize]] = &[&[1, 2, 2], &[2], &[1], &[1]];
    let reads = [Cell::new(0), Cell::new(0), Cell::new(0), Cell::new(0)];
    assert_eq!(
        bound_cycle_roots(edges.len(), |index| {
            reads[index].set(reads[index].get() + 1);
            edges[index].iter().copied()
        }),
        [(0, 1)]
    );
    assert_eq!(reads.map(|count| count.get()), [1, 1, 1, 1]);
}

#[test]
#[should_panic]
fn bound_graph_rejects_an_out_of_range_successor() {
    bound_cycle_roots(1, |_| std::iter::once(1));
}

#[test]
fn bound_graph_preserves_declaration_order_across_multiple_back_edges_and_self_loops() {
    // Vertex 2 has back-edges to 1 and 0 in declaration order [1, 0], so 1 is recorded first.
    assert_eq!(cycles(&[&[1], &[2], &[1, 0]]), [(0, 1)]);
    assert_eq!(cycles(&[&[1], &[2], &[0, 1]]), [(0, 0)]);
    // Acyclic prefix 0 -> 1 followed by self-loop 1 -> 1 and independent cycle 3 <-> 4.
    assert_eq!(cycles(&[&[1], &[1], &[], &[4], &[3]]), [(0, 1), (3, 3)]);
}
