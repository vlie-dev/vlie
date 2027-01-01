// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/kotlin_call/selection.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn ambiguous_overloads_with_differing_omitted_default_types_report_ambiguity() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "fun f(a: Int, b: String = \"\"): Int = 1
             fun f(a: Int, b: Long = 0L): Int = 2
             fun caller() {
                 f(1)
             }",
        );
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KOverloadResolutionAmbiguity),
            "expected overload resolution ambiguity for overloads differing in omitted-default types: {diags:?}"
        );
    }
