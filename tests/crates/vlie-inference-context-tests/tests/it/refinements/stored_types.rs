// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type of a written value decides whether a write breaks a smart cast:
//! a value of the narrowed type keeps it, once the value has a type.

use vlie_hir_queries::{Expr, ExprId, FunctionLoc};
use vlie_type_model::{InferTy, PrimitiveType, Type};

use super::{Needs, Scene, assert_unstable_for, inferred, local_named, local_read};

const INT: Needs = Needs::Value(PrimitiveType::Int);

/// The expression of `body` that writes, the `index`-th of them.
fn write_in<'db>(scene: &'db Scene, body: FunctionLoc<'db>, index: usize) -> ExprId<'db> {
    vlie_hir_queries::function_body(scene.db(), body)
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| {
            matches!(
                expr,
                Expr::Assign { .. } | Expr::CompoundAssign { .. } | Expr::PostIncrement { .. }
            )
        })
        .map(|(id, _)| id)
        .nth(index)
        .expect("a write")
}

#[test]
fn a_write_of_the_narrowed_type_keeps_the_smart_cast() {
    assert_unstable_for(
        INT,
        &[
            ("the same type", "var x = 0\nkeep { x = 1 }\nr1(x)", ""),
            ("another type", "var x = 0\nkeep { x = 1L }\nr1(x)", "r1"),
            ("null", "var x = 0\nkeep { x = null }\nr1(x)", "r1"),
            (
                "a value without a type",
                "var x = 0\nkeep { x = unknown() }\nr1(x)",
                "r1",
            ),
            (
                "one of two writes breaks it",
                "var x = 0\nkeep { x = 1; x = null; x = 2 }\nr1(x)",
                "r1",
            ),
            ("an increment", "var x = 0\nkeep { x++ }\nr1(x)", ""),
            (
                "writes of two closures",
                "var x = 0\nkeep { x = 1 }\nr1(x)\nkeep { x = null }\nr2(x)",
                "r2",
            ),
            (
                "writes of two locals",
                "var x = 0\nvar y = 0\nkeep { x = 1; y = null }\nr1(x)\nr2(y)",
                "r2",
            ),
            (
                "a method of an object",
                "var x = 0\nobject { fun m() { x = 1 } }\nr1(x)",
                "",
            ),
            (
                "a method of an object that breaks it",
                "var x = 0\nobject { fun m() { x = null } }\nr1(x)",
                "r1",
            ),
        ],
    );
}

#[test]
fn a_value_with_an_error_keeps_the_smart_cast() {
    // The value has its own diagnostic.
    assert_unstable_for(
        INT,
        &[("an error", "var x = 0\nkeep { x = broken }\nr1(x)", "")],
    );
}

#[test]
fn a_read_that_needs_the_same_value_ignores_the_type() {
    for statements in [
        "var x = 0\nkeep { x = 1 }\nr1(x)",
        "var x = 0\nkeep { x = broken }\nr1(x)",
        "var x = 0\nobject { fun m() { x = 1 } }\nr1(x)",
    ] {
        let scene = Scene::new(statements);
        assert_eq!(scene.unstable(Needs::SameValue), ["r1"], "{statements}");
        assert_eq!(scene.unstable(INT), [""; 0], "{statements}");
    }
}

#[test]
fn a_write_the_resolution_reaches_after_the_read_has_no_type_yet() {
    assert_unstable_for(
        INT,
        &[
            (
                "a later write of the closure itself",
                "var x = 0\nkeep { x = 1; r1(x) }\nkeep { r2(x); x = 2 }",
                "r1 r2",
            ),
            (
                "the only write of the closure, before the read",
                "var x = 0\nkeep { x = 1; r1(x) }",
                "",
            ),
            (
                "a write after the closure that reads",
                "var x = 0\nkeep { r1(x) }\nx = 1\nr2(x)",
                "r1",
            ),
            (
                "a loop that writes before the closure",
                "var x = 0\nwhile (c) { x = 1; keep { r1(x) } }",
                "",
            ),
            (
                "a loop that writes after the closure",
                "var x = 0\nwhile (c) { keep { r1(x) }; x = 1 }",
                "r1",
            ),
            (
                "two lambdas of a call, the write first",
                "var x = 0\nrun2({ x = 1 }, { r1(x) })",
                "",
            ),
            (
                "two lambdas of a call, the read first",
                "var x = 0\nrun2({ r1(x) }, { x = 1 })",
                "r1",
            ),
            (
                "members of an object",
                "var x = 0\nobject { init { r1(x) }\ninit { x = 1 }\ninit { r2(x) } }",
                "r1",
            ),
            (
                "the value of the write reads",
                "var x = 0\nkeep { x = 1 + r1(x) }",
                "r1",
            ),
        ],
    );
}

