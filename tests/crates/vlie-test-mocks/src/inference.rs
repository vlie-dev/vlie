// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory stand-in for the expression-walk port.

use std::{cell::Cell, sync::Arc};

use vlie_hir_queries::{ExprId, FunctionLoc, InferenceResult, InnerClass, ParameterlessLambda};
use vlie_inference_context::walk_query_hooks::ResolveHooksProvider;
use vlie_inference_context::{ExprWalk, InferenceContext, state::CallCandidates};
use vlie_inference_flow_facts::NarrowingVec;
use vlie_inference_interface::body_inference_hooks::BodyInferenceProvider;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

/// Returns the expression types seeded by a test, with no traversal.
/// Calls requiring worklist behavior fail unless a test specifies that behavior.
#[derive(Copy, Clone)]
pub struct InferenceWalk;

type PostCall = for<'db> fn(&mut InferenceContext<'db>, ExprId<'db>);
type Narrowings =
    for<'db> fn(&InferenceContext<'db>, ExprId<'db>) -> (NarrowingVec<'db>, NarrowingVec<'db>);

type BodyReturnType = for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Option<Type<'db>>;

thread_local! {
    static BODY_RETURN_TYPE: Cell<Option<BodyReturnType>> = const { Cell::new(None) };
    static POST_CALL: Cell<Option<PostCall>> = const { Cell::new(None) };
    static NARROWINGS: Cell<Option<Narrowings>> = const { Cell::new(None) };
}

struct RestoreBodyReturnType(Option<BodyReturnType>);

impl Drop for RestoreBodyReturnType {
    fn drop(&mut self) {
        BODY_RETURN_TYPE.set(self.0);
    }
}

/// Supply an inferred result for a body query during `check` on this thread.
/// The provider has the usual empty response outside this scope.
pub fn with_body_return_type<R>(
    script: for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Option<Type<'db>>,
    check: impl FnOnce() -> R,
) -> R {
    let _restore = RestoreBodyReturnType(BODY_RETURN_TYPE.replace(Some(script)));
    check()
}

struct RestorePostCall(Option<PostCall>);

impl Drop for RestorePostCall {
    fn drop(&mut self) {
        POST_CALL.set(self.0);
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
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Type<'db>,
    ) -> Option<Type<'db>> {
        panic!("unexpected argument reattribution")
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

/// A body-inference port with a scoped result-type response. Every other
/// operation has the same behavior as an unregistered provider, so tests
/// keep independent cold-path semantics unless they supply a response.
/// Register this value only in binaries without the full body walker.
pub const BODY_INFERENCE_HOOKS: BodyInferenceProvider = BodyInferenceProvider {
    anonymous_supertype: |_, _, _| None,
    omitted_member_type: |_, _, _, _, _| None,
    inferred_member_return_type: |_, _, _, _, _| None,
    fn_inferred_return_type: |db, func| BODY_RETURN_TYPE.get().and_then(|script| script(db, func)),
    property_type_from_body: |_, _| None,
    declared_member_function: |db, view, file, loc, member_index| {
        let (loc, index) =
            vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
        FunctionLoc::of_member(db, file.file_id(db), loc, index)
    },
    as_viewed: |_, _, _, ty| ty,
    inference_cyclic: |_, _| Arc::new(InferenceResult::empty()),
    first_stage_inference: |_, _| Arc::new(InferenceResult::empty()),
    completed_lexical_ancestor: |_, _| Arc::new(InferenceResult::empty()),
    implicit_return_is_acyclic: |_, _| false,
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
