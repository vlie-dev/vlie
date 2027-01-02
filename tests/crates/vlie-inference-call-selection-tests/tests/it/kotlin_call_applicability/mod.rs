// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_call_selection::kotlin_call_applicability`,
//! exercised strictly through `KotlinSelection` and public diagnostic observers.

mod callable_refs;
mod concrete_subtyping;
mod extension_and_generics;
mod lambdas_and_return_resolution;
mod nested_pcla_and_mapping;
mod varargs_and_mapping;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Receiver, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::Item;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    member_index_named, member_indices_named, resolve_class,
};

pub(super) fn kotlin_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db
}

pub(super) fn kotlin_db_with_annotations() -> TestDb {
    let mut db = kotlin_db();
    db.add_kotlin(
        "package kotlin\n\
         annotation class OverloadResolutionByLambdaReturnType\n",
    );
    db.add_kotlin(
        "package kotlin.internal\n\
         annotation class LowPriorityInOverloadResolution\n",
    );
    db.add_kotlin(
        "package kotlin.reflect\n\
         interface KCallable<out R>\n\
         interface KFunction<out R> : KCallable<R>, kotlin.Function<R>\n\
         interface KFunction0<out R> : KFunction<R>, kotlin.Function0<R>\n\
         interface KFunction1<in P1, out R> : KFunction<R>, kotlin.Function1<P1, R>\n",
    );
    db
}

pub(super) fn kt_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), &[], Nullability::NotNull)
}

pub(super) fn kt_nullable<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), &[], Nullability::Nullable)
}

pub(super) fn kt_flexible<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), &[], Nullability::Unknown)
}

pub(super) fn kt_applied<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), args, Nullability::NotNull)
}

pub(super) fn kt_any<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Any")
}

pub(super) fn kt_int<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Int")
}

pub(super) fn kt_long<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Long")
}

pub(super) fn kt_number<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Number")
}

pub(super) fn kt_string<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "String")
}

pub(super) fn kt_boolean<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Boolean")
}

pub(super) fn kt_unit<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Unit")
}

pub(super) fn kt_nothing<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new(db, TypeKind::Never, Nullability::NotNull)
}

pub(super) fn kt_null_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new(db, TypeKind::Never, Nullability::Nullable)
}

pub(super) fn error_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_error(db)
}

pub(super) fn type_param_ty<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(db, TypeKind::TypeParam { owner, index }, nullability)
}

pub(super) fn top_level_fn_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    fn_name: &str,
) -> InferenceContext<'db> {
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let idx = tree
        .items
        .iter()
        .enumerate()
        .find_map(|(i, item)| match item {
            Item::Function(f) if f.name.as_str() == fn_name => Some(i as u32),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected top-level function `{fn_name}`"));
    context_for(db, sf, idx, 0)
}

pub(super) fn class_method_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    pkg: &str,
    class_name: &str,
    method_name: &str,
) -> InferenceContext<'db> {
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let class_idx = tree
        .items
        .iter()
        .enumerate()
        .find_map(|(i, item)| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == class_name) => {
                Some(i as u32)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected top-level class `{class_name}`"));
    let owner = resolve_class(db, pkg, class_name);
    let member_idx = member_index_named(db, owner, method_name);
    context_for(db, sf, class_idx, member_idx)
}

pub(super) fn top_level_candidates<'db>(
    ctx: &InferenceContext<'db>,
    sf: SourceFile,
    fn_name: &str,
) -> Vec<Candidate<'db>> {
    let db = ctx.db;
    let file = sf.file_id(db);
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    tree.items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Function(f) if f.name.as_str() == fn_name => {
                let name = ResolvedName::TopLevelFn {
                    file,
                    item_index: i as u32,
                };
                Candidate::of(ctx, &name, Site::Declared)
            }
            _ => None,
        })
        .collect()
}

pub(super) fn extension_candidates<'db>(
    ctx: &InferenceContext<'db>,
    sf: SourceFile,
    fn_name: &str,
    called_on: Type<'db>,
) -> Vec<Candidate<'db>> {
    top_level_candidates(ctx, sf, fn_name)
        .into_iter()
        .map(|mut c| {
            c.called_on = Some(called_on);
            c
        })
        .collect()
}

pub(super) fn member_candidates<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
    receiver: Option<Type<'db>>,
) -> Vec<Candidate<'db>> {
    let site = match receiver {
        Some(ty) => Site::Receiver(Receiver::written(ty)),
        None => Site::Declared,
    };
    member_indices_named(ctx.db, owner, method_name)
        .into_iter()
        .filter_map(|member_index| {
            let name = ResolvedName::Member {
                owner,
                member_index,
            };
            Candidate::of(ctx, &name, site)
        })
        .collect()
}

pub(super) fn find_call<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let call_id = find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call_id] else {
        unreachable!("find_expr matched Call");
    };
    (call_id, args.to_vec())
}

pub(super) fn find_method_ref<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    find_expr(
        ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name.as_str() == name),
    )
}

pub(super) fn find_lambda<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::Lambda { .. }))
}
