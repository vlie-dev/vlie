// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Callable applicability, member and extension properties, receiver dispatch and named arguments.

use super::support::{call, class, class_id, expr, int_literal, java, kinds, kt};
use rowan::TextRange;
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, MemberId};
use vlie_inference_context::InferenceContext;
use vlie_inference_expressions as expressions;
use vlie_inference_receiver_lookup::extension_declarations::ExtensionKind;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_test_mocks::inference::{PretypedWalk, body_context};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

#[test]
fn callable_applicability_rejects_out_of_bounds_call_preserving_candidate_count() {
    kt("fun f() {}", |ctx| {
        let invalid = ExprId::from_raw(la_arena::RawIdx::from_u32(999));
        let owner = vlie_salsa::TypeId::new(
            ctx.db,
            vlie_salsa::DeclOrigin::Source(ctx.func.file(ctx.db)),
            vlie_salsa::FqName::empty(),
        );
        let candidates = [
            (MemberId::new(owner, 0), ExtensionKind::Function),
            (MemberId::new(owner, 1), ExtensionKind::Property),
        ];
        assert_eq!(
            expressions::callable_applicability::callables_applicable_to_call::<PretypedWalk>(
                ctx.db,
                ctx.func,
                invalid,
                None,
                &candidates
            ),
            vec![false, false]
        );
    });
}

#[test]
fn callable_applicability_non_call_keeps_candidates_without_receiver() {
    kt("fun f() = 1", |ctx| {
        let id = int_literal(&ctx, 1);
        let owner = vlie_salsa::TypeId::new(
            ctx.db,
            vlie_salsa::DeclOrigin::Source(ctx.func.file(ctx.db)),
            vlie_salsa::FqName::empty(),
        );
        let candidates = [
            (MemberId::new(owner, 0), ExtensionKind::Function),
            (MemberId::new(owner, 1), ExtensionKind::Property),
        ];
        assert_eq!(
            expressions::callable_applicability::callables_applicable_to_call::<PretypedWalk>(
                ctx.db,
                ctx.func,
                id,
                None,
                &candidates
            ),
            vec![true, true]
        );
    });
}

#[test]
fn extension_property_priority_empty_and_singleton() {
    kt("fun f() = 1", |ctx| {
        let receiver = Type::new_primitive(ctx.db, PrimitiveType::Int);
        let candidate = ResolvedName::TopLevelFn {
            file: ctx.func.file(ctx.db),
            item_index: 0,
        };
        assert_eq!(
            expressions::extension_property_priority::most_specific::<PretypedWalk>(
                &ctx,
                &[],
                None,
                receiver
            ),
            None
        );
        assert_eq!(
            expressions::extension_property_priority::most_specific::<PretypedWalk>(
                &ctx,
                std::slice::from_ref(&candidate),
                None,
                receiver
            ),
            Some(candidate)
        );
    });
}

