// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places a guard or a loop assigns, whose facts end before it repeats
//! or after it fails.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId, PropertyReceiver};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::refinements::{
    collect_assigned_targets, collect_loop_assigned_targets,
};
use vlie_inference_flow_facts::NarrowTarget;

use super::Scene;
use crate::support::{context, java, kotlin};

/// How a place is written, with the owner of a captured local left out.
fn place_name(ctx: &InferenceContext<'_>, target: &NarrowTarget<'_>) -> String {
    match target {
        NarrowTarget::Local(binding) => ctx.bwsm.body.bindings[*binding].name.to_string(),
        NarrowTarget::Captured { owner, binding } => {
            let owner = vlie_hir_queries::function_body(ctx.db, *owner);
            format!("outer {}", owner.body.bindings[*binding].name)
        }
        NarrowTarget::Property { name, .. } => format!("this.{name}"),
        other => panic!("no other place is written: {other:?}"),
    }
}

fn place_names(ctx: &InferenceContext<'_>, targets: &FxHashSet<NarrowTarget<'_>>) -> String {
    let mut names: Vec<_> = targets
        .iter()
        .map(|target| place_name(ctx, target))
        .collect();
    names.sort_unstable();
    names.join(" ")
}

fn body_of<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    ctx.bwsm.body.body_expr.expect("a body")
}

/// Assert what the body of `ctx` assigns, and what a loop around it would
/// forget.
fn assert_assigned(ctx: &InferenceContext<'_>, name: &str, all: &str, in_loop: &str) {
    let root = body_of(ctx);
    let found = collect_assigned_targets(ctx, root);
    assert_eq!(place_names(ctx, &found), all, "{name}");
    let found = collect_loop_assigned_targets(ctx, root);
    assert_eq!(place_names(ctx, &found), in_loop, "{name}, in a loop");
}

#[test]
fn a_kotlin_tree_assigns_what_any_part_of_it_writes() {
    for (name, statements, all, in_loop) in [
        ("nothing", "use(x)", "", ""),
        ("an assignment", "x = 1", "x", "x"),
        ("two assignments", "x = 1; y = 2; x = 3", "x y", "x y"),
        ("a compound assignment", "x += 1", "x", ""),
        ("increments and decrements", "x++; --y", "x y", ""),
        ("an assigned and updated local", "x = 1; x++", "x", "x"),
        ("a property of this", "this.p = 1", "this.p", ""),
        ("an update of a property of this", "this.p++", "this.p", ""),
        ("an element", "x[0] = 1", "", ""),
        ("an annotated target", "(@A x) = 1", "x", "x"),
        ("a value that writes", "x = y++", "x y", "x"),
        ("an argument that writes", "use(1, y++)", "y", ""),
        ("a condition", "if (use(x++)) { y = 1 }", "x y", "y"),
        ("branches", "if (c) x = 1 else y = 1", "x y", "x y"),
        ("a loop", "while (c) { x = 1 }", "x", "x"),
        ("a for loop", "for (i in x) { y = i }", "y", "y"),
        (
            "a when",
            "when (x) { use(y++) -> x = 1\nelse -> use(1) }",
            "x y",
            "x",
        ),
        (
            "a try",
            "try { x = 1 } catch (e: Throwable) { y = 1 } finally { this.p = 1 }",
            "this.p x y",
            "x y",
        ),
        ("a lambda", "keep { x = 1 }", "x", "x"),
        ("a local function", "fun g() { x = 1 }", "x", "x"),
        ("an elvis operator", "use(x ?: y++)", "y", ""),
        ("a safe call", "x?.use(y++)", "y", ""),
        ("a template", "use(\"${y++}\")", "y", ""),
        ("an initializer", "val z = y++", "y", ""),
        (
            "a member of an object",
            "object { fun m() { x = 1 } }",
            "",
            "",
        ),
        ("an unknown name", "z = 1", "", ""),
    ] {
        let (db, file) = kotlin(&format!(
            "fun f(c: Boolean) {{\nvar x = 0\nvar y = 0\n{statements}\n}}"
        ));
        assert_assigned(&context(db.db(), file, 0), name, all, in_loop);
    }
}

