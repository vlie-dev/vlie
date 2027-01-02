// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for human-readable type rendering and structured type
//! parts.

use vlie_test_support as _;

mod generics_and_captures;
mod primitives_and_kinds;
mod styles_parts_and_depth;

use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_display::TypePrinter;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

pub(crate) fn new_db() -> TestDb {
    TestDb::default()
}

pub(crate) fn int_ty(db: &dyn Db) -> Type<'_> {
    Type::new_primitive(db, PrimitiveType::Int)
}

pub(crate) fn printer(db: &dyn Db) -> TypePrinter<'_> {
    TypePrinter::new(db)
}

pub(crate) fn class_id<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(db, DeclOrigin::Error, FqName::from_segments(package, path))
}

pub(crate) fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
) -> Type<'db> {
    applied_null(db, base, args, Nullability::NotNull)
}

pub(crate) fn applied_null<'db>(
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
