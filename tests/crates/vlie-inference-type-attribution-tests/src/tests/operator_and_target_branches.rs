// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::implicit_parameter_inference as implicit;
use attribution::intrinsic_operator_attribution as operators;
use vlie_hir_queries::{ImplicitParam, ParameterlessLambda};
use vlie_inference_context::state::ImplicitIt;
use vlie_name_resolution::ConventionName as C;
use vlie_type_model::InferVarFlavour;

#[test]
fn branch_open_result_is_consumed_only_by_an_informing_frame_or_return() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f(x: Int) { produce { it }; x; 1 }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let literal = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    let name = expression(&ctx, |e| matches!(e, Expr::Path(p) if p.segments[0] == "x"));
    let id = ctx.pcla.variable(call, 0);
    let ty = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let other = int(ctx.db);
    let target = Expected::Type(InferTy::Resolved(ty));
    ctx.open_calls.insert(call);
    assert!(implicit::is_open_result(&ctx, ty));
    assert!(!implicit::is_open_result(&ctx, other));
    implicit::inform_by_return(&mut ctx, &Expected::Unknown, name);
    implicit::inform_by_return(&mut ctx, &target, literal);
    assert!(implicit::is_open_result(&ctx, ty));
    implicit::inform_by_return(&mut ctx, &target, name);
    assert!(!implicit::is_open_result(&ctx, ty));

    ctx.open_calls.insert(call);
    ctx.push_expected(target);
    assert!(matches!(implicit::inform(&mut ctx), Expected::Type(InferTy::Resolved(t)) if t == ty));
    assert!(!implicit::is_open_result(&ctx, ty));
    ctx.push_expected(Expected::Unknown);
    assert!(matches!(implicit::inform(&mut ctx), Expected::Unknown));
}

#[test]
fn branch_implicit_it_uses_the_own_or_enclosing_lambda_state() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { consume { it } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let own = ParameterlessLambda::Own(lambda);
    let enclosing = ParameterlessLambda::Enclosing;
    let ty = int(ctx.db);
    assert_eq!(
        implicit::inside(&ctx, own)
            .expect("unknown own parameter")
            .ty,
        None
    );
    ctx.implicit_its.insert(
        lambda,
        Some(ImplicitIt {
            lambda: own,
            ty: Some(ty),
        }),
    );
    assert_eq!(
        implicit::inside(&ctx, own).expect("typed own parameter").ty,
        Some(ty)
    );
    ctx.implicit_its.insert(lambda, None);
    assert!(implicit::inside(&ctx, own).is_none());
    ctx.enclosing_it = ImplicitParam::Unknown;
    assert_eq!(
        implicit::inside(&ctx, enclosing)
            .expect("unknown enclosing parameter")
            .ty,
        None
    );
    ctx.enclosing_it = ImplicitParam::Typed(ty);
    assert_eq!(
        implicit::inside(&ctx, enclosing)
            .expect("typed enclosing parameter")
            .ty,
        Some(ty)
    );
    ctx.enclosing_it = ImplicitParam::Absent;
    assert!(implicit::inside(&ctx, enclosing).is_none());
}

#[test]
fn branch_implicit_smart_cast_requires_a_declared_type_and_stricter_target() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box
fun f() { consume { it } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let lambda = ParameterlessLambda::Own(expression(&ctx, |e| matches!(e, Expr::Lambda { .. })));
    let read = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "it"),
    );
    let ty = applied(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "", "Box").expect("Box"),
        vec![],
    );
    let nullable = ty.with_top_nullability(ctx.db, Nullability::Nullable);
    ctx.record_lowering_facts = true;
    implicit::note_smart_cast(&mut ctx, read, ImplicitIt { lambda, ty: None }, ty);
    assert!(!ctx.smart_casts.contains(&read));
    implicit::note_smart_cast(
        &mut ctx,
        read,
        ImplicitIt {
            lambda,
            ty: Some(nullable),
        },
        ty,
    );
    assert!(ctx.smart_casts.contains(&read));
    assert_eq!(
        ctx.smart_cast_declared_types.get(&read),
        Some(&(nullable, ty))
    );
    implicit::note_smart_cast(
        &mut ctx,
        read,
        ImplicitIt {
            lambda,
            ty: Some(ty),
        },
        ty,
    );
    assert!(!ctx.smart_casts.contains(&read));
    assert!(!ctx.smart_cast_declared_types.contains_key(&read));
    implicit::note_smart_cast(
        &mut ctx,
        read,
        ImplicitIt {
            lambda,
            ty: Some(ty),
        },
        nullable,
    );
    assert!(!ctx.smart_casts.contains(&read));
}

