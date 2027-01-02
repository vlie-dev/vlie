// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory stand-in for the expression-walk port.

use std::cell::Cell;

use vlie_hir_queries::{ExprId, FunctionLoc, InnerClass, ParameterlessLambda};
use vlie_inference_context::walk_query_hooks::ResolveHooksProvider;
use vlie_inference_context::{ExprWalk, InferenceContext, state::CallCandidates};
use vlie_inference_flow_facts::NarrowingVec;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

/// Returns the expression types seeded by a test, with no traversal.
/// Calls requiring worklist behavior fail unless a test specifies that behavior.
#[derive(Copy, Clone)]
pub struct InferenceWalk;

type PostCall = for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>);
type RetypePoly =
    for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>, Type<'db>) -> Option<Type<'db>>;
type Narrowings =
    for<'db> fn(&InferenceContext<'db>, ExprId<'db>) -> (NarrowingVec<'db>, NarrowingVec<'db>);

thread_local! {
    static POST_CALL: Cell<Option<PostCall>> = const { Cell::new(None) };
    static RETYPE_POLY: Cell<Option<RetypePoly>> = const { Cell::new(None) };
    static NARROWINGS: Cell<Option<Narrowings>> = const { Cell::new(None) };
}

struct RestorePostCall(Option<PostCall>);

impl Drop for RestorePostCall {
    fn drop(&mut self) {
        POST_CALL.set(self.0);
    }
}

struct RestoreRetypePoly(Option<RetypePoly>);

impl Drop for RestoreRetypePoly {
    fn drop(&mut self) {
        RETYPE_POLY.set(self.0);
    }
}

struct RestoreNarrowings(Option<Narrowings>);

impl Drop for RestoreNarrowings {
    fn drop(&mut self) {
        NARROWINGS.set(self.0);
    }
}

impl InferenceWalk {
    /// Execute `check` with a scripted call-attribution response on this thread.
    /// The script is scoped to the check and restored even on unwinding.
    pub fn with_post_call_args<R>(
        script: for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>),
        check: impl FnOnce() -> R,
    ) -> R {
        let _restore = RestorePostCall(POST_CALL.replace(Some(script)));
        check()
    }

    /// Supply a scripted Java poly-argument attribution during a scoped check.
    /// Restore the previous response even when the check unwinds.
    pub fn with_retype_poly_argument<R>(
        script: for<'db> fn(
            &mut InferenceContext<'db>,
            ExprId<'db>,
            Type<'db>,
        ) -> Option<Type<'db>>,
        check: impl FnOnce() -> R,
    ) -> R {
        let _restore = RestoreRetypePoly(RETYPE_POLY.replace(Some(script)));
        check()
    }

    /// Supply condition-outcome facts during a scoped check on this thread.
    pub fn with_narrowings_of<R>(
        script: for<'db> fn(
            &InferenceContext<'db>,
            ExprId<'db>,
        ) -> (NarrowingVec<'db>, NarrowingVec<'db>),
        check: impl FnOnce() -> R,
    ) -> R {
        let _restore = RestoreNarrowings(NARROWINGS.replace(Some(script)));
        check()
    }
}

impl<'db> ExprWalk<'db> for InferenceWalk {
    fn infer_expr(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) -> InferTy<'db> {
        ctx.expr_ty(root)
    }

    fn walk_body(_: &mut InferenceContext<'db>) {
        panic!("unexpected body walk")
    }

    fn retype_poly_argument_in_place(
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        target: Type<'db>,
    ) -> Option<Type<'db>> {
        let script = RETYPE_POLY
            .get()
            .expect("unexpected argument reattribution");
        script(ctx, expr, target)
    }

    fn post_call_args(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
        let script = POST_CALL.get().expect("unexpected call completion");
        script(ctx, expr);
    }

    fn infer_operator_call(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: ExprId<'db>,
        _: ConventionName,
        _: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        panic!("unexpected operator attribution")
    }

    fn infer_kotlin_callable_ref(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Option<ExprId<'db>>,
        _: Option<&TypeRef>,
        _: &str,
    ) -> InferTy<'db> {
        panic!("unexpected callable reference attribution")
    }

    fn record_implicit_it_at_class(
        _: &mut InferenceContext<'db>,
        _: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        panic!("unexpected implicit parameter recording")
    }

    fn most_specific_extension_property(
        _: &InferenceContext<'db>,
        names: &[ResolvedName<'db>],
        _: Option<Type<'db>>,
        _: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        match names {
            [] => None,
            [name] => Some(name.clone()),
            _ => panic!("unexpected competing extension properties"),
        }
    }

    fn operator_callback_candidates(
        _: &InferenceContext<'db>,
        _: ExprId<'db>,
        _: &str,
        _: &[ExprId<'db>],
        _: ExprId<'db>,
        _: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        panic!("unexpected operator callback selection")
    }

    fn narrowings_of(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        NARROWINGS.get().map_or_else(
            || (NarrowingVec::new(), NarrowingVec::new()),
            |script| script(ctx, expr),
        )
    }
}

/// The real lower-level type and place lookup used with an isolated walk.
/// Each companion registers this value in its own test binary, avoiding
/// competing providers when the full production body walker is linked.
pub const RESOLVE_HOOKS: ResolveHooksProvider = ResolveHooksProvider {
    resolve_type_ref_in_body_scope: vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope,
    kotlin_member_hidden: vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden,
    resolve_narrow_target: |ctx, expr| vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<InferenceWalk>(ctx, expr),
};

/// Construct an inference context for a declared member from in-memory HIR.
pub fn context_for_function<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::import_map::file_import_map(db, sf),
    )
}

/// Construct an inference context for the first member of a top-level item.
pub fn context<'db>(db: &'db dyn Db, sf: SourceFile, item: u32) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(item),
        0,
    );
    context_for_function(db, sf, func)
}

/// Construct a non-parameterized nominal type with the written nullability.
pub fn nominal<'db>(db: &'db dyn Db, base: TypeId<'db>, nullability: Nullability) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            outer: None,
            args: Box::new([]),
        },
        nullability,
    )
}

/// Construct a function type for an attributed callback input.
pub fn function_type<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver,
            params: params.into(),
            ret,
            suspend,
        },
        nullability,
    )
}
