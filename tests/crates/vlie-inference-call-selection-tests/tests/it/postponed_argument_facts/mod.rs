// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_call_selection::postponed_argument_facts`.

mod branch_leaves;
mod joint_arguments;

use vlie_hir_queries::ExprId;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::NestedCall;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named,
    resolve_class,
};

pub(super) fn base_paf_db() -> TestDb {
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
        .unwrap_or_else(|| panic!("expected class `{class_name}`"));
    context_for(db.db(), sf, u32::try_from(top).unwrap(), idx)
}

pub(super) fn kt_ty<'db>(db: &'db TestDb, name: &str, nullability: Nullability) -> Type<'db> {
    applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", name),
        &[],
        nullability,
    )
}

pub(super) fn find_local_by_name<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| {
            let binding = ctx.resolve_local(id)?;
            (ctx.bwsm.body.bindings[binding].name.as_str() == name).then_some(id)
        })
        .unwrap_or_else(|| panic!("expected local ref `{name}`"))
}

pub(super) fn make_nested_call<'db>(
    call: ExprId<'db>,
    owner: TypeId<'db>,
    ret: Type<'db>,
) -> NestedCall<'db> {
    NestedCall {
        call,
        owner,
        declared_bounds: vec![Vec::new()],
        pairs: Vec::new(),
        joined: Vec::new(),
        ret,
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    }
}
