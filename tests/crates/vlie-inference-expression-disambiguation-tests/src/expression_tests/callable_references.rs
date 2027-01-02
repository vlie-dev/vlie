// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, MemberId};
use vlie_inference_context::{
    InferenceContext,
    context::{CallbackInputs, Expected},
    state::{ChangedSignatures, NewOverload},
};
use vlie_inference_expression_disambiguation::callable_ref_mod::{self, CallableRefFit};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{class, context, expression, function, nominal};

mod declarations;
mod matching;
mod receivers;
mod selection;
mod targets;

fn reference<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    expression(
        ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == name),
    )
}

fn fit<'db>(ctx: &InferenceContext<'db>, name: &str, target: Type<'db>) -> CallableRefFit<'db> {
    callable_ref_mod::check_against_target::<InferenceWalk>(ctx, reference(ctx, name), target)
}

fn infer_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    name: &str,
    expected: Expected<'db>,
) -> InferTy<'db> {
    let at = reference(ctx, name);
    let hir = ctx.bwsm.clone();
    let Expr::MethodRef {
        receiver,
        type_ref,
        method_name,
        ..
    } = &hir.body.exprs[at]
    else {
        unreachable!("callable reference")
    };
    ctx.push_expected(expected);
    let result = callable_ref_mod::infer_kotlin_callable_ref::<InferenceWalk>(
        ctx,
        at,
        *receiver,
        type_ref.as_ref(),
        method_name,
    );
    ctx.pop_expected();
    result
}

fn typed_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    name: &str,
    target: Type<'db>,
) -> InferTy<'db> {
    infer_reference(ctx, name, Expected::Type(InferTy::Resolved(target)))
}

fn reflection<'db>(
    ctx: &InferenceContext<'db>,
    package: &str,
    name: &str,
    args: &[Type<'db>],
) -> Type<'db> {
    let base = vlie_declaration_index::resolve_type_id(ctx.db, package, name)
        .expect("reflection class in fixture");
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            outer: None,
            args: args.iter().copied().map(TypeArg::Invariant).collect(),
        },
        Nullability::NotNull,
    )
}

fn applied<'db>(ctx: &InferenceContext<'db>, name: &str, args: &[Type<'db>]) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: class(ctx, name),
            outer: None,
            args: args.iter().copied().map(TypeArg::Invariant).collect(),
        },
        Nullability::NotNull,
    )
}

fn seed_reference_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    name: &str,
    ty: Type<'db>,
    classifier: Option<TypeId<'db>>,
) {
    let at = reference(ctx, name);
    if let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[at]
    {
        ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
        if let Some(owner) = classifier {
            ctx.in_progress.record_type_name(receiver, owner);
        }
    } else {
        assert!(
            classifier.is_some(),
            "bound reference must have an expression receiver"
        );
    }
}
