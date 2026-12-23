// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The nullness kotlinc knows of a Java library's methods, whose class files
//! carry no nullness annotations (`predefinedEnhancementInfo.kt`).

use vlie_def::TypeRef;
use vlie_salsa::{Db, TypeId};
use vlie_types::Nullability;

/// Give the method `name` of the Java class `owner` the nullness Kotlin
/// reads its parameter types `params` and its result type `ret` with.
///
/// A `java.util.Optional` never holds null, so `ofNullable` takes a `T?` and
/// gives an `Optional<T & Any>`, itself never null.
pub(super) fn enhance<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    params: &mut [TypeRef],
    ret: &mut Option<TypeRef>,
) {
    let class = owner.fqn_ref(db);
    if class.package != "java.util" || !matches!(&*class.class_path, [class] if class == "Optional")
    {
        return;
    }
    match name {
        "of" => params.iter_mut().for_each(exclude_null),
        "ofNullable" => params.iter_mut().for_each(accept_null),
        _ => {}
    }
    match (name, ret) {
        ("get", Some(value)) => exclude_null(value),
        (
            "empty" | "of" | "ofNullable",
            Some(TypeRef::Named {
                type_args,
                nullable,
                ..
            }),
        ) => {
            type_args.iter_mut().for_each(exclude_null);
            *nullable = Nullability::NotNull;
        }
        _ => {}
    }
}

/// Make the type variable `ty` its definitely non-null type.
fn exclude_null(ty: &mut TypeRef) {
    if let TypeRef::TypeVariable { nullable, .. } = ty {
        *nullable = Nullability::NotNull;
        *ty = TypeRef::DefinitelyNonNull(Box::new(ty.clone()));
    }
}

/// Make the type variable `ty` nullable.
fn accept_null(ty: &mut TypeRef) {
    if let TypeRef::TypeVariable { nullable, .. } = ty {
        *nullable = Nullability::Nullable;
    }
}