/// Whether the operand of the only update in the closure of
/// `var x = 0; keep { update }` loses a smart cast to `Int` once the update
/// stores a value of `stored`.
fn operand_is_unstable(update: &str, stored: PrimitiveType) -> bool {
    let scene = Scene::new(&format!("var x = 0\nkeep {{ {update} }}"));
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let mut ctx = scene.context(owner);
    let (write, operand) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::CompoundAssign { target, .. }
            | Expr::PreIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostIncrement { target }
            | Expr::PostDecrement { target } => Some((id, *target)),
            _ => None,
        })
        .expect("the update");
    let stored = Type::new_primitive(scene.db(), stored);
    ctx.record_assignment_value(write, Some(InferTy::Resolved(stored)));
    let read = local_read(&ctx, operand, INT);
    ctx.local_read_unstable(owner, x, &read, |_| false)
}

#[test]
fn an_increment_reads_its_own_operand() {
    for update in ["x++", "x--", "++x", "--x"] {
        assert!(
            !operand_is_unstable(update, PrimitiveType::Int),
            "{update} keeps the type"
        );
        assert!(
            operand_is_unstable(update, PrimitiveType::Long),
            "{update} breaks the type"
        );
    }
    // kotlinc resolves `x + 1` before the assignment has a type.
    assert!(operand_is_unstable("x += 1", PrimitiveType::Int));
}

#[test]
fn a_prefix_update_reads_the_value_it_wrote() {
    let scene = Scene::new("var x = 0\nkeep { ++x }");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let ctx = scene.context(owner);
    let write = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::PreIncrement { .. }).then_some(id))
        .expect("the update");
    let mut read = local_read(&ctx, write, INT);
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| false));
    read.at = ctx.bwsm.source_map.expr_range_in_body(write).end();
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| false));
    read.narrowed = Needs::Value(PrimitiveType::Long).narrowed(scene.db());
    assert!(ctx.local_read_unstable(owner, x, &read, |_| false));
}

#[test]
fn a_walk_records_the_types_of_its_own_writes() {
    let scene = Scene::new("var x = 0\nkeep { x = unknown() }\nr1(x)");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let mut ctx = scene.context(owner);
    let write = write_in(&scene, owner, 0);
    let read = super::reads(&ctx, INT).remove(0).1;
    assert!(
        ctx.local_read_unstable(owner, x, &read, |_| false),
        "the value has no type"
    );
    assert_eq!(*ctx.captured_mutable_locals.value_types(), []);

    let int = Type::new_primitive(scene.db(), PrimitiveType::Int);
    ctx.record_assignment_value(write, Some(InferTy::Resolved(int)));
    assert!(
        !ctx.local_read_unstable(owner, x, &read, |_| false),
        "the value is an Int"
    );
    assert_eq!(
        *ctx.captured_mutable_locals.value_types(),
        [(owner, write, int)]
    );

    ctx.record_assignment_value(write, None);
    assert!(
        ctx.local_read_unstable(owner, x, &read, |_| false),
        "the value lost its type"
    );

    // A write of another local is no candidate.
    ctx.record_assignment_value(read.expr, Some(InferTy::Resolved(int)));
    assert_eq!(*ctx.captured_mutable_locals.value_types(), []);
}

#[test]
fn a_member_reads_the_values_of_its_own_walk() {
    let scene = Scene::new("var x = 0\nclass C { fun m() { x = 1; r1(x) } }");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let member = scene.bodies()[1];
    let mut ctx = scene.context(member);
    let write = write_in(&scene, member, 0);
    let read = super::reads(&ctx, INT).remove(0).1;
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| false));
    ctx.record_assignment_value(write, None);
    assert!(ctx.local_read_unstable(owner, x, &read, |_| false));
    let long = Type::new_primitive(scene.db(), PrimitiveType::Long);
    ctx.record_assignment_value(write, Some(InferTy::Resolved(long)));
    assert!(ctx.local_read_unstable(owner, x, &read, |_| false));
    let int = Type::new_primitive(scene.db(), PrimitiveType::Int);
    ctx.record_assignment_value(write, Some(InferTy::Resolved(int)));
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| false));
}

#[test]
fn a_member_that_was_not_inferred_yet_breaks_no_typed_smart_cast() {
    // Reporting on a guess would make the result depend on the order of
    // inference. The completing pass decides.
    let scene = Scene::new("var x = 0\nobject { fun m() { x = null } }\nr1(x)");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let mut ctx = scene.context(owner);
    ctx.captured_mutable_locals = scene.untyped();
    let typed = super::reads(&ctx, INT).remove(0).1;
    let same = super::reads(&ctx, Needs::SameValue).remove(0).1;
    assert!(!ctx.local_read_unstable(owner, x, &typed, |_| false));
    assert!(ctx.local_read_unstable(owner, x, &same, |_| false));

    let member = scene.bodies()[1];
    let result = inferred(scene.db(), member);
    assert!(
        ctx.captured_mutable_locals
            .update_member_types(member, &result)
    );
    assert!(ctx.local_read_unstable(owner, x, &typed, |_| false));
}
