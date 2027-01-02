// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_call_selection::java_nullability_sam`.

mod flexibility_checks;
mod resolution;

use std::collections::BTreeMap;

use vlie_core::TargetVersions;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{LanguageVersions, SourceFile, TestDb};
use vlie_type_model::{Nullability, Type, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    member_index_named, resolve_class,
};

pub(super) fn base_sam_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package java.util.concurrent;\n\
         @FunctionalInterface public interface Callable<V> { V call(); }\n",
    );
    db.add_java(
        "package java.util.function;\n\
         public interface NotSam<T> { T first(); T second(); }\n",
    );
    db.add_java(
        "package custom;\n\
         @FunctionalInterface public interface CustomSupplier<T> { T get(); }\n",
    );
    db
}

pub(super) fn set_versions(db: &mut TestDb, versions: TargetVersions) {
    let lv = LanguageVersions::new(db.db_mut(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
}

pub(super) fn host_ctx<'db>(
    db: &'db TestDb,
    sf: SourceFile,
    pkg: &str,
    class_name: &str,
    method_name: &str,
) -> InferenceContext<'db> {
    let host = resolve_class(db.db(), pkg, class_name);
    let idx = member_index_named(db.db(), host, method_name);
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let top = tree
        .items
        .iter()
        .position(|item| {
            matches!(item, vlie_item_tree::Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == class_name))
        })
        .unwrap_or_else(|| panic!("expected class `{class_name}`"));
    context_for(db.db(), sf, u32::try_from(top).unwrap(), idx)
}

pub(super) fn named_type_ref(name: &str, nullable: Nullability) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new(name),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable,
    }
}

pub(super) fn kt_ty<'db>(db: &'db TestDb, name: &str, nullability: Nullability) -> Type<'db> {
    applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", name),
        &[],
        nullability,
    )
}

pub(super) fn supplier_ty<'db>(
    db: &'db TestDb,
    arg: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    let sup = resolve_class(db.db(), "java.util.function", "Supplier");
    applied_ty(db.db(), sup, &[TypeArg::Invariant(arg)], nullability)
}

pub(super) fn find_lambda<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::Lambda { .. }))
}

pub(super) fn find_call<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::Call { .. }))
}

pub(super) fn find_local<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_all_locals(ctx)
        .into_iter()
        .next()
        .expect("expected local reference in body")
}

pub(super) fn find_all_locals<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    let mut found: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            (matches!(expr, Expr::LocalRef(_)) || ctx.resolve_local(id).is_some()).then_some(id)
        })
        .collect();
    found.sort_by_key(|&id| ctx.expr_diagnostic_range(id).start());
    found
}
