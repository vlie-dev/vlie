// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_call_selection::delegate_operator_selection`.

mod applies_and_members;
mod extensions;
mod overloads_and_constraints;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{SourceFile, TestDb};
use vlie_type_model::{Nullability, Type, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    member_index_named, resolve_class,
};

pub(super) fn base_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db
}

pub(super) fn class_ctx<'db>(
    db: &'db TestDb,
    sf: SourceFile,
    pkg: &str,
    class_name: &str,
    method_name: &str,
) -> InferenceContext<'db> {
    let tid = resolve_class(db.db(), pkg, class_name);
    let idx = member_index_named(db.db(), tid, method_name);
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let top = tree
        .items
        .iter()
        .position(|item| {
            matches!(item, vlie_item_tree::Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == class_name))
        })
        .unwrap_or_else(|| panic!("expected top-level class `{class_name}`"));
    context_for(db.db(), sf, u32::try_from(top).unwrap(), idx)
}

pub(super) fn any_call_expr<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::Call { .. }))
}

pub(super) fn kt_ty<'db>(
    db: &'db TestDb,
    pkg: &str,
    name: &str,
    nullability: Nullability,
) -> Type<'db> {
    applied_ty(db.db(), resolve_class(db.db(), pkg, name), &[], nullability)
}

pub(super) fn kprop_star<'db>(db: &'db TestDb) -> Type<'db> {
    let kprop = resolve_class(db.db(), "kotlin.reflect", "KProperty");
    applied_ty(db.db(), kprop, &[TypeArg::Star], Nullability::NotNull)
}
