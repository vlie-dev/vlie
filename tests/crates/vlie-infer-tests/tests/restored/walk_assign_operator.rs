// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/assign_operator.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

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
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KTypeMismatch),
            "value-only `a += 1` whose `plus` returns `Other` instead of `Box` must emit type mismatch: {diags:?}"
        );
    }
