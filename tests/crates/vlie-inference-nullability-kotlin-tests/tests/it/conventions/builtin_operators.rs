// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The first operand of an operator the compiler computes itself.

use vlie_inference_nullability_kotlin::check_enhanced_builtin_operator_receiver;
use vlie_type_model::InferTy;

use crate::support::{Code, expr, reported, ty};

/// What is reported of the operand `x` of the type `receiver`.
fn reports(receiver: &str) -> Vec<String> {
    let code = Code::kotlin("fun test(x: Int) { x + 1 }");
    let mut ctx = code.context();
    let value = expr(&ctx, "x");
    let receiver = InferTy::Resolved(ty(&ctx, receiver));
    check_enhanced_builtin_operator_receiver(&mut ctx, value, &receiver);
    reported(&ctx)
}

#[test]
fn an_operand_an_annotation_makes_nullable_is_reported() {
    for (receiver, expected) in [
        ("@Nullable Int", "null `x` Int?"),
        ("@Nullable Boolean", "null `x` Boolean?"),
        ("arg Int", "argument `x` Int? / Int"),
    ] {
        assert_eq!(reports(receiver), [expected], "`{receiver}`");
    }
}

#[test]
fn an_operand_no_annotation_makes_nullable_is_not_reported() {
    for receiver in [
        "Int",
        "Int!",
        "@NotNull Int",
        // An error of another check.
        "Int?",
        "j.List<@Nullable Int>!",
        // Without members of its own there is no read-only interface here.
        "@Unmodifiable j.List<Int>",
        "@Nullable j.List<error>",
    ] {
        assert_eq!(reports(receiver), [""; 0], "`{receiver}`");
    }
}

#[test]
fn an_operand_without_a_type_yet_is_not_reported() {
    let code = Code::kotlin("fun test(x: Int) { x + 1 }");
    let mut ctx = code.context();
    let value = expr(&ctx, "x");
    let open = ctx.table.fresh_var();
    check_enhanced_builtin_operator_receiver(&mut ctx, value, &open);
    assert_eq!(reported(&ctx), [""; 0], "an open variable");

    let nullable = InferTy::Resolved(ty(&ctx, "@Nullable Int"));
    assert!(ctx.table.unify(ctx.db, open.clone(), nullable));
    check_enhanced_builtin_operator_receiver(&mut ctx, value, &open);
    assert_eq!(reported(&ctx), ["null `x` Int?"], "the variable solved");
}
