// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests of `vlie-type-model`, one module for each part of it.

mod capture;
mod capture_bounds;
mod constant;
mod constant_float_text;
mod constant_folding;
mod constant_operators;
mod constant_string;
mod constant_unsigned;
mod flags;
mod graph;
mod infer_ty;
mod kind;
mod kind_flags;
mod mapping;
mod nullability;
mod primitive;
mod structure;
mod type_nullability;
mod warning;

use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind,
};

/// The class `package.name`, read from a class file.
fn class_id<'db>(db: &'db dyn vlie_salsa::Db, package: &str, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(package, &[name]),
    )
}

/// The not-null type `p.name<args>`.
fn class<'db>(
    db: &'db dyn vlie_salsa::Db,
    name: &str,
    args: impl IntoIterator<Item = TypeArg<'db>>,
) -> Type<'db> {
    applied(db, class_id(db, "p", name), args, None)
}

fn applied<'db>(
    db: &'db dyn vlie_salsa::Db,
    base: TypeId<'db>,
    args: impl IntoIterator<Item = TypeArg<'db>>,
    outer: Option<Type<'db>>,
) -> Type<'db> {
    let args = args.into_iter().collect();
    not_null(db, TypeKind::Applied { base, args, outer })
}

fn not_null<'db>(db: &'db dyn vlie_salsa::Db, kind: TypeKind<'db>) -> Type<'db> {
    Type::new(db, kind, Nullability::NotNull)
}

/// The type parameter `index` of the class `p.Owner`.
fn param(db: &dyn vlie_salsa::Db, index: u16) -> Type<'_> {
    let owner = class_id(db, "p", "Owner");
    not_null(db, TypeKind::TypeParam { owner, index })
}

fn infer_var(db: &dyn vlie_salsa::Db) -> Type<'_> {
    not_null(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::Invocation,
        },
    )
}

/// A capture of the class `p.Owner` with the bounds `upper` and `lower`.
fn captured<'db>(
    db: &'db dyn vlie_salsa::Db,
    site: CaptureSite,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
) -> Type<'db> {
    not_null(
        db,
        TypeKind::Captured {
            owner: class_id(db, "p", "Owner"),
            index: 0,
            upper,
            lower,
            site,
            siblings: Box::default(),
        },
    )
}

/// Each way a type can hold `part`, by name, beside parts that are `other`.
fn holders<'db>(
    db: &'db dyn vlie_salsa::Db,
    part: Type<'db>,
    other: Type<'db>,
) -> Vec<(&'static str, Type<'db>)> {
    let list = class_id(db, "p", "List");
    let function = |receiver, param, ret| {
        not_null(
            db,
            TypeKind::Function {
                receiver,
                params: Box::new([other, param]),
                ret,
                suspend: true,
            },
        )
    };
    let site = CaptureSite::Expression(0);
    let sibling = |upper, lower| {
        let bounds = vlie_type_model::CaptureBounds {
            index: 1,
            upper,
            lower,
        };
        not_null(
            db,
            TypeKind::Captured {
                owner: class_id(db, "p", "Owner"),
                index: 0,
                upper: other,
                lower: None,
                site,
                siblings: Box::new([bounds]),
            },
        )
    };
    vec![
        ("argument", class(db, "List", [TypeArg::Invariant(part)])),
        (
            "out argument",
            class(db, "List", [TypeArg::Covariant(part)]),
        ),
        (
            "in argument",
            class(db, "List", [TypeArg::Contravariant(part)]),
        ),
        (
            "second argument",
            class(db, "Map", [TypeArg::Star, TypeArg::Invariant(part)]),
        ),
        ("enclosing type", applied(db, list, [], Some(part))),
        ("receiver", function(Some(part), other, other)),
        ("parameter", function(None, part, other)),
        ("result", function(Some(other), other, part)),
        (
            "intersection",
            not_null(db, TypeKind::Intersection(Box::new([other, part]))),
        ),
        (
            "lower bound of an interval",
            not_null(
                db,
                TypeKind::Flexible {
                    lower: part,
                    upper: other,
                },
            ),
        ),
        (
            "upper bound of an interval",
            not_null(
                db,
                TypeKind::Flexible {
                    lower: other,
                    upper: part,
                },
            ),
        ),
        ("capture's upper bound", captured(db, site, part, None)),
        (
            "capture's lower bound",
            captured(db, site, other, Some(part)),
        ),
        ("sibling's upper bound", sibling(part, None)),
        ("sibling's lower bound", sibling(other, Some(part))),
        ("array element", not_null(db, TypeKind::Array(part))),
    ]
}
