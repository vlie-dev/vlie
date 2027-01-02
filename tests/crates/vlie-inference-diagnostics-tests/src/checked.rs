// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_diagnostics::{argument_exceptions, check_exceptions, checked::callback_thrown};
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Type};

use crate::support::{calls, class, context, count, exprs, owner};

fn exceptions(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    for stub in [
        "package java.lang; public class Object {}",
        "package java.lang; public class Throwable extends Object {}",
        "package java.lang; public class Exception extends Throwable {}",
        "package java.lang; public class RuntimeException extends Exception {}",
        "package java.lang; public class Error extends Throwable {}",
        "package java.io; public class IOException extends Exception {}",
    ] {
        db.add_java(stub);
    }
    db.seal_workspace();
    (db, file)
}

#[test]
fn unhandled_checked_call_reports_but_runtime_exception_does_not() {
    let (db, file) = exceptions(
        "import java.io.IOException; class Use { void io() throws IOException {} void unchecked() throws RuntimeException {} void run() { io(); unchecked(); } }",
    );
    let mut ctx = context(&db, file, 0, 2);
    let use_type = owner(&ctx, "", "Use");
    for (name, index) in [("io", 0), ("unchecked", 1)] {
        let sites = calls(&ctx, name);
        assert_eq!(sites.len(), 1);
        ctx.in_progress
            .call_resolutions
            .insert(sites[0], Some((use_type, index)));
    }
    check_exceptions(&mut ctx);
    let kind = DiagnosticKind::UnreportedCheckedException;
    assert_eq!(count(&ctx, kind), 1);
    let diagnostic = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    assert!(
        diagnostic
            .args
            .iter()
            .any(|arg| arg.contains("IOException"))
    );
}

#[test]
fn declared_supertype_and_matching_catch_cover_checked_call() {
    let (db, file) = exceptions(
        "import java.io.IOException; class Use { void io() throws IOException {} void declared() throws Exception { io(); } void caught() { try { io(); } catch(IOException e) {} } }",
    );
    for index in [1, 2] {
        let mut ctx = context(&db, file, 0, index);
        let use_type = owner(&ctx, "", "Use");
        let sites = calls(&ctx, "io");
        assert_eq!(sites.len(), 1);
        ctx.in_progress
            .call_resolutions
            .insert(sites[0], Some((use_type, 0)));
        check_exceptions(&mut ctx);
        assert_eq!(count(&ctx, DiagnosticKind::UnreportedCheckedException), 0);
        assert_eq!(count(&ctx, DiagnosticKind::ExceptionNeverThrownInTry), 0);
    }
}

#[test]
fn never_thrown_exception_requires_known_call_resolution() {
    let (db, file) = exceptions(
        "import java.io.IOException; class Use { void clean() {} void run() { try { clean(); } catch(IOException e) {} } }",
    );
    let mut ctx = context(&db, file, 0, 1);
    let site = calls(&ctx, "clean")[0];
    check_exceptions(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::ExceptionNeverThrownInTry), 0);
    let use_type = owner(&ctx, "", "Use");
    ctx.in_progress
        .call_resolutions
        .insert(site, Some((use_type, 0)));
    check_exceptions(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::ExceptionNeverThrownInTry), 1);
}

#[test]
fn argument_without_throwable_is_known_only_when_it_does_not_call() {
    let (mut db, file) = TestDb::single_java(
        "class Use { int value() { return 1; } int call() { return value(); } }",
    );
    db.seal_workspace();
    let mut plain = context(&db, file, 0, 0);
    assert_eq!(argument_exceptions(&mut plain), Some(Vec::new()));
    let mut call = context(&db, file, 0, 1);
    assert_eq!(argument_exceptions(&mut call), None);
}

#[test]
fn argument_exception_collection_deduplicates_and_requires_known_callees() {
    let (db, file) = exceptions(
        "import java.io.IOException; class Use { void io() throws IOException {} void run(){ io(); io(); } }",
    );
    let mut ctx = context(&db, file, 0, 1);
    let use_type = owner(&ctx, "", "Use");
    let sites = calls(&ctx, "io");
    assert_eq!(sites.len(), 2);
    ctx.in_progress
        .call_resolutions
        .insert(sites[0], Some((use_type, 0)));
    assert_eq!(argument_exceptions(&mut ctx), None);
    ctx.in_progress
        .call_resolutions
        .insert(sites[1], Some((use_type, 0)));
    let expected = class(&ctx, "java.io", "IOException");
    assert_eq!(argument_exceptions(&mut ctx), Some(vec![expected]));
    assert_eq!(count(&ctx, DiagnosticKind::UnreportedCheckedException), 0);
}

