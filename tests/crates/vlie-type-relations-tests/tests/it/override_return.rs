// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie_type_relations::override_return`.

use vlie_declaration_index::{ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view};
use vlie_salsa::{Db, TestDb, TypeId};
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeArg, TypeKind};

mod owner_reach;
mod raw_unchecked;
mod unchecked;

// ============================================================================
// Shared test helpers
// ============================================================================

const JAVA_LANG_STUBS: &str = "\
package java.lang;
public class Object {}
public class String {}
public class Number {}
public class Integer extends Number {}
public class Long extends Number {}
public interface CharSequence {}
public interface Comparable<T> {}
public interface Iterable<T> {}
";

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Box<[TypeArg<'db>]>,
    outer: Option<Type<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied { base, args, outer },
        Nullability::NotNull,
    )
}

fn bare<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied(db, base, Box::new([]), None)
}

fn parameterized<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    applied(db, base, args.to_vec().into_boxed_slice(), None)
}

fn arr<'db>(db: &'db dyn Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::NotNull)
}

fn tp<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

fn intersection<'db>(db: &'db dyn Db, parts: &[Type<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Intersection(parts.to_vec().into_boxed_slice()),
        Nullability::NotNull,
    )
}

fn single_capture<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    site: CaptureSite,
) -> Type<'db> {
    Type::capture_group(
        db,
        owner,
        site,
        &[CaptureBounds {
            index,
            upper,
            lower,
        }],
        Nullability::NotNull,
    )[0]
}

fn java_workspace(source: &str) -> (TestDb, vlie_core::FileId) {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_LANG_STUBS);
    let (_, file_id) = tdb.add_java(source);
    tdb.seal_workspace();
    (tdb, file_id)
}

fn class_id<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected class {pkg}.{name}"))
}

fn nested_id<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    outer: TypeId<'db>,
    name: &str,
) -> TypeId<'db> {
    declared_nested_type_id_in(db, view, outer, name)
        .unwrap_or_else(|| panic!("expected nested class {name}"))
}
