// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::extension_property_lookup`.

use std::collections::BTreeMap;

use vlie_core::{FileId, KotlinVersion, TargetVersions};
use vlie_hir_queries::{Expr, ExprId, InnerClass, ParameterlessLambda, ScopeIdx};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::expression_walk::ExprWalk;
use vlie_inference_context::state::CallCandidates;
use vlie_inference_flow_facts::NarrowingVec;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{LanguageVersions, TestDb};
use vlie_type_model::{InferTy, Type};

mod implicit_before;
mod receiver_lookup;

/// Test walker selecting the first extension property candidate.
#[derive(Copy, Clone)]
pub(super) struct FirstWalk;

/// Test walker returning `None` from `most_specific_extension_property`.
#[derive(Copy, Clone)]
pub(super) struct RejectWalk;

impl<'db> ExprWalk<'db> for FirstWalk {
    fn infer_expr(_ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        unreachable!("not called by extension_property_lookup")
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {
        unreachable!("not called by extension_property_lookup")
    }

    fn retype_poly_argument_in_place(
        _ctx: &mut InferenceContext<'db>,
        _arg_id: ExprId<'db>,
        _target: Type<'db>,
    ) -> Option<Type<'db>> {
        unreachable!("not called by extension_property_lookup")
    }

    fn post_call_args(_ctx: &mut InferenceContext<'db>, _expr_id: ExprId<'db>) {
        unreachable!("not called by extension_property_lookup")
    }

    fn infer_operator_call(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: ExprId<'db>,
        _convention: ConventionName,
        _args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        unreachable!("not called by extension_property_lookup")
    }

    fn infer_kotlin_callable_ref(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: Option<ExprId<'db>>,
        _type_ref: Option<&TypeRef>,
        _method_name: &str,
    ) -> InferTy<'db> {
        unreachable!("not called by extension_property_lookup")
    }

    fn record_implicit_it_at_class(
        _ctx: &mut InferenceContext<'db>,
        _class: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        unreachable!("not called by extension_property_lookup")
    }

    fn most_specific_extension_property(
        _ctx: &InferenceContext<'db>,
        names: &[ResolvedName<'db>],
        _dispatch: Option<Type<'db>>,
        _receiver: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        names.first().cloned()
    }

    fn operator_callback_candidates(
        _ctx: &InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _method_name: &str,
        _args: &[ExprId<'db>],
        _operand: ExprId<'db>,
        _receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        unreachable!("not called by extension_property_lookup")
    }

    fn narrowings_of(
        _ctx: &InferenceContext<'db>,
        _condition: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        unreachable!("not called by extension_property_lookup")
    }
}

impl<'db> ExprWalk<'db> for RejectWalk {
    fn infer_expr(_ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        unreachable!("not called by extension_property_lookup")
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {
        unreachable!("not called by extension_property_lookup")
    }

    fn retype_poly_argument_in_place(
        _ctx: &mut InferenceContext<'db>,
        _arg_id: ExprId<'db>,
        _target: Type<'db>,
    ) -> Option<Type<'db>> {
        unreachable!("not called by extension_property_lookup")
    }

    fn post_call_args(_ctx: &mut InferenceContext<'db>, _expr_id: ExprId<'db>) {
        unreachable!("not called by extension_property_lookup")
    }

    fn infer_operator_call(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: ExprId<'db>,
        _convention: ConventionName,
        _args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        unreachable!("not called by extension_property_lookup")
    }

    fn infer_kotlin_callable_ref(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: Option<ExprId<'db>>,
        _type_ref: Option<&TypeRef>,
        _method_name: &str,
    ) -> InferTy<'db> {
        unreachable!("not called by extension_property_lookup")
    }

    fn record_implicit_it_at_class(
        _ctx: &mut InferenceContext<'db>,
        _class: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        unreachable!("not called by extension_property_lookup")
    }

    fn most_specific_extension_property(
        _ctx: &InferenceContext<'db>,
        _names: &[ResolvedName<'db>],
        _dispatch: Option<Type<'db>>,
        _receiver: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        None
    }

    fn operator_callback_candidates(
        _ctx: &InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _method_name: &str,
        _args: &[ExprId<'db>],
        _operand: ExprId<'db>,
        _receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        unreachable!("not called by extension_property_lookup")
    }

    fn narrowings_of(
        _ctx: &InferenceContext<'db>,
        _condition: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        unreachable!("not called by extension_property_lookup")
    }
}

pub(super) fn find_path_expr<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected path expression `{name}`"))
}

pub(super) fn lambda_scopes_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<ScopeIdx<'db>> {
    let at = ctx.bwsm.scopes.expr_scopes[&expr];
    ctx.bwsm.scopes.lambda_scopes(at).collect()
}

pub(super) fn configure_api_version(db: &mut TestDb, _file_id: FileId, api_version: &str) {
    let kotlin = KotlinVersion::of_release(api_version).expect("valid Kotlin API version");
    let versions = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            kotlin,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
}
