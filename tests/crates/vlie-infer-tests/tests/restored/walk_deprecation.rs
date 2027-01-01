// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/deprecation.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn enable_deprecation(db: &mut TestDb) {
        let kind = DiagnosticKind::DeprecatedApiUse;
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
    fn deprecated_local_class_suppresses_deprecation_warning() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public @interface Deprecated { boolean forRemoval() default false; }");
        db.add_java("package p; public class Old { @Deprecated public static void legacy() {} }");
        let (sf, _) = db.add_java(
            "
            package q;
            import p.Old;

            class Use {
                void host() {
                    @Deprecated
                    class Suppressed {
                        void call() {
                            Old.legacy();
                        }
                    }
                    class Active {
                        void call() {
                            Old.legacy();
                        }
                    }
                    new Suppressed().call();
                    new Active().call();
                }
            }
            ",
        );
        enable_deprecation(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::DeprecatedApiUse)
            .cloned()
            .collect();
        assert_eq!(
            diags.len(),
            1,
            "expected J30002 only from non-deprecated local class: {diags:?}"
        );
    }
