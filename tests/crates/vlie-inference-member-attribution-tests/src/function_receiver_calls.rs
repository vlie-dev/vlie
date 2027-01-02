// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context, function};
use vlie_hir_queries::Expr;
use vlie_inference_member_attribution::function_receiver_calls::*;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

#[test]
fn invocation_candidates_put_explicit_receiver_before_parameters() {
    let (mut fixture, file) = TestDb::single_kotlin("class A\nfun f() { g() }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let receiver = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let unit = Type::new_unit(ctx.db);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .expect("call");
    assert!(function_invocations(&ctx, call, int).is_empty());
    let plain = function(ctx.db, None, &[int], unit, Nullability::NotNull);
    let candidates = function_invocations(&ctx, call, plain);
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].params, vec![int]);
    assert_eq!(candidates[0].called_on, Some(plain));
    assert_eq!(candidates[0].result.probe(), unit);
    let extension = function(ctx.db, Some(receiver), &[int], unit, Nullability::NotNull);
    let candidates = function_invocations(&ctx, call, extension);
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].params, vec![receiver, int]);
    assert_eq!(candidates[0].extended, None);
}

#[test]
fn receiver_function_parameters_require_compatible_nonnull_receiver() {
    let (mut fixture, file) = TestDb::single_kotlin("class A\nclass B\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let nullable_a = Type::new(ctx.db, a.kind(ctx.db).clone(), Nullability::Nullable);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let result = Type::new_unit(ctx.db);
    let plain = function(ctx.db, None, &[int], result, Nullability::NotNull);
    let extension = function(ctx.db, Some(a), &[int], result, Nullability::NotNull);
    assert!(receiver_function_params(&ctx, plain, a).is_none());
    assert!(receiver_function_params(&ctx, extension, b).is_none());
    assert!(receiver_function_params(&ctx, extension, nullable_a).is_none());
    assert_eq!(
        receiver_function_params(&ctx, extension, a),
        Some((&[int][..], result))
    );
    assert!(takes_receiver(&ctx, &InferTy::Resolved(extension), a));
    assert!(!takes_receiver(&ctx, &InferTy::Resolved(extension), b));
    assert!(!takes_receiver(&ctx, &InferTy::Resolved(plain), a));
    assert!(takes_receiver(
        &ctx,
        &InferTy::Resolved(Type::new_error(ctx.db)),
        a
    ));
}

#[test]
fn implicit_extension_receiver_adds_second_invocation_candidate() {
    let (mut fixture, file) =
        TestDb::single_kotlin("open class Base\nclass Owner : Base() { fun f() { g() } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let formal = applied(ctx.db, class(ctx.db, "Base"), vec![]);
    let actual = applied(ctx.db, class(ctx.db, "Owner"), vec![]);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let result = Type::new_unit(ctx.db);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .expect("call");
    let value = function(ctx.db, Some(formal), &[int], result, Nullability::NotNull);
    let candidates = function_invocations(&ctx, call, value);
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].params, vec![formal, int]);
    assert_eq!(candidates[0].extended, None);
    assert_eq!(candidates[1].params, vec![int]);
    assert_eq!(candidates[1].extended, Some(formal));
    assert_eq!(candidates[1].called_on, Some(actual));
    assert_eq!(candidates[1].result.probe(), result);
}

#[test]
fn receiver_function_accepts_nullable_formal_and_checks_invariant_args() {
    use vlie_type_model::TypeArg;
    let (mut fixture, file) = TestDb::single_kotlin("class Box<T>\nclass A\nclass B\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let base = class(ctx.db, "Box");
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let formal = applied(ctx.db, base, vec![TypeArg::Invariant(a)]);
    let nullable = Type::new(ctx.db, formal.kind(ctx.db).clone(), Nullability::Nullable);
    let incompatible = applied(ctx.db, base, vec![TypeArg::Invariant(b)]);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let f = function(ctx.db, Some(nullable), &[int], int, Nullability::NotNull);
    assert_eq!(
        receiver_function_params(&ctx, f, nullable),
        Some((&[int][..], int))
    );
    assert_eq!(
        receiver_function_params(&ctx, f, formal),
        Some((&[int][..], int))
    );
    assert!(receiver_function_params(&ctx, f, incompatible).is_none());
}

#[test]
fn receiver_presence_walks_flexible_and_intersection_types() {
    use vlie_type_model::{InferVarFlavour, InferVarId, TypeKind};
    let (mut fixture, file) = TestDb::single_kotlin("class A\nclass B\nfun f() {}");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let unit = Type::new_unit(ctx.db);
    let left = function(ctx.db, Some(a), &[], unit, Nullability::NotNull);
    let right = function(ctx.db, Some(b), &[], unit, Nullability::Nullable);
    let flex = Type::new(
        ctx.db,
        TypeKind::Flexible {
            lower: left,
            upper: right,
        },
        Nullability::Unknown,
    );
    let conjunction = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([left, right, left])),
        Nullability::NotNull,
    );
    for value in [flex, conjunction] {
        assert!(takes_receiver(&ctx, &InferTy::Resolved(value), a));
        assert!(takes_receiver(&ctx, &InferTy::Resolved(value), b));
    }
    let open = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    assert!(takes_receiver(&ctx, &InferTy::Resolved(open), a));
    let unresolved = ctx.table.fresh_var();
    assert!(takes_receiver(&ctx, &unresolved, a));
    assert!(!takes_receiver(&ctx, &InferTy::IntLiteral, a));
}
