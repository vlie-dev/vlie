// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

#[test]
fn nested_constructor_param_in_delegate_recomputes_on_param_edit() {
    let mut db = TestDb::new();
    let with_param = r#"
class Outer(private val state: String) {
    private class Common(state: CharSequence) {
        val length: Int by when (state.length) {
            0 -> state::length
            else -> state::length
        }
    }
}
"#;
    let (file, _) = db.add_file_at("Nested.kt", with_param, Language::Kotlin);
    db.seal_workspace();

    let outer_receiver_diags = |db: &TestDb| {
        vlie_analysis::hir_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KInaccessibleOuterClassReceiver)
            .count()
    };

    assert_eq!(
        outer_receiver_diags(&db),
        0,
        "primary constructor parameter must shadow outer property in property delegate expressions"
    );

    let without_param = r#"
class Outer(private val state: String) {
    private class Common {
        val length: Int by when (state.length) {
            0 -> state::length
            else -> state::length
        }
    }
}
"#;
    db.set_file_text(file, without_param);

    assert_eq!(
        outer_receiver_diags(&db),
        3,
        "removing the constructor parameter must recompute K07004 on all three outer-property references"
    );
}
