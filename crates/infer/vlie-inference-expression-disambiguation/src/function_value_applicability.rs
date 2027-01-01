// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines if a function value can accept the arguments attributed so far.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;

/// Whether `test` holds for the call `expr_id` as far as its arguments are
/// typed, those `known_arg_tys` gives at that type.
pub fn holds_so_far<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    known_arg_tys: &[Option<Type<'db>>],
    test: impl FnOnce(&ReceiverCall<'_, 'db>) -> bool,
) -> bool {
    let Expr::Call {
        method_name,
        args,
        type_args,
        ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return false;
    };
    let arg_tys: Vec<_> = args
        .iter()
        .enumerate()
        .map(|(index, &arg)| {
            known_arg_tys
                .get(index)
                .copied()
                .flatten()
                .map(InferTy::Resolved)
                .unwrap_or_else(|| crate::integer_literal::given_type(ctx, arg))
        })
        .collect();
    let call = ReceiverCall {
        expr_id,
        method_name,
        args,
        arg_tys: &arg_tys,
        type_args,
        pass: Pass::Declared,
    };
    test(&call)
}
