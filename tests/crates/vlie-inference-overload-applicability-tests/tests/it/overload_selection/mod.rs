// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_overload_applicability::overload_selection`.

mod functional_and_poly_overloads;
mod phases_and_applicability;
mod specificity_and_ties;
mod undecided_and_invocation_type;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::Candidate;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, make_candidate, make_own_type_params,
    member_index_named, member_indices_named, resolve_class,
};

/// Creates a Java workspace with `java.lang`/`java.util` stubs, auxiliary files,
/// and a primary Java file.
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

/// Creates a Kotlin workspace with Java and Kotlin stdlib stubs, auxiliary
/// files, and a primary Kotlin file.
pub(super) fn kotlin_setup(
    extra_java: &[&str],
    extra_kt: &[&str],
    body_kt: &str,
) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    for src in extra_java {
        db.add_java(src);
    }
    for src in extra_kt {
        db.add_kotlin(src);
    }
    let (sf, _) = db.add_kotlin(body_kt);
    db.seal_workspace();
    (db, sf)
}

/// Builds a non-generic class type `pkg.name`.
pub(super) fn class_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), &[], Nullability::Unknown)
}

/// Builds a parameterized class type `pkg.name<args...>`.
pub(super) fn generic_class_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), args, Nullability::Unknown)
}

/// Builds a type parameter reference `owner[index]`.
pub(super) fn type_param_ty<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

/// Creates a synthetic [`TypeId`] owner for isolated generic candidate tests.
pub(super) fn synthetic_owner<'db>(db: &'db dyn Db, label: &str) -> TypeId<'db> {
    TypeId::new(db, DeclOrigin::Error, FqName::from_segments(label, &[]))
}

/// Resolves the first member named `method` on `owner` as a [`ResolvedName::Member`].
pub(super) fn member_name<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    method: &str,
) -> ResolvedName<'db> {
    ResolvedName::Member {
        owner,
        member_index: member_index_named(db, owner, method),
    }
}

/// Resolves all members named `method` on `owner` as [`ResolvedName::Member`]s.
pub(super) fn all_member_names<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    method: &str,
) -> Vec<ResolvedName<'db>> {
    member_indices_named(db, owner, method)
        .into_iter()
        .map(|member_index| ResolvedName::Member {
            owner,
            member_index,
        })
        .collect()
}

/// Builds a synthetic [`ResolvedName::Member`] with a distinct `member_index`.
pub(super) fn synthetic_member<'db>(db: &'db dyn Db, label: &str, index: u32) -> ResolvedName<'db> {
    ResolvedName::Member {
        owner: synthetic_owner(db, label),
        member_index: index,
    }
}

/// Builds a generic [`Candidate`] owning type parameters under `own_owner`.
pub(super) fn generic_candidate<'db>(
    name: ResolvedName<'db>,
    method_name: &str,
    own_owner: TypeId<'db>,
    tp_names: &[&str],
    bounds: Vec<Vec<Type<'db>>>,
    params: Vec<Type<'db>>,
    ret: Type<'db>,
) -> Candidate<'db> {
    let mut cand = make_candidate(name, method_name, params, ret);
    cand.type_params = Some(make_own_type_params(own_owner, tp_names, bounds));
    cand
}

/// Builds a variable-arity [`Candidate`] whose last parameter is its array type.
pub(super) fn varargs_candidate<'db>(
    name: ResolvedName<'db>,
    method_name: &str,
    params: Vec<Type<'db>>,
    ret: Type<'db>,
) -> Candidate<'db> {
    let mut cand = make_candidate(name, method_name, params, ret);
    cand.varargs = true;
    cand
}

/// Finds the first call to `method_name` in `ctx`'s body and returns `(call_id, args)`.
pub(super) fn call_args<'db>(
    ctx: &InferenceContext<'db>,
    method_name: &str,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                method_name: name,
                args,
                ..
            } if name.as_str() == method_name => Some((id, args.to_vec())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected call to `{method_name}`"))
}

/// Builds a function type `params -> ret`.
pub(super) fn fn_ty<'db>(db: &'db dyn Db, params: &[Type<'db>], ret: Type<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: params.into(),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    )
}
