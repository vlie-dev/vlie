// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::InferenceContext;
use vlie_salsa::{SourceFile, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type};

mod bindings;
mod callable_references;
mod callback_review;
mod calls;
mod constants;
mod numeric_boundaries;
mod path_review;

fn context<'db>(db: &'db TestDb, file: SourceFile, item: u32) -> InferenceContext<'db> {
    vlie_test_mocks::inference::context(db.db(), file, item)
}

fn expression<'db>(
    ctx: &InferenceContext<'db>,
    matches: impl Fn(&Expr<'db>) -> bool,
) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches(expr).then_some(id))
        .expect("expression present in fixture")
}

fn nominal<'db>(ctx: &InferenceContext<'db>, name: &str) -> Type<'db> {
    let base = class(ctx, name);
    vlie_test_mocks::inference::nominal(ctx.db, base, Nullability::NotNull)
}

fn class<'db>(ctx: &InferenceContext<'db>, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id(ctx.db, "", name).expect("class declared in fixture")
}

fn function<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
) -> Type<'db> {
    vlie_test_mocks::inference::function_type(
        ctx.db,
        receiver,
        params,
        ret,
        suspend,
        Nullability::NotNull,
    )
}

inventory::submit! {
    vlie_test_mocks::inference::RESOLVE_HOOKS
}

inventory::submit! {
    vlie_test_mocks::inference::BODY_INFERENCE_HOOKS
}

// A SAM constructor reaches the descriptor owner through this link-time port.
inventory::submit! {
    vlie_inference_context::walk_query_hooks::SamSignatureProvider {
        sam_function_shape: |ty, ctx| {
            vlie_inference_overload_applicability::functional_descriptors::function_type(ty, ctx)
                .map(|f| (f.receiver, f.params, f.ret, f.suspend))
        },
    }
}