#[test]
fn invocation_class_name_miss_on_unknown_type_is_silent() {
    kt("fun f() { missing() }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
        let receiver = Type::new_error(ctx.db);
        assert_eq!(
            expressions::invocation_attribution::class_name_miss::<PretypedWalk>(
                &mut ctx,
                &call(id, "missing"),
                receiver
            ),
            ctx.error_ty()
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn java_argument_check_ignores_argument_without_formal() {
    java("class C { void f() { g(1); } }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
        let arg = int_literal(&ctx, 1);
        ctx.in_progress.record_expr(arg, InferTy::IntLiteral);
        expressions::java_member_attribution::check_arguments::<PretypedWalk>(
            &mut ctx,
            id,
            &[],
            false,
            None,
            &[arg],
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert_eq!(ctx.recorded_ty(arg), InferTy::IntLiteral);
    });
}

#[test]
fn literal_receiver_dispatch_empty_tower_does_not_resolve() {
    kt("fun f() { missing() }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
        for fallback in [
            ArityFallback::Refused,
            ArityFallback::Allowed,
            ArityFallback::OrdinaryOnly,
        ] {
            assert!(
                expressions::literal_receiver_dispatch::on_literal_receiver::<PretypedWalk>(
                    &mut ctx,
                    &call(id, "missing"),
                    fallback
                )
                .is_none()
            );
            assert!(
                expressions::literal_receiver_dispatch::on_receivers::<PretypedWalk>(
                    &mut ctx,
                    &call(id, "missing"),
                    vec![],
                    fallback
                )
                .is_none()
            );
        }
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn named_arguments_non_call_has_no_parameters() {
    kt("fun f() = 1", |ctx| {
        let id = int_literal(&ctx, 1);
        assert_eq!(
            expressions::named_arguments::nameable_parameters::<PretypedWalk>(
                ctx.db,
                ctx.func,
                &vlie_hir_queries::InferenceResult::empty(),
                id,
                &[],
                TextRange::default()
            ),
            None
        );
    });
}

#[test]
fn named_arguments_empty_candidates_produce_empty_per_candidate_result() {
    kt("fun f() { missing(1) }", |ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
        assert_eq!(
            expressions::named_arguments::nameable_parameters::<PretypedWalk>(
                ctx.db,
                ctx.func,
                &vlie_hir_queries::InferenceResult::empty(),
                id,
                &[],
                TextRange::default()
            ),
            Some(vec![])
        );
    });
}

#[test]
fn property_call_dispatch_this_requires_this_name() {
    kt("fun f() { missing() }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
        let receiver = ctx.value_type(PrimitiveType::Int);
        assert!(
            expressions::property_call_dispatch::implicit_member_value_call::<PretypedWalk>(
                &mut ctx,
                &call(id, "missing"),
                receiver
            )
            .is_none()
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn property_value_check_accepts_same_type_and_reports_mismatch() {
    kt("fun f() = 1", |mut ctx| {
        let id = int_literal(&ctx, 1);
        let int = ctx.value_type(PrimitiveType::Int);
        let boolean = ctx.value_type(PrimitiveType::Boolean);
        ctx.in_progress.record_expr(id, InferTy::Resolved(int));
        expressions::property_value_checks::check_value(&mut ctx, int, id, InferTy::Resolved(int));
        assert!(ctx.in_progress.diagnostics.is_empty());
        expressions::property_value_checks::check_value(
            &mut ctx,
            boolean,
            id,
            InferTy::Resolved(int),
        );
        assert_eq!(kinds(&ctx), vec![DiagnosticKind::KTypeMismatch]);
        assert_eq!(
            ctx.in_progress.diagnostics[0].range,
            ctx.expr_diagnostic_range(id)
        );
    });
}

#[test]
fn generic_extension_receiver_restricts_argument_to_receiver_type() {
    use vlie_inference_bodies::worklist_walk::WorklistWalk;
    let mut fixture = TestDb::new();
    let (_, ext_file) = fixture.add_file_at(
        "/w/ext/Ext.kt",
        "package ext\nclass Box<T>\nclass A\nclass B\nfun <T> Box<T>.foo(x: T): T = x",
        vlie_salsa::Language::Kotlin,
    );
    let (_, use_file) = fixture.add_file_at("/w/use/Use.kt", "package use\nimport ext.Box\nimport ext.A\nimport ext.B\nfun matches(box: Box<A>, a: A) { box.foo(a) }\nfun mismatch(box: Box<A>, b: B) { box.foo(b) }", vlie_salsa::Language::Kotlin);
    fixture.seal_workspace();
    let db = fixture.db();
    let facade = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Source(ext_file),
        vlie_salsa::FqName::from_segments("ext", &["ExtKt"]),
    );
    let member = MemberId::new(facade, 3);
    for (index, expected) in [(0, true), (1, false)] {
        let func = FunctionLoc::of_member(db, use_file, ItemLoc::top_level(index), 0);
        let ctx = body_context(db, func);
        let id = expr(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == "foo"),
        );
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[id]
        else {
            panic!("extension call")
        };
        let inferred = vlie_inference_bodies::inference(db, func);
        let receiver = inferred
            .expr_types
            .get(receiver)
            .expect("inferred receiver");
        assert_eq!(
            expressions::callable_applicability::callables_applicable_to_call::<WorklistWalk>(
                db,
                func,
                id,
                Some(receiver),
                &[(member, ExtensionKind::Function)]
            ),
            vec![expected]
        );
    }
}

#[test]
fn named_arguments_skip_used_parameters_and_reject_incompatible_written_value() {
    kt(
        "fun f(api: Api) { api.mixed(1, true) }; class Api { fun mixed(a: Int, b: Int, c: Boolean = false): Int = a }",
        |ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "mixed"),
            );
            let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[id] else {
                panic!("call")
            };
            let owner = class_id(&ctx, "", "Api");
            let decl = ctx.type_decl(owner);
            let member = decl
                .members(ctx.db)
                .iter()
                .find(|m| m.name.as_str() == "mixed")
                .expect("member")
                .member_index;
            let candidate = [(owner, member)];
            let typed = ctx.bwsm.source_map.expr_range_at(
                args[1],
                vlie_hir_queries::body_base_offset(ctx.db, ctx.func),
            );
            let mut inference = vlie_hir_queries::InferenceResult::empty();
            let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
            let first = args[0].into_raw().into_u32() as usize;
            slots[first] = Some(ctx.value_type(PrimitiveType::Int));
            inference.expr_types = vlie_hir_queries::ExprTypeMap::from_slots(slots.clone());
            assert_eq!(
                expressions::named_arguments::nameable_parameters::<PretypedWalk>(
                    ctx.db, ctx.func, &inference, id, &candidate, typed
                ),
                Some(vec![vec![1, 2]])
            );
            slots[first] = Some(ctx.value_type(PrimitiveType::Boolean));
            inference.expr_types = vlie_hir_queries::ExprTypeMap::from_slots(slots);
            assert_eq!(
                expressions::named_arguments::nameable_parameters::<PretypedWalk>(
                    ctx.db, ctx.func, &inference, id, &candidate, typed
                ),
                Some(vec![vec![]])
            );
            let parameters = expressions::named_arguments::kotlin_value_parameters(
                ctx.db,
                ctx.func,
                &[MemberId::new(owner, member)],
            );
            let params = parameters[0].as_ref().expect("Kotlin parameter names");
            assert_eq!(
                params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
                vec!["a", "b", "c"]
            );
            assert_eq!(
                params.iter().map(|p| p.has_default).collect::<Vec<_>>(),
                vec![false, false, true]
            );
        },
    );
}

#[test]
fn member_property_call_reaches_function_value_only_when_invokable() {
    use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
    kt(
        "fun f(c: C) { c.action() }; class C { val action: () -> C = { this }; val plain: C = this }",
        |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "action"),
            );
            let ty = class(&ctx, "", "C");
            let result = expressions::property_call_dispatch::member_property_call::<PretypedWalk>(
                &mut ctx,
                &call(id, "action"),
                ty,
                CalledOn::Written,
            );
            assert_eq!(result, Some(InferTy::Resolved(ty)));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(
                expressions::property_call_dispatch::member_property_call::<PretypedWalk>(
                    &mut ctx,
                    &call(id, "plain"),
                    ty,
                    CalledOn::Written
                )
                .is_none()
            );
        },
    );
}

