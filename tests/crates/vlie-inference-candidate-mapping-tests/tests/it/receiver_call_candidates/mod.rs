// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::receiver_call_candidates`.

mod class_and_local_lookup;
mod miss_and_recovery;
mod static_and_value_callees;

use std::collections::BTreeMap;

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_hir_queries::{BindingId, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Db, LanguageVersions, SourceFile, TestDb};
use vlie_type_model::{Nullability, Type, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, resolve_class,
};

/// Creates a Java `TestDb` with stdlib stubs, adds every source in `sources`, and seals.
pub(super) fn java_db_multi(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let files = sources.iter().map(|src| db.add_java(src).0).collect();
    db.seal_workspace();
    (db, files)
}

/// Creates a Kotlin `TestDb` with stdlib stubs, adds `src`, and seals.
pub(super) fn kotlin_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

/// Sets the workspace default Kotlin language version (minimum supported: `V2_0`).
pub(super) fn set_kotlin_version(db: &mut TestDb, kotlin: KotlinVersion) {
    let versions = TargetVersions {
        kotlin,
        ..TargetVersions::default()
    };
    let lv = LanguageVersions::new(db.db_mut(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
}

/// Builds an [`InferenceContext`] for a top-level Kotlin function at `item_index`.
pub(super) fn top_level_fn_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    item_index: u32,
) -> InferenceContext<'db> {
    context_for(db, sf, item_index, 0)
}

/// Resolves a Kotlin builtin type from `kotlin` package with the given nullability.
pub(super) fn kt_ty<'db>(db: &'db dyn Db, name: &str, nullability: Nullability) -> Type<'db> {
    applied_ty(db, resolve_class(db, "kotlin", name), &[], nullability)
}

/// Builds a simple named non-null Kotlin [`TypeRef`] with no qualifier segments.
pub(super) fn simple_type_ref(name: &str) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new(name),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable: Nullability::NotNull,
    }
}

/// Builds a [`ReceiverCall`] with the given explicit type arguments.
pub(super) fn make_receiver_call<'a, 'db>(
    expr_id: ExprId<'db>,
    method_name: &'a str,
    type_args: &'a [TypeRef],
) -> ReceiverCall<'a, 'db> {
    ReceiverCall {
        expr_id,
        method_name,
        args: &[],
        arg_tys: &[],
        type_args,
        pass: Pass::Final,
    }
}

/// Finds the first local binding named `name` in `ctx`'s body.
pub(super) fn find_binding<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected local binding `{name}`"))
}

/// Builds an applied type `base<arg0>` with `Nullability::NotNull`.
pub(super) fn applied1<'db>(
    db: &'db dyn Db,
    base: vlie_salsa::TypeId<'db>,
    arg: TypeArg<'db>,
) -> Type<'db> {
    applied_ty(db, base, &[arg], Nullability::NotNull)
}
