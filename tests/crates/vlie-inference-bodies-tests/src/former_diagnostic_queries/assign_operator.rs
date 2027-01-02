// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public file diagnostic query contracts.

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_bodies::type_diagnostics;
use vlie_test_mocks::TestDb;

#[test]
fn value_only_compound_assign_with_incompatible_plus_return_emits_type_mismatch() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(
        "class Other
            class Box {
                operator fun plus(n: Int): Other = Other()
            }
            fun use() {
                var a = Box()
                a += 1
            }",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KTypeMismatch),
        "value-only `a += 1` whose `plus` returns `Other` instead of `Box` must emit type mismatch: {diags:?}"
    );
}
