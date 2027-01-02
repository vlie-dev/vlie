// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The order in which the steps of the worklist run. The worklist is a stack,
//! so each test reads it from the top down.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_hir_queries::Expr;
use vlie_hir_queries::ExprId;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::CallbackInputs;
use vlie_inference_context::context::Expected;
use vlie_inference_context::expression_walk::PostStep;
use vlie_inference_context::expression_walk::Step;
use vlie_inference_context::expression_walk::push_post;
use vlie_inference_context::expression_walk::sched_body;
use vlie_inference_context::expression_walk::sched_child;
use vlie_inference_context::expression_walk::sched_child_with_expected;
use vlie_inference_context::expression_walk::sched_operand;
use vlie_inference_context::expression_walk::sched_safe_chain;
use vlie_inference_context::expression_walk::sched_stmt;
use vlie_type_model::InferTy;
use vlie_type_model::PrimitiveType;
use vlie_type_model::Type;

use crate::support::context;
use crate::support::expr_where;
use crate::support::kotlin;

/// The name a test gives each expression it schedules.
type Names<'db> = FxHashMap<ExprId<'db>, String>;

fn expectation(expected: &Expected<'_>) -> &'static str {
    match expected {
        Expected::Nothing => "nothing",
        Expected::Inferred(_) => "inferred",
        Expected::Type(_) => "type",
        Expected::Hint(_) => "hint",
        Expected::CallbackInputs(_) => "inputs",
        Expected::Unknown => "unknown",
    }
}

/// The steps of `stack` in the order they run.
fn run_order(stack: Vec<Step<'_>>, names: &Names<'_>) -> Vec<String> {
    stack
        .into_iter()
        .rev()
        .map(|step| match step {
            Step::Eval(expr) => format!("eval {}", names[&expr]),
            Step::EvalStmt(_) => "eval statement".to_string(),
            Step::SaveRefinements => "save".to_string(),
            Step::AssumeNonNull(expr) => format!("assume {}", names[&expr]),
            Step::SettleSafeCallReceiver(expr) => format!("settle {}", names[&expr]),
            Step::SkipSafeCallLink => "skip".to_string(),
            Step::PushExpected(expected) => format!("expect {}", expectation(&expected)),
            Step::PopExpected => "forget expected".to_string(),
            Step::PushReturnTarget(target) => format!("return {target:?}"),
            Step::PopReturnTarget => "forget return".to_string(),
            Step::Post(PostStep::Expr(expr)) => format!("finish {}", names[&expr]),
            Step::Post(PostStep::JoinSafeCall(expr)) => format!("join {}", names[&expr]),
            _ => panic!("no step of a schedule"),
        })
        .collect()
}

/// The links of the chain of safe calls that the body ends with, the first one
/// first, each with its selector, and the receiver of the first.
struct Chain<'db> {
    links: Vec<(ExprId<'db>, ExprId<'db>)>,
    receiver: ExprId<'db>,
    names: Names<'db>,
}

impl<'db> Chain<'db> {
    fn of(ctx: &InferenceContext<'db>) -> Self {
        let exprs = &ctx.bwsm.body.exprs;
        let inner: Vec<_> = exprs
            .iter()
            .filter_map(|(_, expr)| match expr {
                Expr::SafeCall { receiver, .. } => Some(*receiver),
                _ => None,
            })
            .collect();
        let last = exprs
            .iter()
            .find_map(|(id, expr)| {
                (matches!(expr, Expr::SafeCall { .. }) && !inner.contains(&id)).then_some(id)
            })
            .expect("a chain of safe calls");
        let mut links = Vec::new();
        let mut receiver = last;
        while let Expr::SafeCall {
            receiver: before,
            call,
        } = &exprs[receiver]
        {
            links.insert(0, (receiver, *call));
            receiver = *before;
        }
        let mut names = Names::default();
        names.insert(receiver, "receiver".to_string());
        for (number, (link, selector)) in (1..).zip(&links) {
            names.insert(*link, format!("link {number}"));
            names.insert(*selector, format!("selector {number}"));
        }
        Self {
            links,
            receiver,
            names,
        }
    }

    fn last(&self) -> ExprId<'db> {
        self.links.last().expect("a chain has a link").0
    }
}

/// What runs before the first selector.
const START: [&str; 6] = [
    "expect nothing",
    "eval receiver",
    "forget expected",
    "save",
    "assume receiver",
    "settle receiver",
];

#[test]
fn a_selector_runs_once_every_link_before_it_gave_a_value() {
    for (chain, selectors) in [
        (
            "x?.f()",
            [
                "eval selector 1",
                "finish link 1",
                "assume selector 1",
                "join link 1",
            ]
            .as_slice(),
        ),
        (
            "x?.f()?.g()",
            &[
                "expect nothing",
                "eval selector 1",
                "forget expected",
                "finish link 1",
                "skip",
                "assume selector 1",
                "settle link 1",
                "eval selector 2",
                "finish link 2",
                "assume selector 2",
                "join link 2",
            ],
        ),
        (
            "x?.f()?.g()?.h",
            &[
                "expect nothing",
                "eval selector 1",
                "forget expected",
                "finish link 1",
                "skip",
                "assume selector 1",
                "settle link 1",
                "expect nothing",
                "eval selector 2",
                "forget expected",
                "finish link 2",
                "skip",
                "assume selector 2",
                "settle link 2",
                "eval selector 3",
                "finish link 3",
                "assume selector 3",
                "join link 3",
            ],
        ),
    ] {
        let (db, file) = kotlin(&format!("fun m(x: A?) {{ {chain} }}"));
        let db = db.db();
        let ctx = context(db, file, 0);
        let links = Chain::of(&ctx);
        let mut stack = Vec::new();
        let receiver = sched_safe_chain(&ctx, &mut stack, links.last());
        assert_eq!(receiver, links.receiver, "{chain}");
        let expected: Vec<_> = START.iter().chain(selectors).copied().collect();
        assert_eq!(run_order(stack, &links.names), expected, "{chain}");
    }
}

