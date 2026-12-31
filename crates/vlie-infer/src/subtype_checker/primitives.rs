// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Primitive widening, numeric promotion, and boxing/unboxing helpers
//! (JLS §5.1.2, §5.1.7, §5.1.8, §5.6.2, §15.25.2).

use vlie_salsa::{Db, TypeId};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

/// Whether `src` converts to `tgt` by identity or widening primitive conversion
/// (JLS §5.1.2): `byte` → `short` → `int` → `long` → `float` → `double`, and
/// `char` → `int` → `long` → `float` → `double`.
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

/// JLS §5.6.2 binary numeric promotion: `double` > `float` > `long` > `int`.
pub(crate) fn binary_numeric_promotion(a: PrimitiveType, b: PrimitiveType) -> PrimitiveType {
    use PrimitiveType::*;
    match (a, b) {
        (Double, _) | (_, Double) => Double,
        (Float, _) | (_, Float) => Float,
        (Long, _) | (_, Long) => Long,
        _ => Int,
    }
}

/// The common widened numeric primitive for a conditional expression's branches
/// (JLS §5.1.2, Table 15.25-B), or `None` when either operand is `boolean`.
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

/// The boxed wrapper type for `primitive` (JLS §5.1.7: `java.lang.Integer` for
/// `int`, etc.), resolved against the workspace/classpath type index. Falls
/// back to an `Error`-origin placeholder `TypeId` (never a missing type) if the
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

/// Whether `type_id` is the `java.lang` wrapper class corresponding to
/// `primitive` (JLS §5.1.7, §5.1.8).
pub(crate) fn is_boxed_class<'db>(
    primitive: PrimitiveType,
    type_id: &TypeId<'db>,
    db: &'db dyn Db,
) -> bool {
    let fqn = type_id.fqn_ref(db);
    if fqn.package.as_str() != "java.lang" {
        return false;
    }
    let [class_name] = fqn.class_path.as_ref() else {
        return false;
    };
    let expected = match primitive {
        PrimitiveType::Boolean => "Boolean",
        PrimitiveType::Byte => "Byte",
        PrimitiveType::Short => "Short",
        PrimitiveType::Int => "Integer",
        PrimitiveType::Long => "Long",
        PrimitiveType::Float => "Float",
        PrimitiveType::Double => "Double",
        PrimitiveType::Char => "Character",
    };
    class_name.as_str() == expected
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb};

    use super::*;

    #[test]
    fn can_widen_primitive_follows_jls_5_1_2() {
        use PrimitiveType::*;
        for p in PrimitiveType::ALL {
            assert!(can_widen_primitive(p, p), "{p:?} widens to itself");
        }
        assert!(can_widen_primitive(Byte, Short));
        assert!(can_widen_primitive(Byte, Double));
        assert!(can_widen_primitive(Char, Int));
        assert!(can_widen_primitive(Char, Double));
        assert!(!can_widen_primitive(Byte, Char));
        assert!(!can_widen_primitive(Short, Char));
        assert!(!can_widen_primitive(Char, Short));
        assert!(!can_widen_primitive(Int, Short));
        assert!(!can_widen_primitive(Boolean, Int));
        assert!(!can_widen_primitive(Int, Boolean));
    }

    #[test]
    fn binary_numeric_promotion_follows_jls_5_6_2() {
        use PrimitiveType::*;
        assert_eq!(binary_numeric_promotion(Byte, Short), Int);
        assert_eq!(binary_numeric_promotion(Char, Byte), Int);
        assert_eq!(binary_numeric_promotion(Int, Long), Long);
        assert_eq!(binary_numeric_promotion(Long, Float), Float);
        assert_eq!(binary_numeric_promotion(Float, Double), Double);
    }

    #[test]
    fn common_primitive_widening_handles_mixed_and_boolean() {
        use PrimitiveType::*;
        assert_eq!(common_primitive_widening(Byte, Short), Some(Short));
        assert_eq!(common_primitive_widening(Short, Byte), Some(Short));
        assert_eq!(common_primitive_widening(Byte, Char), Some(Int));
        assert_eq!(common_primitive_widening(Short, Char), Some(Int));
        assert_eq!(common_primitive_widening(Int, Long), Some(Long));
        assert_eq!(common_primitive_widening(Long, Float), Some(Float));
        assert_eq!(common_primitive_widening(Float, Double), Some(Double));
        assert_eq!(common_primitive_widening(Boolean, Int), None);
        assert_eq!(common_primitive_widening(Boolean, Boolean), None);
    }

    #[test]
    fn is_boxed_class_matches_java_lang_wrappers_only() {
        let db = TestDb::new();
        let db = db.db();
        let tid = |pkg: &str, segs: &[&str]| {
            TypeId::new(db, DeclOrigin::Error, FqName::from_segments(pkg, segs))
        };
        let cases = [
            (PrimitiveType::Boolean, "Boolean"),
            (PrimitiveType::Byte, "Byte"),
            (PrimitiveType::Short, "Short"),
            (PrimitiveType::Int, "Integer"),
            (PrimitiveType::Long, "Long"),
            (PrimitiveType::Float, "Float"),
            (PrimitiveType::Double, "Double"),
            (PrimitiveType::Char, "Character"),
        ];
        for (prim, name) in cases {
            let wrapper = tid("java.lang", &[name]);
            assert!(is_boxed_class(prim, &wrapper, db));
            let wrong_pkg = tid("com.example", &[name]);
            assert!(!is_boxed_class(prim, &wrong_pkg, db));
            let nested = tid("java.lang", &[name, "Inner"]);
            assert!(!is_boxed_class(prim, &nested, db));
        }
        let integer = tid("java.lang", &["Integer"]);
        assert!(!is_boxed_class(PrimitiveType::Long, &integer, db));
    }
}
