// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/serial_access.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn enable_serial_access(db: &mut TestDb) {
        let kinds = [
            DiagnosticKind::AccessToMemberFromSerializableLambda,
            DiagnosticKind::AccessToMemberFromSerializableElement,
        ];
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            Default::default(),
            Default::default(),
            kinds
                .iter()
                .map(|kind| (kind.code().to_string(), kind.default_severity()))
                .collect(),
            Default::default(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
    }

    fn add_serial_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public interface Runnable { void run(); }");
        db.add_java("package java.io; public interface Serializable {}");
    }

    #[test]
    fn serializable_method_reference_reports_non_public_member_access() {
        let (mut db, sf) = TestDb::single_java(
            "
            package java.util;
            import java.io.Serializable;

            public class Foo {
                static void nonPublicMethod() {}

                void test() {
                    Runnable r = (Runnable & Serializable) Foo::nonPublicMethod;
                }
            }
            ",
        );
        add_serial_stubs(&mut db);
        enable_serial_access(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DiagnosticKind::AccessToMemberFromSerializableLambda
                        | DiagnosticKind::AccessToMemberFromSerializableElement
                )
            })
            .cloned()
            .collect();
        assert!(
            !diags.is_empty(),
            "expected J31015/J31016 on serializable method reference Foo::nonPublicMethod"
        );
    }

    #[test]
    fn anonymous_and_local_owner_members_do_not_panic() {
        let (mut db, sf) = TestDb::single_java(
            "
            package p;
            import java.io.Serializable;

            public class Host implements Serializable {
                void test() {
                    class Local {
                        public void helper() {}
                    }
                    Local local = new Local();
                    local.helper();
                    var anon = new Object() {
                        public void ping() {}
                    };
                    anon.ping();
                }
            }
            ",
        );
        add_serial_stubs(&mut db);
        enable_serial_access(&mut db);
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::AccessToMemberFromSerializableElement),
            "expected J31016 for local/anonymous non-public member access: {diags:?}"
        );
    }
