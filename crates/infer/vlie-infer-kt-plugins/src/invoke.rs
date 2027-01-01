// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `invoke` in `vlie-infer-kt-plugins`.

use vlie_hir::{Expr, ExprId};
use vlie_types::{InferTy, Type};

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_java_func::call::ReceiverCall;
use vlie_infer_solve::call::Pass;

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.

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

