// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_type_model::graph::{STEPS, break_cycles_in_order, strongly_connected_components};

#[test]
fn a_component_comes_after_the_ones_it_leads_to() {
    // 0 and 1 form a cycle that leads to 2, which 3 names as well.
    let component = strongly_connected_components(&[vec![1], vec![0, 2], vec![2], vec![2]]);
    assert_eq!(component[0], component[1]);
    assert!(component[2] < component[0]);
    assert!(component[2] < component[3]);
    assert_ne!(component[0], component[3]);
    assert!(strongly_connected_components(&[]).is_empty());
}

#[test]
fn cycle_breaking_revisits_only_affected_components() {
    let n = 4096;
    let mut edges: Vec<Vec<usize>> = (0..n - 1).map(|i| vec![i + 1]).collect();
    edges.push(vec![n - 2]);
    STEPS.set(0);
    let cleared = break_cycles_in_order(edges);
    assert!(cleared[n - 2]);
    assert_eq!(cleared.iter().filter(|&&b| b).count(), 1);
    assert!(STEPS.get() <= 2 * n + 2);

    let mut edges: Vec<Vec<usize>> = (0..n - 2).map(|_| vec![n - 2, n - 1]).collect();
    edges.extend([vec![n - 1], vec![n - 2]]);
    STEPS.set(0);
    let cleared = break_cycles_in_order(edges);
    assert!(cleared[n - 2]);
    assert_eq!(cleared.iter().filter(|&&b| b).count(), 1);
    assert!(STEPS.get() <= 3 * n + 2);
}

#[test]
fn cycle_breaking_respects_declaration_order_in_branching_components() {
    assert_eq!(
        break_cycles_in_order(vec![vec![1], vec![0, 2], vec![1]]),
        [true, true, false]
    );
    assert_eq!(
        break_cycles_in_order(vec![vec![1, 2], vec![0], vec![0]]),
        [true, false, false]
    );
}