#[test]
fn deferred_member_property_call_rejects_an_ordinary_callable_property() {
    use expressions::property_call_dispatch::{
        deferred_member_property_call, member_property_call,
    };
    use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
    use vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers;

    kt(
        "fun C.f() { action() }; class C { val action: () -> C = { this } }",
        |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "action"),
            );
            let ty = class(&ctx, "", "C");
            let owner = class_id(&ctx, "", "C");
            let receiver = lexical_receivers(&ctx, id)
                .into_iter()
                .find(|receiver| receiver.ty == ty)
                .expect("implicit extension receiver");
            let call = call(id, "action");
            assert!(deferred_member_property_call::<PretypedWalk>(&mut ctx, &call).is_none());
            assert!(ctx.in_progress.call_resolutions.get(id).is_none());
            assert!(!ctx.invoked_operators.contains_key(&id));
            assert!(ctx.in_progress.diagnostics.is_empty());

            let result = member_property_call::<PretypedWalk>(
                &mut ctx,
                &call,
                receiver.ty,
                CalledOn::Implicit(receiver.id),
            );
            assert_eq!(result, Some(InferTy::Resolved(ty)));
            assert_eq!(
                ctx.in_progress
                    .call_resolutions
                    .get(id)
                    .copied()
                    .flatten()
                    .map(|(owner, _)| owner),
                Some(owner)
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn extension_property_priority_picks_specific_receiver_independent_of_order() {
    kt(
        "fun f() = 0; open class Base; class Sub: Base(); class Host { val Base.p: Base get() = this; val Sub.p: Sub get() = this }",
        |ctx| {
            let owner = class_id(&ctx, "", "Host");
            let base_prop = ResolvedName::Member {
                owner,
                member_index: 0,
            };
            let sub_prop = ResolvedName::Member {
                owner,
                member_index: 1,
            };
            let dispatch = Some(class(&ctx, "", "Host"));
            let sub = class(&ctx, "", "Sub");
            let base = class(&ctx, "", "Base");
            for names in [
                [base_prop.clone(), sub_prop.clone()],
                [sub_prop.clone(), base_prop.clone()],
            ] {
                assert_eq!(
                    expressions::extension_property_priority::most_specific::<PretypedWalk>(
                        &ctx, &names, dispatch, sub
                    ),
                    Some(sub_prop.clone())
                );
                assert_eq!(
                    expressions::extension_property_priority::most_specific::<PretypedWalk>(
                        &ctx, &names, dispatch, base
                    ),
                    Some(base_prop.clone())
                );
            }
        },
    );
}

#[test]
fn extension_property_priority_ambiguous_intersection_keeps_first_candidate() {
    kt(
        "fun f() = 0; interface Left; interface Right; class Both: Left, Right; class Host { val Left.p: Left get() = this; val Right.p: Right get() = this }",
        |ctx| {
            let owner = class_id(&ctx, "", "Host");
            let left_prop = ResolvedName::Member {
                owner,
                member_index: 0,
            };
            let right_prop = ResolvedName::Member {
                owner,
                member_index: 1,
            };
            let dispatch = Some(class(&ctx, "", "Host"));
            let receiver = class(&ctx, "", "Both");
            for names in [
                [left_prop.clone(), right_prop.clone()],
                [right_prop.clone(), left_prop.clone()],
            ] {
                assert_eq!(
                    expressions::extension_property_priority::most_specific::<PretypedWalk>(
                        &ctx, &names, dispatch, receiver
                    ),
                    Some(names[0].clone())
                );
            }
        },
    );
}

fn install_literal_receivers<'db>(
    ctx: &mut InferenceContext<'db>,
    id: ExprId<'db>,
    receivers: &[Type<'db>],
) {
    use vlie_inference_context::context::LambdaReceiver;
    let scopes: Vec<_> = ctx
        .bwsm
        .scopes
        .lambda_scopes(ctx.bwsm.scopes.scope_of(id))
        .collect();
    assert_eq!(scopes.len(), receivers.len());
    for (scope, &ty) in scopes.into_iter().zip(receivers) {
        let lambda = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(lambda, e)| match e {
                Expr::Lambda { body, .. }
                    if ctx
                        .bwsm
                        .scopes
                        .lambda_scopes(ctx.bwsm.scopes.scope_of(*body))
                        .next()
                        == Some(scope) =>
                {
                    Some(lambda)
                }
                _ => None,
            })
            .expect("literal owning the receiver scope");
        ctx.lambda_receiver_scopes
            .insert(scope, LambdaReceiver { lambda, ty });
    }
}