#[test]
fn branch_binary_intrinsics_distinguish_character_numeric_unsigned_boolean_and_text() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin\nclass UInt\nclass ULong\nclass String\nclass Int");
    let (file, _) = fixture.add_kotlin("fun f() { call(1) }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let arg = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    let ty = |p| Type::new_primitive(ctx.db, p);
    let classifier = |name| {
        applied(
            ctx.db,
            vlie_declaration_index::kotlin_builtin_type_id(ctx.db, name).expect("builtin"),
            vec![],
        )
    };
    let int = ty(P::Int);
    let double = ty(P::Double);
    let char = ty(P::Char);
    let boolean = ty(P::Boolean);
    let unsigned = classifier("UInt");
    let ulong = classifier("ULong");
    let string = classifier("String");
    let nullable = classifier("Int").with_top_nullability(ctx.db, Nullability::Nullable);
    for (case, (receiver, operand, convention, expected)) in [
        (char, int, C::Plus, true),
        (char, char, C::Plus, false),
        (char, char, C::Minus, true),
        (char, int, C::Minus, true),
        (char, int, C::Times, false),
        (char, double, C::Minus, false),
        (int, double, C::Div, true),
        (boolean, int, C::Plus, false),
        (int, char, C::Rem, false),
        (unsigned, ulong, C::Plus, true),
        (unsigned, int, C::Times, false),
        (int, nullable, C::Plus, false),
        (nullable, int, C::Plus, false),
        (string, nullable, C::Plus, true),
        (string, int, C::Times, false),
        (string, string, C::CompareTo, true),
        (string, int, C::CompareTo, false),
        (boolean, boolean, C::CompareTo, true),
        (char, char, C::CompareTo, true),
        (int, double, C::CompareTo, true),
        (unsigned, ulong, C::CompareTo, true),
        (int, nullable, C::CompareTo, false),
        (int, char, C::CompareTo, false),
        (int, int, C::Contains, false),
    ]
    .into_iter()
    .enumerate()
    {
        ctx.in_progress
            .expr_tys
            .insert(arg, InferTy::Resolved(operand));
        assert_eq!(
            operators::is_built_in(&ctx, convention, &InferTy::Resolved(receiver), &[arg]),
            expected,
            "case {case}: {convention:?} {receiver:?} {operand:?}"
        );
    }
    assert!(operators::is_built_in(
        &ctx,
        C::Inc,
        &InferTy::Resolved(unsigned),
        &[]
    ));
    assert!(!operators::is_built_in(
        &ctx,
        C::UnaryMinus,
        &InferTy::Resolved(unsigned),
        &[]
    ));
    assert!(!operators::is_built_in(
        &ctx,
        C::Times,
        &InferTy::Resolved(int),
        &[]
    ));
}

#[test]
fn branch_intrinsic_signature_records_selected_parameter_and_every_operand_target() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f(a: Int) { a[0, 1]; a.get(2, 3) }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .collect();
    let (index, base, args) = calls
        .iter()
        .find_map(|&id| operators::index_target(&ctx, id).map(|(base, args)| (id, base, args)))
        .expect("multi-index");
    assert_eq!(args.len(), 2);
    assert!(matches!(ctx.bwsm.body.exprs[base], Expr::Path(_)));
    let ordinary = calls
        .into_iter()
        .find(|&id| id != index)
        .expect("ordinary get");
    assert_eq!(operators::index_target(&ctx, ordinary), None);
    let parameter = int(ctx.db);
    let result = Type::new_primitive(ctx.db, P::Long);
    operators::record_intrinsic_binary(&mut ctx, index, &args, parameter, result);
    let signature = ctx.intrinsic_signatures[&index];
    assert!(
        matches!(signature.kind(ctx.db), TypeKind::Function {receiver:None,params,ret,suspend:false} if params.as_ref()==[parameter] && *ret==result)
    );
    assert_eq!(
        ctx.call_arg_targets[&index].as_slice(),
        &[(args[0], parameter), (args[1], parameter)]
    );
}
