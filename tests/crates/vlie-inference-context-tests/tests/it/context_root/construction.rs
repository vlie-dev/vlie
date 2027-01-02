// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a new context holds before the walk: nothing found yet, and the facts
//! that the lowered body alone decides.

use std::sync::Arc;

use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{ImplicitParam, Stmt, file_functions, function_body};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::ReturnExpectation;
use vlie_inference_context::state::InferenceStage;
use vlie_name_resolution::import_map::file_import_map;
use vlie_type_model::InferTy;

use crate::support::{context, expr_where, java, kotlin, sources};

/// The context reads the declarations of the compilation its file is in.
#[test]
fn a_context_reads_its_body_through_the_view_of_its_file() {
    let (db, file) = java("class A { int first() { return 1; } int second() { return 2; } }");
    let function = file_functions(&*db, file)[1];
    let body = function_body(&*db, function);
    let ctx = InferenceContext::new(&*db, function, body.clone(), file_import_map(&*db, file));
    assert_eq!(ctx.func, function);
    assert_eq!(ctx.file, file.file_id(&*db));
    assert_eq!(ctx.view, ClassViewKey::of_file(&*db, file.file_id(&*db)));
    assert!(Arc::ptr_eq(&ctx.bwsm, &body));
    assert!(std::ptr::eq(ctx.fim(), &*ctx.file_import_map));
}

#[test]
fn nothing_is_found_before_the_walk() {
    let (db, file) = kotlin("fun f(a: Int): Int = a + 1");
    let ctx = context(&*db, file, 0);
    let found = &ctx.in_progress;
    assert_eq!(found.expr_tys.iter().count(), 0);
    assert_eq!(found.call_resolutions.iter().count(), 0);
    assert_eq!(found.path_resolutions.iter().count(), 0);
    assert_eq!(found.field_resolutions.iter().count(), 0);
    assert_eq!(found.method_ref_resolutions.iter().count(), 0);
    assert!(found.diagnostics.is_empty());
    assert!(ctx.binding_types.is_empty());
    assert!(ctx.in_place_closures.is_empty());
    assert!(ctx.smart_casts.is_empty());
    assert!(!ctx.record_lowering_facts);
    assert!(!ctx.keep_target_captures);
    assert_eq!(ctx.lambda_depth, 0);
}

/// Until the walk reads the declaration, a `return` has an open target, and
/// no expression is expected to have a type.
#[test]
fn a_new_context_expects_nothing() {
    let (db, file) = kotlin("fun f(): Int = 1");
    let ctx = context(&*db, file, 0);
    assert!(matches!(ctx.fn_return, ReturnExpectation::Unknown));
    assert!(matches!(ctx.return_ty, InferTy::Var(_)));
    assert_eq!(ctx.table.peek_resolved(&ctx.return_ty, &*db), None);
    assert!(ctx.current_expected().is_none());
    assert!(ctx.return_target().is_none());
    assert!(ctx.yield_target().is_none());
    assert!(matches!(ctx.stage, InferenceStage::Types));
    assert_eq!(ctx.enclosing_it, ImplicitParam::Unknown);
    assert!(ctx.enclosing_it_calls.is_empty());
}

/// Only Kotlin has smart casts, which a write in a closure makes unstable.
/// A captured local of Java is effectively final (JLS 15.27.2).
#[test]
fn only_a_kotlin_body_has_captured_and_reassigned_locals() {
    let (db, file) = kotlin("fun f() { var x = 1; val g = { x = 2 } }");
    let ctx = context(&*db, file, 0);
    let x = binding(&ctx, "x");
    assert!(!ctx.captured_mutable_locals.is_empty());
    assert!(ctx.has_capture_candidates(ctx.func, x));

    let (db, file) = java("class A { void f() { int x = 1; Runnable g = () -> { x = 2; }; } }");
    let ctx = context(&*db, file, 0);
    let x = binding(&ctx, "x");
    assert!(ctx.captured_mutable_locals.is_empty());
    assert!(!ctx.has_capture_candidates(ctx.func, x));
}

fn binding<'db>(ctx: &InferenceContext<'db>, name: &str) -> vlie_hir_queries::BindingId<'db> {
    let mut bindings = ctx.bwsm.body.bindings.iter();
    bindings
        .find_map(|(id, binding)| (binding.name == name).then_some(id))
        .expect("the local")
}

/// A branch can leave a variable to the others only in Kotlin: a Java
/// conditional is typed against its target (JLS 15.25).
#[test]
fn only_a_kotlin_body_has_branch_results() {
    let (db, file) = kotlin("fun f(c: Boolean) = if (c) 1 else 2");
    let ctx = context(&*db, file, 0);
    assert_eq!(sources(&ctx, ctx.kotlin_branch_results.clone()), ["1", "2"]);

    let (db, file) = java("class A { int f(boolean c) { return c ? 1 : 2; } }");
    let ctx = context(&*db, file, 0);
    assert!(ctx.kotlin_branch_results.is_empty());
}

/// The index is of this body alone, which another body of the file shares
/// nothing with.
#[test]
fn each_body_has_places_of_its_own() {
    let (db, file) = kotlin("fun f() { g(1) }\nfun g(x: Int) { f(); g(2) }");
    let first = context(&*db, file, 0);
    let second = context(&*db, file, 1);
    assert_eq!(sources(&first, first.call_arguments.clone()), ["1"]);
    assert_eq!(sources(&second, second.call_arguments.clone()), ["2"]);
}

/// A body with a syntax error has the places of what was read.
#[test]
fn a_body_with_an_error_keeps_the_places_that_were_read() {
    let (db, file) = kotlin("fun f() { g(1, ) ; h( }");
    let ctx = context(&*db, file, 0);
    assert!(sources(&ctx, ctx.call_arguments.clone()).contains(&"1".to_string()));
}

/// A member with no body has a context that says nothing.
#[test]
fn a_member_without_a_body_has_no_places() {
    let (db, file) = java("class A { void f() {} } abstract class B { abstract void g(); }");
    for index in 0..file_functions(&*db, file).len() {
        let ctx = context(&*db, file, index);
        assert!(ctx.call_arguments.is_empty(), "{index}");
        assert!(ctx.call_receivers.is_empty(), "{index}");
        assert!(ctx.lambda_results.is_empty(), "{index}");
        assert!(ctx.safe_call_inner.is_empty(), "{index}");
    }
}

#[test]
fn a_statement_has_a_position_and_its_value_the_same_body() {
    let (db, file) = kotlin("fun f() { val x = 1 }");
    let ctx = context(&*db, file, 0);
    let (_, statement) = ctx.bwsm.body.stmts.iter().next().expect("the declaration");
    let Stmt::Let {
        initializer: Some(value),
        ..
    } = statement
    else {
        panic!("a declaration with a value")
    };
    let literal = expr_where(&ctx, |expr| {
        matches!(expr, vlie_hir_queries::Expr::Literal(_))
    });
    assert_eq!(*value, literal);
}
