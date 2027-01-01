// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/operator_selection.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::ResolvedName;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use crate::infer_compat::context::InferenceContext;

    #[test]
    fn cyclic_inheritance_overrides_operator_does_not_stack_overflow() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "open class A : B() {
                override fun plus(x: Int): Int = x
            }
            open class B : A() {
                override fun plus(x: Int): Int = x
            }
            fun use(a: A) { a + 1 }",
        );
        db.seal_workspace();
        let db = db.db();
        let sf = db.lookup_file(file_id).expect("source file");
        let imports = vlie_resolve::file_import_map(db, sf);
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(2), 0);
        let body = vlie_hir::function_body(db, func);
        let ctx = InferenceContext::new(db, func, body, imports);
        let class_a = TypeId::new(
            db,
            DeclOrigin::Source(file_id),
            FqName::new(
                smol_str::SmolStr::new_static(""),
                vec![smol_str::SmolStr::new_static("A")].into_boxed_slice(),
            ),
        );
        assert!(
            !crate::infer_compat::walk::operator_selection::is_operator(
                &ctx,
                &ResolvedName::Member {
                    owner: class_a,
                    member_index: 0,
                },
            ),
            "cyclic non-operator overrides must terminate as false without overflowing"
        );
    }

    #[test]
    fn override_inherits_operator_only_from_matching_parameter_signature() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(
            "open class Base {
                operator fun plus(s: String): Int = 0
                open fun plus(n: Int): Int = n
            }
            class Sub : Base() {
                override fun plus(n: Int): Int = n
            }
            fun use(sub: Sub) {
                sub + 1
            }",
        );
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KOperatorModifierRequired),
            "override fun plus(Int) must not inherit operator from plus(String): {diags:?}"
        );
    }
