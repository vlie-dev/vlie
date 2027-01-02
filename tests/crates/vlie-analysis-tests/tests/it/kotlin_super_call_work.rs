// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_inheritance_kotlin::semantic::inheritance::super_calls::ARITY_LOOKUPS;
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

#[test]
fn super_defaults_bucket_each_candidate_once() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base {
            fun f(a: Int = 1) {}
            fun f(a: Int, b: Int) {}
            fun f(a: Int, b: Int, c: Int) {}
            fun f(a: Int, b: Int, c: Int, d: Int) {}
        }
        class Derived : Base() { fun test() = super.f() }",
    );
    db.seal_workspace();
    ARITY_LOOKUPS.set(0);
    let diagnostics = vlie_analysis_semantic_context::semantic::run_semantic_checks(
        db.db(),
        file,
        &[Box::new(
            vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinSuperCallErrorCheck,
        )],
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KSuperCallWithDefaultParameters)
            .count(),
        1
    );
    assert_eq!(ARITY_LOOKUPS.get(), 4);
}
