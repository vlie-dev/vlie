// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which Kotlin expressions take their integer type from their context.

use vlie_constant_evaluation::kotlin_literals::{
    is_of_integer_literals, is_unsigned_literal_operator_tree, unsigned_literal,
};
use vlie_hir_queries::{BinaryOp, BodyWithSourceMap, Expr, FunctionLoc, ItemLoc, UnaryOp};
use vlie_salsa::TestDb;

/// What `read` says of `expression`, written as a property's initializer.
fn of<T>(
    expression: &str,
    read: impl for<'db> Fn(&BodyWithSourceMap<'db>, vlie_hir_queries::ExprId<'db>) -> T,
) -> T {
    let (mut db, file) = TestDb::single_kotlin(&format!("val x = {expression}\n"));
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    let body = vlie_hir_queries::function_body(db, func);
    let root = body
        .body
        .body_expr
        .unwrap_or_else(|| panic!("`{expression}` has no body"));
    read(&body, root)
}

fn integer(expression: &str, binary: bool) -> bool {
    of(expression, |body, root| {
        is_of_integer_literals(body, root, binary)
    })
}

fn unsigned_tree(expression: &str) -> bool {
    of(expression, is_unsigned_literal_operator_tree)
}

#[test]
fn a_signed_integer_literal_takes_its_type_from_context() {
    for expression in ["1", "-1", "+1", "-(-1)", "- -1", "0xFF", "(7)"] {
        for binary in [false, true] {
            assert!(integer(expression, binary), "{expression}, {binary}");
        }
    }
}

/// `val b: Byte = 1 + 1` is an error in Kotlin and `val l: Long = 1 + 1` is
/// not, so the caller says whether an operator may stand in the expression.
#[test]
fn an_operator_on_literals_counts_only_where_the_caller_allows_it() {
    for expression in [
        "1 + 2",
        "1 - 2",
        "1 * 2",
        "1 / 2",
        "1 % 2",
        "-(1 + 2)",
        "1 + -2 * (3 - 4)",
        "1.plus(2)",
        "1.minus(2)",
        "1.times(2)",
        "1.div(2)",
        "1.rem(2)",
        "1 shl 2",
        "1 shr 2",
        "1 ushr 2",
        "1 and 2",
        "1 or 2",
        "1 xor 2",
        "1.inv()",
        "1.unaryMinus()",
        "1.unaryPlus()",
        "(1 shl 2).inv() + 3",
    ] {
        assert!(integer(expression, true), "{expression}");
        assert!(!integer(expression, false), "{expression}");
    }
}

#[test]
fn a_part_that_has_a_type_of_its_own_fixes_the_type() {
    for expression in [
        "1L",
        "1u",
        "1.0",
        "1f",
        "'a'",
        "\"1\"",
        "true",
        "null",
        "y",
        "1 + 2L",
        "2L + 1",
        "1 + y",
        "-y",
        "-1L",
        "!1",
        "1 == 2",
        "1 < 2",
        "1.plus(y)",
        "y shl 2",
        "1.plus(2L)",
        "1.floorDiv(2)",
        "1.toInt()",
        "1.inc()",
        "1.inv(2)",
        "plus(1)",
        "1 + (2 to 3)",
    ] {
        assert!(!integer(expression, true), "{expression}");
    }
}

/// The walk keeps a list and no stack frame for each operand.
#[test]
fn a_long_chain_of_literals_is_walked_without_recursion() {
    let (mut db, file) = TestDb::single_kotlin("val x = 1\n");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    let mut body = (*vlie_hir_queries::function_body(db, func)).clone();
    let one = body.body.body_expr.unwrap();
    let (mut sum, mut negated) = (one, one);
    for _ in 0..200_000 {
        sum = body.body.exprs.alloc(Expr::BinaryOp {
            lhs: sum,
            rhs: one,
            op: BinaryOp::Add,
        });
        negated = body.body.exprs.alloc(Expr::UnaryOp {
            expr: negated,
            op: UnaryOp::Neg,
        });
    }
    assert!(is_of_integer_literals(&body, sum, true));
    assert!(!is_of_integer_literals(&body, sum, false));
    assert!(is_of_integer_literals(&body, negated, false));
    assert!(!is_unsigned_literal_operator_tree(&body, sum));
}

#[test]
fn only_a_literal_with_a_plain_unsigned_suffix_is_an_unsigned_literal() {
    for (expression, expected) in [
        ("1u", Some(1)),
        ("0xFFU", Some(255)),
        ("4294967296u", Some(4_294_967_296)),
        ("1uL", None),
        ("1", None),
        ("1u + 1u", None),
        ("y", None),
    ] {
        assert_eq!(of(expression, unsigned_literal), expected, "{expression}");
    }
}

#[test]
fn operators_on_plain_unsigned_literals_widen_together() {
    for expression in [
        "1u",
        "1u + 2u",
        "1u - 2u",
        "1u * 2u",
        "1u / 2u",
        "1u % 2u",
        "1u + 2u * (3u - 4u)",
        "1u and 2u",
        "1u or 2u",
        "1u xor 2u",
        "1u.plus(2u)",
        "1u.minus(2u)",
        "1u.times(2u)",
        "1u.div(2u)",
        "1u.rem(2u)",
        "(1u + 2u) and 3u",
    ] {
        assert!(unsigned_tree(expression), "{expression}");
    }
}

/// A shift takes its distance as an `Int`, which says nothing about the type
/// of what is shifted.
#[test]
fn a_shift_of_an_unsigned_literal_has_a_signed_distance() {
    for expression in ["1u shl 2", "1u shr 2", "1u shl (1 + 2)", "(1u + 2u) shl -1"] {
        assert!(unsigned_tree(expression), "{expression}");
    }
    for expression in ["1u shl 2u", "1u shl 2L", "1u shl y", "1 shl 2", "1u ushr 2"] {
        assert!(!unsigned_tree(expression), "{expression}");
    }
}

#[test]
fn any_other_part_keeps_an_unsigned_expression_from_widening() {
    for expression in [
        "1",
        "1uL",
        "1u + 2uL",
        "1u + 2",
        "y",
        "1u + y",
        "1u and y",
        "1u.inv()",
        "1u.coerceAtLeast(2u)",
        "1u.plus(2u, 3u)",
        "plus(1u)",
        "1u == 2u",
        "1u..2u",
        "+1u",
    ] {
        assert!(!unsigned_tree(expression), "{expression}");
    }
}
