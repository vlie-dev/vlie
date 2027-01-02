// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

#[test]
fn unknown_call_sibling_lambdas_suppress_outer_receiver_linearly() {
    let mut body = String::from("class Outer { val x = 1; class Nested { fun f() {\n");
    for _ in 0..100 {
        body.push_str("    unknownCall { x }\n");
    }
    body.push_str("    val direct = x\n    val next = x\n} } }\n");
    vlie_analysis_hir_kotlin::hir::outer_receivers::RECEIVER_BUILDS.set(0);
    let (mut db, file) = TestDb::single_kotlin(&body);
    db.seal_workspace();
    let count = vlie_analysis_hir_context::run_hir_checks(
        db.db(),
        file,
        vlie_analysis_hir_kotlin::hir::body_checks(),
        vlie_analysis_hir_kotlin::hir::file_checks(),
    )
    .iter()
    .filter(|d| d.kind == DiagnosticKind::KInaccessibleOuterClassReceiver)
    .count();
    assert_eq!(count, 2);
    assert_eq!(
        vlie_analysis_hir_kotlin::hir::outer_receivers::RECEIVER_BUILDS.get(),
        1
    );
}