/// A desugaring shares a typed receiver, which must not run twice. The chain
/// itself runs again, whatever an earlier typing recorded for it.
#[test]
fn a_chain_starts_at_the_last_link_that_has_a_type() {
    let (db, file) = kotlin("fun m(x: A?) { x?.f()?.g() }");
    let db = db.db();
    let mut ctx = context(db, file, 0);
    let mut chain = Chain::of(&ctx);
    let (first, last) = (chain.links[0].0, chain.last());
    let unit = InferTy::Resolved(Type::new_unit(db));
    for typed in [first, last] {
        ctx.in_progress.expr_tys.insert(typed, unit.clone());
    }
    let mut stack = Vec::new();
    assert_eq!(sched_safe_chain(&ctx, &mut stack, last), first);
    chain.names.insert(first, "receiver".to_string());
    let rest = [
        "eval selector 2",
        "finish link 2",
        "assume selector 2",
        "join link 2",
    ];
    let expected: Vec<_> = START.iter().chain(&rest).copied().collect();
    assert_eq!(run_order(stack, &chain.names), expected);
}

#[test]
fn a_schedule_runs_before_the_steps_already_on_the_stack() {
    let (db, file) = kotlin("fun m(x: A?) { x?.f() }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let chain = Chain::of(&ctx);
    let mut stack = vec![Step::SkipSafeCallLink];
    sched_safe_chain(&ctx, &mut stack, chain.last());
    let order = run_order(stack, &chain.names);
    assert_eq!(order.last().map(String::as_str), Some("skip"));
    assert_eq!(order.iter().filter(|step| *step == "skip").count(), 1);
}

/// An expression to schedule, named `child`.
fn child<'db>(ctx: &InferenceContext<'db>) -> (ExprId<'db>, Names<'db>) {
    let child = expr_where(ctx, |expr| matches!(expr, Expr::Literal(_)));
    (child, Names::from_iter([(child, "child".to_string())]))
}

#[test]
fn a_child_runs_inside_the_expectation_scheduled_with_it() {
    let (db, file) = kotlin("fun m() { 1 }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let (child, names) = child(&ctx);
    let int = InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Int));

    let mut stack = Vec::new();
    sched_child(&mut stack, child);
    assert_eq!(run_order(stack, &names), ["eval child"]);

    for (frame, label) in [
        (Expected::Type(int.clone()), "expect type"),
        (Expected::Hint(int), "expect hint"),
    ] {
        let mut stack = Vec::new();
        sched_child_with_expected(&mut stack, child, frame);
        assert_eq!(
            run_order(stack, &names),
            [label, "eval child", "forget expected"]
        );
    }
}

#[test]
fn only_a_standalone_operand_is_cut_off_from_the_expectation_around_it() {
    let (db, file) = kotlin("fun m() { 1 }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let (child, names) = child(&ctx);
    for (standalone, expected) in [
        (
            true,
            ["expect nothing", "eval child", "forget expected"].as_slice(),
        ),
        (false, &["eval child"]),
    ] {
        let mut stack = Vec::new();
        sched_operand(&mut stack, child, standalone);
        assert_eq!(run_order(stack, &names), expected, "{standalone}");
    }
}

#[test]
fn a_return_in_a_lambda_body_has_the_type_expected_of_the_body() {
    let (db, file) = kotlin("fun m() { 1 }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let (child, names) = child(&ctx);
    let int = InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Int));
    let inputs = CallbackInputs {
        receiver: None,
        params: Box::new([]),
        suspend: false,
    };
    for (expected, known) in [
        (Expected::Type(int.clone()), true),
        (Expected::Inferred(int.clone()), true),
        (Expected::Nothing, false),
        (Expected::Unknown, false),
        (Expected::CallbackInputs(Arc::new(inputs)), false),
    ] {
        let target = known.then_some(&int);
        let name = expectation(&expected);
        let mut stack = Vec::new();
        sched_body(&mut stack, child, expected);
        let order = [
            format!("return {target:?}"),
            format!("expect {name}"),
            "eval child".to_string(),
            "forget expected".to_string(),
            "forget return".to_string(),
        ];
        assert_eq!(run_order(stack, &names), order, "{name}");
    }
}

#[test]
fn a_post_step_pushed_first_runs_after_the_children() {
    let (db, file) = kotlin("fun m() { val x = 1 }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let (child, names) = child(&ctx);
    let (stmt, _) = ctx.bwsm.body.stmts.iter().next().expect("a statement");
    let mut stack = Vec::new();
    push_post(&mut stack, PostStep::Expr(child));
    sched_child(&mut stack, child);
    sched_stmt(&mut stack, stmt);
    let expected = ["eval statement", "eval child", "finish child"];
    assert_eq!(run_order(stack, &names), expected);
}
