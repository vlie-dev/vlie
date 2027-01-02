// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the creation of an anonymous object ends for the code around it: the
//! captured places its initialization writes.

use vlie_hir_queries::{
    CompoundAssignOperator, Expr, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult,
    InitializerFlow, InnerClass, NarrowTarget, SparseMap, function_body,
};
use vlie_inference_context::refinements::{CapturedLocals, compute_captured_mutated_locals};
use vlie_salsa::Db;

use super::{Scene, inferred, local_named};

/// The names of the captured locals the creation of `class` clears, in the
/// order they are written, or `None` when it tells nothing.
fn cleared(db: &dyn Db, captures: &CapturedLocals<'_>, class: InnerClass) -> Option<String> {
    let flow = captures.initializer_flow(class)?;
    let names: Vec<_> = flow
        .cleared
        .iter()
        .map(|target| match target {
            NarrowTarget::Captured { owner, binding } => function_body(db, *owner).body.bindings
                [*binding]
                .name
                .to_string(),
            other => panic!("only captured locals are cleared: {other:?}"),
        })
        .collect();
    Some(names.join(" "))
}

#[test]
fn the_writes_of_an_initializer_end_facts_of_the_code_around_it() {
    for (name, object, expected) in [
        ("a write", "init { x = 1 }", Some("x")),
        ("two locals", "init { y = 1 }\nval p = x++", Some("y x")),
        ("one local twice", "init { x = 1; x = 2; x-- }", Some("x")),
        ("a read", "init { use(x) }", Some("")),
        ("a value operator", "init { x += 1 }", Some("x")),
        ("a lambda in place", "init { run { x = 1 } }", Some("x")),
        (
            "nested lambdas in place",
            "init { run { run { x = 1 } } }",
            Some("x"),
        ),
        (
            "a closure that escapes",
            "init { keep { x = 1 } }",
            Some(""),
        ),
        (
            "a lambda in place in one that escapes",
            "init { keep { run { x = 1 } } }",
            Some(""),
        ),
        ("a method", "fun m() { x = 1 }", None),
        ("a local of its own", "init { var x = 0; x = 1 }", None),
        ("no local at all", "init { use(1) }", None),
        ("no initializer", "", None),
        ("a constant", "init { constant = 1 }", Some("constant")),
    ] {
        let scene = Scene::new(&format!(
            "var x = 0\nvar y = 0\nval constant = 0\nobject {{ {object} }}"
        ));
        let ctx = scene.context(scene.function());
        assert_eq!(
            cleared(
                scene.db(),
                &ctx.captured_mutable_locals,
                InnerClass::Anonymous(0)
            )
            .as_deref(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn only_a_direct_anonymous_object_has_a_flow() {
    let scene = Scene::new(
        "var x = 0\nclass C { init { x = 1 } }\n\
         object { init { object { init { x = 1 } } } }",
    );
    let ctx = scene.context(scene.function());
    let captures = &ctx.captured_mutable_locals;
    for class in [
        InnerClass::Local(0),
        InnerClass::Anonymous(0),
        InnerClass::Anonymous(1),
    ] {
        assert_eq!(cleared(scene.db(), captures, class), None, "{class:?}");
    }
    assert!(!captures.is_empty());
}

#[test]
fn a_flow_alone_makes_the_relation_worth_keeping() {
    let scene = Scene::new("val x = 0\nobject { init { use(x) } }");
    let captures = scene.untyped();
    assert!(!captures.is_empty());
    let initializer = scene.bodies()[1];
    assert_eq!(captures.writing_members(scene.db()), [initializer]);
}

#[test]
fn a_flow_reads_no_lambda_as_in_place_before_its_body_has_types() {
    let scene = Scene::new("var x = 0\nvar y = 0\nobject { init { x = 1; run { y = 1 } } }");
    let captures = scene.untyped();
    assert_eq!(
        cleared(scene.db(), &captures, InnerClass::Anonymous(0)).as_deref(),
        Some("x")
    );
}

#[test]
fn a_flow_names_a_local_of_any_body_around_the_object() {
    let scene = Scene::new("var x = 0\nclass C { fun m() { object { init { x = 1 } } } }");
    let member = scene.bodies()[1];
    let (owner, binding) = local_named(scene.db(), scene.function(), "x");
    let captures =
        compute_captured_mutated_locals(scene.db(), member, &function_body(scene.db(), member));
    let flow = captures
        .initializer_flow(InnerClass::Anonymous(0))
        .expect("the flow of the object");
    assert_eq!(*flow.cleared, [NarrowTarget::Captured { owner, binding }]);
    assert!(
        !captures.reassigns(binding, |_| false),
        "x is no local of m"
    );
}

/// The result of `function` that has `flow` and, when it has an update,
/// selects `operator` for it.
fn result_with<'db>(
    db: &'db dyn Db,
    function: FunctionLoc<'db>,
    flow: Option<InitializerFlow<'db>>,
    operator: CompoundAssignOperator,
) -> InferenceResult<'db> {
    let updates = function_body(db, function)
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::CompoundAssign { .. }))
        .map(|(id, _)| (id, operator))
        .collect();
    InferenceResult::new(
        ExprTypeMap::default(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        InferenceExtras {
            compound_assign_operators: SparseMap::from_entries(updates),
            initializer_flow: flow.map(Box::new),
            ..InferenceExtras::default()
        },
    )
}

#[test]
fn an_operator_that_mutates_the_value_writes_no_local() {
    let scene = Scene::new("var x = 0\nobject { init { x += 1 } }");
    let member = scene.bodies()[1];
    for (operator, expected) in [
        (CompoundAssignOperator::Assign, ""),
        (CompoundAssignOperator::Value, "x"),
    ] {
        let mut captures = scene.untyped();
        let result = result_with(scene.db(), member, None, operator);
        captures.update_member_types(member, &result);
        assert_eq!(
            cleared(scene.db(), &captures, InnerClass::Anonymous(0)).as_deref(),
            Some(expected),
            "{operator:?}"
        );
    }
}

#[test]
fn the_flow_of_the_result_keeps_its_facts_and_each_place_once() {
    let scene = Scene::new("var x = 0\nvar y = 0\nobject { init { x = 1; y = 1 } }");
    let member = scene.bodies()[1];
    let captured = |name| {
        let (owner, binding) = local_named(scene.db(), scene.function(), name);
        NarrowTarget::Captured { owner, binding }
    };
    let flow = InitializerFlow {
        cleared: Box::new([captured("y")]),
        ..InitializerFlow::default()
    };
    let mut captures = scene.untyped();
    let result = result_with(
        scene.db(),
        member,
        Some(flow),
        CompoundAssignOperator::Value,
    );
    captures.update_member_types(member, &result);
    assert_eq!(
        cleared(scene.db(), &captures, InnerClass::Anonymous(0)).as_deref(),
        Some("y x")
    );

    // The result of another body says nothing about the object.
    let other = inferred(scene.db(), scene.function());
    captures.update_member_types(scene.function(), &other);
    assert_eq!(
        cleared(scene.db(), &captures, InnerClass::Anonymous(0)).as_deref(),
        Some("y x")
    );
}
