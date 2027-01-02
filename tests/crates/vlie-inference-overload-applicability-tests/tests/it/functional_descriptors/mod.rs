// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_overload_applicability::functional_descriptors`.

mod descriptors_and_predicates;
mod intersection_conflicts;
mod java_lambda_checks;
mod java_method_ref_checks;
mod java_method_ref_targets;

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_compiler_options::{KotlinPluginConfig, KotlincOptions};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Compilation, CompilationId, Db, FileCompilations, FileId, SourceFile, TestDb};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, find_expr, resolve_class,
};

/// Creates a workspace with `java.lang` stubs, optional auxiliary Java files,
/// and a primary Java file whose [`SourceFile`] is returned.
pub(super) fn java_setup(extra_java: &[&str], body_java: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    for src in extra_java {
        db.add_java(src);
    }
    let (sf, _) = db.add_java(body_java);
    db.seal_workspace();
    (db, sf)
}

/// Creates a workspace with Java and Kotlin stdlib stubs, optional extra Java
/// and Kotlin files, and a primary Kotlin file.
pub(super) fn kotlin_setup(
    extra_java: &[&str],
    extra_kt: &[&str],
    body_kt: &str,
) -> (TestDb, SourceFile, FileId) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    for src in extra_java {
        db.add_java(src);
    }
    for src in extra_kt {
        db.add_kotlin(src);
    }
    let (sf, file_id) = db.add_kotlin(body_kt);
    db.seal_workspace();
    (db, sf, file_id)
}

/// Builds a non-generic class type `pkg.name` with unknown nullability.
pub(super) fn class_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    let tid = resolve_class(db, pkg, name);
    applied_ty(db, tid, &[], Nullability::Unknown)
}

/// Builds a parameterized class type `pkg.name<args...>`.
pub(super) fn generic_class_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    let tid = resolve_class(db, pkg, name);
    applied_ty(db, tid, args, Nullability::Unknown)
}

/// Builds an intersection type `parts[0] & parts[1] & ...`.
pub(super) fn intersection_ty<'db>(db: &'db dyn Db, parts: &[Type<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Intersection(parts.into()),
        Nullability::NotNull,
    )
}

/// Collects all diagnostic kinds emitted into `ctx`.
pub(super) fn diag_kinds(ctx: &InferenceContext<'_>) -> Vec<DiagnosticKind> {
    ctx.in_progress.diagnostics.iter().map(|d| d.kind).collect()
}

/// Returns the formatted arguments of the `index`-th diagnostic in `ctx`.
pub(super) fn diag_args(ctx: &InferenceContext<'_>, index: usize) -> Vec<String> {
    ctx.in_progress.diagnostics[index]
        .args
        .iter()
        .map(|s| s.as_str().to_owned())
        .collect()
}

/// Finds the first lambda expression in `ctx`'s body.
pub(super) fn first_lambda<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::Lambda { .. }))
}

/// Finds the first method-reference expression in `ctx`'s body.
pub(super) fn first_mref<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::MethodRef { .. }))
}

/// Finds the first cast expression in `ctx`'s body.
pub(super) fn first_cast<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::Cast { .. }))
}

/// Records `target` as the assignment target of `expr`.
pub(super) fn set_assignment_target<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    target: Type<'db>,
) {
    ctx.in_progress.assignment_targets.insert(expr, target);
}

/// Records `target` as the resolved type of `cast`.
pub(super) fn set_cast_target<'db>(
    ctx: &mut InferenceContext<'db>,
    cast: ExprId<'db>,
    target: Type<'db>,
) {
    ctx.in_progress
        .expr_tys
        .insert(cast, InferTy::Resolved(target));
}

/// Asserts two types are equal after stripping top-level nullability.
pub(super) fn assert_same_type<'db>(db: &'db dyn Db, actual: Type<'db>, expected: Type<'db>) {
    assert_eq!(
        actual.with_nullability_stripped(db),
        expected.with_nullability_stripped(db)
    );
}

/// Assigns each target in `targets` to the corresponding expression in `exprs`.
pub(super) fn set_assignment_targets<'db>(
    ctx: &mut InferenceContext<'db>,
    exprs: &[ExprId<'db>],
    targets: &[Type<'db>],
) {
    assert_eq!(exprs.len(), targets.len());
    for (&expr, &target) in exprs.iter().zip(targets) {
        set_assignment_target(ctx, expr, target);
    }
}

/// Installs Kotlin `sam-with-receiver` plugin annotations for `file_id`.
pub(super) fn configure_sam_with_receiver(db: &mut TestDb, file_id: FileId, annotations: &[&str]) {
    let options = KotlincOptions {
        plugins: vec![KotlinPluginConfig {
            id: SmolStr::new("org.jetbrains.kotlin.samWithReceiver"),
            options: annotations
                .iter()
                .map(|ann| SmolStr::new(format!("annotation={ann}")))
                .collect(),
        }],
        ..KotlincOptions::default()
    };
    let comp_id = CompilationId {
        module: SmolStr::new("app"),
        name: SmolStr::new("main"),
    };
    let comp = Compilation {
        kotlinc: Some(Arc::new(options)),
        ..Compilation::default()
    };
    let mut by_file = BTreeMap::new();
    by_file.insert(file_id, comp_id.clone());
    let mut compilations = BTreeMap::new();
    compilations.insert(comp_id, comp);
    let fc = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(fc);
}