#[test]
fn a_java_tree_assigns_what_any_part_of_it_writes() {
    for (name, statements, all, in_loop) in [
        ("nothing", "use(x);", "", ""),
        ("an assignment", "x = 1;", "x", "x"),
        ("a chain of assignments", "x = y = 1;", "x y", "x y"),
        ("a compound assignment", "x <<= 1;", "x", ""),
        ("increments and decrements", "x++; --y;", "x y", ""),
        ("a field of this", "this.p = 1;", "this.p", ""),
        ("an element", "a[x++] = 1;", "x", ""),
        (
            "a for loop",
            "for (x = 0; x < 1; y++) { use(x); }",
            "x y",
            "x",
        ),
        ("a do loop", "do { x = 1; } while (use(y++));", "x y", "x"),
        (
            "a switch",
            "switch (x) { case 1: x = 2; break; default: y = 1; }",
            "x y",
            "x y",
        ),
        (
            "a switch expression",
            "use(switch (x) { case 1 -> { x = 2; yield 1; } default -> y++; });",
            "x y",
            "x",
        ),
        (
            "a synchronized statement",
            "synchronized (this) { x = 1; }",
            "x",
            "x",
        ),
        ("a conditional", "use(c ? x++ : --y);", "x y", ""),
        (
            "an array",
            "use(new int[] { x++ }, new int[y++]);",
            "x y",
            "",
        ),
        ("a cast", "use((long) (x = 1));", "x", "x"),
        ("an assertion", "assert c : x = 1;", "x", "x"),
        ("a throw", "throw use(x = 1);", "x", "x"),
        ("a return", "return use(x = 1);", "x", "x"),
        (
            "an anonymous class",
            "use(new A(x = 1) { int q = 1; });",
            "x",
            "x",
        ),
    ] {
        let (db, file) = java(&format!(
            "class A {{ void f(boolean c, int[] a) {{ int x = 0, y = 0; {statements} }} }}"
        ));
        assert_assigned(&context(db.db(), file, 0), name, all, in_loop);
    }
}

#[test]
fn a_subtree_assigns_only_what_it_holds() {
    let (db, file) = kotlin("fun f() {\nvar x = 0\nvar y = 0\nuse(x++)\nkeep { y = 1 }\n}");
    let ctx = context(db.db(), file, 0);
    let closure = crate::support::expr_where(&ctx, |expr| matches!(expr, Expr::Lambda { .. }));
    let found = collect_assigned_targets(&ctx, closure);
    assert_eq!(place_names(&ctx, &found), "y");
    let call = crate::support::call_of(&ctx, "use");
    let found = collect_assigned_targets(&ctx, call);
    assert_eq!(place_names(&ctx, &found), "x");
}

#[test]
fn a_member_assigns_the_locals_it_captures() {
    let scene = Scene::new("var x = 0\nobject { fun m() { var y = 0; x = 1; y = 1; x++ } }");
    let ctx = scene.context(scene.bodies()[1]);
    assert_assigned(&ctx, "a method", "outer x y", "outer x y");
}

#[test]
fn a_loop_keeps_the_facts_of_a_property_it_assigns() {
    // The parameter of a primary constructor that declares a property is a
    // local of the initialization, but the write assigns the property.
    let source = "class A(var p: Int, q: Int) {\n\
                  init {\nvar x = 0\np = 1\nx = 1\n\
                  object { fun m() { p = 2; x = 2 } }\n} }";
    let scene = Scene::of_file(source);
    let initializer = scene.function();
    let ctx = scene.context(initializer);
    assert!(!ctx.bwsm.body.constructor_properties.is_empty());
    assert_assigned(&ctx, "the initializer", "p x", "x");
    let member = scene.context(scene.bodies()[1]);
    assert_assigned(&member, "a member inside it", "outer p outer x", "outer x");
}

#[test]
fn a_shared_subtree_is_read_once() {
    let (db, file) = kotlin("fun f() {\nvar x = 0\nx = 1\n}");
    let mut ctx = context(db.db(), file, 0);
    let body = &mut std::sync::Arc::make_mut(&mut ctx.bwsm).body;
    let mut root = body.body_expr.expect("a body");
    // Reading both operands each time would take 2^200 steps.
    for _ in 0..200 {
        root = body.exprs.alloc(Expr::Elvis {
            expr: root,
            fallback: root,
        });
    }
    let found = collect_assigned_targets(&ctx, root);
    assert_eq!(place_names(&ctx, &found), "x");
}

#[test]
fn a_property_of_this_belongs_to_the_receiver_of_the_body() {
    let (db, file) = kotlin("fun Any.f() { this.p = 1 }");
    let ctx = context(db.db(), file, 0);
    assert_eq!(
        collect_assigned_targets(&ctx, body_of(&ctx)),
        FxHashSet::from_iter([NarrowTarget::Property {
            receiver: PropertyReceiver::Extension(ctx.func),
            name: "p".into(),
        }])
    );
}
