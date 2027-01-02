// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture conversion: of a Java type's wildcards (JLS 5.1.10), of a Kotlin
//! type's projections (K2 `captureFromArguments`), and the bound a declaration
//! gives a captured argument.

mod declared_bounds;
mod java_wildcards;
mod kotlin_projections;

use vlie_declaration_index::workspace_type_index;
use vlie_salsa::Db;
use vlie_salsa::TypeId;
use vlie_type_model::Nullability;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;

use super::applied;

/// The class of the root package named `name`.
fn named<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    workspace_type_index(db).lookup("", name)[0]
}

/// The non-null type of the class `name` without arguments.
fn plain<'db>(db: &'db dyn Db, name: &str) -> Type<'db> {
    applied(db, named(db, name), &[])
}

/// The argument `index` of a captured type, which a capture leaves invariant.
fn argument<'db>(db: &'db dyn Db, ty: Type<'db>, index: usize) -> Type<'db> {
    let TypeKind::Applied { args, .. } = ty.kind(db) else {
        panic!("{ty:?} must be a class type");
    };
    match args[index] {
        TypeArg::Invariant(argument) => argument,
        ref projection => panic!("{projection:?} must be captured"),
    }
}

/// The upper and the lower bound of the capture `ty`, as it reads them.
fn bounds<'db>(db: &'db dyn Db, ty: Type<'db>) -> (Type<'db>, Option<Type<'db>>) {
    let TypeKind::Captured { lower, .. } = ty.kind(db) else {
        panic!("{ty:?} must be a capture");
    };
    (
        ty.captured_upper(db).expect("a capture has a bound"),
        *lower,
    )
}

/// The intersection `a & b`.
fn both<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>, nullability: Nullability) -> Type<'db> {
    Type::new(db, TypeKind::Intersection(Box::new([a, b])), nullability)
}
