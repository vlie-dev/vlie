// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/identity.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn enable_identity(db: &mut TestDb) {
        let kind = DiagnosticKind::ValueBasedWhereIdentityExpected;
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            Default::default(),
            Default::default(),
            std::collections::BTreeMap::from([(kind.code().to_string(), kind.default_severity())]),
            Default::default(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
    }

    #[test]
    fn non_varargs_extra_argument_does_not_report_identity_warning() {
        let (mut db, sf) = TestDb::single_java(
            "
            @jdk.internal.ValueBased
            final class Vb {}

            class Use {
                void fixed(@jdk.internal.RequiresIdentity Object o) {}
                void variadic(@jdk.internal.RequiresIdentity Object... os) {}

                void test(Object ok, Vb vb) {
                    fixed(ok, vb);
                    variadic(ok, vb);
                }
            }
            ",
        );
        db.add_java("package java.lang; public class Object {}");
        enable_identity(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::ValueBasedWhereIdentityExpected)
            .cloned()
            .collect();
        assert_eq!(
            diags.len(),
            1,
            "expected only variadic call to warn: {diags:?}"
        );
    }

    #[test]
    fn error_typed_value_based_does_not_leak_error_in_diagnostic() {
        let (mut db, sf) = TestDb::single_java(
            "
            @jdk.internal.ValueBased
            final class Vb<T> {}

            class Use {
                void fixed(@jdk.internal.RequiresIdentity Object o) {}

                void test(Vb<Unknown> vb) {
                    fixed(vb);
                }
            }
            ",
        );
        db.add_java("package java.lang; public class Object {}");
        enable_identity(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::ValueBasedWhereIdentityExpected)
            .cloned()
            .collect();
        assert!(
            diags.is_empty(),
            "error-tainted type must not emit J32006 with <error>: {diags:?}"
        );
    }
