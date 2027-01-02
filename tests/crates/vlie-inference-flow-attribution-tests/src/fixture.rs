// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::resolve_type_id_in_view;
use vlie_hir_queries::{BindingId, Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_flow_facts::NarrowTarget;
use vlie_salsa::{FqName, TypeId};
use vlie_type_model::{InferTy, Nullability, Type};

pub(crate) use vlie_test_mocks::inference::{context, nominal};

pub(crate) fn binding<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name == name).then_some(id))
        .expect("local binding")
}

pub(crate) fn local<'db>(ctx: &InferenceContext<'db>, name: &str) -> NarrowTarget<'db> {
    NarrowTarget::Local(binding(ctx, name))
}

pub(crate) fn expr<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| predicate(expr).then_some(id))
        .expect("expression")
}

pub(crate) fn named<'db>(
    ctx: &InferenceContext<'db>,
    package: &str,
    name: &str,
    nullability: Nullability,
) -> Type<'db> {
    let id = resolve_type_id_in_view(ctx.db, ctx.view, package, name)
        .or_else(|| {
            if package == "kotlin" {
                vlie_declaration_index::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, name)
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            TypeId::new(
                ctx.db,
                vlie_salsa::DeclOrigin::Error,
                FqName::from_segments(package, &[name]),
            )
        });
    nominal(ctx.db, id, nullability)
}

pub(crate) fn record<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>, ty: Type<'db>) {
    ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
}

// Connect lower-layer type and place lookup without loading the complete
// body inference driver.
inventory::submit! {
    vlie_test_mocks::inference::RESOLVE_HOOKS
}
