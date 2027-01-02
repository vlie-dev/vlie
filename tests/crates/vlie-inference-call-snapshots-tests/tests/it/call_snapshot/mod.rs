// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The public speculative attribution transaction and its effect on a call's
//! inference state, including what `clear_call_state` drops.

mod clear;
mod flow;
mod generated;
mod reported;
mod scope;
mod tables;
mod values;

use vlie_hir_queries::ExprId;
use vlie_inference_call_snapshots::call_snapshot::try_call_attribution;
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{SourceFile, TestDb};

use crate::support::{call, exprs, kotlin, label_of};

/// Attribute a call provisionally and reject its changes.
fn reject<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    attempt: impl FnOnce(&mut InferenceContext<'db>),
) {
    assert!(!try_call_attribution(ctx, call, |ctx| {
        attempt(ctx);
        false
    }));
}

/// The call `sink(x)`, with the argument it takes and a literal that no part
/// of the call reaches.
struct Site<'db> {
    call: ExprId<'db>,
    argument: ExprId<'db>,
    outside: ExprId<'db>,
}

/// A body whose last statement is the call of a [`Site`].
fn site_source() -> (TestDb, SourceFile) {
    kotlin(
        "fun sink(a: Int): Int = a
         fun test(x: Int) {
             val keep = 7
             sink(x)
         }",
    )
}

/// The [`Site`] of a body of [`site_source`].
fn site<'db>(ctx: &InferenceContext<'db>) -> Site<'db> {
    let labeled = |label: &str| {
        exprs(ctx)
            .into_iter()
            .find(|&expr| label_of(ctx, expr) == label)
            .expect("an expression of that label")
    };
    Site {
        call: call(ctx, "sink"),
        argument: labeled("x"),
        outside: labeled("7"),
    }
}
