// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/implicit_it.rs`.

use std::sync::Arc;
use vlie_hir_queries::{Expr, FunctionLoc, Literal, LiteralKind};
use vlie_test_mocks::TestDb;

use crate::infer_compat::context::InferenceContext;
use crate::infer_compat::walk::implicit_it::informs_target;

#[test]
fn informs_target_handles_2000_nested_blocks_without_stack_overflow() {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_kotlin("fun f() {}");
    db.seal_workspace();
    let db_ref = db.db();
    let func = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut bwsm = (*vlie_hir_queries::function_body(db_ref, func)).clone();

    let mut literal_cur = bwsm.body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(1),
    }));
    let mut expr_cur = bwsm.body.exprs.alloc(Expr::This { qualifier: None });
    for _ in 0..2000 {
        literal_cur = bwsm.body.exprs.alloc(Expr::Block {
            stmts: Box::new([]),
            tail: Some(literal_cur),
            label: None,
        });
        expr_cur = bwsm.body.exprs.alloc(Expr::Block {
            stmts: Box::new([]),
            tail: Some(expr_cur),
            label: None,
        });
    }

    let ctx = InferenceContext::new(
        db_ref,
        func,
        Arc::new(bwsm),
        vlie_name_resolution::file_import_map(db_ref, sf),
    );
    assert!(!informs_target(&ctx, literal_cur));
    assert!(informs_target(&ctx, expr_cur));
}
