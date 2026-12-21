// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

pub(crate) fn can_widen_primitive(src: PrimitiveType, tgt: PrimitiveType) -> bool {
    use PrimitiveType::*;
    match (src, tgt) {
        (Byte, Short | Int | Long | Float | Double) => true,
        (Short, Int | Long | Float | Double) => true,
        (Char, Int | Long | Float | Double) => true,
        (Int, Long | Float | Double) => true,
        (Long, Float | Double) => true,
        (Float, Double) => true,
        _ => src == tgt,
    }
}

/// JLS 5.6.2 binary numeric promotion: `double` > `float` > `long` > `int`.
pub(crate) fn binary_numeric_promotion(a: PrimitiveType, b: PrimitiveType) -> PrimitiveType {
    use PrimitiveType::*;
    match (a, b) {
        (Double, _) | (_, Double) => Double,
        (Float, _) | (_, Float) => Float,
        (Long, _) | (_, Long) => Long,
        _ => Int,
    }
}

pub(crate) fn common_primitive_widening(
    a: PrimitiveType,
    b: PrimitiveType,
) -> Option<PrimitiveType> {
    use PrimitiveType::*;
    match (a, b) {
        (Byte, Byte) => Some(Byte),
        (Short, Short) => Some(Short),
        (Char, Char) => Some(Char),
        (Int, Int) => Some(Int),
        (Long, Long) => Some(Long),
        (Float, Float) => Some(Float),
        (Double, Double) => Some(Double),
        // Mixed widening: pick the common widened numeric type (JLS Table 15.25-B).
        (Byte, Short) | (Short, Byte) => Some(Short),
        (Byte | Short, Char) | (Char, Byte | Short) => Some(Int),
        (Byte | Short | Char, Int) | (Int, Byte | Short | Char) => Some(Int),
        (Byte | Short | Char | Int, Long) | (Long, Byte | Short | Char | Int) => Some(Long),
        (Byte | Short | Char | Int | Long, Float) | (Float, Byte | Short | Char | Int | Long) => {
            Some(Float)
        }
        (Byte | Short | Char | Int | Long | Float, Double)
        | (Double, Byte | Short | Char | Int | Long | Float) => Some(Double),
        _ => None,
    }
}

/// The boxed wrapper type for `primitive` (`java.lang.Integer` for `int`,
/// etc.), resolved against the workspace/classpath type index. Falls back to
/// an `Error`-origin placeholder `TypeId` (never a missing type) if the
/// wrapper class genuinely can't be found, matching the same fallback
/// `walk::entry::well_known_type_id` uses for `java.lang.Object`/`String`.
pub(crate) fn boxed_type<'db>(
    primitive: PrimitiveType,
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
) -> Type<'db> {
    let fqn = primitive.boxed_class_name();
    let simple_name = fqn.rsplit('.').next().unwrap_or(fqn);
    let base = vlie_def::resolve_type_id_in_view(db, view, "java.lang", simple_name)
        .unwrap_or_else(|| {
            TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Error,
                vlie_salsa::FqName::from_segments("java.lang", &[simple_name]),
            )
        });
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

pub(crate) fn is_boxed_class<'db>(
    primitive: PrimitiveType,
    type_id: &TypeId<'db>,
    db: &'db dyn Db,
) -> bool {
    let fqn = type_id.fqn(db);
    let expected = primitive.boxed_class_name();
    let actual = format!(
        "{}.{}",
        fqn.package.as_str(),
        fqn.class_path
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(".")
    );
    actual == expected
}

/// Whether `type_id` names the Kotlin builtin class that denotes the JVM
/// `primitive` — `kotlin.Int` for `int`, `kotlin.Boolean` for `boolean`, etc. In
/// Kotlin these are the *same* type, but a parameter/property `x: Int` resolves to
/// `Applied { kotlin.Int }` while a literal produces `Primitive(Int)`. Keyed on the
/// `kotlin.*` package so a Java type never matches.
pub(super) fn is_kotlin_builtin_primitive_class<'db>(
    primitive: PrimitiveType,
    type_id: &TypeId<'db>,
    db: &'db dyn Db,
) -> bool {
    let class = match primitive {
        PrimitiveType::Boolean => WellKnownType::KotlinBoolean,
        PrimitiveType::Byte => WellKnownType::KotlinByte,
        PrimitiveType::Short => WellKnownType::KotlinShort,
        PrimitiveType::Int => WellKnownType::KotlinInt,
        PrimitiveType::Long => WellKnownType::KotlinLong,
        PrimitiveType::Float => WellKnownType::KotlinFloat,
        PrimitiveType::Double => WellKnownType::KotlinDouble,
        PrimitiveType::Char => WellKnownType::KotlinChar,
    };
    type_id.is(db, class)
}