#[test]
fn literal_receiver_dispatch_passes_inapplicable_inner_member_for_outer_applicable_member() {
    use expressions::literal_receiver_dispatch::on_literal_receiver;
    let source = "fun f() { val a = { val b = { ping() }; b } }; class Inner { fun ping(arg: Inner): Inner = arg }; class Outer { fun ping(): Outer = this }";
    for fallback in [
        ArityFallback::Refused,
        ArityFallback::OrdinaryOnly,
        ArityFallback::Allowed,
    ] {
        kt(source, |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "ping"),
            );
            let inner = class(&ctx, "", "Inner");
            let outer = class(&ctx, "", "Outer");
            install_literal_receivers(&mut ctx, id, &[inner, outer]);
            let result = on_literal_receiver::<PretypedWalk>(&mut ctx, &call(id, "ping"), fallback);
            if fallback == ArityFallback::Allowed {
                assert_eq!(
                    result,
                    Some(InferTy::Resolved(inner)),
                    "recovery retains a result from the nearest declaration"
                );
            } else {
                assert_eq!(result, Some(InferTy::Resolved(outer)));
                assert!(ctx.in_progress.diagnostics.is_empty());
                assert_eq!(
                    ctx.in_progress
                        .call_resolutions
                        .get(id)
                        .copied()
                        .flatten()
                        .map(|(owner, _)| owner),
                    Some(class_id(&ctx, "", "Outer"))
                );
            }
        });
    }
}

