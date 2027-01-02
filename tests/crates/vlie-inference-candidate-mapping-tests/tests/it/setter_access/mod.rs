// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_mapping::setter_access`.

mod initializers_and_local;
mod java_and_scripts;
mod kotlin_properties;

use std::collections::BTreeMap;

use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, ParameterlessLambda, function_body};
use vlie_inference_candidate_mapping::setter_access::{Write, check};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::ImplicitIt;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, LanguageVersions, SourceFile, TestDb};
use vlie_type_model::Nullability;

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    member_index_named, resolve_class,
};

pub(super) fn set_kotlin_versions(
    db: &mut TestDb,
    kotlin: KotlinVersion,
    compiler: Option<KotlinCompilerVersion>,
) {
    let versions = TargetVersions {
        kotlin,
        kotlin_compiler: compiler,
        ..TargetVersions::default()
    };
    let lv = LanguageVersions::new(db.db_mut(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
}

pub(super) fn context_for_loc<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

pub(super) fn assign_target<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    match ctx.bwsm.body.exprs[find_expr(ctx, |e| matches!(e, Expr::Assign { .. }))] {
        Expr::Assign { target, .. } => target,
        _ => unreachable!(),
    }
}

pub(super) fn unwrap_target<'db>(
    ctx: &InferenceContext<'db>,
    mut expr: ExprId<'db>,
) -> ExprId<'db> {
    loop {
        expr = match &ctx.bwsm.body.exprs[expr] {
            Expr::Annotated { expr, .. } => *expr,
            Expr::SafeCall { call, .. } => *call,
            _ => return expr,
        };
    }
}

#[test]
fn write_enum_supports_copy_debug_and_eq() {
    let a = Write::Assign;
    let b = a;
    assert_eq!(a, b);
    assert_ne!(Write::Assign, Write::Update);
    assert_ne!(Write::Update, Write::Undecided);
    assert_ne!(Write::Assign, Write::Undecided);
    assert_eq!(format!("{:?}", Write::Assign), "Assign");
    assert_eq!(format!("{:?}", Write::Update), "Update");
    assert_eq!(format!("{:?}", Write::Undecided), "Undecided");
}

#[test]
fn check_is_noop_for_java_bodies_even_on_final_field() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package p;\n\
         public class Box {\n\
             public final int x = 1;\n\
             void m() { this.x = 2; }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let box_tid = resolve_class(d, "p", "Box");
    let x_idx = member_index_named(d, box_tid, "x");
    let m_idx = member_index_named(d, box_tid, "m");
    let mut ctx = context_for(d, sf, 0, m_idx);
    let target = assign_target(&ctx);
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((box_tid, x_idx)));

    check(&mut ctx, target, Write::Assign);
    check(&mut ctx, target, Write::Update);
    check(&mut ctx, target, Write::Undecided);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn check_unwraps_safe_call_and_annotated_targets_before_checking_member() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         annotation class Ann\n\
         class Box {\n\
             val readOnly: Int = 1\n\
         }\n\
         fun safeWrite(b: Box?) {\n\
             b?.readOnly = 2\n\
         }\n\
         fun annotatedWrite(b: Box?) {\n\
             @Ann b?.readOnly\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let box_tid = resolve_class(d, "p", "Box");
    let prop_idx = member_index_named(d, box_tid, "readOnly");

    let mut safe_ctx = context_for(d, sf, 2, 0);
    let safe_target = assign_target(&safe_ctx);
    assert!(matches!(
        safe_ctx.bwsm.body.exprs[safe_target],
        Expr::SafeCall { .. }
    ));
    let safe_inner = unwrap_target(&safe_ctx, safe_target);
    safe_ctx
        .in_progress
        .field_resolutions
        .insert(safe_inner, Some((box_tid, prop_idx)));
    check(&mut safe_ctx, safe_target, Write::Assign);
    assert_eq!(safe_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        safe_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(
        safe_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["readOnly"]
    );

    let mut ann_ctx = context_for(d, sf, 3, 0);
    let ann_target = find_expr(&ann_ctx, |e| matches!(e, Expr::Annotated { .. }));
    let ann_inner = unwrap_target(&ann_ctx, ann_target);
    ann_ctx
        .in_progress
        .field_resolutions
        .insert(ann_inner, Some((box_tid, prop_idx)));
    check(&mut ann_ctx, ann_target, Write::Update);
    assert_eq!(ann_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ann_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(
        ann_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["readOnly"]
    );
}

#[test]
fn check_reports_read_only_for_implicit_it_on_assign_and_update_but_not_undecided_or_shadowed() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun applyInt(f: (Int) -> Unit) {}\n\
         fun writeIt() {\n\
             applyInt { it = 1 }\n\
         }\n\
         fun shadowedIt() {\n\
             applyInt { var it = 0; it = 1 }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let int_tid = resolve_class(d, "kotlin", "Int");
    let int_ty = applied_ty(d, int_tid, &[], Nullability::NotNull);

    let mut ctx = context_for(d, sf, 1, 0);
    let lambda_id = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    ctx.implicit_its.insert(
        lambda_id,
        Some(ImplicitIt {
            lambda: ParameterlessLambda::Own(lambda_id),
            ty: Some(int_ty),
        }),
    );
    let target = assign_target(&ctx);

    check(&mut ctx, target, Write::Undecided);
    assert!(ctx.in_progress.diagnostics.is_empty());

    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["it"]);

    ctx.in_progress.diagnostics.clear();
    check(&mut ctx, target, Write::Update);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["it"]);

    let mut shadow_ctx = context_for(d, sf, 2, 0);
    let shadow_lambda = find_expr(&shadow_ctx, |e| matches!(e, Expr::Lambda { .. }));
    shadow_ctx.implicit_its.insert(
        shadow_lambda,
        Some(ImplicitIt {
            lambda: ParameterlessLambda::Own(shadow_lambda),
            ty: Some(int_ty),
        }),
    );
    let shadow_target = assign_target(&shadow_ctx);
    check(&mut shadow_ctx, shadow_target, Write::Assign);
    assert!(shadow_ctx.in_progress.diagnostics.is_empty());
}
