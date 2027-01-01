// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/flow.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir::FunctionLoc;
    use vlie_salsa::TestDb;

    const JAVA_LANG_STUBS: &str = r#"
        package java.lang;
        public class Object {}
        public final class String {}
        public abstract class Number {}
        public final class Integer extends Number {}
        public final class Long extends Number {}
        public final class Float extends Number {}
        public final class Double extends Number {}
        public final class Boolean {}
    "#;

    #[test]
    fn java_long_literal_to_boolean_and_string_emit_type_mismatch() {
        let mut db = TestDb::new();
        db.add_java(JAVA_LANG_STUBS);
        let (sf, _) = db.add_java(
            r#"
            class C {
                void toBool() { boolean b = 1L; }
                void toStr() { String s = 1L; }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let file_id = sf.file_id(db);
        let bool_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 0);
        let str_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 1);

        let bool_res = crate::infer_compat::inference_cyclic(db, bool_fn);
        assert!(
            bool_res
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::TypeMismatch),
            "`boolean b = 1L;` must emit J08001, got {:?}",
            bool_res.diagnostics
        );
        let str_res = crate::infer_compat::inference_cyclic(db, str_fn);
        assert!(
            str_res
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::TypeMismatch),
            "`String s = 1L;` must emit J08001, got {:?}",
            str_res.diagnostics
        );
    }

    #[test]
    fn java_int_literal_to_rigid_type_param_emits_type_mismatch() {
        let mut db = TestDb::new();
        db.add_java(JAVA_LANG_STUBS);
        let (sf, _) = db.add_java(
            r#"
            class C {
                <T> T f() { return 1; }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
        let res = crate::infer_compat::inference_cyclic(db, func);
        assert!(
            res.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::TypeMismatch),
            "`<T> T f() {{ return 1; }}` must emit J08001, got {:?}",
            res.diagnostics
        );
    }

    #[test]
    fn java_int_literal_compared_with_string_and_boolean_emits_incomparable() {
        let mut db = TestDb::new();
        db.add_java(JAVA_LANG_STUBS);
        let (sf, _) = db.add_java(
            r#"
            class C {
                boolean withString() { return 1 == "a"; }
                boolean withBool() { return 1 == true; }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let file_id = sf.file_id(db);
        let s_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 0);
        let b_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 1);

        let s_res = crate::infer_compat::inference_cyclic(db, s_fn);
        assert!(
            s_res
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::OperatorNotApplicable),
            "`1 == \"a\"` must emit J08008, got {:?}",
            s_res.diagnostics
        );
        let b_res = crate::infer_compat::inference_cyclic(db, b_fn);
        assert!(
            b_res
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::IncomparableTypes),
            "`1 == true` must emit J08005, got {:?}",
            b_res.diagnostics
        );
    }

    #[test]
    fn java_non_constant_conditional_to_byte_emits_lossy_and_constant_stays_clean() {
        let (mut db, sf) = TestDb::single_java(
            r#"
            class C {
                void nonConst(boolean cond) { byte b = cond ? 1 : 200; }
                void constant() { byte b = true ? 1 : 2; }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let file_id = sf.file_id(db);
        let bad_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 0);
        let ok_fn = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 1);

        let bad_res = crate::infer_compat::inference_cyclic(db, bad_fn);
        assert!(
            bad_res
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::LossyConversion),
            "`byte b = cond ? 1 : 200;` must emit J08002, got {:?}",
            bad_res.diagnostics
        );
        let ok_res = crate::infer_compat::inference_cyclic(db, ok_fn);
        assert!(
            !ok_res.diagnostics.iter().any(|d| matches!(
                d.kind,
                DiagnosticKind::LossyConversion | DiagnosticKind::TypeMismatch
            )),
            "`byte b = true ? 1 : 2;` must stay clean, got {:?}",
            ok_res.diagnostics
        );
    }
