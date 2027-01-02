// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The expressions whose values a Kotlin function literal returns.

mod nesting;
mod returns;
mod tails;

use vlie_hir_queries::Expr;
use vlie_inference_nullability_kotlin::collect_lambda_returned_exprs;

use crate::support::{Code, literal, sources};

/// The source of each expression the outermost literal of `body` returns.
fn returned(body: &str) -> Vec<String> {
    let code = Code::kotlin(&format!("fun test(c: Boolean) {{ {body} }}"));
    let ctx = code.context();
    let literal = literal(&ctx);
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[literal] else {
        panic!("a function literal");
    };
    let mut returned = Vec::new();
    collect_lambda_returned_exprs(&ctx, literal, body, &mut returned);
    (sources(&ctx, &returned).into_iter())
        .map(str::to_owned)
        .collect()
}

/// Assert what the literal of each body returns.
fn assert_returned(rows: &[(&str, &[&str])]) {
    for (body, expected) in rows {
        assert_eq!(returned(body), *expected, "`{body}`");
    }
}
