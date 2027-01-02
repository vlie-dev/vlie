// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_callback_attribution::method_reference_attribution`.

use std::cell::RefCell;

use vlie_hir_queries::{
    Expr, ExprId, InnerClass, NarrowTarget, Narrowing, ParameterlessLambda, ScopeIdx,
};
use vlie_inference_callback_attribution::method_reference_attribution::infer_method_ref_combine;
use vlie_inference_context::ExprWalk;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::CallCandidates;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{Db, TypeId};
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

use crate::common::prim_ty;

mod applicability_and_callbacks;
mod bind_lambda_scope;
mod callbacks_and_owners;
mod infer_method_ref;
mod infer_method_ref_advanced;
mod infer_method_ref_standalone;
mod projected_disagreements;

/// Recorded invocation of [`MockWalk::infer_kotlin_callable_ref`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KotlinRefCall {
    pub method_name: String,
    pub has_receiver: bool,
    pub has_type_ref: bool,
}

thread_local! {
    static KOTLIN_REF_CALLS: RefCell<Vec<KotlinRefCall>> = const { RefCell::new(Vec::new()) };
}

/// Clears any previously recorded [`MockWalk::infer_kotlin_callable_ref`] calls on this thread.
pub fn reset_kotlin_ref_calls() {
    KOTLIN_REF_CALLS.with(|calls| calls.borrow_mut().clear());
}

/// Drains and returns all recorded [`MockWalk::infer_kotlin_callable_ref`] calls on this thread.
pub fn take_kotlin_ref_calls() -> Vec<KotlinRefCall> {
    KOTLIN_REF_CALLS.with(|calls| std::mem::take(&mut *calls.borrow_mut()))
}

/// Minimal mock [`ExprWalk`] recording `infer_kotlin_callable_ref` delegations.
#[derive(Copy, Clone)]
pub struct MockWalk;

impl<'db> ExprWalk<'db> for MockWalk {
    fn infer_expr(_ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        unreachable!("MockWalk::infer_expr should not be called")
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {
        unreachable!("MockWalk::walk_body should not be called")
    }

    fn retype_poly_argument_in_place(
        _ctx: &mut InferenceContext<'db>,
        _arg_id: ExprId<'db>,
        _target: Type<'db>,
    ) -> Option<Type<'db>> {
        unreachable!("MockWalk::retype_poly_argument_in_place should not be called")
    }

    fn post_call_args(_ctx: &mut InferenceContext<'db>, _expr_id: ExprId<'db>) {
        unreachable!("MockWalk::post_call_args should not be called")
    }

    fn infer_operator_call(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: ExprId<'db>,
        _convention: ConventionName,
        _args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        unreachable!("MockWalk::infer_operator_call should not be called")
    }

    fn infer_kotlin_callable_ref(
        ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        receiver: Option<ExprId<'db>>,
        type_ref: Option<&TypeRef>,
        method_name: &str,
    ) -> InferTy<'db> {
        KOTLIN_REF_CALLS.with(|calls| {
            calls.borrow_mut().push(KotlinRefCall {
                method_name: method_name.to_owned(),
                has_receiver: receiver.is_some(),
                has_type_ref: type_ref.is_some(),
            });
        });
        InferTy::Resolved(prim_ty(ctx.db, PrimitiveType::Double))
    }

    fn record_implicit_it_at_class(
        _ctx: &mut InferenceContext<'db>,
        _class: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        unreachable!("MockWalk::record_implicit_it_at_class should not be called")
    }

    fn most_specific_extension_property(
        _ctx: &InferenceContext<'db>,
        _names: &[ResolvedName<'db>],
        _dispatch: Option<Type<'db>>,
        _receiver: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        unreachable!("MockWalk::most_specific_extension_property should not be called")
    }

    fn operator_callback_candidates(
        _ctx: &InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _method_name: &str,
        _args: &[ExprId<'db>],
        _operand: ExprId<'db>,
        _receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        unreachable!("MockWalk::operator_callback_candidates should not be called")
    }

    fn narrowings_of(
        _ctx: &InferenceContext<'db>,
        _condition: ExprId<'db>,
    ) -> (
        Vec<(NarrowTarget<'db>, Narrowing<'db>)>,
        Vec<(NarrowTarget<'db>, Narrowing<'db>)>,
    ) {
        unreachable!("MockWalk::narrowings_of should not be called")
    }
}

/// Records `tid`/`ty` as a static type-name qualifier on `mref`'s receiver expression if present.
pub fn bind_type_qualifier<'db>(
    ctx: &mut InferenceContext<'db>,
    mref: ExprId<'db>,
    tid: TypeId<'db>,
    ty: Type<'db>,
) {
    if let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[mref]
    {
        ctx.in_progress.record_expr(recv, InferTy::Resolved(ty));
        ctx.in_progress.record_type_name(recv, tid);
    }
}

