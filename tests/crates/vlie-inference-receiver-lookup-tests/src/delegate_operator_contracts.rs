// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, kotlin, nominal};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_receiver_lookup::delegate_operator_contracts::*;
use vlie_type_model::Type;

#[test]
fn delegation_records_each_operator_in_call_order() {
    let (fixture, file) = kotlin("fun f() { val x by factory() }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let delegate = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .unwrap()
        .0;
    let owner = nominal(db, "p", "Delegate");
    record_delegate_operators(&mut ctx, delegate, vec![(owner, 0), (owner, 2)]);
    record_delegate_operators(&mut ctx, delegate, vec![(owner, 1)]);
    assert_eq!(
        ctx.delegate_operators.get(&delegate).unwrap(),
        &vec![(owner, 0), (owner, 2), (owner, 1)]
    );
    assert_eq!(return_constraint(&ctx, delegate, Type::new_error(db)), None);
    assert!(!shares_delegate_constraints(&ctx, delegate));
    let variable = ctx.pcla.variable(delegate, 0);
    let postponed = Type::new(
        db,
        vlie_type_model::TypeKind::InferVar {
            id: variable,
            flavour: vlie_type_model::InferVarFlavour::BuilderReceiver,
        },
        vlie_type_model::Nullability::NotNull,
    );
    let pending =
        crate::fixture::applied(db, owner, &[vlie_type_model::TypeArg::Invariant(postponed)]);
    ctx.in_progress
        .record_expr(delegate, vlie_type_model::InferTy::Resolved(pending));
    assert!(shares_delegate_constraints(&ctx, delegate));
    ctx.in_progress.record_expr(
        delegate,
        vlie_type_model::InferTy::Resolved(Type::new_unit(db)),
    );
    assert!(!shares_delegate_constraints(&ctx, delegate));
    let block = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Block { .. }))[0];
    ctx.in_progress
        .record_expr(block, vlie_type_model::InferTy::Resolved(pending));
    assert!(!shares_delegate_constraints(&ctx, block));
}

#[test]
fn operator_errors_preserve_scope_code_and_range() {
    let (fixture, file) = kotlin("fun f() {}");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let range = rowan::TextRange::new(1.into(), 5.into());
    push_ambiguity_error(&mut ctx, range, "getValue");
    push_contract_error(
        &mut ctx,
        DelegateContractKinds::LOCAL.missing,
        range,
        &["getValue"],
    );
    push_contract_error(
        &mut ctx,
        DelegateContractKinds::MEMBER.none_applicable,
        range,
        &["setValue"],
    );
    let diags = &ctx.in_progress.diagnostics;
    assert_eq!(diags.len(), 3);
    assert_eq!(diags[0].kind, DiagnosticKind::KConventionCallAmbiguity);
    assert_eq!(diags[1].kind, DiagnosticKind::KDelegateOperatorMissing);
    assert_eq!(
        diags[2].kind,
        DiagnosticKind::KDelegatedPropertyMemberOperatorNoneApplicable
    );
    assert_eq!(diags[0].range, range);
}

#[test]
fn delegate_constraint_substitutes_factory_type_arguments_only_for_matching_base() {
    use crate::fixture::applied;
    use vlie_inference_context::context::DelegateConstraint;
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    use vlie_type_model::{PrimitiveType, TypeArg};
    let (fixture, file) = kotlin("fun f() = factory()");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let delegate = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .unwrap()
        .0;
    let owner = nominal(db, "p", "Delegate");
    let other = nominal(db, "p", "Other");
    let property_type = ctx.value_type(PrimitiveType::Long);
    let inferred = ctx.value_type(PrimitiveType::Int);
    let getter = placeholder(db, owner, 0);
    let factory = applied(db, owner, &[TypeArg::Invariant(inferred)]);
    assert_eq!(return_constraint(&ctx, delegate, factory), None);
    ctx.delegate_constraints.insert(
        delegate,
        DelegateConstraint::Pending {
            property_type,
            is_property: true,
        },
    );
    assert_eq!(return_constraint(&ctx, delegate, factory), None);
    ctx.delegate_constraints.insert(
        delegate,
        DelegateConstraint::Resolved {
            base: owner,
            getter_result: getter,
            property_type,
        },
    );
    assert_eq!(
        return_constraint(&ctx, delegate, factory),
        Some((inferred, property_type))
    );
    assert_eq!(
        return_constraint(
            &ctx,
            delegate,
            applied(db, other, &[TypeArg::Invariant(inferred)])
        ),
        None
    );
    assert_eq!(return_constraint(&ctx, delegate, inferred), None);
}

#[test]
fn kproperty_star_reads_the_reflection_class_when_available() {
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{TypeArg, TypeKind};
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KProperty<T>");
    let (_, file) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let ty = kproperty_star_type(&ctx).expect("reflection class in view");
    assert!(
        matches!(ty.kind(db), TypeKind::Applied { base, args, .. } if base.fqn(db).display() == "kotlin.reflect.KProperty" && **args == [TypeArg::Star])
    );
}

#[test]
fn declaring_type_uses_member_identity_and_ignores_top_level_or_extension() {
    use crate::fixture::candidate;
    use vlie_name_resolution::ResolvedName;
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = nominal(db, "p", "Owner");
    let mut c = candidate(&ctx, vec![], Type::new_unit(db));
    c.name = ResolvedName::Member {
        owner,
        member_index: 2,
    };
    assert_eq!(declaring_type(&c), Some(owner));
    c.name = ResolvedName::Extension {
        receiver: owner,
        member_index: 2,
    };
    assert_eq!(declaring_type(&c), None);
    c.name = ResolvedName::TopLevelFn {
        file,
        item_index: 0,
    };
    assert_eq!(declaring_type(&c), None);
}

#[test]
fn extension_count_excludes_functions_without_receivers() {
    let (fixture, file) =
        kotlin("class R\nclass S\nfun R.op() {}\nfun S.op() {}\nfun op() {}\nfun f() { op() }");
    let db = fixture.db();
    let ctx = context(db, file, 5, 0);
    let call = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }))[0];
    assert_eq!(extensions_named(&ctx, call, "op"), 2);
    assert_eq!(extensions_named(&ctx, call, "missing"), 0);
}

#[test]
fn specificity_uses_subtyping_and_treats_open_type_parameters_conservatively() {
    use crate::fixture::applied;
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    let (fixture, file) = kotlin("open class A\nclass B: A()\nclass C\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let resolve = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).unwrap(),
            &[],
        )
    };
    let a = resolve("A");
    let b = resolve("B");
    let c = resolve("C");
    let mut checker = vlie_type_relations::SubtypeChecker::new(db, ctx.view);
    assert!(receiver_is_as_specific(&ctx, &mut checker, a, a));
    assert!(receiver_is_as_specific(&ctx, &mut checker, b, a));
    assert!(!receiver_is_as_specific(&ctx, &mut checker, a, b));
    assert!(!receiver_is_as_specific(&ctx, &mut checker, c, a));
    let open = placeholder(db, nominal(db, "p", "Owner"), 0);
    assert!(receiver_is_as_specific(&ctx, &mut checker, open, a));
    assert!(receiver_is_as_specific(&ctx, &mut checker, a, open));
}
