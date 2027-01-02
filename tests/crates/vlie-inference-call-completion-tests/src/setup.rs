// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::{BindingId, Expr, ExprId};
use vlie_inference_context::InferenceContext;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::{
    TestDb,
    inference::{RESOLVE_HOOKS, context_for_function, function_type, nominal},
};
use vlie_type_model::{InferTy, Nullability, Type};

pub(super) fn with_body(
    source: &str,
    language: Language,
    test: impl for<'db> FnOnce(&mut InferenceContext<'db>),
) {
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_lang(source, language);
    if language == Language::Java {
        db.add_java("package java.lang; public class Object {}");
    }
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let function = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|&f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "test")
        })
        .expect("test function");
    let mut context = context_for_function(db, sf, function);
    test(&mut context);
}

pub(super) fn kotlin(source: &str, test: impl for<'db> FnOnce(&mut InferenceContext<'db>)) {
    with_body(source, Language::Kotlin, test);
}

pub(super) fn call<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name == name => Some((id, args.to_vec())),
            _ => None,
        })
        .expect("call in fixture")
}

pub(super) fn binding<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name == name).then_some(id))
        .expect("binding in fixture")
}

pub(super) fn class<'db>(ctx: &InferenceContext<'db>, name: &str) -> Type<'db> {
    let class = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", name)[0];
    nominal(ctx.db, class, Nullability::NotNull)
}

pub(super) fn owner<'db>(ctx: &InferenceContext<'db>) -> TypeId<'db> {
    TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("test", &["owner"]),
    )
}

pub(super) fn function<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    function_type(ctx.db, receiver, params, ret, false, nullability)
}

pub(super) fn seed<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>, ty: Type<'db>) {
    ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
}

// Use the descriptor owner directly, keeping the expression walker isolated.
inventory::submit! {
    vlie_inference_context::walk_query_hooks::SamSignatureProvider {
        sam_function_shape: |ty, ctx| {
            vlie_inference_overload_applicability::functional_descriptors::function_type(ty, ctx)
                .map(|f| (f.receiver, f.params, f.ret, f.suspend))
        },
    }
}

inventory::submit! { RESOLVE_HOOKS }
