// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_flow_attribution::contract_returns::apply_return_contracts;
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::{InferenceWalk, TestDb};

use crate::fixture::{context, expr, local};

mod getters;
mod receiver_substitution;

#[test]
fn unconditional_contract_maps_named_arguments_before_applying_facts() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        fun guard(a: String?, b: String?) {
            contract { returns() implies (a != null && b == null) }
        }
        fun f(x: String?, y: String?) = guard(b = x, a = y)
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "guard"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(
        ctx.refinements
            .facts()
            .any(|fact| fact == (local(&ctx, "x"), Narrowing::Null))
    );
    assert!(
        ctx.refinements
            .facts()
            .any(|fact| fact == (local(&ctx, "y"), Narrowing::NotNull))
    );
    assert!(!ctx.call_contract_narrowings.contains_key(&call));
}

#[test]
fn conditional_contracts_are_recorded_without_narrowing_before_result_is_known() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        fun guard(a: String?): Boolean? {
            contract {
                returns(true) implies (a != null)
                returns(false) implies (a == null)
                returns(null) implies (a == null)
                returnsNotNull() implies (a != null)
            }
            return null
        }
        fun f(x: String?) = guard(x)
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "guard"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("conditional facts");
    let x = local(&ctx, "x");
    assert_eq!(facts.on_true, [(x.clone(), Narrowing::NotNull)]);
    assert_eq!(facts.on_false, [(x.clone(), Narrowing::Null)]);
    assert_eq!(facts.on_null, [(x.clone(), Narrowing::Null)]);
    assert_eq!(facts.on_not_null, [(x, Narrowing::NotNull)]);
}

#[test]
fn unresolved_calls_and_calls_without_contracts_leave_facts_unchanged() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun guard(a: String?) {}\nfun f(x: String?) = guard(x)");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(ctx.call_contract_narrowings.is_empty());
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(ctx.call_contract_narrowings.is_empty());
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
}

#[test]
fn invalid_argument_mapping_does_not_apply_selected_contract() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"import kotlin.contracts.*
        fun guard(a: String?) { contract { returns() implies (a != null) } }
        fun f(x: String?) = guard(unknown = x)"#,
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    let x = local(&ctx, "x");
    ctx.refinements.narrow_target(&x, Narrowing::Null);
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert_eq!(
        ctx.refinements.facts().collect::<Vec<_>>(),
        [(x, Narrowing::Null)]
    );
    assert!(!ctx.call_contract_narrowings.contains_key(&call));
}

#[test]
fn contract_conclusions_keep_conjunctions_and_negated_disjunctions_with_argument_facts() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        fun guard(a: String?, b: String?, condition: Boolean): Boolean {
            contract {
                returns(true) implies (!(a == null || b == null) && condition)
                returns(false) implies (a == null || b == null)
            }
            return false
        }
        fun f(x: String?, y: String?, z: String?) = guard(x, y, z != null)
    "#,
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = ctx.bwsm.body.body_expr.unwrap();
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    InferenceWalk::with_narrowings_of(
        |ctx, condition| extract_narrowings::<InferenceWalk>(ctx, condition, |_| None),
        || apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]),
    );
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("conditional facts");
    assert_eq!(
        facts.on_true,
        [
            (local(&ctx, "x"), Narrowing::NotNull),
            (local(&ctx, "y"), Narrowing::NotNull),
            (local(&ctx, "z"), Narrowing::NotNull),
        ]
    );
    assert!(facts.on_false.is_empty());
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "z")));
}

#[test]
fn facade_contract_uses_default_parameter_mapping_and_boolean_argument_negation() {
    let source = r#"
        import kotlin.contracts.*
        fun probe(condition: Boolean, spare: String? = null): Boolean {
            contract {
                returns(true) implies (condition && spare != null)
                returns(false) implies !condition
            }
            return condition
        }
        fun f(x: String?) = probe(x != null)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let owner = vlie_declaration_index::source_facade(db, sf).expect("function facade");
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((owner, 0)));
    InferenceWalk::with_narrowings_of(
        |ctx, condition| extract_narrowings::<InferenceWalk>(ctx, condition, |_| None),
        || apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]),
    );
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("mapped contract facts");
    assert_eq!(facts.on_true, [(local(&ctx, "x"), Narrowing::NotNull)]);
    assert_eq!(facts.on_false, [(local(&ctx, "x"), Narrowing::Null)]);
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
}