/// Records `ty` as a bound value receiver on `mref`'s receiver expression.
pub fn bind_value_receiver<'db>(ctx: &mut InferenceContext<'db>, mref: ExprId<'db>, ty: Type<'db>) {
    let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[mref]
    else {
        panic!("expected value receiver expression on method reference");
    };
    ctx.in_progress.record_expr(recv, InferTy::Resolved(ty));
}

/// Records `Type::new_error` on `mref`'s receiver expression (used for `T::m` or unresolved paths).
pub fn bind_error_receiver<'db>(ctx: &mut InferenceContext<'db>, mref: ExprId<'db>) {
    let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[mref]
    else {
        panic!("expected receiver expression on method reference");
    };
    let err = Type::new_error(ctx.db);
    ctx.in_progress.record_expr(recv, InferTy::Resolved(err));
}

/// Invokes [`infer_method_ref_combine`] with [`MockWalk`] using `mref`'s HIR fields.
pub fn invoke_combine<'db>(ctx: &mut InferenceContext<'db>, mref: ExprId<'db>) -> InferTy<'db> {
    let (receiver, type_ref, method_name) = match &ctx.bwsm.body.exprs[mref] {
        Expr::MethodRef {
            receiver,
            type_ref,
            method_name,
            ..
        } => (*receiver, type_ref.clone(), method_name.clone()),
        _ => panic!("expected Expr::MethodRef"),
    };
    infer_method_ref_combine::<MockWalk>(ctx, mref, receiver, type_ref.as_ref(), &method_name)
}

/// Creates an invocation-flavour inference variable type `InferVar(id)`.
pub fn unsolved_var<'db>(db: &'db dyn Db, id: u32) -> Type<'db> {
    Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId(id),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Unknown,
    )
}

/// Creates a type-parameter reference `TypeParam { owner, index }`.
pub fn type_param_ty<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

/// Extracts the resolved [`Type`] from an [`InferTy`], panicking otherwise.
pub fn expect_resolved<'db>(ty: &InferTy<'db>) -> Type<'db> {
    match ty {
        InferTy::Resolved(t) => *t,
        other => panic!("expected InferTy::Resolved, got {other:?}"),
    }
}

/// Extracts `(receiver, params, ret, suspend)` from a `TypeKind::Function`.
pub fn expect_fn_sig<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
) -> (Option<Type<'db>>, Vec<Type<'db>>, Type<'db>, bool) {
    match ty.kind(db) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => (*receiver, params.to_vec(), *ret, *suspend),
        other => panic!("expected TypeKind::Function, got {other:?}"),
    }
}

/// Returns the base [`TypeId`] if `ty` is `TypeKind::Applied`.
pub fn applied_base<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Returns the type arguments if `ty` is `TypeKind::Applied`.
pub fn applied_args<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<Vec<TypeArg<'db>>> {
    match ty.kind(db) {
        TypeKind::Applied { args, .. } => Some(args.to_vec()),
        _ => None,
    }
}

/// Extracts the body expression id of an `Expr::Lambda`.
pub fn lambda_body_of<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> ExprId<'db> {
    match ctx.bwsm.body.exprs[lambda] {
        Expr::Lambda { body, .. } => body,
        _ => panic!("expected Expr::Lambda"),
    }
}

/// Returns the innermost `ScopeKind::Lambda` enclosing `body`.
pub fn first_lambda_scope<'db>(ctx: &InferenceContext<'db>, body: ExprId<'db>) -> ScopeIdx<'db> {
    ctx.bwsm
        .scopes
        .expr_scopes
        .get(&body)
        .and_then(|&scope| ctx.bwsm.scopes.lambda_scopes(scope).next())
        .expect("expected lambda scope for lambda body")
}
