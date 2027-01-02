// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use vlie_analysis::builtin_semantic_checks;
use vlie_core::Language;

/// No two checks of the Kotlin semantic registry share a code today, so a
/// new overlap between them is a decision.
#[test]
fn kotlin_semantic_codes_have_unique_owners() {
    let mut owners = FxHashMap::default();
    for check in builtin_semantic_checks(Language::Kotlin) {
        for &code in check.codes() {
            assert_eq!(
                owners.insert(code.code(), check.name()),
                None,
                "duplicate owner for {code:?}"
            );
        }
    }
}

#[test]
fn companion_receiver_diagnostics_share_classifier_resolution() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    let source = r#"
class Container<T> {
    companion object Named {
        fun T.flagged() {}
        fun <T> T.generic() {}
        fun <T> helper() { fun T.localExtension() {} }
    }
}
class Shadow<T> {
    companion object {
        class T
        fun T.extension() {}
    }
}
"#;
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let diagnostics = vlie_analysis::all_diagnostics(db.db(), file);
    let receivers: Vec<_> = diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.kind,
                DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter
                    | DiagnosticKind::KUnresolvedTypeRef
            )
        })
        .collect();
    assert_eq!(receivers.len(), 1, "{receivers:?}");
    assert_eq!(
        receivers[0].kind,
        DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter
    );
    assert_eq!(
        usize::from(receivers[0].range.start()),
        source.find("T.flagged").unwrap()
    );
    assert_eq!(&source[receivers[0].range], "T");
}
