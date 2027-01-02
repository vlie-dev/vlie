// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_invocation_checks::operator_diagnostic_range`.

use vlie_hir_queries::{BinaryOp, Expr};
use vlie_inference_invocation_checks::operator_diagnostic_range::operator_range;
use vlie_salsa::TestDb;

use crate::common::{add_kotlin_stdlib_stubs, context_for, find_all_exprs, find_expr};

fn range_text(source: &str, range: rowan::TextRange) -> &str {
    let start: usize = range.start().into();
    let end: usize = range.end().into();
    &source[start..end]
}

#[test]
fn binary_operators_highlight_exact_operator_tokens() {
    let source = "fun f(a: Int, b: Int, xs: Any) {\n\
                      a + b\n\
                      a - b\n\
                      a * b\n\
                      a / b\n\
                      a % b\n\
                      a == b\n\
                      a != b\n\
                      a < b\n\
                      a <= b\n\
                      a > b\n\
                      a >= b\n\
                      a in xs\n\
                      a !in xs\n\
                  }";
    let (mut db, sf) = TestDb::single_kotlin(source);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let ops = find_all_exprs(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let expected = [
        (BinaryOp::Add, "+"),
        (BinaryOp::Sub, "-"),
        (BinaryOp::Mul, "*"),
        (BinaryOp::Div, "/"),
        (BinaryOp::Mod, "%"),
        (BinaryOp::Eq, "=="),
        (BinaryOp::Ne, "!="),
        (BinaryOp::Lt, "<"),
        (BinaryOp::Le, "<="),
        (BinaryOp::Gt, ">"),
        (BinaryOp::Ge, ">="),
        (BinaryOp::In, "in"),
        (BinaryOp::NotIn, "!in"),
    ];
    assert_eq!(ops.len(), expected.len());
    for (expr, (want_op, want_token)) in ops.into_iter().zip(expected) {
        let Expr::BinaryOp { op, .. } = ctx.bwsm.body.exprs[expr] else {
            panic!("expected BinaryOp");
        };
        assert_eq!(op, want_op);
        let got = range_text(source, operator_range(&ctx, expr));
        assert_eq!(got, want_token, "operator {want_op:?} range text");
    }
}

#[test]
fn when_in_entries_highlight_in_and_not_in_tokens() {
    let source = "fun f(x: Int, xs: Any) {\n\
                      when (x) {\n\
                          in xs -> 1\n\
                          !in xs -> 2\n\
                          else -> 3\n\
                      }\n\
                  }";
    let (mut db, sf) = TestDb::single_kotlin(source);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let when_ins = find_all_exprs(&ctx, |e| matches!(e, Expr::WhenIn { .. }));
    assert_eq!(when_ins.len(), 2);
    assert_eq!(range_text(source, operator_range(&ctx, when_ins[0])), "in");
    assert_eq!(range_text(source, operator_range(&ctx, when_ins[1])), "!in");
}

#[test]
fn assignment_and_compound_assignments_highlight_operator_tokens() {
    let source = "fun f(a: Int, b: Int) {\n\
                      var x = a\n\
                      x = b\n\
                      x += b\n\
                      x -= b\n\
                      x *= b\n\
                      x /= b\n\
                      x %= b\n\
                  }";
    let (mut db, sf) = TestDb::single_kotlin(source);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let assign = find_expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    assert_eq!(range_text(source, operator_range(&ctx, assign)), "=");

    let compounds = find_all_exprs(&ctx, |e| matches!(e, Expr::CompoundAssign { .. }));
    let expected = ["+=", "-=", "*=", "/=", "%="];
    assert_eq!(compounds.len(), expected.len());
    for (expr, want) in compounds.into_iter().zip(expected) {
        assert_eq!(range_text(source, operator_range(&ctx, expr)), want);
    }
}

#[test]
fn postfix_increment_and_decrement_highlight_suffix_tokens() {
    let source = "fun f() {\n\
                      var x = 0\n\
                      x++\n\
                      x--\n\
                  }";
    let (mut db, sf) = TestDb::single_kotlin(source);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let inc = find_expr(&ctx, |e| matches!(e, Expr::PostIncrement { .. }));
    let dec = find_expr(&ctx, |e| matches!(e, Expr::PostDecrement { .. }));
    assert_eq!(range_text(source, operator_range(&ctx, inc)), "++");
    assert_eq!(range_text(source, operator_range(&ctx, dec)), "--");
}

#[test]
fn range_calls_highlight_range_tokens_while_index_call_uses_whole_expression() {
    let source = "fun f(a: Int, b: Int, xs: Any) {\n\
                      a..b\n\
                      a..<b\n\
                      xs[0]\n\
                      xs[0, 1]\n\
                  }";
    let (mut db, sf) = TestDb::single_kotlin(source);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let range_to = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "rangeTo"),
    );
    let range_until = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "rangeUntil"),
    );
    let single_index = find_expr(&ctx, |e| matches!(e, Expr::Index { .. }));
    let multi_index = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "get"),
    );

    assert_eq!(range_text(source, operator_range(&ctx, range_to)), "..");
    assert_eq!(range_text(source, operator_range(&ctx, range_until)), "..<");
    assert_eq!(
        operator_range(&ctx, single_index),
        ctx.expr_diagnostic_range(single_index)
    );
    assert_eq!(
        range_text(source, operator_range(&ctx, single_index)).trim(),
        "xs[0]"
    );
    assert_eq!(
        operator_range(&ctx, multi_index),
        ctx.expr_diagnostic_range(multi_index)
    );
    assert_eq!(
        range_text(source, operator_range(&ctx, multi_index)).trim(),
        "xs[0, 1]"
    );
}

#[test]
fn prefix_unary_and_other_expressions_fall_back_to_whole_expression_range() {
    let source = "fun f(x: Int, flag: Boolean) {\n\
                      var y = x\n\
                      -x\n\
                      !flag\n\
                      ++y\n\
                      --y\n\
                      x\n\
                  }";
    let (mut db, sf) = TestDb::single_kotlin(source);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let unaries = find_all_exprs(&ctx, |e| matches!(e, Expr::UnaryOp { .. }));
    let pre_inc = find_expr(&ctx, |e| matches!(e, Expr::PreIncrement { .. }));
    let pre_dec = find_expr(&ctx, |e| matches!(e, Expr::PreDecrement { .. }));
    let path = find_expr(&ctx, |e| matches!(e, Expr::Path(_)));

    assert_eq!(unaries.len(), 2);
    for expr in [unaries[0], unaries[1], pre_inc, pre_dec, path] {
        assert_eq!(
            operator_range(&ctx, expr),
            ctx.expr_diagnostic_range(expr),
            "prefix/non-infix expressions must highlight their full diagnostic range"
        );
    }
}
