// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/switch_labels.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn add_object_stub(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class Boolean {}");
    }

    #[test]
    fn object_switch_with_boolean_cases_and_default_does_not_report_boolean_exhaustiveness() {
        let (mut db, sf) = TestDb::single_java(
            "
            class Use {
                int test(Object obj) {
                    switch (obj) {
                        case true:
                        case false:
                        default:
                            return 0;
                    }
                }
            }
            ",
        );
        add_object_stub(&mut db);
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::DefaultAndBothBooleanValues),
            "Object switch must not report DefaultAndBothBooleanValues: {diags:?}"
        );
    }

    #[test]
    fn unresolved_case_variable_does_not_cascade_pattern_required() {
        let (mut db, sf) = TestDb::single_java(
            "
            class Use {
                int test(Object obj) {
                    Unknown u = null;
                    switch (obj) {
                        case u:
                            return 1;
                        default:
                            return 0;
                    }
                }
            }
            ",
        );
        add_object_stub(&mut db);
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::PatternOrEnumConstantRequired),
            "unresolved case label must not cascade PatternOrEnumConstantRequired: {diags:?}"
        );
    }
