// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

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

#[test]
fn an_extension_requires_an_available_receiver_to_hide_an_outer_member() {
    let text = "fun String.clear() {}\n\
         class Outer {\n\
             fun clear() {}\n\
             fun reset() {}\n\
             class Nested {\n\
                 fun unavailable() { clear() }\n\
                 fun String.available() { clear() }\n\
                 fun Int.reset() {}\n\
                 fun unavailableReset() { reset() }\n\
                 fun Int.availableReset() { reset() }\n\
             }\n\
         }";
    let (db, source) = TestDb::single_kotlin(text);
    let diagnostics = vlie_analysis::hir_diagnostics(db.db(), source);
    let mut found: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KInaccessibleOuterClassReceiver)
        .map(|d| u32::from(d.range.start()))
        .collect();
    found.sort_unstable();
    let expected = ["fun unavailable() { ", "fun unavailableReset() { "].map(|prefix| {
        u32::try_from(text.find(prefix).expect("call site") + prefix.len()).expect("source offset")
    });
    assert_eq!(found, expected);
}
