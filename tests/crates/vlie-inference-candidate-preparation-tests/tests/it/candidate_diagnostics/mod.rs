// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::candidate_diagnostics`.

mod access_and_creations;
mod ambiguity_and_varargs_access;
mod argument_and_varargs_mismatches;
mod arity_and_type_args;
mod callback_shapes_and_compact_faults;
mod diamond_and_invocations;
mod early_exits_and_phases;
mod edge_cases_and_bounds;
mod method_ref_arity_and_lambda_compat;
mod return_types_and_erasure;

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Receiver, Site};
use vlie_inference_overload_applicability::callable_reference_signatures::ReferenceSiteOps as _;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{CompilerOptions, Db, JavacOptions, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg};

use crate::common;

pub fn java_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    (db, sf)
}

pub fn java_db_verbose(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    enable_verbose_diags(&mut db);
    (db, sf)
}

pub fn java_multi_db(files: &[&str], verbose: bool) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    let mut sfs = Vec::with_capacity(files.len());
    for &src in files {
        let (sf, _) = db.add_java(src);
        sfs.push(sf);
    }
    db.seal_workspace();
    if verbose {
        enable_verbose_diags(&mut db);
    }
    (db, sfs)
}

pub fn kotlin_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    common::add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

fn enable_verbose_diags(db: &mut TestDb) {
    let opts = CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::new(JavacOptions::parse(&["-Xdiags:verbose".to_owned()])),
        BTreeMap::new(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(opts);
}

pub fn java_class_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    let tid = common::resolve_class(db, pkg, name);
    common::applied_ty(db, tid, &[], Nullability::Unknown)
}

pub fn java_generic_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    let tid = common::resolve_class(db, pkg, name);
    common::applied_ty(db, tid, args, Nullability::Unknown)
}

pub fn member_name<'db>(owner: TypeId<'db>, member_index: u32) -> ResolvedName<'db> {
    ResolvedName::Member {
        owner,
        member_index,
    }
}

pub fn member_names_for<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<ResolvedName<'db>> {
    common::member_indices_named(db, owner, method_name)
        .into_iter()
        .map(|member_index| ResolvedName::Member {
            owner,
            member_index,
        })
        .collect()
}

pub fn candidates_at_site<'db>(
    ctx: &InferenceContext<'db>,
    names: &[ResolvedName<'db>],
    site: Site<'db>,
) -> Vec<Candidate<'db>> {
    names
        .iter()
        .filter_map(|name| Candidate::of(ctx, name, site))
        .collect()
}

pub fn receiver_site<'db>(ty: Type<'db>) -> Site<'db> {
    Site::Receiver(Receiver::written(ty))
}

pub fn find_call<'db>(ctx: &InferenceContext<'db>, name: &str) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let expr = common::find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    );
    let args = match &ctx.bwsm.body.exprs[expr] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    (expr, args)
}

pub fn find_new<'db>(ctx: &InferenceContext<'db>) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let expr = common::find_expr(ctx, |e| matches!(e, Expr::New { .. }));
    let args = match &ctx.bwsm.body.exprs[expr] {
        Expr::New { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    (expr, args)
}

pub fn find_new_anon<'db>(ctx: &InferenceContext<'db>) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let expr = common::find_expr(ctx, |e| matches!(e, Expr::NewAnonymous { .. }));
    let args = match &ctx.bwsm.body.exprs[expr] {
        Expr::NewAnonymous { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    (expr, args)
}

pub fn diag_kinds(ctx: &InferenceContext<'_>) -> Vec<DiagnosticKind> {
    ctx.in_progress.diagnostics.iter().map(|d| d.kind).collect()
}

pub fn register_method_ref_site<'db>(
    ctx: &mut InferenceContext<'db>,
    mref: ExprId<'db>,
    resolved_receiver: Option<Type<'db>>,
) {
    if resolved_receiver.is_none()
        && let Expr::MethodRef {
            receiver: Some(r), ..
        } = &ctx.bwsm.body.exprs[mref]
        && ctx.expr_ty(*r) == ctx.error_ty()
        && let Expr::Path(p) = &ctx.bwsm.body.exprs[*r]
    {
        let r = *r;
        let segs: Vec<vlie_item_tree::Name> = p
            .segments
            .iter()
            .map(|s| vlie_item_tree::Name::new(s.clone()))
            .collect();
        if let Some((last, prefix)) = segs.split_last() {
            let tr = vlie_item_tree::TypeRef::named(prefix.to_vec(), last.clone());
            let ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                ctx,
                &tr,
                ctx.expr_position(r),
            );
            if let vlie_type_model::TypeKind::Applied { base, .. } = ty.kind(ctx.db) {
                ctx.in_progress.record_type_name(r, *base);
                ctx.in_progress
                    .record_expr(r, vlie_type_model::InferTy::Resolved(ty));
            }
        }
    }
    let site = vlie_inference_context::state::ReferenceSite::compute(ctx, mref, resolved_receiver)
        .expect("expected ReferenceSite for method reference");
    ctx.reference_sites.insert(mref, site);
}
