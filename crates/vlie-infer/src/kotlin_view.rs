// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Java declaration's type as Kotlin reads it (SPC-0530).
//!
//! kotlinc reads a Java member's JVM primitive as the Kotlin class that
//! stands for it, so a Kotlin call on an `int` a Java method returns selects
//! a member of `kotlin.Int`, as `counter.count().plus(1)` does. Java has no
//! such reading: javac reports a member selected on a primitive.

use vlie_salsa::Db;
use vlie_types::{PrimitiveType, Type, TypeArg, TypeKind};

/// The Kotlin class Kotlin reads the JVM primitive `ty` as, `kotlin.Int` for
/// `int`, with `ty`'s nullability; `None` for a type that is no primitive,
/// or when the Kotlin standard library isn't on the class path.
pub(crate) fn kotlin_class_of_primitive<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<Type<'db>> {
    let TypeKind::Primitive(primitive) = ty.kind(db) else {
        return None;
    };
    let name = match primitive {
        PrimitiveType::Boolean => "Boolean",
        PrimitiveType::Byte => "Byte",
        PrimitiveType::Short => "Short",
        PrimitiveType::Int => "Int",
        PrimitiveType::Long => "Long",
        PrimitiveType::Float => "Float",
        PrimitiveType::Double => "Double",
        PrimitiveType::Char => "Char",
    };
    let base = vlie_def::resolve_type_id(db, "kotlin", name)?;
    Some(Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        ty.nullability(db),
    ))
}

/// The JVM primitive the Kotlin class `ty` stands for, `int` for
/// `kotlin.Int`, whatever `ty`'s nullability; `None` for any other type.
pub(crate) fn primitive_of_kotlin_class<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
) -> Option<PrimitiveType> {
    use vlie_salsa::WellKnownType as W;
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return None;
    };
    [
        (W::KotlinBoolean, PrimitiveType::Boolean),
        (W::KotlinByte, PrimitiveType::Byte),
        (W::KotlinShort, PrimitiveType::Short),
        (W::KotlinInt, PrimitiveType::Int),
        (W::KotlinLong, PrimitiveType::Long),
        (W::KotlinFloat, PrimitiveType::Float),
        (W::KotlinDouble, PrimitiveType::Double),
        (W::KotlinChar, PrimitiveType::Char),
    ]
    .into_iter()
    .find_map(|(class, primitive)| base.is(db, class).then_some(primitive))
}

/// Returns the element supplied by a spread of a Kotlin or JVM array.
pub(crate) fn spread_element<'db>(db: &'db dyn Db, array: Type<'db>) -> Option<Type<'db>> {
    match array.kind(db) {
        TypeKind::Array(element) => {
            Some(kotlin_class_of_primitive(db, *element).unwrap_or(*element))
        }
        TypeKind::Applied { base, args, .. } => {
            let fqn = base.fqn(db);
            if fqn.package.as_str() != "kotlin" || fqn.class_path.len() != 1 {
                return None;
            }
            if fqn.class_path[0].as_str() == "Array" {
                return match args.as_ref() {
                    [TypeArg::Invariant(element) | TypeArg::Covariant(element)] => Some(*element),
                    _ => None,
                };
            }
            let primitive = primitive_of_kotlin_array_class(db, array)?;
            kotlin_class_of_primitive(db, Type::new_primitive(db, primitive))
        }
        _ => None,
    }
}

/// The JVM primitive whose Kotlin specialized array class `ty` is,
/// `int` for `kotlin.IntArray`; `None` for any other type.
pub(crate) fn primitive_of_kotlin_array_class<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
) -> Option<PrimitiveType> {
    use PrimitiveType::{Boolean, Byte, Char, Double, Float, Int, Long, Short};
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return None;
    };
    let fqn = base.fqn(db);
    if fqn.package.as_str() != "kotlin" || fqn.class_path.len() != 1 {
        return None;
    }
    [Boolean, Byte, Short, Int, Long, Float, Double, Char]
        .into_iter()
        .find(|p| {
            p.kotlin_array_class_name().strip_prefix("kotlin.") == Some(fqn.class_path[0].as_str())
        })
}
