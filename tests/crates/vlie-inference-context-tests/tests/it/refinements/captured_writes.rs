// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which writes a closure captures, and the reads after the closure that
//! lose their smart cast.

use vlie_hir_queries::{Expr, file_functions, function_body};
use vlie_inference_context::refinements::{CapturedLocals, compute_captured_mutated_locals};

use super::{Needs, Scene, assert_unstable, local_named, local_read};
use crate::support::{context, java, kotlin};

/// Whether `f` has candidate writes of `x`, by both public questions.
fn captures_x(scene: &Scene) -> bool {
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let ctx = scene.context(owner);
    assert_eq!(
        ctx.has_capture_candidates(owner, x),
        !scene.untyped().is_empty(),
        "x is the only local a closure writes"
    );
    ctx.has_capture_candidates(owner, x)
}

#[test]
fn each_form_of_write_in_a_lambda_captures_its_local() {
    for write in [
        "x = 1",
        "x += 1",
        "x -= 1",
        "x *= 2",
        "x /= 2",
        "x %= 2",
        "x++",
        "x--",
        "++x",
        "--x",
        "(x) = 1",
        "@Suppress(\"A\") x = 1",
        "(@Suppress(\"A\") x) = 1",
        "(@A @B x)++",
        "if (c) x = 1",
        "while (c) { x = 1 }",
        "do { x++ } while (c)",
        "for (i in y) x = i",
        "try { x = 1 } catch (e: Throwable) { }",
        "try { } catch (e: Throwable) { x = 1 }",
        "try { } finally { x = 1 }",
        "when { c -> x = 1 }",
        "when (x) { 1 -> { x = 2 } }",
        "val z = y[x++]",
        "a(x++)",
        "here@ for (i in y) { x = 1; continue@here }",
        "return@keep run { x = 1 }",
        "y.let { x = 1 }",
        "a { b { x = 1 } }",
    ] {
        let scene = Scene::new(&format!("var x = 0\nval y = 1\nkeep {{ {write} }}\nr1(x)"));
        assert!(captures_x(&scene), "{write}");
        assert_eq!(scene.unstable(Needs::SameValue), ["r1"], "{write}");
    }
}

#[test]
fn an_expression_that_writes_no_local_captures_nothing() {
    for (name, expression) in [
        ("a read", "x"),
        ("a comparison", "x == 1"),
        ("a write of an element", "x[0] = 1"),
        ("a write of a property", "x.size = 1"),
        ("a write of a qualified name", "this.x = 1"),
        ("a write of an unknown name", "z = 1"),
        ("an increment of a call", "x()++"),
        ("a write of a local of the lambda", "var w = 0; w = 1"),
        ("a write of a local that hides it", "var x = 0; x = 1"),
        ("a write of a constant", "constant = 1"),
        ("a write of a parameter of the function", "c = true"),
        ("a negation", "-x"),
        ("an empty body", ""),
    ] {
        let scene = Scene::new(&format!(
            "var x = 0\nval constant = 1\nkeep {{ {expression} }}\nr1(x)"
        ));
        assert!(!captures_x(&scene), "{name}");
        assert_eq!(scene.unstable(Needs::SameValue), [""; 0], "{name}");
    }
}

#[test]
fn every_kind_of_function_literal_captures() {
    assert_unstable(&[
        ("a lambda", "var x = 0\nkeep { x = 1 }\nr1(x)", "r1"),
        (
            "a trailing lambda",
            "var x = 0\nkeep(1) { x = 1 }\nr1(x)",
            "r1",
        ),
        (
            "an anonymous function",
            "var x = 0\nkeep(fun() { x = 1 })\nr1(x)",
            "r1",
        ),
        (
            "a local function",
            "var x = 0\nfun write() { x = 1 }\nr1(x)",
            "r1",
        ),
        (
            "a local function with an expression body",
            "var x = 0\nfun write() = x++\nr1(x)",
            "r1",
        ),
        (
            "a lambda in a property",
            "var x = 0\nval write = { x = 1 }\nr1(x)",
            "r1",
        ),
        (
            "a labelled lambda",
            "var x = 0\nkeep here@{ x = 1 }\nr1(x)",
            "r1",
        ),
        (
            "an annotated lambda",
            "var x = 0\nkeep(@A { x = 1 })\nr1(x)",
            "r1",
        ),
        (
            "a lambda passed to a constructor",
            "var x = 0\nThread { x = 1 }\nr1(x)",
            "r1",
        ),
        (
            "a default value of a local function",
            "var x = 0\nfun write(y: Int = x++) { }\nr1(x)",
            "r1",
        ),
    ]);
}

