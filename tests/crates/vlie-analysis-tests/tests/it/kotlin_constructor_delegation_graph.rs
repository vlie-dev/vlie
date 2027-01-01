// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_inheritance_kotlin::semantic::construction::cyclic_delegations;

#[test]
fn constructor_delegation_long_chains_and_cycles() {
    const LENGTH: usize = 100_000;
    let mut edges: Vec<_> = (1..LENGTH).map(Some).collect();
    edges.push(None);
    assert!(cyclic_delegations(&edges).into_iter().all(|cyclic| !cyclic));

    edges[LENGTH - 1] = Some(LENGTH / 2);
    edges.push(Some(LENGTH - 1));
    edges.push(None);
    edges.push(Some(LENGTH + 1));
    let cyclic = cyclic_delegations(&edges);
    assert!(cyclic[..=LENGTH].iter().all(|flag| *flag));
    assert!(!cyclic[LENGTH + 1]);
    assert!(!cyclic[LENGTH + 2]);
}
