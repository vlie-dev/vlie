// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_mapping::property_invoke_candidates`.

mod competing_extensions;
mod member_values_and_invokes;

use vlie_hir_queries::{Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::Type;

pub(super) fn context_for_loc<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

pub(super) fn bind_lambda_receiver_at<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda_index: usize,
    receiver_ty: Type<'db>,
) -> ExprId<'db> {
    let mut lambdas: Vec<(ExprId<'db>, ExprId<'db>)> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match *expr {
            Expr::Lambda { body, .. } => Some((id, body)),
            _ => None,
        })
        .collect();
    lambdas.sort_by_key(|&(id, _)| ctx.expr_diagnostic_range(id).start());
    let (lambda_id, body_id) = lambdas[lambda_index];
    let scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(ctx.bwsm.scopes.scope_of(body_id))
        .next()
        .expect("expected lambda scope");
    ctx.lambda_receiver_scopes.insert(
        scope,
        LambdaReceiver {
            lambda: lambda_id,
            ty: receiver_ty,
        },
    );
    lambda_id
}

pub(super) fn call_args_of<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    call_expr: ExprId<'db>,
) -> &'a [ExprId<'db>] {
    match &ctx.bwsm.body.exprs[call_expr] {
        Expr::Call { args, .. } => args,
        _ => panic!("expected Expr::Call"),
    }
}

pub(super) fn make_receiver_call<'a, 'db>(
    expr_id: ExprId<'db>,
    method_name: &'a str,
    args: &'a [ExprId<'db>],
) -> ReceiverCall<'a, 'db> {
    ReceiverCall {
        expr_id,
        method_name,
        args,
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    }
}