#[test]
fn a_read_before_the_closure_and_a_write_outside_one_keep_the_smart_cast() {
    assert_unstable(&[
        (
            "reads around the closure",
            "var x = 0\nr1(x)\nkeep { r2(x); x = 1; r3(x) }\nr4(x)",
            "r2 r3 r4",
        ),
        (
            "a write in the plain flow of the body",
            "var x = 0\nr1(x)\nx = 1\nr2(x)",
            "",
        ),
        (
            "a closure that only reads",
            "var x = 0\nx = 1\nkeep { r1(x) }\nr2(x)",
            "",
        ),
        (
            "another local",
            "var x = 0\nvar y = 0\nkeep { x = 1 }\nr1(y)\nr2(x)",
            "r2",
        ),
        (
            "the branch without the closure, which comes later",
            "var x = 0\nif (c) { keep { x = 1 }; r1(x) } else { r2(x) }\nr3(x)",
            "r1 r2 r3",
        ),
        (
            "the branch without the closure, which comes first",
            "var x = 0\nif (c) { r1(x) } else { keep { x = 1 }; r2(x) }\nr3(x)",
            "r2 r3",
        ),
        (
            "a loop whose body ends with the closure",
            "var x = 0\nwhile (c) { r1(x); keep { x = 1 } }\nr2(x)",
            "r2",
        ),
    ]);
}

#[test]
fn a_write_counts_only_for_closures_inside_the_scope_of_its_local() {
    assert_unstable(&[
        (
            "a local of the closure that writes it",
            "keep { var x = 0; x = 1; r1(x) }",
            "",
        ),
        (
            "a local of an outer closure",
            "keep { var x = 0; keep { x = 1 }; r1(x) }",
            "r1",
        ),
        (
            "a local of a block",
            "if (c) { var x = 0; keep { x = 1 }; r1(x) }",
            "r1",
        ),
        (
            "two locals of one name",
            "if (c) { var x = 0; keep { x = 1 }; r1(x) }\nif (c) { var x = 0; r2(x) }",
            "r1",
        ),
        (
            "a local that hides the captured one",
            "var x = 0\nkeep { x = 1 }\nkeep { var x = 0; r1(x) }\nr2(x)",
            "r2",
        ),
        (
            "a parameter of a lambda that hides the captured one",
            "var x = 0\nkeep { x = 1 }\nkeep { x -> r1(x) }",
            "",
        ),
    ]);
}

#[test]
fn a_lambda_that_runs_in_place_captures_nothing() {
    assert_unstable(&[
        ("a write in place", "var x = 0\nrun { x = 1 }\nr1(x)", ""),
        (
            "a write in place at two levels",
            "var x = 0\nrun { run { x = 1 }; r1(x) }\nr2(x)",
            "",
        ),
        (
            "an escaping closure in one that runs in place",
            "var x = 0\nrun { r1(x); keep { x = 1 }; r2(x) }\nr3(x)",
            "r2 r3",
        ),
        (
            "a lambda in place in an escaping closure, entered with the closure",
            "var x = 0\nkeep { r1(x); run { x = 1 }; r2(x) }\nr3(x)",
            "r1 r2 r3",
        ),
        (
            "one write in place and one that escapes",
            "var x = 0\nrun { x = 1 }\nr1(x)\nkeep { x = 2 }\nr2(x)",
            "r2",
        ),
        (
            "a local function, which no call runs in place",
            "var x = 0\nrun { fun write() { x = 1 }; r1(x) }",
            "r1",
        ),
    ]);
}

#[test]
fn reassigns_asks_about_each_closure_around_the_write() {
    for (name, statements, escaping, in_place) in [
        ("no closure", "var x = 0\nx = 1", false, false),
        ("one lambda", "var x = 0\nkeep { x = 1 }", true, false),
        (
            "nested lambdas",
            "var x = 0\nkeep { keep { x = 1 } }",
            true,
            false,
        ),
        (
            "a method of an object, whatever the lambdas",
            "var x = 0\nrun { object { fun m() { x = 1 } } }",
            true,
            true,
        ),
        (
            "an initializer of an object",
            "var x = 0\nobject { init { x = 1 } }",
            false,
            false,
        ),
        (
            "an initializer of a local class",
            "var x = 0\nclass C { init { x = 1 } }",
            true,
            true,
        ),
        (
            "a write that only follows a closure",
            "var x = 0\nkeep { x }\nx = 1",
            false,
            false,
        ),
    ] {
        let scene = Scene::new(statements);
        let captures = scene.untyped();
        let (_, x) = local_named(scene.db(), scene.function(), "x");
        assert_eq!(captures.reassigns(x, |_| false), escaping, "{name}");
        assert_eq!(captures.reassigns(x, |_| true), in_place, "{name}");
    }
}

