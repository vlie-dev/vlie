// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The link-time hooks of the walk in a binary that links the providers the
//! `it` binary has to be without, and leaves out the one it has.

use std::sync::Arc;

use vlie_hir_queries::Expr;
use vlie_hir_queries::ExprId;
use vlie_hir_queries::ExprTypeMap;
use vlie_hir_queries::InferenceResult;
use vlie_hir_queries::file_functions;
use vlie_inference_context::state::BodyInferenceWithFacts;
use vlie_inference_context::state::BodyLoweringFacts;
use vlie_inference_context::walk_query_hooks::CallbackThrownProvider;
use vlie_inference_context::walk_query_hooks::LoweringInferenceProvider;
use vlie_inference_context::walk_query_hooks::SamSignatureProvider;
use vlie_inference_context::walk_query_hooks::body_inference_with_facts;
use vlie_inference_context::walk_query_hooks::callback_thrown;
use vlie_inference_context::walk_query_hooks::kotlin_member_hidden;
use vlie_inference_context::walk_query_hooks::resolve_narrow_target;
use vlie_inference_context::walk_query_hooks::resolve_type_ref_in_body_scope;
use vlie_inference_context::walk_query_hooks::sam_function_shape;
use vlie_item_tree::Name;
use vlie_item_tree::TypeRef;
use vlie_salsa::DeclOrigin;
use vlie_salsa::FqName;
use vlie_salsa::TypeId;
use vlie_test_support as _;
use vlie_type_model::Nullability;
use vlie_type_model::PrimitiveType;
use vlie_type_model::Type;

#[path = "it/support.rs"]
#[expect(dead_code, reason = "the `it` binary uses the rest")]
mod support;

use support::context;
use support::expr_where;
use support::java;

inventory::submit! {
    LoweringInferenceProvider {
        // The result has one type for each member the class has before the body.
        body_inference_with_facts: |db, func| {
            let index = func.member(db).expect("a member") as usize;
            let slots = vec![Some(Type::new_unit(db)); index + 1];
            let mut result = InferenceResult::empty();
            result.expr_types = ExprTypeMap::from_slots(slots);
            BodyInferenceWithFacts {
                result: Arc::new(result),
                facts: Arc::new(BodyLoweringFacts::empty()),
            }
        },
    }
}

inventory::submit! {
    CallbackThrownProvider {
        callback_thrown: |ctx, arg| {
            matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. })
                .then(|| vec![Type::new_unit(ctx.db)])
        },
    }
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: |ty, ctx| {
            let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
            (ty == int).then(|| (None, vec![ty], Type::new_unit(ctx.db), true))
        },
    }
}

#[test]
fn a_linked_inference_answers_for_the_body_it_is_asked_for() {
    let (db, file) = java("class A { void first() {} void second() {} }");
    let db = db.db();
    let bodies = file_functions(db, file);
    for (body, types) in [(bodies[0], 1), (bodies[1], 2)] {
        let inferred = body_inference_with_facts(db, body);
        assert_eq!(inferred.result.expr_types.iter().count(), types);
    }
}

#[test]
fn a_linked_callback_reader_gets_the_argument() {
    let (db, file) = java("class A { void m() { run(() -> { }); } }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let lambda = expr_where(&ctx, |expr| matches!(expr, Expr::Lambda { .. }));
    let call: ExprId<'_> = expr_where(&ctx, |expr| matches!(expr, Expr::Call { .. }));
    assert_eq!(
        callback_thrown(&ctx, lambda),
        Some(vec![Type::new_unit(db)])
    );
    assert_eq!(callback_thrown(&ctx, call), None);
}

#[test]
fn a_linked_signature_reader_gets_the_type() {
    let (db, file) = java("class A { void m() {} }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let unit = Type::new_unit(db);
    let shape = (None, vec![int], unit, true);
    assert_eq!(sam_function_shape(int, &ctx), Some(shape));
    assert_eq!(sam_function_shape(unit, &ctx), None);
}

#[test]
fn a_body_scope_without_its_resolver_knows_no_type_place_or_hidden_member() {
    let (db, file) = java("class A { int m(int x) { return x; } }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let read = expr_where(&ctx, |expr| matches!(expr, Expr::Path(_)));
    assert_eq!(resolve_narrow_target(&ctx, read), None);
    let written = TypeRef::named([], Name::new("A"));
    let given = resolve_type_ref_in_body_scope(&ctx, &written, None);
    assert_eq!(given, Type::new_error(db));
    assert_eq!(given.nullability(db), Nullability::NotNull);
    let class = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["A"]));
    assert!(!kotlin_member_hidden(&ctx, class, class, 0));
}
