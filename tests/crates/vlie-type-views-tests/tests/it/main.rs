// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for Java and Kotlin type projections, views,
//! substitution, and type keys.

use vlie_test_support as _;

mod function_class;
mod java_view;
mod java_view_edge_cases;
mod kotlin_view;
mod kotlin_view_edge_cases;
mod owner_subst;
mod platform_and_keys_edge_cases;
mod platform_reading;
mod type_keys;

use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

pub(crate) fn synthetic_id<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(package, path),
    )
}

pub(crate) fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer: None,
        },
        nullability,
    )
}
