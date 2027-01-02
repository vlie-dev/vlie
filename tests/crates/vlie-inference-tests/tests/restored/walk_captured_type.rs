// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/captured_type.rs`.

use crate::prelude::*;
use vlie_hir_queries::FunctionLoc;
use vlie_salsa::TestDb;

#[test]
fn ordinary_block_before_when_is_not_captured_subject() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(
        "class Box<T>(private val v: T) { fun get(): T = v }\n\
             fun f(box: Box<out Any>) {\n\
                 val x = box.get()\n\
                 when (x) {\n\
                     else -> Unit\n\
                 }\n\
             }\n\
             fun g(box: Box<out Any>, other: Any) {\n\
                 val x = box.get()\n\
                 when (other) {\n\
                     else -> Unit\n\
                 }\n\
             }\n\
             fun h(box: Box<out Any>) {\n\
                 when (val x = box.get()) {\n\
                     else -> Unit\n\
                 }\n\
             }\n",
    );
    fixture.seal_workspace();
    let db = fixture.db();

    for top_level in [1, 2] {
        let func = FunctionLoc::of_member(
            db,
            file,
            vlie_declaration_types::ItemLoc::top_level(top_level),
            0,
        );
        let bwsm = vlie_hir_queries::function_body(db, func);
        let result = crate::infer_compat::inference_cyclic(db, func);
        let scrutinee = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match e {
                Expr::Match { scrutinee, .. } => Some(*scrutinee),
                _ => None,
            })
            .expect("when expression");
        assert!(
            !result.is_captured_subject(scrutinee),
            "ordinary block before when (top_level={top_level}) must not be recorded as a captured subject"
        );
    }

    // Control: a declared `when (val x = box.get())` subject IS captured.
    let func = FunctionLoc::of_member(db, file, vlie_declaration_types::ItemLoc::top_level(3), 0);
    let bwsm = vlie_hir_queries::function_body(db, func);
    let result = crate::infer_compat::inference_cyclic(db, func);
    let scrutinee = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Match { scrutinee, .. } => Some(*scrutinee),
            _ => None,
        })
        .expect("when expression");
    assert!(
        result.is_captured_subject(scrutinee),
        "declared `when (val x = box.get())` subject should be recorded as captured"
    );
}
