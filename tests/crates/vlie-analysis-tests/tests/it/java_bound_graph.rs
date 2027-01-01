// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[test]
fn bound_cycle_walk_visits_each_edge_once() {
    let size = 10_000;
    let mut edges: Vec<Vec<usize>> = (1..size).map(|next| vec![next]).collect();
    edges.push(vec![size - 2]);
    vlie_analysis_declarations_java::redeclaration::BOUND_WALK_STEPS.set(0);
    assert_eq!(
        vlie_analysis_declarations_java::redeclaration::bound_cycle_roots(&edges),
        [(0, size - 2)]
    );
    assert_eq!(
        vlie_analysis_declarations_java::redeclaration::BOUND_WALK_STEPS.get(),
        2 * size + 1
    );
}
