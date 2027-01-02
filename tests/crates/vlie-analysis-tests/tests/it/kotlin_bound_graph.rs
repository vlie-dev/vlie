// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_declarations_kotlin::semantic::CHAIN_VISITS;
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

#[test]
fn kotlin_bound_walk_visits_each_parameter_once() {
    let source = "class Chain<A : B, B : C, C : D, D : C>";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    CHAIN_VISITS.set(0);
    let mut positions: Vec<_> = vlie_analysis::all_diagnostics(db.db(), file)
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KCyclicUpperBound)
        .map(|d| usize::from(d.range.start()))
        .collect();
    positions.sort_unstable();
    assert_eq!(
        positions,
        [source.find("C :").unwrap(), source.find("D :").unwrap()]
    );
    assert_eq!(CHAIN_VISITS.get(), 4);
}