#[test]
fn reassigns_takes_the_lambdas_of_a_member_from_its_own_inference() {
    for (name, callee, expected) in [
        ("a lambda of the initializer that escapes", "keep", true),
        (
            "a lambda of the initializer that runs in place",
            "run",
            false,
        ),
    ] {
        let scene = Scene::new(&format!(
            "var x = 0\nobject {{ init {{ {callee} {{ x = 1 }} }} }}"
        ));
        let ctx = scene.context(scene.function());
        let (_, x) = local_named(scene.db(), scene.function(), "x");
        assert_eq!(
            ctx.captured_mutable_locals.reassigns(x, |_| false),
            expected,
            "{name}"
        );
    }
}

#[test]
fn an_empty_relation_holds_for_every_question() {
    let scene = Scene::new("var x = 0\nx = 1\nr1(x)");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let captures = CapturedLocals::default();
    assert!(captures.is_empty());
    assert!(!captures.reassigns(x, |_| false));
    assert!(captures.writing_members(scene.db()).is_empty());
    assert!(captures.value_types().is_empty());
    assert_eq!(
        captures.initializer_flow(vlie_hir_queries::InnerClass::Anonymous(0)),
        None
    );
    let ctx = scene.context(owner);
    assert!(ctx.captured_mutable_locals.is_empty());
}

#[test]
fn a_body_around_the_read_without_a_relation_makes_nothing_unstable() {
    let scene = Scene::new("var x = 0\nobject { fun m() { x = 1; r1(x) } }");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let member = scene.bodies()[1];
    let mut ctx = scene.context(member);
    let read = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name == "r1" => Some(args[0]),
            _ => None,
        })
        .expect("the read");
    let read = local_read(&ctx, read, Needs::SameValue);
    assert!(ctx.has_capture_candidates(owner, x));
    assert!(ctx.local_read_unstable(owner, x, &read, |_| false));
    ctx.enclosing_captures.clear();
    assert!(!ctx.has_capture_candidates(owner, x));
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| false));
}

#[test]
fn a_java_body_has_no_capture_relation() {
    let (db, file) = java(
        "class A { void f() { int x = 0; x = 1; Runnable r = () -> { int y = 0; y++; }; \
         new Object() { void m() { int z = 0; z = 1; } }; } }",
    );
    let ctx = context(db.db(), file, 0);
    assert!(ctx.captured_mutable_locals.is_empty());
    for (binding, _) in ctx.bwsm.body.bindings.iter() {
        assert!(!ctx.has_capture_candidates(ctx.func, binding));
    }
}

#[test]
fn equal_bodies_have_equal_relations() {
    let statements = "var x = 0\nvar y = 0\nkeep { x = 1; r1(y) }\nkeep { y = 1 }\n\
                      object { fun m() { x = 2; y = 2 } }\n\
                      class C { init { x = 3 } }\nx = 4\ny = 4";
    let scene = Scene::new(statements);
    assert_eq!(scene.untyped(), scene.untyped());
    let typed = |scene: &Scene| {
        let ctx = scene.context(scene.function());
        ctx.captured_mutable_locals.value_types().len()
    };
    assert_eq!(typed(&scene), 7, "one type for each literal value");
}

#[test]
fn a_kotlin_body_that_did_not_parse_has_a_relation_of_what_remains() {
    let (db, file) = kotlin("fun f() {\nvar x = 0\nkeep { x = }\nkeep { = 1 }\nx +");
    let function = file_functions(db.db(), file)[0];
    let captures =
        compute_captured_mutated_locals(db.db(), function, &function_body(db.db(), function));
    let (_, x) = local_named(db.db(), function, "x");
    assert!(captures.reassigns(x, |_| false));
}

#[test]
fn a_local_has_candidates_once_a_write_can_leave_the_plain_flow() {
    for (name, statements, expected) in [
        ("no closure", "x = 1", false),
        ("a closure that reads", "keep { use(x) }", false),
        ("a closure that writes", "keep { x = 1 }", true),
        ("a closure in place", "run { x = 1 }", true),
        ("a write after a closure", "keep { use(1) }\nx = 1", true),
        ("a write before a closure", "x = 1\nkeep { use(1) }", false),
        (
            "an initializer of an object",
            "object { init { x = 1 } }",
            true,
        ),
        (
            "a later supertype argument",
            "object : Base(1) { }\nx = 1",
            true,
        ),
    ] {
        let scene = Scene::new(&format!("var x = 0\n{statements}"));
        let (owner, x) = local_named(scene.db(), scene.function(), "x");
        let ctx = scene.context(owner);
        assert_eq!(ctx.has_capture_candidates(owner, x), expected, "{name}");
    }

    let scene = Scene::new("var x = 0\nvar y = 0\nclass C { fun m() { x = 1; use(y) } }");
    let f = scene.function();
    let member = scene.context(scene.bodies()[1]);
    for (name, expected) in [("x", true), ("y", false)] {
        let (owner, local) = local_named(scene.db(), f, name);
        assert_eq!(
            member.has_capture_candidates(owner, local),
            expected,
            "{name} in a member"
        );
    }
}
