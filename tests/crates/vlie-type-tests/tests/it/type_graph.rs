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
    assert!(strongly_connected_components(&[]).is_empty());
}