#[test]
fn literal_receiver_dispatch_selects_ordinary_receiver_before_low_priority_member() {
    use expressions::literal_receiver_dispatch::on_literal_receiver;
    for (ordinary, expected_name) in [
        ("fun ping(): Outer = this", "Outer"),
        ("fun unrelated(): Outer = this", "Inner"),
    ] {
        let source = format!(
            "fun f() {{ val a = {{ val b = {{ ping() }}; b }} }}; class Inner {{ @kotlin.internal.LowPriorityInOverloadResolution fun ping(): Inner = this }}; class Outer {{ {ordinary} }}"
        );
        kt(&source, |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::Call { method_name, .. } if method_name == "ping"),
            );
            let inner = class(&ctx, "", "Inner");
            let outer = class(&ctx, "", "Outer");
            install_literal_receivers(&mut ctx, id, &[inner, outer]);
            let expected = class(&ctx, "", expected_name);
            assert_eq!(
                on_literal_receiver::<PretypedWalk>(
                    &mut ctx,
                    &call(id, "ping"),
                    ArityFallback::Refused
                ),
                Some(InferTy::Resolved(expected))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        });
    }
}

fn assert_nameable_parameters<'db>(
    ctx: &InferenceContext<'db>,
    method: &str,
    types: &[Type<'db>],
    expected: Vec<usize>,
) {
    let id = expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == method),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[id] else {
        panic!("call")
    };
    assert_eq!(args.len(), types.len() + 1);
    let owner = class_id(ctx, "", "Api");
    let decl = ctx.type_decl(owner);
    let member = decl
        .members(ctx.db)
        .iter()
        .find(|m| m.name.as_str() == method)
        .expect("member")
        .member_index;
    let candidate = [(owner, member)];
    let placeholder = *args.last().expect("placeholder argument");
    let typed = ctx.bwsm.source_map.expr_range_at(
        placeholder,
        vlie_hir_queries::body_base_offset(ctx.db, ctx.func),
    );
    let mut inference = vlie_hir_queries::InferenceResult::empty();
    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    for (&arg, &ty) in args.iter().zip(types) {
        slots[arg.into_raw().into_u32() as usize] = Some(ty);
    }
    inference.expr_types = vlie_hir_queries::ExprTypeMap::from_slots(slots);
    assert_eq!(
        expressions::named_arguments::nameable_parameters::<PretypedWalk>(
            ctx.db, ctx.func, &inference, id, &candidate, typed
        ),
        Some(vec![expected])
    );
}

#[test]
fn named_arguments_positional_and_named_vararg_leave_tail_nameable() {
    let declaration = "class Api { fun takes(vararg xs: Int, tail: Boolean = false) {} }";
    kt(
        &format!("fun f(api: Api, cur: Int) {{ api.takes(1, 2, cur) }}; {declaration}"),
        |ctx| {
            let int = ctx.value_type(PrimitiveType::Int);
            assert_nameable_parameters(&ctx, "takes", &[int, int], vec![1]);
        },
    );
    kt(
        &format!(
            "fun f(api: Api, arr: IntArray, cur: Int) {{ api.takes(xs = arr, cur) }}; {declaration}"
        ),
        |ctx| {
            let base = vlie_declaration_index::kotlin_builtin_type_id_in_view(
                ctx.db, ctx.view, "IntArray",
            )
            .expect("Kotlin IntArray identity");
            let array = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    args: Box::default(),
                    outer: None,
                },
                Nullability::NotNull,
            );
            assert_nameable_parameters(&ctx, "takes", &[array], vec![1]);
        },
    );
    kt(
        &format!("fun f(api: Api, cur: Int) {{ api.takes(false, cur) }}; {declaration}"),
        |ctx| {
            let boolean = ctx.value_type(PrimitiveType::Boolean);
            assert_nameable_parameters(&ctx, "takes", &[boolean], vec![]);
        },
    );
}

#[test]
fn named_arguments_mixed_names_preserve_positions_and_written_types() {
    let declaration = "class Api { fun mixed(a: Int, b: Int, c: Boolean = false) {} }";
    for (written, expected) in [
        ("1, cur", vec![1, 2]),
        ("1, c = true, cur", vec![1]),
        ("b = 1, cur", vec![0, 2]),
        ("false, cur", vec![]),
    ] {
        let source = format!("fun f(api: Api, cur: Int) {{ api.mixed({written}) }}; {declaration}");
        kt(&source, |ctx| {
            let int = ctx.value_type(PrimitiveType::Int);
            let boolean = ctx.value_type(PrimitiveType::Boolean);
            let types = match written {
                "1, c = true, cur" => vec![int, boolean],
                "false, cur" => vec![boolean],
                _ => vec![int],
            };
            assert_nameable_parameters(&ctx, "mixed", &types, expected);
        });
    }
}
