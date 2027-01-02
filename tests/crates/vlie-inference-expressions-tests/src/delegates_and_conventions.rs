// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Delegate contracts and iterator and component conventions.

use super::support::{class, class_id, expr, int_literal, java, kinds, kt};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, Stmt};
use vlie_inference_expressions as expressions;
use vlie_inference_receiver_lookup::delegate_operator_contracts::DelegateContractKinds;
use vlie_test_mocks::inference::PretypedWalk;
use vlie_type_model::{InferTy, PrimitiveType, Type};

#[test]
fn unresolved_delegate_does_not_emit_secondary_contract_error() {
    kt("fun f() { val x by missing }", |mut ctx| {
        let delegate = expr(&ctx, |e| matches!(e, Expr::Path(_)));
        assert!(
            expressions::delegate_contract_attribution::check_delegate_contract::<PretypedWalk>(
                &mut ctx,
                delegate,
                false,
                None,
                DelegateContractKinds::LOCAL,
                false
            )
            .is_none()
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn java_delegate_preparation_cannot_leave_stale_constraints() {
    java("class C { int f() { return 1; } }", |mut ctx| {
        let value = int_literal(&ctx, 1);
        let declared = Type::new_primitive(ctx.db, PrimitiveType::Int);
        let base = class_id(&ctx, "", "C");
        ctx.delegate_constraints.insert(
            value,
            vlie_inference_context::context::DelegateConstraint {
                base,
                getter_result: declared,
                property_type: declared,
            },
        );
        assert!(expressions::delegate_contract_attribution::prepare_delegate_constraint::<PretypedWalk>(&mut ctx, value, Some(&InferTy::Resolved(declared)), true).is_none());
        assert!(!ctx.delegate_constraints.contains_key(&value));
    });
}

#[test]
fn annotated_delegate_preparation_clears_wrapper_and_factory_constraints() {
    kt(
        "fun f() { val x by @Suppress(\"unused\") make() }; class D",
        |mut ctx| {
            let wrapper = expr(&ctx, |e| matches!(e, Expr::Annotated { .. }));
            let factory = ctx.bwsm.body.unannotated(wrapper).expect("wrapped factory");
            assert_ne!(wrapper, factory);
            let ty = class(&ctx, "", "D");
            let base = class_id(&ctx, "", "D");
            for id in [wrapper, factory] {
                ctx.delegate_constraints.insert(
                    id,
                    vlie_inference_context::context::DelegateConstraint {
                        base,
                        getter_result: ty,
                        property_type: ty,
                    },
                );
            }
            assert!(
                expressions::delegate_contract_attribution::prepare_delegate_constraint::<
                    PretypedWalk,
                >(&mut ctx, wrapper, None, false)
                .is_none()
            );
            assert!(!ctx.delegate_constraints.contains_key(&wrapper));
            assert!(!ctx.delegate_constraints.contains_key(&factory));
        },
    );
}

#[test]
fn convention_lookup_reports_ambiguity_only_at_written_range() {
    use expressions::iteration_and_component_conventions::check_componentn_convention_ambiguity;
    kt(
        "fun f(x: Both) = x; interface Left; interface Right; interface Both: Left, Right; operator fun Left.component1(): Left = this; operator fun Right.component1(): Right = this",
        |mut ctx| {
            let written = expr(&ctx, |e| matches!(e, Expr::Path(_) | Expr::LocalRef(_)));
            let synthetic = std::sync::Arc::make_mut(&mut ctx.bwsm)
                .body
                .exprs
                .alloc(Expr::Missing);
            assert!(ctx.expr_diagnostic_range(synthetic).is_empty());
            let ty = InferTy::Resolved(class(&ctx, "", "Both"));
            check_componentn_convention_ambiguity::<PretypedWalk>(
                &mut ctx,
                synthetic,
                &ty,
                "component1",
            );
            check_componentn_convention_ambiguity::<PretypedWalk>(
                &mut ctx, written, &ty, "missing",
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            check_componentn_convention_ambiguity::<PretypedWalk>(
                &mut ctx,
                written,
                &ty,
                "component1",
            );
            assert_eq!(kinds(&ctx), vec![DiagnosticKind::KConventionCallAmbiguity]);
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_diagnostic_range(written)
            );
        },
    );
}

#[test]
fn convention_lookup_distinguishes_modifier_from_valid_function() {
    use expressions::iteration_and_component_conventions::check_componentn_convention_ambiguity;
    kt(
        "fun f(x: C) = x; class C { operator fun component1(): C = this; fun component2(): C = this; fun component3(x: C): C = this }",
        |mut ctx| {
            let receiver = expr(&ctx, |e| matches!(e, Expr::Path(_) | Expr::LocalRef(_)));
            let ty = InferTy::Resolved(class(&ctx, "", "C"));
            for name in ["component1", "component3", "component4"] {
                check_componentn_convention_ambiguity::<PretypedWalk>(
                    &mut ctx, receiver, &ty, name,
                );
            }
            assert!(ctx.in_progress.diagnostics.is_empty());
            check_componentn_convention_ambiguity::<PretypedWalk>(
                &mut ctx,
                receiver,
                &ty,
                "component2",
            );
            assert_eq!(kinds(&ctx), vec![DiagnosticKind::KOperatorModifierRequired]);
        },
    );
}

#[test]
fn delegate_contract_reports_missing_setter_only_for_mutable_property() {
    kt(
        "fun f(d: D) { val x by d }; class D { operator fun getValue(thisRef: D?, property: D): D = this }",
        |mut ctx| {
            let (_, delegate) = ctx
                .bwsm
                .body
                .stmts
                .iter()
                .find_map(|(id, stmt)| match stmt {
                    Stmt::Let {
                        delegate: Some(delegate),
                        ..
                    } => Some((id, *delegate)),
                    _ => None,
                })
                .expect("delegated local");
            let ty = class(&ctx, "", "D");
            ctx.in_progress.record_expr(delegate, InferTy::Resolved(ty));
            let valid = expressions::delegate_contract_attribution::check_delegate_contract::<
                PretypedWalk,
            >(
                &mut ctx,
                delegate,
                false,
                None,
                DelegateContractKinds::LOCAL,
                false,
            );
            assert_eq!(valid, Some(InferTy::Resolved(ty)));
            assert!(ctx.in_progress.diagnostics.is_empty());
            let mutable = expressions::delegate_contract_attribution::check_delegate_contract::<
                PretypedWalk,
            >(
                &mut ctx,
                delegate,
                true,
                None,
                DelegateContractKinds::LOCAL,
                false,
            );
            assert_eq!(mutable, Some(InferTy::Resolved(ty)));
            assert_eq!(kinds(&ctx), vec![DiagnosticKind::KDelegateOperatorMissing]);
            assert_eq!(ctx.in_progress.diagnostics[0].args[0], "setValue");
        },
    );
}

#[test]
fn delegate_provider_redirects_getter_and_setter_to_provided_type() {
    kt(
        "fun f(p: P) { var x by p }; class P { operator fun provideDelegate(r: P?, prop: P): D = TODO() }; class D { operator fun getValue(r: P?, prop: P): D = this; operator fun setValue(r: P?, prop: P, value: D) {} }",
        |mut ctx| {
            let delegate = ctx
                .bwsm
                .body
                .stmts
                .iter()
                .find_map(|(_, stmt)| match stmt {
                    Stmt::Let { delegate, .. } => *delegate,
                    _ => None,
                })
                .expect("delegate");
            let provider = class(&ctx, "", "P");
            let value = class(&ctx, "", "D");
            let owners = [class_id(&ctx, "", "P"), class_id(&ctx, "", "D")];
            ctx.in_progress
                .record_expr(delegate, InferTy::Resolved(provider));
            let result = expressions::delegate_contract_attribution::check_delegate_contract::<
                PretypedWalk,
            >(
                &mut ctx,
                delegate,
                true,
                Some(&InferTy::Resolved(value)),
                DelegateContractKinds::LOCAL,
                false,
            );
            assert_eq!(result, Some(InferTy::Resolved(value)));
            assert!(ctx.in_progress.diagnostics.is_empty());
            let selected = ctx
                .delegate_operators
                .get(&delegate)
                .expect("provider and accessor resolutions");
            assert_eq!(selected.len(), 3);
            assert_eq!(
                selected
                    .iter()
                    .filter(|(owner, _)| *owner == owners[0])
                    .count(),
                1
            );
            assert_eq!(
                selected
                    .iter()
                    .filter(|(owner, _)| *owner == owners[1])
                    .count(),
                2
            );
        },
    );
}

#[test]
fn for_loop_conventions_resolve_iterator_steps_and_require_boolean_has_next() {
    use expressions::iteration_and_component_conventions::{
        check_for_loop_convention_ambiguity, for_loop_takes,
    };
    use vlie_hir_queries::InferenceResult;
    for (has_next, operator, next, expected) in [
        ("Boolean", "operator ", "operator ", true),
        ("Int", "operator ", "operator ", false),
        ("Boolean", "", "operator ", false),
        ("Boolean", "operator ", "", false),
    ] {
        let source = format!(
            "fun f(xs: Source) {{ for (i in xs) {{}} }}; class Source {{ {operator}fun iterator(): Iter = TODO() }}; class Iter {{ operator fun hasNext(): {has_next} = TODO(); {next}fun next(): Iter = this }}"
        );
        kt(&source, |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "iterator"),
            );
            let Expr::Call {
                receiver: Some(iterable),
                ..
            } = ctx.bwsm.body.exprs[id]
            else {
                panic!("iterator receiver")
            };
            let ty = class(&ctx, "", "Source");
            assert_eq!(
                for_loop_takes::<PretypedWalk>(
                    ctx.db,
                    ctx.func,
                    &InferenceResult::empty(),
                    iterable,
                    ty
                ),
                expected
            );
            check_for_loop_convention_ambiguity::<PretypedWalk>(
                &mut ctx,
                iterable,
                &InferTy::Resolved(ty),
            );
            if operator.is_empty() || next.is_empty() {
                assert_eq!(kinds(&ctx), vec![DiagnosticKind::KOperatorModifierRequired]);
                assert_eq!(
                    ctx.in_progress.diagnostics[0].args[0],
                    if operator.is_empty() {
                        "iterator"
                    } else {
                        "next"
                    }
                );
            } else {
                assert!(ctx.in_progress.diagnostics.is_empty());
            }
        });
    }
}

#[test]
fn ambiguous_iterator_does_not_invent_step_diagnostics() {
    use expressions::iteration_and_component_conventions::{
        check_for_loop_convention_ambiguity, for_loop_takes,
    };
    kt(
        "fun f(xs: Both) { for (i in xs) {} }; interface Left; interface Right; interface Both: Left, Right; operator fun Left.iterator(): Left = this; operator fun Right.iterator(): Right = this",
        |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "iterator"),
            );
            let Expr::Call {
                receiver: Some(iterable),
                ..
            } = ctx.bwsm.body.exprs[id]
            else {
                panic!("iterator receiver")
            };
            let ty = class(&ctx, "", "Both");
            assert!(!for_loop_takes::<PretypedWalk>(
                ctx.db,
                ctx.func,
                &vlie_hir_queries::InferenceResult::empty(),
                iterable,
                ty
            ));
            check_for_loop_convention_ambiguity::<PretypedWalk>(
                &mut ctx,
                iterable,
                &InferTy::Resolved(ty),
            );
            assert_eq!(kinds(&ctx), vec![DiagnosticKind::KConventionCallAmbiguity]);
            assert_eq!(ctx.in_progress.diagnostics[0].args[0], "iterator");
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_diagnostic_range(iterable)
            );
        },
    );
}

#[test]
fn destructuring_reports_ambiguous_component_and_missing_modifier_independently() {
    use expressions::iteration_and_component_conventions::check_componentn_convention_ambiguity;
    kt(
        "fun f(x: Both) { val (a, b, c) = x }; interface Left; interface Right; interface Both: Left, Right { fun component2(): Both = this; operator fun component3(): Both = this }; operator fun Left.component1(): Left = this; operator fun Right.component1(): Right = this",
        |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "component1"),
            );
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[id]
            else {
                panic!("component receiver")
            };
            let ty = InferTy::Resolved(class(&ctx, "", "Both"));
            for name in ["component1", "component2", "component3"] {
                check_componentn_convention_ambiguity::<PretypedWalk>(
                    &mut ctx, receiver, &ty, name,
                );
            }
            assert_eq!(
                kinds(&ctx),
                vec![
                    DiagnosticKind::KConventionCallAmbiguity,
                    DiagnosticKind::KOperatorModifierRequired
                ]
            );
            assert_eq!(ctx.in_progress.diagnostics[0].args[0], "component1");
            assert_eq!(ctx.in_progress.diagnostics[1].args[0], "component2");
        },
    );
}
