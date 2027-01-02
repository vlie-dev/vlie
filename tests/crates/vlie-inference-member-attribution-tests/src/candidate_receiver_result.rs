// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context};
use vlie_inference_context::state::Receiver;
use vlie_inference_member_attribution::candidate_receiver_result::receiver_result;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

#[test]
fn receiver_result_substitutes_owner_arguments_and_keeps_unrelated_results() {
    let (mut fixture, file) = TestDb::single_java("class Value {} class Box<T> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let owner = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let typed = applied(ctx.db, owner, vec![TypeArg::Invariant(value)]);
    assert_eq!(
        receiver_result(&ctx, owner, param, Receiver::written(typed)),
        value
    );
    let other = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert_eq!(
        receiver_result(&ctx, owner, other, Receiver::written(typed)),
        other
    );
    assert_eq!(
        receiver_result(&ctx, owner, param, Receiver::written(other)),
        param
    );
}

#[test]
fn self_bounded_star_receiver_keeps_original_subclass_for_chain() {
    let (mut fixture, file) = TestDb::single_java(
        "class Self<T extends Self<T>> {} class Sub extends Self<Sub> {} class C { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let owner = class(ctx.db, "Self");
    let sub = applied(ctx.db, class(ctx.db, "Sub"), vec![]);
    let nullable_sub = Type::new(ctx.db, sub.kind(ctx.db).clone(), Nullability::Nullable);
    let star = applied(ctx.db, owner, vec![TypeArg::Star]);
    let declared = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    assert_eq!(
        receiver_result(
            &ctx,
            owner,
            declared,
            Receiver {
                ty: star,
                whole: nullable_sub,
                written: Some(nullable_sub)
            }
        ),
        sub
    );
    let invariant = applied(ctx.db, owner, vec![TypeArg::Invariant(sub)]);
    assert_eq!(
        receiver_result(&ctx, owner, declared, Receiver::written(invariant)),
        sub
    );
}

#[test]
fn receiver_result_projects_wildcard_into_nested_return_type() {
    let (mut fixture, file) =
        TestDb::single_java("class Value {} class Box<T> {} class Container<T> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let owner = class(ctx.db, "Container");
    let box_id = class(ctx.db, "Box");
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let declared = applied(ctx.db, box_id, vec![TypeArg::Invariant(param)]);
    let receiver = applied(ctx.db, owner, vec![TypeArg::Covariant(value)]);
    let projected = receiver_result(&ctx, owner, declared, Receiver::written(receiver));
    assert!(
        matches!(projected.kind(ctx.db),TypeKind::Applied {base,args,..} if *base==box_id&&matches!(args.as_ref(),[TypeArg::Covariant(t)] if *t==value))
    );
}
