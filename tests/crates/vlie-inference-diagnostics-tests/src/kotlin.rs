// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Body, Expr, FunctionLoc, Stmt};
use vlie_inference_context::context::LambdaReceiver;
use vlie_inference_diagnostics::{
    block_value, check_dsl_scopes, check_unexpected_type, is_type_as_value,
    record_implicit_return_calls,
};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;

use crate::support::{calls, class, context, count, exprs, java, owner};

#[test]
fn block_value_prefers_tail_to_last_statement() {
    let mut body = Body::default();
    let last = body.exprs.alloc(Expr::Missing);
    let tail = body.exprs.alloc(Expr::Missing);
    let stmt = body.stmts.alloc(Stmt::Expr(last));
    let block = body.exprs.alloc(Expr::Block {
        stmts: Box::new([stmt]),
        tail: Some(tail),
        label: None,
    });
    assert_eq!(block_value(&body, block), Some(tail));
    body.exprs[block] = Expr::Block {
        stmts: Box::new([stmt]),
        tail: None,
        label: None,
    };
    assert_eq!(block_value(&body, block), Some(last));
    body.exprs[block] = Expr::Block {
        stmts: Box::new([]),
        tail: None,
        label: None,
    };
    assert_eq!(block_value(&body, block), None);
    assert_eq!(block_value(&body, last), None);
}

#[test]
fn block_ending_in_declaration_has_no_value() {
    let (mut db, file) = TestDb::single_kotlin("fun run() { val x = 1 }");
    db.seal_workspace();
    let ctx = context(&db, file, 0, 0);
    let body = &ctx.bwsm.body;
    let root = body.body_expr.unwrap();
    assert!(matches!(body.exprs[root], Expr::Block { .. }));
    assert_eq!(block_value(body, root), None);
}

#[test]
fn omitted_return_call_records_only_expression_body_with_no_explicit_type() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Use { fun implicit() = 1; fun explicit(): Int = 1; fun block() {} ; fun run() { implicit(); explicit(); block() } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 3);
    let tid = owner(&ctx, "", "Use");
    let implicit = calls(&ctx, "implicit")[0];
    for (name, index) in [("implicit", 0), ("explicit", 1), ("block", 2)] {
        let site = calls(&ctx, name)[0];
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((tid, index)));
    }
    record_implicit_return_calls(&mut ctx);
    assert_eq!(ctx.implicit_return_calls.len(), 1);
    let read = ctx.implicit_return_calls[&implicit];
    let expected = FunctionLoc::of_member(
        ctx.db,
        file.file_id(ctx.db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    assert_eq!(read.function, expected);
    assert!(!read.smart_cast);
}

#[test]
fn java_call_does_not_record_an_implicit_return_read() {
    let (db, file) = java("class Use { int value() { return 1; } void run() { value(); } }");
    let mut ctx = context(&db, file, 0, 1);
    let tid = owner(&ctx, "", "Use");
    let site = calls(&ctx, "value")[0];
    ctx.in_progress
        .call_resolutions
        .insert(site, Some((tid, 0)));
    record_implicit_return_calls(&mut ctx);
    assert!(ctx.implicit_return_calls.is_empty());
}

#[test]
fn kotlin_type_name_is_not_java_wrong_kind_diagnostic() {
    let (mut db, file) = TestDb::single_kotlin("class Use { fun run() { val x = Use } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let tid = owner(&ctx, "", "Use");
    let sites = exprs(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == "Use")),
    );
    assert_eq!(sites.len(), 1);
    ctx.in_progress
        .path_resolutions
        .insert(sites[0], ResolvedName::Type(tid));
    assert!(!is_type_as_value(&ctx, sites[0]));
    check_unexpected_type(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::UnexpectedType), 0);
}

#[test]
fn nearer_dsl_receiver_hides_outer_dispatch_only_when_markers_match() {
    for annotated in [false, true] {
        let mut db = TestDb::new();
        db.add_kotlin("package kotlin\nannotation class DslMarker");
        db.add_kotlin("@DslMarker annotation class Marker");
        db.add_kotlin("@Marker class Outer { fun member() {} }");
        db.add_kotlin(if annotated {
            "@Marker class Inner"
        } else {
            "class Inner"
        });
        let (file, _) = db.add_kotlin("fun run() { outer { inner { member() } } }");
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 0);
        let site = calls(&ctx, "member")[0];
        let outer = owner(&ctx, "", "Outer");
        let outer_ty = class(&ctx, "", "Outer");
        let inner_ty = class(&ctx, "", "Inner");
        let scopes = &ctx.bwsm.scopes;
        let chain: Vec<_> = scopes.lambda_scopes(scopes.scope_of(site)).collect();
        assert_eq!(chain.len(), 2);
        for (index, name, ty) in [(0, "inner", inner_ty), (1, "outer", outer_ty)] {
            let call = calls(&ctx, name)[0];
            let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
                panic!("call")
            };
            let lambda = args[0];
            ctx.lambda_receiver_scopes
                .insert(chain[index], LambdaReceiver { lambda, ty });
        }
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((outer, 0)));
        ctx.in_progress
            .dispatch_receiver_types
            .insert(site, outer_ty);
        check_dsl_scopes(&mut ctx);
        assert_eq!(
            count(&ctx, DiagnosticKind::KUnresolvedReference),
            usize::from(annotated)
        );
    }
}
