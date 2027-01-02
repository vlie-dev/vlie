// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/entry/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, FunctionLoc};
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;

use crate::infer_compat::walk::entry::*;

#[test]
fn java_field_initializer_reads_normalized_written_target() {
    let mut fixture = TestDb::new();
    fixture.add_java("package androidx.annotation; public @interface Nullable {}");
    let (file, id) = fixture
        .add_java("import androidx.annotation.Nullable; class C { @Nullable C value = null; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, id, ItemLoc::top_level(0), 0);
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::import_map::file_import_map(db, file);
    let ctx = InferenceContext::new(db, func, body, imports);
    assert_eq!(
        java_field_type(&ctx).unwrap().nullability(db),
        Nullability::Nullable
    );
}

#[test]
fn kotlin_try_catch_with_null_infers_nullable_string() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin\nclass String\nopen class Throwable");
    let (_, file_id) =
        fixture.add_kotlin(r#"fun f() { val x = try { "ok" } catch (e: Throwable) { null } }"#);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), 0);
    let bwsm = vlie_hir_queries::function_body(db, func);
    let result = crate::infer_compat::inference(db, func);
    let try_expr = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Try { .. }).then_some(id))
        .expect("try expression present");
    let try_ty = result
        .expr_types
        .get(try_expr)
        .expect("try expression typed");
    assert_eq!(
        try_ty.nullability(db),
        Nullability::Nullable,
        "try {{ \"ok\" }} catch (e: Throwable) {{ null }} must infer nullable String?"
    );
    assert!(
        matches!(try_ty.kind(db), TypeKind::Applied { base, .. } if base.fqn_ref(db).class_path.last().map(|s| s.as_str()) == Some("String")),
        "expected String?, got {:?}",
        try_ty.kind(db)
    );
}

#[test]
fn java_missing_return_value_with_unknown_return_type_never_leaks_error() {
    let (mut fixture, sf) = TestDb::single_java("class C { Unknown f() { return; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
    let result = crate::infer_compat::inference(db, func);
    for diag in &result.diagnostics {
        assert_ne!(
            diag.kind,
            DiagnosticKind::MissingReturnValue,
            "unresolved return type must not emit MissingReturnValue with <error>: {diag:?}"
        );
        for arg in &diag.args {
            assert!(
                !arg.contains("<error>"),
                "diagnostic must never leak <error>: {diag:?}"
            );
        }
    }
}
