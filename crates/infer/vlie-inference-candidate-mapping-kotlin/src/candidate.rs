// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `candidate` in `vlie-inference-candidate-mapping-kotlin`.

use smol_str::SmolStr;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The receiver of a call through an expression or a type, as the class
/// whose member is looked up sees it.
use vlie_inference_context::state::CandidateResult;
use vlie_inference_context::state::TypeArgFit;

/// Operations on [`vlie_inference_context::state::Candidate`].
pub trait CandidateFunctionValueOps<'db>: Sized {
    /// The value `name` of the function type `ty`, whose call invokes it: an
    /// extension function type takes its receiver as the first argument.
    /// `None` when `ty` is no function type.
    fn function_value(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        ty: Type<'db>,
    ) -> Option<Self>;
}

impl<'db> CandidateFunctionValueOps<'db> for vlie_inference_context::state::Candidate<'db> {
    /// The value `name` of the function type `ty`, whose call invokes it: an
    /// extension function type takes its receiver as the first argument.
    /// `None` when `ty` is no function type.
    fn function_value(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        ty: Type<'db>,
    ) -> Option<Self> {
        let TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } = ty.kind(ctx.db)
        else {
            return None;
        };
        let mut params: Vec<Type<'db>> = receiver.iter().chain(params.iter()).copied().collect();
        // A `vararg` parameter is listed by the type of each argument.
        let vararg = crate::kotlin_call_mapping::kt_candidate_params(ctx, name)
            .and_then(|params| params.iter().position(|param| param.is_vararg))
            .map(|index| index + usize::from(receiver.is_some()));
        if let Some(param) = vararg.and_then(|index| params.get_mut(index)) {
            *param = vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, *param)
                .unwrap_or(*param);
        }
        Some(Self {
            name: name.clone(),
            method_name: SmolStr::new_static("invoke"),
            type_params: None,
            varargs: vararg.is_some_and(|index| index + 1 == params.len()),
            params,
            kotlin_mapping: None,
            result: CandidateResult::declared(*ret),
            polymorphic_signature: false,
            throws: Vec::new(),
            thrown: Vec::new(),
            accessible: true,
            is_abstract: false,
            cls_subst: None,
            type_arg_fit: TypeArgFit::Fits,
            called_on: None,
            dispatch: None,
            extended: None,
        })
    }
}
