// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::kotlin_call_candidate`.

mod construction_and_metadata;
mod extension_and_witnesses;
mod ranking_and_sam_priority;
mod specificity_and_generics;

use smol_str::SmolStr;
use vlie_hir_queries::{BindingId, Expr};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{
    Candidate, CandidateResult, KotlinArgumentMapping, OwnTypeParams, TypeArgFit,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, resolve_class,
};

/// Adds extra Kotlin stdlib stubs (`Comparable`, `IntArray`, unsigned ints) needed by specificity and vararg tests.
pub(super) fn add_extra_kotlin_stubs(db: &mut TestDb) {
    db.add_kotlin(
        "package kotlin\n\
         interface Comparable<in T> { operator fun compareTo(other: T): Int }\n\
         class IntArray : Any() { val size: Int = 0 }\n\
         class UByte : Any()\n\
         class UShort : Any()\n\
         class UInt : Any()\n\
         class ULong : Any()\n",
    );
}

/// Creates a Kotlin `TestDb` seeded with Kotlin stdlib + extra stubs, adds `src`, and seals.
pub(super) fn kotlin_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    add_extra_kotlin_stubs(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

/// Creates a mixed Java + Kotlin `TestDb` seeded with both stdlib stubs, adds `java_src` and `kt_src`, and seals.
pub(super) fn mixed_db(java_src: &str, kt_src: &str) -> (TestDb, SourceFile, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    add_extra_kotlin_stubs(&mut db);
    let (java_sf, _) = db.add_java(java_src);
    let (kt_sf, _) = db.add_kotlin(kt_src);
    db.seal_workspace();
    (db, java_sf, kt_sf)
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

/// Builds a type parameter placeholder `TypeKind::TypeParam { owner, index }`.
pub(super) fn tp_ty<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

/// Builds an applied type `base<arg0>` with the given nullability.
pub(super) fn applied1<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    arg: TypeArg<'db>,
    nullability: Nullability,
) -> Type<'db> {
    applied_ty(db, base, &[arg], nullability)
}

/// Optional configuration for [`make_kt_candidate`].
#[derive(Default)]
pub(super) struct KtCandidateOpts<'db> {
    pub(super) type_params: Option<OwnTypeParams<'db>>,
    pub(super) varargs: bool,
    pub(super) extended: Option<Type<'db>>,
    pub(super) called_on: Option<Type<'db>>,
    pub(super) kotlin_mapping: Option<KotlinArgumentMapping<'db>>,
}

/// Builds a configurable [`Candidate`] with optional type params, varargs, extension receiver, and mapping.
pub(super) fn make_kt_candidate<'db>(
    name: ResolvedName<'db>,
    method_name: &str,
    params: Vec<Type<'db>>,
    ret: Type<'db>,
    opts: KtCandidateOpts<'db>,
) -> Candidate<'db> {
    Candidate {
        name,
        method_name: SmolStr::new(method_name),
        type_params: opts.type_params,
        params,
        kotlin_mapping: opts.kotlin_mapping,
        result: CandidateResult::declared(ret),
        varargs: opts.varargs,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        dispatch: None,
        called_on: opts.called_on,
        extended: opts.extended,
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

/// Extracts the argument slice of a call expression in `ctx`.
pub(super) fn call_args<'db>(
    ctx: &InferenceContext<'db>,
    call: vlie_hir_queries::ExprId<'db>,
) -> Vec<vlie_hir_queries::ExprId<'db>> {
    match &ctx.bwsm.body.exprs[call] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => panic!("expected Expr::Call"),
    }
}
