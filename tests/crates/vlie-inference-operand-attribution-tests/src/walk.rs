// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Controlled expression-walk callback for testing scheduling and dispatch.

use vlie_hir_queries::{ExprId, InnerClass, ParameterlessLambda};
use vlie_inference_context::{ExprWalk, context::InferenceContext, state::CallCandidates};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing, NarrowingVec};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{InferTy, Type};

#[derive(Clone, Copy)]
pub struct Walk;

impl<'db> ExprWalk<'db> for Walk {
    fn infer_expr(_: &mut InferenceContext<'db>, _: ExprId<'db>) -> InferTy<'db> {
        unreachable!("unexpected evaluation")
    }
    fn walk_body(_: &mut InferenceContext<'db>) {
        unreachable!("unexpected body walk")
    }
    fn retype_poly_argument_in_place(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Type<'db>,
    ) -> Option<Type<'db>> {
        unreachable!("unexpected retyping")
    }
    fn post_call_args(_: &mut InferenceContext<'db>, _: ExprId<'db>) {
        unreachable!("unexpected call attribution")
    }

    fn infer_operator_call(
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        receiver: ExprId<'db>,
        convention: ConventionName,
        args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        let [argument] = args else {
            panic!("operator has one argument")
        };
        // Record which operand was delivered as the argument. Its type is
        // deliberately different from the receiver's type in the tests.
        ctx.in_progress.record_expr(expr, ctx.expr_ty(*argument));
        match convention {
            ConventionName::Plus | ConventionName::Contains => Some(ctx.expr_ty(receiver)),
            _ => None,
        }
    }

    fn infer_kotlin_callable_ref(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Option<ExprId<'db>>,
        _: Option<&vlie_item_tree::TypeRef>,
        _: &str,
    ) -> InferTy<'db> {
        unreachable!("unexpected callable reference")
    }
    fn record_implicit_it_at_class(
        _: &mut InferenceContext<'db>,
        _: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        unreachable!("unexpected local class")
    }
    fn most_specific_extension_property(
        _: &InferenceContext<'db>,
        _: &[ResolvedName<'db>],
        _: Option<Type<'db>>,
        _: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        unreachable!("unexpected property resolution")
    }
    fn operator_callback_candidates(
        _: &InferenceContext<'db>,
        _: ExprId<'db>,
        _: &str,
        _: &[ExprId<'db>],
        _: ExprId<'db>,
        _: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        unreachable!("unexpected candidates")
    }

    fn narrowings_of(
        ctx: &InferenceContext<'db>,
        _: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        let binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find_map(|(id, binding)| (binding.name.as_str() == "value").then_some(id))
            .expect("fixture binding");
        let target = NarrowTarget::Local(binding);
        (
            vec![(target.clone(), Narrowing::NotNull)],
            vec![(target, Narrowing::Null)],
        )
    }
}
