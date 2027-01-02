// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared in-memory database and attribution fixtures for branch-coverage tests.

use vlie_declaration_index::resolve_type_id_in_view;
use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{
    Expr, ExprId, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult, Pat, PatId,
    SparseMap, TypeRefSource,
};
use vlie_inference_branch_coverage::flow_match::{in_progress_when_coverage, kotlin_when_coverage};
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

pub(super) fn nominal<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            outer: None,
            args: Box::new([]),
        },
        Nullability::NotNull,
    )
}

pub(super) fn context<'db>(db: &'db dyn Db, sf: SourceFile, item: u32) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(item),
        0,
    );
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::import_map::file_import_map(db, sf);
    InferenceContext::new(db, func, body, imports)
}

pub(super) fn lookup<'db>(ctx: &InferenceContext<'db>, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(ctx.db, ctx.view, "", name).expect("declared type")
}

pub(super) fn lookup_in<'db>(ctx: &InferenceContext<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(ctx.db, ctx.view, pkg, name).expect("declared package type")
}

pub(super) fn first_match<'db>(ctx: &InferenceContext<'db>) -> (ExprId<'db>, ExprId<'db>) {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
            _ => None,
        })
        .expect("when expression")
}

pub(super) fn type_test_patterns<'db>(ctx: &InferenceContext<'db>) -> Vec<PatId<'db>> {
    ctx.bwsm
        .body
        .pats
        .iter()
        .filter_map(|(id, pat)| matches!(pat, Pat::TypeTest { .. }).then_some(id))
        .collect()
}

pub(super) fn literal_pattern_exprs<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    ctx.bwsm
        .body
        .pats
        .iter()
        .filter_map(|(_, pat)| match pat {
            Pat::Literal(expr) => Some(*expr),
            _ => None,
        })
        .collect()
}

pub(super) fn attribute_when<'db>(
    ctx: &mut InferenceContext<'db>,
    ty: Type<'db>,
    tested: &[Type<'db>],
) -> ExprId<'db> {
    let (id, selector) = first_match(ctx);
    ctx.in_progress.record_expr(selector, InferTy::Resolved(ty));
    let patterns = type_test_patterns(ctx);
    assert_eq!(patterns.len(), tested.len());
    for (pat, &pat_ty) in patterns.into_iter().zip(tested) {
        ctx.in_progress
            .type_ref_resolutions
            .insert(TypeRefSource::Pattern { pat }, pat_ty);
    }
    id
}

pub(super) fn published_result<'db>(
    ctx: &InferenceContext<'db>,
    scrutinee: ExprId<'db>,
    ty: Type<'db>,
    tested: &[(PatId<'db>, Type<'db>)],
) -> InferenceResult<'db> {
    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    slots[scrutinee.into_raw().into_u32() as usize] = Some(ty);
    let resolutions: Vec<_> = tested
        .iter()
        .map(|&(pat, pat_ty)| (TypeRefSource::Pattern { pat }, pat_ty))
        .collect();
    let extras = InferenceExtras {
        type_ref_resolutions: resolutions.into_boxed_slice(),
        ..InferenceExtras::default()
    };
    InferenceResult::new(
        ExprTypeMap::from_slots(slots),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        vec![],
        extras,
    )
}

pub(super) fn check_coverage(
    declarations: &str,
    conditions: &str,
    types: impl for<'db> Fn(&InferenceContext<'db>) -> (Type<'db>, Vec<Type<'db>>),
    expected: WhenCoverage,
) {
    let (mut fixture, sf) =
        TestDb::single_kotlin(&format!("fun f(x: Any) = when(x) {{ {conditions} }}"));
    fixture.add_kotlin(declarations);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let (ty, tested) = types(&ctx);
    let id = attribute_when(&mut ctx, ty, &tested);
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(expected),
        "in-progress: {conditions}"
    );
    let (_, scrutinee) = first_match(&ctx);
    let pat_pairs: Vec<_> = type_test_patterns(&ctx).into_iter().zip(tested).collect();
    let infer = published_result(&ctx, scrutinee, ty, &pat_pairs);
    assert_eq!(
        kotlin_when_coverage(ctx.db, ctx.file, &ctx.bwsm, &infer),
        [(id, expected)],
        "published: {conditions}"
    );
}
