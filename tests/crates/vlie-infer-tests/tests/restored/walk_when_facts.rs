// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/when_facts.rs`.

use crate::prelude::*;
    use crate::infer_compat::walk::when_facts::*;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;

    #[test]
    fn subjectless_when_condition_write_invalidates_prior_failed_narrowing() {
        let (mut db, sf) = TestDb::single_kotlin(
            r#"
            class S(val length: Int)
            inline fun <R> run(block: () -> R): R = block()
            fun test(p: S?) {
                var x = p
                when {
                    x == null, run { x = null; false } -> {}
                    else -> x.length
                }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let tree = vlie_def::queries::item_tree(db, sf);
        let func = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db, tree)
                    .is_some_and(|i| i.name.as_str() == "test")
            })
            .expect("test");
        let result = crate::infer_compat::inference_cyclic(db, func);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KUnsafeCall),
            "write in second condition must invalidate `x != null` from first condition, got {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn when_null_subject_populates_matched_null_narrowing() {
        let (mut db, sf) = TestDb::single_kotlin(
            r#"
            fun test(x: String?) {
                when (null) {
                    x -> {}
                    else -> {}
                }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, bwsm, fim);
        let (when_expr, subject, arm_pat) = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Match {
                    scrutinee, arms, ..
                } => Some((id, *scrutinee, arms[0].pat)),
                _ => None,
            })
            .expect("when expression");
        let x_binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name == "x")
            .map(|(id, _)| id)
            .expect("binding `x`");
        let facts = of_entry::<vlie_infer::drive::WorklistWalk>(&mut ctx, when_expr, subject, arm_pat);
        assert!(
            facts
                .matched
                .contains(&(NarrowTarget::Local(x_binding), Narrowing::Null)),
            "expected matched Null narrowing for `x`, got {:?}",
            facts.matched
        );
    }

    #[test]
    fn subjectful_when_boolean_condition_narrows_variable() {
        let (mut db, sf) = TestDb::single_kotlin(
            r#"
            class S(val length: Int)
            fun ok(x: S?) {
                when (x != null) {
                    true -> x.length
                    false -> 0
                }
            }
            fun bad(x: S?) {
                when (x != null) {
                    false -> x.length
                    true -> 0
                }
            }
            "#,
        );
        db.seal_workspace();
        let db = db.db();
        let tree = vlie_def::queries::item_tree(db, sf);
        let ok_fn = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db, tree)
                    .is_some_and(|i| i.name.as_str() == "ok")
            })
            .expect("ok");
        let bad_fn = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db, tree)
                    .is_some_and(|i| i.name.as_str() == "bad")
            })
            .expect("bad");
        let ok_res = crate::infer_compat::inference_cyclic(db, ok_fn);
        assert!(
            !ok_res
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KUnsafeCall),
            "`when (x != null) {{ true -> x.length }}` must narrow `x`, got {:?}",
            ok_res.diagnostics
        );
        let bad_res = crate::infer_compat::inference_cyclic(db, bad_fn);
        assert!(
            bad_res
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::KUnsafeCall),
            "`when (x != null) {{ false -> x.length }}` must flag unsafe call, got {:?}",
            bad_res.diagnostics
        );
    }
