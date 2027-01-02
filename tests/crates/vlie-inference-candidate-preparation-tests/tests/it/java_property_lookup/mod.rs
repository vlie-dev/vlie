// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_preparation::java_property_lookup`.

mod getters_and_accessors;
mod setters_and_reads;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, find_expr};

pub(super) fn setup_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db
}

pub(super) fn caller_ctx<'db>(
    db: &'db dyn Db,
    kt_sf: SourceFile,
    top_level: u32,
    member_index: u32,
) -> (InferenceContext<'db>, ExprId<'db>) {
    let ctx = context_for(db, kt_sf, top_level, member_index);
    let expr = find_expr(&ctx, |e| {
        matches!(e, Expr::FieldAccess { .. } | Expr::Path(_))
    });
    (ctx, expr)
}

pub(super) fn applied_with_outer<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer,
        },
        nullability,
    )
}

pub(super) fn base_of<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}