#[test]
fn callback_lambda_requires_typed_body_and_collects_only_checked_throws() {
    let (db, file) = exceptions(
        "import java.io.IOException; class Use { void io() throws IOException {} void unchecked() throws RuntimeException {} void run(){ Object x = () -> { io(); unchecked(); }; } }",
    );
    let mut ctx = context(&db, file, 0, 2);
    let lambdas = exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 1);
    let lambda = lambdas[0];
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("lambda")
    };
    assert_eq!(callback_thrown(&ctx, lambda), None);
    let use_type = owner(&ctx, "", "Use");
    for (name, index) in [("io", 0), ("unchecked", 1)] {
        let site = calls(&ctx, name)[0];
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((use_type, index)));
    }
    let unit = Type::new_unit(ctx.db);
    ctx.in_progress.record_expr(body, InferTy::Resolved(unit));
    assert_eq!(
        callback_thrown(&ctx, lambda),
        Some(vec![class(&ctx, "java.io", "IOException")])
    );
    assert_eq!(callback_thrown(&ctx, body), None);
}

#[test]
fn callback_method_reference_uses_selected_declaration() {
    let (db, file) = exceptions(
        "import java.io.IOException; class Use { static void io() throws IOException {} static void ok() {} void run() { Object x = Use::io; Object y = Use::ok; } }",
    );
    let mut ctx = context(&db, file, 0, 2);
    let use_type = owner(&ctx, "", "Use");
    for (name, index, throws) in [
        ("io", 0, vec![class(&ctx, "java.io", "IOException")]),
        ("ok", 1, Vec::new()),
    ] {
        let refs = exprs(
            &ctx,
            |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == name),
        );
        assert_eq!(refs.len(), 1);
        let site = refs[0];
        assert_eq!(callback_thrown(&ctx, site), None);
        ctx.in_progress
            .method_ref_resolutions
            .insert(site, Some((use_type, index)));
        assert_eq!(callback_thrown(&ctx, site), Some(throws));
    }
}

#[test]
fn intersection_receiver_abstract_throws_intersect_known_declarations() {
    for (second_throws, expected) in [
        ("throws java.io.IOException", Some("IOException")),
        ("throws Exception", Some("Exception")),
        ("", None),
    ] {
        let source = format!(
            "interface A {{ void io() throws Exception; }} interface B {{ void io() {second_throws}; }} class Use {{ <T extends A & B> void run(T value) {{ value.io(); }} }}"
        );
        let (db, file) = exceptions(&source);
        let mut ctx = context(&db, file, 2, 0);
        let a = class(&ctx, "", "A");
        let b = class(&ctx, "", "B");
        let intersection = Type::new(
            ctx.db,
            vlie_type_model::TypeKind::Intersection(Box::new([a, b])),
            vlie_type_model::Nullability::NotNull,
        );
        let site = calls(&ctx, "io")[0];
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[site]
        else {
            panic!("receiver")
        };
        let owner = owner(&ctx, "", "A");
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(intersection));
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((owner, 0)));
        let expected_set: Vec<_> = expected
            .into_iter()
            .map(|name| {
                class(
                    &ctx,
                    if name == "IOException" {
                        "java.io"
                    } else {
                        "java.lang"
                    },
                    name,
                )
            })
            .collect();
        assert_eq!(argument_exceptions(&mut ctx), Some(expected_set));
        check_exceptions(&mut ctx);
        let kind = DiagnosticKind::UnreportedCheckedException;
        assert_eq!(count(&ctx, kind), usize::from(expected.is_some()));
        if let Some(name) = expected {
            let diagnostic = ctx
                .in_progress
                .diagnostics
                .iter()
                .find(|d| d.kind == kind)
                .unwrap();
            assert!(diagnostic.args.iter().any(|arg| arg.ends_with(name)));
        }
    }
}

