// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/branches.rs`.

use crate::prelude::*;
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;

    use crate::infer_compat::walk::branches::*;

    #[test]
    fn empty_when_returns_false_from_each_result_fits() {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f() { when {} }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, imports);
        crate::infer_compat::walk::entry::walk_body(&mut ctx);
        let when_expr = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Match { .. }).then_some(id))
            .expect("empty when should lower to Expr::Match");
        let target = crate::infer_compat::kotlin_view::top_class(db, ctx.view);
        assert!(
            !each_result_fits(&ctx, when_expr, target),
            "empty when must not vacuously fit a target type"
        );
    }
