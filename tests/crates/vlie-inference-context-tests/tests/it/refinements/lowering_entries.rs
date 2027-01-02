// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The captured locals a body publishes for its lowering: those a closure or
//! a member body that can run later writes.

use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_inference_context::state::{BodyLoweringFacts, CapturedMutableLocal};

use super::Scene;

/// The captured locals in the lowering facts of `f`.
fn published(scene: &Scene) -> Vec<CapturedMutableLocal<'_>> {
    let mut ctx = scene.context(scene.function());
    ctx.record_lowering_facts = true;
    let (_, facts) = ctx.fixup_with_lowering_facts(
        Vec::new(),
        |_, _| Vec::new(),
        |input| BodyLoweringFacts {
            captured_mutable_locals: input.captured_mutable_locals,
            ..BodyLoweringFacts::empty()
        },
    );
    facts
        .expect("the facts the test asked for")
        .captured_mutable_locals
        .into_vec()
}

/// Each published local with, for each write, the place of its body among
/// the bodies of the scene and whether its value has a type.
fn described(scene: &Scene) -> String {
    let bodies = scene.bodies();
    let index = |body: FunctionLoc<'_>| {
        bodies
            .iter()
            .position(|&other| other == body)
            .expect("a body of the scene")
    };
    let hir = function_body(scene.db(), scene.function());
    let locals: Vec<_> = published(scene)
        .iter()
        .map(|local| {
            let writes: Vec<_> = local
                .writes
                .iter()
                .map(|write| {
                    let typed = if write.value_type.is_some() { "" } else { "?" };
                    format!("{}{typed}", index(write.body))
                })
                .collect();
            let name = &hir.body.bindings[local.binding].name;
            format!("{name}({})", writes.join(" "))
        })
        .collect();
    locals.join(" ")
}

#[test]
fn a_body_publishes_the_locals_that_closures_write() {
    for (name, statements, expected) in [
        ("no closure", "x = 1", ""),
        ("a closure that reads", "keep { use(x) }\nx = 1", ""),
        ("a lambda", "keep { x = 1 }", "x(0)"),
        ("a lambda in place", "run { x = 1 }", "x(0)"),
        (
            "an initializer of an object",
            "object { init { x = 1 } }",
            "",
        ),
        (
            "a lambda in the initializer of an object",
            "object { init { keep { x = 1 } } }",
            "x(1)",
        ),
        ("a method", "object { fun m() { x = 1 } }", "x(1)"),
        ("a local class", "class C { init { x = 1 } }", "x(1)"),
        ("a value without a type", "keep { x = unknown() }", "x(0?)"),
        (
            "writes of two bodies, and one in the plain flow",
            "x = 1\nobject { fun m() { x = 2; x = 3 } }\nkeep { x = unknown() }",
            "x(0? 1 1)",
        ),
        (
            "two locals in the order of their declarations",
            "keep { y = 1; x = 1 }",
            "x(0) y(0)",
        ),
    ] {
        let scene = Scene::new(&format!("var x = 0\nvar y = 0\n{statements}"));
        assert_eq!(described(&scene), expected, "{name}");
    }
}

#[test]
fn the_writes_of_a_local_are_sorted_by_their_expression() {
    let scene = Scene::new("var x = 0\nkeep { x = 1; x = 2 }\nkeep { x = 3 }\nkeep { x++ }");
    let [local] = &published(&scene)[..] else {
        panic!("one captured local");
    };
    assert_eq!(local.writes.len(), 4);
    assert!(local.writes.is_sorted_by_key(|write| write.expr));
}