#[test]
fn intersection_receiver_with_unknown_abstract_throws_leaves_catch_unknown() {
    let (db, file) = exceptions(
        "interface A { void io() throws Exception; } interface B { void io() throws Missing; } class Use { <T extends A & B> void run(T value) { try { value.io(); } catch(java.io.IOException e) {} } }",
    );
    let mut ctx = context(&db, file, 2, 0);
    let a = class(&ctx, "", "A");
    let b = class(&ctx, "", "B");
    let intersection = Type::new(
        ctx.db,
        vlie_type_model::TypeKind::Intersection(Box::new([a, b])),
        vlie_type_model::Nullability::NotNull,
    );
    let site = calls(&ctx, "io")[0];
    let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[site]
    else {
        panic!("call")
    };
    let owner = owner(&ctx, "", "A");
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(intersection));
    ctx.in_progress
        .call_resolutions
        .insert(site, Some((owner, 0)));
    assert_eq!(argument_exceptions(&mut ctx), None);
    check_exceptions(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::UnreportedCheckedException), 0);
    assert_eq!(count(&ctx, DiagnosticKind::ExceptionNeverThrownInTry), 0);
}

#[test]
fn nested_handlers_cover_inner_call_and_rethrow_but_not_finally_outside_handler() {
    let source = "import java.io.IOException; class Use { void io() throws IOException {} void run() { try { try { io(); } catch(IOException e) { throw e; } } catch(Exception e) {} finally { io(); } } }";
    let (db, file) = exceptions(source);
    let mut ctx = context(&db, file, 0, 1);
    let owner = owner(&ctx, "", "Use");
    let sites = calls(&ctx, "io");
    assert_eq!(sites.len(), 2);
    for &site in &sites {
        ctx.in_progress
            .call_resolutions
            .insert(site, Some((owner, 0)));
    }
    let io = class(&ctx, "java.io", "IOException");
    let throw = exprs(&ctx, |e| matches!(e, Expr::Throw(_)))[0];
    let Expr::Throw(value) = ctx.bwsm.body.exprs[throw] else {
        panic!("throw")
    };
    let binding = ctx.bwsm.scopes.local_named(value, "e").unwrap();
    ctx.in_progress
        .path_resolutions
        .insert(value, vlie_name_resolution::ResolvedName::Local(binding));
    ctx.in_progress.record_expr(value, InferTy::Resolved(io));
    let kind = DiagnosticKind::UnreportedCheckedException;
    check_exceptions(&mut ctx);
    assert_eq!(count(&ctx, kind), 1);
    assert_eq!(count(&ctx, DiagnosticKind::ExceptionNeverThrownInTry), 0);
    let diagnostic = ctx
        .in_progress
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .unwrap();
    assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(sites[1]));
}

#[test]
fn deeply_nested_rethrows_preserve_checked_type_at_direct_pass_boundary() {
    let depth = 80;
    let mut body = String::from("io();");
    for _ in 0..depth {
        body = format!("try {{ {body} }} catch (java.io.IOException e) {{ throw e; }}");
    }
    let source = format!(
        "class Use {{ void io() throws java.io.IOException {{}} void run() throws java.io.IOException {{ {body} }} }}"
    );
    let (db, file) = exceptions(&source);
    let mut ctx = context(&db, file, 0, 1);
    let tid = owner(&ctx, "", "Use");
    let site = calls(&ctx, "io")[0];
    ctx.in_progress
        .call_resolutions
        .insert(site, Some((tid, 0)));
    let throws = exprs(&ctx, |e| matches!(e, Expr::Throw(_)));
    assert_eq!(throws.len(), depth);
    let io = class(&ctx, "java.io", "IOException");
    for throw in throws {
        let Expr::Throw(value) = ctx.bwsm.body.exprs[throw] else {
            panic!("throw")
        };
        let binding = ctx.bwsm.scopes.local_named(value, "e").unwrap();
        ctx.in_progress
            .path_resolutions
            .insert(value, vlie_name_resolution::ResolvedName::Local(binding));
        ctx.in_progress.record_expr(value, InferTy::Resolved(io));
    }
    assert_eq!(argument_exceptions(&mut ctx), Some(vec![io]));
    check_exceptions(&mut ctx);
    assert_eq!(count(&ctx, DiagnosticKind::UnreportedCheckedException), 0);
    assert_eq!(count(&ctx, DiagnosticKind::ExceptionNeverThrownInTry), 0);
}
