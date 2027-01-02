// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/receivers.rs`.

use vlie_hir_queries::{Expr, FunctionLoc};
use vlie_salsa::{TestDb, WellKnownType};
use vlie_type_model::TypeKind;

#[test]
fn kotlin_super_without_explicit_supertype_resolves_to_kotlin_any() {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_kotlin(
        "class Plain {
                fun s(): String = super.toString()
            }",
    );
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let body = vlie_hir_queries::function_body(db, func);
    let super_expr = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Super { .. }).then_some(id))
        .expect("super expression in body");
    let inferred = crate::infer_compat::inference_cyclic(db, func);
    let super_ty = inferred
        .expr_types
        .get(super_expr)
        .expect("super expression typed");
    let TypeKind::Applied { base, .. } = super_ty.kind(db) else {
        panic!(
            "expected Applied type for super, got {:?}",
            super_ty.kind(db)
        );
    };
    assert!(
        base.is(db, WellKnownType::KotlinAny),
        "expected kotlin.Any for super on Plain, got {:?}",
        base.fqn(db)
    );
    let diags = crate::infer_compat::type_diagnostics(db, sf);
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
}
