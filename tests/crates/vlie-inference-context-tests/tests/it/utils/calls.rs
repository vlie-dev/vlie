// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The language of a body and of a declaration, the expressions lowering made
//! up, and what a second typing of a call forgets.

use vlie_hir_queries::Expr;
use vlie_hir_queries::ExprId;
use vlie_hir_queries::UnaryOp;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_context::context::Expected;
use vlie_inference_context::context::Invocation;
use vlie_inference_context::context::KotlinInvocationFact;
use vlie_inference_context::utils::begin_call;
use vlie_inference_context::utils::is_java;
use vlie_inference_context::utils::is_synthetic;
use vlie_inference_context::utils::owner_is_java;
use vlie_salsa::TestDb;
use vlie_type_model::InferTy;
use vlie_type_model::Type;

use super::class;
use super::missing_class;
use crate::support::call_of;
use crate::support::context;
use crate::support::expr_where;
use crate::support::java;
use crate::support::kotlin;

#[test]
fn the_language_of_a_class_is_that_of_its_declaration_and_not_of_the_reader() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java("class J { void m() {} }");
    let (kotlin, _) = db.add_kotlin("fun m() {}\nclass K");
    db.seal_workspace();
    let db = db.db();
    let (j, k) = (class(db, java, &["J"]), class(db, kotlin, &["K"]));
    let missing = missing_class(db, "gone", "Gone");
    for (reader, java_body) in [(java, true), (kotlin, false)] {
        let ctx = context(db, reader, 0);
        assert_eq!(is_java(&ctx), java_body);
        assert!(owner_is_java(&ctx, j));
        assert!(!owner_is_java(&ctx, k));
        assert!(!owner_is_java(&ctx, missing));
    }
}

#[test]
fn only_an_expression_that_lowering_made_up_is_synthetic() {
    let (db, file) = java("class A { void m(boolean go) { while (go) { } } }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let negated = |expr: &Expr<'_>| {
        let not = UnaryOp::Not;
        matches!(expr, Expr::UnaryOp { op, .. } if *op == not)
    };
    assert!(is_synthetic(&ctx, expr_where(&ctx, negated)));
    let read = expr_where(&ctx, |expr| matches!(expr, Expr::Path(_)));
    assert!(!is_synthetic(&ctx, read));

    let (db, file) = java("class A { boolean m(boolean go) { return !go; } }");
    let db = db.db();
    let ctx = context(db, file, 0);
    assert!(!is_synthetic(&ctx, expr_where(&ctx, negated)));
}

/// Records for `call` everything an earlier typing of it can have left.
fn record<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    let unit = Type::new_unit(ctx.db);
    let member = (missing_class(ctx.db, "", "A"), 0);
    ctx.inferred_invocations.insert(call);
    ctx.call_contract_narrowings
        .insert(call, CallContractNarrowings::default());
    ctx.intrinsic_signatures.insert(call, unit);
    ctx.call_arg_targets.insert(call, vec![(call, unit)]);
    ctx.kotlin_invocations.insert(
        call,
        KotlinInvocationFact {
            member,
            is_constructor: false,
            vararg_element: None,
            signature_parameters: None,
            signature_result: None,
            extension_receiver: None,
            suspend: false,
            awaits_completion: false,
        },
    );
    let typed = &mut ctx.in_progress;
    typed.call_candidates.insert(call, Vec::new());
    typed.refused_call_candidates.insert(call, Vec::new());
    typed.reported_calls.insert(call);
    typed.method_type_args.insert(call, (member.0, vec![unit]));
    typed.invocations.insert(
        call,
        Invocation {
            polymorphic_signature: false,
            member,
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: Vec::new(),
            unchecked_bound: false,
        },
    );
}

/// The records of `call`, first those every walk makes, then those only the
/// lowering reads.
fn recorded<'db>(ctx: &InferenceContext<'db>, call: ExprId<'db>) -> ([bool; 5], [bool; 5]) {
    let typed = &ctx.in_progress;
    (
        [
            ctx.inferred_invocations.contains(&call),
            typed.call_candidates.contains_key(&call),
            typed.refused_call_candidates.contains_key(&call),
            typed.reported_calls.contains(&call),
            ctx.call_contract_narrowings.contains_key(&call),
        ],
        [
            typed.invocations.contains_key(&call),
            ctx.kotlin_invocations.contains_key(&call),
            ctx.intrinsic_signatures.contains_key(&call),
            ctx.call_arg_targets.contains_key(&call),
            typed.method_type_args.contains_key(&call),
        ],
    )
}

/// A walk that records nothing for the lowering leaves those records alone.
#[test]
fn a_second_typing_of_a_call_forgets_the_first_one_of_that_call_alone() {
    let (db, file) = kotlin("fun m() { again(); other() }");
    let db = db.db();
    for for_lowering in [false, true] {
        let mut ctx = context(db, file, 0);
        ctx.record_lowering_facts = for_lowering;
        let [again, other] = ["again", "other"].map(|name| call_of(&ctx, name));
        for call in [again, other] {
            record(&mut ctx, call);
            assert_eq!(recorded(&ctx, call), ([true; 5], [true; 5]));
        }
        begin_call(&mut ctx, again);
        let expected = ([false; 5], [!for_lowering; 5]);
        assert_eq!(recorded(&ctx, again), expected, "{for_lowering}");
        assert_eq!(
            recorded(&ctx, other),
            ([true; 5], [true; 5]),
            "{for_lowering}"
        );
    }
}

#[test]
fn only_a_kotlin_call_with_a_known_target_is_targeted() {
    let (db, kotlin) = kotlin("fun m() { call() }");
    let kotlin_db = db.db();
    let (db, java) = java("class A { void m() { call(); } }");
    let java_db = db.db();
    for (db, file, is_kotlin) in [(kotlin_db, kotlin, true), (java_db, java, false)] {
        let mut ctx = context(db, file, 0);
        let call = call_of(&ctx, "call");
        let unit = InferTy::Resolved(Type::new_unit(db));
        let open = ctx.table.fresh_var();
        for (expected, known) in [
            (Expected::Nothing, false),
            (Expected::Unknown, false),
            (Expected::Type(open), false),
            (Expected::Type(unit), true),
        ] {
            let message = format!("{expected:?}, Kotlin: {is_kotlin}");
            ctx.push_expected(expected);
            begin_call(&mut ctx, call);
            ctx.pop_expected();
            let targeted = ctx.targeted_calls.remove(&call);
            assert!(targeted == (known && is_kotlin), "{message}");
        }
    }
}