#[test]
fn null_return_contract_transfers_local_and_argument_null_implications() {
    let source = r#"
        import kotlin.contracts.*
        fun guard(a: String?): Boolean {
            contract { returns(true) implies (a == null) }
            return a == null
        }
        fun f(x: String?, y: String?, z: String?) = guard(x)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let z = local(&ctx, "z");
    let binding = crate::fixture::binding(&ctx, "x");
    ctx.refinements.record_implications(
        binding,
        VariableImplications {
            on_null: vec![(y.clone(), Narrowing::Null)],
            ..Default::default()
        },
    );
    ctx.call_contract_narrowings.insert(
        args[0],
        CallContractNarrowings {
            on_null: vec![(z.clone(), Narrowing::Null)],
            ..Default::default()
        },
    );
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("conditional facts");
    assert_eq!(
        facts.on_true,
        [
            (y, Narrowing::Null),
            (x, Narrowing::Null),
            (z, Narrowing::Null)
        ]
    );
    assert!(facts.on_false.is_empty());
}

#[test]
fn invocation_only_and_mixed_contracts_apply_only_return_effects() {
    for mixed in [false, true] {
        let extra = if mixed {
            "; returns() implies (x != null)"
        } else {
            ""
        };
        let source = format!(
            r#"
            import kotlin.contracts.*
            inline fun guard(x: String?, block: () -> Unit) {{
                contract {{ callsInPlace(block, InvocationKind.EXACTLY_ONCE){extra} }}
                block()
            }}
            fun f(a: String?) = guard(a) {{}}
        "#
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 1);
        let call = ctx.bwsm.body.body_expr.expect("call");
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
            panic!("call");
        };
        let args = args.clone();
        ctx.in_progress.path_resolutions.insert(
            call,
            ResolvedName::TopLevelFn {
                file: ctx.file,
                item_index: 0,
            },
        );
        let a = local(&ctx, "a");
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
        let expected = mixed
            .then_some((a, Narrowing::NotNull))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(
            ctx.refinements.facts().collect::<Vec<_>>(),
            expected,
            "mixed={mixed}"
        );
        assert!(ctx.call_contract_narrowings.is_empty(), "mixed={mixed}");
    }
}

#[test]
fn selected_member_path_maps_value_parameters_and_negated_conjunction_proves_nothing() {
    let source = r#"
        import kotlin.contracts.*
        class C {
            fun probe(a: String?, b: String?): Boolean {
                contract { returns(true) implies !(a != null && b != null)
                           returns(false) implies (a != null && b != null) }
                return true
            }
        }
        fun f(c: C, x: String?, y: String?) = c.probe(b = x, a = y)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, receiver, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let receiver = *receiver;
    let ty = crate::fixture::named(&ctx, "", "C", vlie_type_model::Nullability::NotNull);
    let vlie_type_model::TypeKind::Applied { base: owner, .. } = ty.kind(db) else {
        panic!("class");
    };
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "probe")
        .expect("member")
        .member_index;
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::Member {
            owner: *owner,
            member_index,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, receiver, &args, &[]);
    let facts = ctx.call_contract_narrowings.get(&call).expect("contract");
    assert!(facts.on_true.is_empty());
    assert_eq!(
        facts.on_false,
        [
            (local(&ctx, "y"), Narrowing::NotNull),
            (local(&ctx, "x"), Narrowing::NotNull)
        ]
    );
}

