// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Link-time cold-path hook for reading `body_inference_with_facts` from
//! `vlie-inference-lowering-facts` without creating a crate cycle.

use std::sync::Arc;

use vlie_hir_queries::{ExprId, FunctionLoc, InferenceResult};
use vlie_salsa::Db;
use vlie_type_model::Type;

use crate::context::InferenceContext;
use crate::state::{BodyInferenceWithFacts, BodyLoweringFacts};

/// Cold-path lowering hook submitted by `vlie-inference-bodies` at link time.
pub struct LoweringInferenceProvider {
    /// Run or read `body_inference_with_facts` for `func`.
    pub body_inference_with_facts:
        for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> BodyInferenceWithFacts<'db>,
}

inventory::collect!(LoweringInferenceProvider);

fn provider() -> Option<&'static LoweringInferenceProvider> {
    static PROVIDER: std::sync::OnceLock<Option<&'static LoweringInferenceProvider>> =
        std::sync::OnceLock::new();
    *PROVIDER.get_or_init(|| {
        inventory::iter::<LoweringInferenceProvider>
            .into_iter()
            .next()
    })
}

/// Run or read `body_inference_with_facts` via the link-time provider.
pub fn body_inference_with_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> BodyInferenceWithFacts<'db> {
    provider().map_or_else(
        || BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::empty()),
            facts: Arc::new(BodyLoweringFacts::empty()),
        },
        |p| (p.body_inference_with_facts)(db, func),
    )
}

/// Cold-path hook for reading checked exceptions thrown by a Java lambda or
/// method reference callback (submitted by `vlie-inference-bodies` at link time).
pub struct CallbackThrownProvider {
    /// Return checked exceptions thrown by `arg`.
    pub callback_thrown: for<'db> fn(&InferenceContext<'db>, ExprId<'db>) -> Option<Vec<Type<'db>>>,
}

inventory::collect!(CallbackThrownProvider);

/// Checked exceptions a Java lambda or method-reference argument can throw.
pub fn callback_thrown<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<Type<'db>>> {
    static PROVIDER: std::sync::OnceLock<Option<&'static CallbackThrownProvider>> =
        std::sync::OnceLock::new();
    let p =
        (*PROVIDER.get_or_init(|| inventory::iter::<CallbackThrownProvider>.into_iter().next()))?;
    (p.callback_thrown)(ctx, arg)
}

/// Function shape extracted from a functional interface: `(receiver, params, ret, suspend)`.
pub type SamFunctionShape<'db> = (Option<Type<'db>>, Vec<Type<'db>>, Type<'db>, bool);

/// Link-time hook for extracting a functional interface's SAM function shape
/// without pulling `vlie-inference-overload-applicability` below `vlie-inference-receiver-lookup`.
pub struct SamSignatureProvider {
    /// Extract `(receiver, params, ret, suspend)` for a functional interface `ty`.
    pub sam_function_shape:
        for<'db> fn(Type<'db>, &InferenceContext<'db>) -> Option<SamFunctionShape<'db>>,
}

inventory::collect!(SamSignatureProvider);

/// Extract `(receiver, params, ret, suspend)` for a functional interface `ty`.
pub fn sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    static PROVIDER: std::sync::OnceLock<Option<&'static SamSignatureProvider>> =
        std::sync::OnceLock::new();
    let p = (*PROVIDER.get_or_init(|| inventory::iter::<SamSignatureProvider>.into_iter().next()))?;
    (p.sam_function_shape)(ty, ctx)
}

/// Link-time hooks for body-scope type resolution and Kotlin member visibility
/// used by receiver-tower queries in `vlie-inference-receiver-lookup`.
pub struct ResolveHooksProvider {
    /// Resolve `type_ref` in `ctx`'s body scope at optional offset `at`.
    pub resolve_type_ref_in_body_scope: for<'db> fn(
        &InferenceContext<'db>,
        &vlie_item_tree::TypeRef,
        Option<rowan::TextSize>,
    ) -> Type<'db>,
    /// Whether member `member_index` of `owner` is hidden at receiver `site`.
    pub kotlin_member_hidden: for<'db> fn(
        &InferenceContext<'db>,
        vlie_salsa::TypeId<'db>,
        vlie_salsa::TypeId<'db>,
        u32,
    ) -> bool,
    /// Resolve `expr` to a flow-narrowing target place.
    pub resolve_narrow_target: for<'db> fn(
        &InferenceContext<'db>,
        ExprId<'db>,
    )
        -> Option<vlie_inference_refinements::NarrowTarget<'db>>,
}

inventory::collect!(ResolveHooksProvider);

fn resolve_hooks() -> Option<&'static ResolveHooksProvider> {
    static HOOKS: std::sync::OnceLock<Option<&'static ResolveHooksProvider>> =
        std::sync::OnceLock::new();
    *HOOKS.get_or_init(|| inventory::iter::<ResolveHooksProvider>.into_iter().next())
}

/// Resolve `expr` to a flow-narrowing target place via the link-time provider.
pub fn resolve_narrow_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<vlie_inference_refinements::NarrowTarget<'db>> {
    let p = resolve_hooks()?;
    (p.resolve_narrow_target)(ctx, expr)
}

/// Resolve `type_ref` in `ctx`'s body scope via the link-time provider.
pub fn resolve_type_ref_in_body_scope<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    resolve_hooks().map_or_else(
        || Type::new_error(ctx.db),
        |p| (p.resolve_type_ref_in_body_scope)(ctx, type_ref, at),
    )
}

/// Check whether `member_index` of `owner` is hidden at receiver `site` via the link-time provider.
pub fn kotlin_member_hidden<'db>(
    ctx: &InferenceContext<'db>,
    site: vlie_salsa::TypeId<'db>,
    owner: vlie_salsa::TypeId<'db>,
    member_index: u32,
) -> bool {
    resolve_hooks().is_some_and(|p| (p.kotlin_member_hidden)(ctx, site, owner, member_index))
}
