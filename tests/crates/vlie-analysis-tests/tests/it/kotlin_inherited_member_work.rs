// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_inheritance_kotlin::semantic::inheritance::class_kind::INHERITED_VISITS;
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

#[test]
fn generated_members_scan_inherited_methods_once() {
    let scans = |properties: &str| {
        let source = format!(
            "open class Base {{ fun component1(): Int = 0 }}
             data class Derived({properties}) : Base()"
        );
        let (mut db, file) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        INHERITED_VISITS.set(0);
        let diagnostics = vlie_analysis_semantic_context::semantic::run_semantic_checks(
            db.db(),
            file,
            &[Box::new(vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinDataClassInheritedMemberCheck)],
        );
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KDataClassInheritedMemberConflict)
                .count(),
            1
        );
        INHERITED_VISITS.get()
    };
    let single = scans("val a: Int");
    assert!(single > 0);
    assert_eq!(single, scans("val a: Int, val b: Int, val c: Int"));
}