#[test]
fn facade_contract_uses_named_parameter_after_vararg_and_resolves_type_conclusion() {
    let source = r#"
        import kotlin.contracts.*
        fun guard(vararg numbers: Int, x: Any?) {
            contract { returns() implies (x is String) }
        }
        fun f(a: Any?) = guard(1, 2, x = a)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let owner = vlie_declaration_index::source_facade(db, sf).expect("facade");
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((owner, 0)));
    let string = crate::fixture::named(
        &ctx,
        "kotlin",
        "String",
        vlie_type_model::Nullability::NotNull,
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert_eq!(
        ctx.refinements.facts().collect::<Vec<_>>(),
        [(local(&ctx, "a"), Narrowing::IsType(string))]
    );
    assert!(ctx.call_contract_narrowings.is_empty());
}

#[test]
fn java_call_does_not_apply_selected_kotlin_return_contract() {
    let (mut fixture, sf) = TestDb::single_java("class J { void f(String x) { guard(x); } }");
    let (_, contract_file) = fixture.add_kotlin(
        r#"
        import kotlin.contracts.*
        fun guard(a: String?) { contract { returns() implies (a != null) } }
    "#,
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "guard"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: contract_file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(ctx.refinements.facts().next().is_none());
    assert!(ctx.call_contract_narrowings.is_empty());
}

#[test]
fn selected_overload_wins_over_the_prior_path_resolution() {
    let source = r#"
        import kotlin.contracts.*
        fun guard(a: String?): Boolean {
            contract { returns(true) implies (a != null) }
            return a != null
        }
        fun guard(a: String?, b: String?): Boolean {
            contract {
                returns(true) implies (b == null)
                returns(false) implies (a != null)
            }
            return b == null
        }
        fun f(x: String?, y: String?) = guard(y, x)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let owner = vlie_declaration_index::source_facade(db, sf).expect("facade");
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    for (selected, expected) in [(Some((owner, 1)), true), (None, false)] {
        ctx.in_progress.call_resolutions.insert(call, selected);
        ctx.call_contract_narrowings.remove(&call);
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
        if expected {
            let facts = ctx
                .call_contract_narrowings
                .get(&call)
                .expect("selected overload");
            assert_eq!(facts.on_true, [(x.clone(), Narrowing::Null)]);
            assert_eq!(facts.on_false, [(y.clone(), Narrowing::NotNull)]);
            assert!(facts.on_null.is_empty());
            assert!(facts.on_not_null.is_empty());
        } else {
            // Fallback path refers to the single-argument overload, whose
            // shape cannot consume this two-argument call.
            assert!(!ctx.call_contract_narrowings.contains_key(&call));
        }
        assert!(ctx.refinements.facts().next().is_none());
    }
}

#[test]
fn normal_and_conditional_contracts_keep_their_outcomes_separate() {
    let source = r#"
        import kotlin.contracts.*
        fun guard(a: String?, b: String?, c: String?): Boolean? {
            contract {
                returns() implies (a != null)
                returns(true) implies (b == null)
                returns(false) implies (b != null)
                returns(null) implies (c == null)
                returnsNotNull() implies (c != null)
            }
            return null
        }
        fun f(x: String?, y: String?, z: String?) = guard(x, y, z)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let z = local(&ctx, "z");
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    ctx.refinements.narrow_target(&y, Narrowing::NotNull);
    ctx.call_contract_narrowings.insert(
        args[2],
        CallContractNarrowings {
            on_not_null: vec![(x.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("conditional facts");
    assert_eq!(facts.on_true, [(y.clone(), Narrowing::Null)]);
    assert_eq!(facts.on_false, [(y.clone(), Narrowing::NotNull)]);
    assert_eq!(facts.on_null, [(z.clone(), Narrowing::Null)]);
    assert_eq!(
        facts.on_not_null,
        [
            (x.clone(), Narrowing::NotNull),
            (z.clone(), Narrowing::NotNull)
        ]
    );
    let normal = ctx.refinements.facts().collect::<Vec<_>>();
    assert_eq!(normal.len(), 2);
    assert!(normal.contains(&(x, Narrowing::NotNull)));
    assert!(normal.contains(&(y, Narrowing::NotNull)));
    assert!(!ctx.refinements.has_narrowing(&z));
}

#[test]
fn unmapped_default_parameter_drops_only_its_own_condition() {
    let source = r#"
        import kotlin.contracts.*
        inline fun <reified T> guard(x: Any?, spare: Any? = null, flag: Boolean = false): Boolean {
            contract {
                returns(true) implies (x is T && spare is T && flag)
                returns(false) implies (x !is T && spare !is T && !flag)
            }
            return x is T
        }
        class Payload
        fun f(a: Any?) = guard<Payload>(a)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call {
        args, type_args, ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        panic!("call");
    };
    let args = args.clone();
    let type_args = type_args.clone();
    let payload = crate::fixture::named(&ctx, "", "Payload", vlie_type_model::Nullability::NotNull);
    let a = local(&ctx, "a");
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &type_args);
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("mapped facts");
    assert_eq!(facts.on_true, [(a.clone(), Narrowing::IsType(payload))]);
    assert_eq!(facts.on_false, [(a, Narrowing::IsNotType(payload))]);
    assert!(facts.on_null.is_empty());
    assert!(facts.on_not_null.is_empty());
    assert!(ctx.refinements.facts().next().is_none());
}

#[test]
fn return_contract_on_safe_cast_result_transfers_only_non_null_outcome_to_cast_operand() {
    let source = r#"
        import kotlin.contracts.*
        class Payload
        fun guard(a: Payload?): Boolean {
            contract {
                returns(true) implies (a != null)
                returns(false) implies (a == null)
            }
            return a != null
        }
        fun f(x: Any?, y: Any?) = guard(x as? Payload)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let Expr::Cast {
        expr: operand,
        safe: true,
        ..
    } = ctx.bwsm.body.exprs[args[0]]
    else {
        panic!("safe cast");
    };
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let payload = crate::fixture::named(&ctx, "", "Payload", vlie_type_model::Nullability::NotNull);
    let any = crate::fixture::named(
        &ctx,
        "kotlin",
        "Any",
        vlie_type_model::Nullability::Nullable,
    );
    crate::fixture::record(&mut ctx, operand, any);
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 1,
        },
    );
    // The safe expression itself can establish call-result facts, but a
    // failed cast does not establish that its operand was null.
    ctx.call_contract_narrowings.insert(
        args[0],
        CallContractNarrowings {
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    for (cast_type, expected) in [
        (payload.or_null(db), true),
        (vlie_type_model::Type::new_error(db), false),
    ] {
        crate::fixture::record(&mut ctx, args[0], cast_type);
        ctx.call_contract_narrowings.remove(&call);
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
        let facts = ctx
            .call_contract_narrowings
            .get(&call)
            .expect("non-null result contract");
        let mut wanted = vec![(y.clone(), Narrowing::NotNull)];
        if expected {
            wanted.push((x.clone(), Narrowing::IsType(payload)));
        }
        wanted.push((x.clone(), Narrowing::NotNull));
        assert_eq!(facts.on_true, wanted, "known cast type: {expected}");
        assert!(facts.on_false.is_empty(), "known cast type: {expected}");
        assert!(ctx.refinements.facts().next().is_none());
    }
}

#[test]
fn residual_non_place_argument_type_test_only_transfers_non_null_contract() {
    let source = r#"
        import kotlin.contracts.*
        class Payload
        fun probe(): Any? = null
        fun check(x: Any?): Boolean {
            contract {
                returns(true) implies (x is Payload)
                returns(false) implies (x !is Payload)
            }
            return x is Payload
        }
        fun f(y: Any?) = check(probe())
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 3);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let y = local(&ctx, "y");
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn { file: ctx.file, item_index: 2 },
    );
    ctx.call_contract_narrowings.insert(
        args[0],
        CallContractNarrowings {
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    let facts = ctx.call_contract_narrowings.get(&call).expect("contract");
    assert_eq!(facts.on_true, [(y, Narrowing::NotNull)]);
    assert!(facts.on_false.is_empty());
    assert!(ctx.refinements.facts().next().is_none());
}
