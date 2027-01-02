// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which expressions belong to an attempt: the call, everything written in
//! it, and the safe call it is the selector of.
//!
//! An expression belongs to it exactly when a restore drops what was recorded
//! for it since the snapshot.

use std::fmt::Write as _;

use vlie_hir_queries::ExprId;
use vlie_inference_context::context::InferenceContext;

use super::reject;
use crate::support::{call, context, exprs, kotlin, label_of};

/// The expressions whose entries a snapshot of `call` restores, and the
/// others.
fn split<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
) -> (Vec<ExprId<'db>>, Vec<ExprId<'db>>) {
    let exprs = exprs(ctx);
    reject(ctx, call, |ctx| ctx.open_calls.extend(&exprs));
    exprs
        .into_iter()
        .partition(|expr| !ctx.open_calls.contains(expr))
}

/// The sorted labels of `exprs`.
fn labels(ctx: &InferenceContext<'_>, exprs: &[ExprId<'_>]) -> Vec<String> {
    let mut labels: Vec<_> = exprs.iter().map(|&expr| label_of(ctx, expr)).collect();
    labels.sort();
    labels
}

/// Assert that the attempt of the call of `name` in `body` takes in the
/// expressions labeled `inside`, in any order, and no other.
fn assert_scope(what: &str, body: &str, name: &str, inside: &[&str]) {
    let (db, file) = kotlin(&format!("fun test() {{\n{body}\n}}"));
    let mut ctx = context(db.db(), file);
    let call = call(&ctx, name);
    let (scope, _) = split(&mut ctx, call);
    let mut inside = inside.to_vec();
    inside.sort_unstable();
    assert_eq!(labels(&ctx, &scope), inside, "{what}: `{name}` in `{body}`");
}

#[test]
fn a_call_takes_in_its_receiver_and_its_arguments() {
    let body = "outer(a.p.f(b, c), d)";
    assert_scope("the call", body, "f", &["f()", ".p", "a", "b", "c"]);
    assert_scope(
        "the call around it",
        body,
        "outer",
        &["outer()", "f()", ".p", "a", "b", "c", "d"],
    );
}

#[test]
fn a_call_takes_in_no_other_statement_and_nothing_around_it() {
    let (db, file) = kotlin(
        "fun test() {
             val v = before(a)
             around(f(b), c)
             after(d)
         }",
    );
    let mut ctx = context(db.db(), file);
    let f = call(&ctx, "f");
    let (_, outside) = split(&mut ctx, f);
    assert_eq!(
        labels(&ctx, &outside),
        ["a", "after()", "around()", "before()", "c", "d", "{}"]
    );
}

#[test]
fn a_call_takes_in_the_bodies_of_its_callbacks() {
    assert_scope(
        "the statements, the initializer and the result",
        "f { val v = a\n g(b)\n c }",
        "f",
        &["f()", "fn", "{}", "a", "g()", "b", "c"],
    );
    assert_scope(
        "the delegate of a local",
        "f { val v by a\n b }",
        "f",
        &["f()", "fn", "{}", "a", "b"],
    );
    assert_scope(
        "a callback in a callback",
        "f { g { h(a) } }",
        "f",
        &["f()", "fn", "{}", "g()", "fn", "{}", "h()", "a"],
    );
    assert_scope(
        "the default value of a parameter of a local function",
        "f { fun local(p: Int = a) { b }\n c }",
        "f",
        &["f()", "fn", "{}", "a", "fn", "{}", "b", "c"],
    );
}

#[test]
fn a_call_takes_in_every_branch_of_its_branching_arguments() {
    assert_scope(
        "if",
        "f(if (a) b else c)",
        "f",
        &["f()", "if", "a", "b", "c"],
    );
    assert_scope(
        "when",
        "f(when (a) { 1 -> b\n else -> c })",
        "f",
        &["f()", "when", "a", "1", "b", "c"],
    );
    assert_scope(
        "try",
        "f(try { a } catch (e: E) { b } finally { c })",
        "f",
        &["f()", "try", "{}", "a", "{}", "b", "{}", "c"],
    );
    assert_scope("elvis", "f(a ?: b)", "f", &["f()", "?:", "a", "b"]);
}

#[test]
fn a_safe_call_belongs_to_the_attempt_of_its_selector() {
    // The result of `a?.f(b)` is that of `f`, so an attempt of `f` records
    // types for both.
    assert_scope(
        "one link",
        "around(a?.f(b), c)",
        "f",
        &["?.", "f()", "a", "b"],
    );
    let chain = "a?.p?.f(b)?.g(c)";
    assert_scope(
        "a link takes in the links before it, not those after it",
        chain,
        "f",
        &["?.", "f()", "?.", ".p", "a", "b"],
    );
    assert_scope(
        "the last link",
        chain,
        "g",
        &["?.", "g()", "c", "?.", "f()", "b", "?.", ".p", "a"],
    );
}

#[test]
fn the_safe_call_around_an_enclosing_call_stays_out() {
    assert_scope(
        "an argument of a selector",
        "a?.g(f(b))",
        "f",
        &["f()", "b"],
    );
    assert_scope("a receiver of a selector", "f(a)?.g()", "f", &["f()", "a"]);
}

#[test]
fn a_call_takes_in_the_arguments_of_an_object_but_not_its_members() {
    // The members are bodies of their own, each with its own context.
    assert_scope(
        "an anonymous object",
        "f(object : A(a) { fun m() { g(b) } })",
        "f",
        &["f()", "object", "a"],
    );
}

#[test]
fn an_attempt_works_on_its_own_call_however_long_the_body_is() {
    for statements in [0, 2, 200] {
        let mut body = String::new();
        for index in 0..statements {
            writeln!(body, "val v{index} = f(a, g(b))").expect("a string");
        }
        let (db, file) = kotlin(&format!("fun test() {{\n{body}\nlast(c)\n}}"));
        let mut ctx = context(db.db(), file);
        let last = call(&ctx, "last");
        let (inside, outside) = split(&mut ctx, last);
        assert_eq!(labels(&ctx, &inside), ["c", "last()"], "{statements}");
        // Two calls and two names for each statement, and the block.
        assert_eq!(outside.len(), 4 * statements + 1, "{statements}");
    }
}
