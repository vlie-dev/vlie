// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/integer_literal.rs`.

use crate::prelude::*;
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;

    use crate::infer_compat::walk::integer_literal::*;

    #[test]
    fn constant_extracts_value_from_null_elvis() {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f() { val x = null ?: 1 }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, imports);
        crate::infer_compat::walk::entry::walk_body(&mut ctx);
        let elvis = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Elvis { .. }).then_some(id))
            .expect("elvis expression present");
        assert_eq!(constant(&ctx, elvis), Some(1));
    }

    #[test]
    fn unsigned_constant_accepts_zero_arg_inv() {
        let mut fixture = TestDb::new();
        fixture.add_kotlin("package kotlin\nclass UInt { fun inv(): UInt = this }");
        let (sf, file_id) = fixture.add_kotlin("fun f() { val x = 1u.inv() }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, imports);
        crate::infer_compat::walk::entry::walk_body(&mut ctx);
        let inv_call = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                matches!(e, Expr::Call { method_name, .. } if method_name == "inv").then_some(id)
            })
            .expect("1u.inv() call present");
        assert_eq!(
            unsigned_constant(&ctx, inv_call),
            Some(IntegerConstant {
                value: None,
                unsigned: true,
            })
        );
    }
