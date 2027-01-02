// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::kotlin_call_mapping`.

mod candidate_mapping_matrix;
mod check_phase_mapping;
mod effective_parameters_and_origin;
mod expected_argument_mapping;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, SourceFile, TestDb};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use crate::common;

fn add_kotlin_primitive_arrays(db: &mut TestDb) {
    db.add_kotlin(
        "package kotlin\n\
         class ByteArray : Any()\n\
         class ShortArray : Any()\n\
         class IntArray : Any()\n\
         class LongArray : Any()\n\
         class FloatArray : Any()\n\
         class DoubleArray : Any()\n\
         class BooleanArray : Any()\n\
         class CharArray : Any()\n",
    );
}

pub fn kotlin_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    common::add_kotlin_stdlib_stubs(&mut db);
    add_kotlin_primitive_arrays(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

pub fn mixed_db(
    java_srcs: &[&str],
    kt_srcs: &[&str],
) -> (TestDb, Vec<SourceFile>, Vec<SourceFile>) {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    common::add_kotlin_stdlib_stubs(&mut db);
    add_kotlin_primitive_arrays(&mut db);
    let mut java_sfs = Vec::with_capacity(java_srcs.len());
    for &src in java_srcs {
        let (sf, _) = db.add_java(src);
        java_sfs.push(sf);
    }
    let mut kt_sfs = Vec::with_capacity(kt_srcs.len());
    for &src in kt_srcs {
        let (sf, _) = db.add_kotlin(src);
        kt_sfs.push(sf);
    }
    db.seal_workspace();
    (db, java_sfs, kt_sfs)
}

pub fn kt_class_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    nullability: Nullability,
) -> Type<'db> {
    let tid = common::resolve_class(db, pkg, name);
    common::applied_ty(db, tid, &[], nullability)
}

pub fn kt_array_ty<'db>(db: &'db dyn Db, elem: Type<'db>, nullability: Nullability) -> Type<'db> {
    let arr = common::resolve_class(db, "kotlin", "Array");
    common::applied_ty(db, arr, &[TypeArg::Invariant(elem)], nullability)
}

pub fn kt_out_array_ty<'db>(
    db: &'db dyn Db,
    elem: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    let arr = common::resolve_class(db, "kotlin", "Array");
    common::applied_ty(db, arr, &[TypeArg::Covariant(elem)], nullability)
}

pub fn find_kt_call<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let call = common::find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    );
    let args = call_args(ctx, call);
    (call, args)
}

pub fn find_all_kt_calls<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> Vec<(ExprId<'db>, Vec<ExprId<'db>>)> {
    common::find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
    .into_iter()
    .map(|call| (call, call_args(ctx, call)))
    .collect()
}

fn call_args<'db>(ctx: &InferenceContext<'db>, call: ExprId<'db>) -> Vec<ExprId<'db>> {
    match &ctx.bwsm.body.exprs[call] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => panic!("expected Expr::Call"),
    }
}

fn spread_inner<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> ExprId<'db> {
    match ctx.bwsm.body.exprs[arg] {
        Expr::Spread(inner) => inner,
        _ => panic!("expected Expr::Spread argument"),
    }
}

pub fn set_spread_inner_ty<'db>(
    ctx: &mut InferenceContext<'db>,
    arg: ExprId<'db>,
    ty: InferTy<'db>,
) {
    let inner = spread_inner(ctx, arg);
    ctx.in_progress.record_expr(inner, ty);
}

pub fn top_level_candidate<'db>(
    ctx: &InferenceContext<'db>,
    sf: SourceFile,
    item_index: u32,
) -> (ResolvedName<'db>, Candidate<'db>) {
    let name = ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index,
    };
    let cand = Candidate::of(ctx, &name, Site::Declared).expect("expected top-level candidate");
    (name, cand)
}

pub fn member_candidate<'db>(
    ctx: &InferenceContext<'db>,
    pkg: &str,
    class_name: &str,
    method_name: &str,
) -> (ResolvedName<'db>, Candidate<'db>) {
    let owner = common::resolve_class(ctx.db, pkg, class_name);
    let idx = common::member_index_named(ctx.db, owner, method_name);
    let name = ResolvedName::Member {
        owner,
        member_index: idx,
    };
    let cand = Candidate::of(ctx, &name, Site::Declared).expect("expected member candidate");
    (name, cand)
}
