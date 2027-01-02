// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::subtype_checker::primitives::{
    binary_numeric_promotion, boxed_type, can_widen_primitive, common_primitive_widening,
    is_boxed_class,
};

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
fn can_widen_primitive_exhaustive_64_pair_matrix() {
    use PrimitiveType::*;
    let expected = |src: PrimitiveType, tgt: PrimitiveType| -> bool {
        if src == tgt {
            return true;
        }
        matches!(
            (src, tgt),
            (Byte, Short | Int | Long | Float | Double)
                | (Short | Char, Int | Long | Float | Double)
                | (Int, Long | Float | Double)
                | (Long, Float | Double)
                | (Float, Double)
        )
    };
    for src in PrimitiveType::ALL {
        for tgt in PrimitiveType::ALL {
            assert_eq!(
                can_widen_primitive(src, tgt),
                expected(src, tgt),
                "can_widen_primitive({src:?}, {tgt:?})"
            );
        }
    }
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
fn binary_numeric_promotion_exhaustive_64_pair_matrix_and_symmetry() {
    use PrimitiveType::*;
    let expected = |a: PrimitiveType, b: PrimitiveType| -> PrimitiveType {
        if a == Double || b == Double {
            Double
        } else if a == Float || b == Float {
            Float
        } else if a == Long || b == Long {
            Long
        } else {
            Int
        }
    };
    for a in PrimitiveType::ALL {
        for b in PrimitiveType::ALL {
            let ab = binary_numeric_promotion(a, b);
            let ba = binary_numeric_promotion(b, a);
            assert_eq!(ab, ba, "symmetry for ({a:?}, {b:?})");
            assert_eq!(ab, expected(a, b), "promotion({a:?}, {b:?})");
        }
    }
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
fn common_primitive_widening_exhaustive_64_pair_matrix_and_symmetry() {
    use PrimitiveType::*;
    let expected = |a: PrimitiveType, b: PrimitiveType| -> Option<PrimitiveType> {
        if a == Boolean || b == Boolean {
            return None;
        }
        if a == b {
            return Some(a);
        }
        Some(match (a, b) {
            (Double, _) | (_, Double) => Double,
            (Float, _) | (_, Float) => Float,
            (Long, _) | (_, Long) => Long,
            (Int, _) | (_, Int) | (Char, _) | (_, Char) => Int,
            (Byte, Short) | (Short, Byte) => Short,
            _ => unreachable!("same-type and boolean handled above"),
        })
    };
    for a in PrimitiveType::ALL {
        for b in PrimitiveType::ALL {
            let ab = common_primitive_widening(a, b);
            let ba = common_primitive_widening(b, a);
            assert_eq!(ab, ba, "symmetry for ({a:?}, {b:?})");
            assert_eq!(
                ab,
                expected(a, b),
                "common_primitive_widening({a:?}, {b:?})"
            );
        }
    }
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

    // Exhaustive 8x8 matrix: only the diagonal matches, plus non-wrapper java.lang classes.
    for (row_prim, _) in cases {
        for (col_prim, col_name) in cases {
            let wrapper = tid("java.lang", &[col_name]);
            assert_eq!(
                is_boxed_class(row_prim, &wrapper, db),
                row_prim == col_prim,
                "{row_prim:?} vs java.lang.{col_name}"
            );
        }
        for non_wrapper in ["Object", "Number", "String", "Void"] {
            let other = tid("java.lang", &[non_wrapper]);
            assert!(!is_boxed_class(row_prim, &other, db));
        }
        let kotlin_pkg = tid("kotlin", &[row_prim.kotlin_name()]);
        assert!(!is_boxed_class(row_prim, &kotlin_pkg, db));
    }
}

#[test]
fn boxed_type_resolves_workspace_wrappers_and_falls_back_when_absent() {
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

    // Without java.lang wrappers on workspace/classpath, falls back to Error-origin TypeId.
    let empty_db = TestDb::new();
    for (prim, expected_name) in cases {
        let ty = boxed_type(prim, empty_db.db(), ClassViewKey::POOL);
        assert_eq!(ty.nullability(empty_db.db()), Nullability::NotNull);
        let TypeKind::Applied { base, args, outer } = ty.kind(empty_db.db()) else {
            panic!("expected Applied boxed type for {prim:?}");
        };
        assert!(args.is_empty());
        assert!(outer.is_none());
        assert_eq!(base.origin(empty_db.db()), DeclOrigin::Error);
        assert_eq!(base.fqn_ref(empty_db.db()).package.as_str(), "java.lang");
        assert_eq!(
            base.fqn_ref(empty_db.db()).class_path.as_ref(),
            [expected_name]
        );
        assert!(is_boxed_class(prim, base, empty_db.db()));
    }

    // With java.lang wrappers declared in workspace, resolves to their Source TypeIds.
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "package java.lang;\n\
         public final class Boolean {}\n\
         public final class Byte {}\n\
         public final class Short {}\n\
         public final class Integer {}\n\
         public final class Long {}\n\
         public final class Float {}\n\
         public final class Double {}\n\
         public final class Character {}",
    );
    db.seal_workspace();
    let view = ClassViewKey::of_file(db.db(), java_file);
    for (prim, expected_name) in cases {
        let ty = boxed_type(prim, db.db(), view);
        let TypeKind::Applied { base, .. } = ty.kind(db.db()) else {
            panic!("expected Applied boxed type");
        };
        assert_eq!(base.origin(db.db()), DeclOrigin::Source(java_file));
        assert_eq!(
            *base,
            resolve_type_id_in_view(db.db(), view, "java.lang", expected_name).unwrap()
        );
    }
}

#[test]
fn primitive_subtyping_widening_boxing_and_unboxing_matrices() {
    let mut db = TestDb::new();
    db.add_java("package java.io; public interface Serializable {}");
    let (_, java_file) = db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public interface Comparable<T> {}\n\
         public abstract class Number implements java.io.Serializable {}\n\
         public final class Boolean implements java.io.Serializable, Comparable<Boolean> {}\n\
         public final class Byte extends Number implements Comparable<Byte> {}\n\
         public final class Short extends Number implements Comparable<Short> {}\n\
         public final class Integer extends Number implements Comparable<Integer> {}\n\
         public final class Long extends Number implements Comparable<Long> {}\n\
         public final class Float extends Number implements Comparable<Float> {}\n\
         public final class Double extends Number implements Comparable<Double> {}\n\
         public final class Character implements java.io.Serializable, Comparable<Character> {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let mut chk = SubtypeChecker::new(db, view);

    let prim_ty = |p| Type::new_primitive(db, p);
    let box_ty = |p| boxed_type(p, db, view);

    // 1. Primitive -> Primitive: is_subtype (identity only), is_subtype_or_primitive_widening
    //    and is_assignable (JLS 5.1.2 widening).
    for src in PrimitiveType::ALL {
        for tgt in PrimitiveType::ALL {
            assert_eq!(
                chk.is_subtype(prim_ty(src), prim_ty(tgt)),
                src == tgt,
                "is_subtype({src:?}, {tgt:?})"
            );
            assert_eq!(
                chk.is_subtype_or_primitive_widening(prim_ty(src), prim_ty(tgt)),
                can_widen_primitive(src, tgt),
                "is_subtype_or_primitive_widening({src:?}, {tgt:?})"
            );
            assert_eq!(
                chk.is_assignable(prim_ty(src), prim_ty(tgt)),
                can_widen_primitive(src, tgt),
                "is_assignable({src:?}, {tgt:?})"
            );
        }
    }

    // 2. Primitive -> Boxed wrapper: JLS 5.2 permits boxing ONLY to exact wrapper,
    //    NEVER widening-then-boxing (e.g., `int` is NOT assignable to `Long`).
    for src in PrimitiveType::ALL {
        for tgt in PrimitiveType::ALL {
            assert_eq!(
                chk.is_assignable(prim_ty(src), box_ty(tgt)),
                src == tgt,
                "primitive {src:?} -> boxed {tgt:?}"
            );
            assert!(!chk.is_subtype(prim_ty(src), box_ty(tgt)));
        }
    }

    // 3. Boxed wrapper -> Primitive: JLS 5.1.8 unboxing + optional JLS 5.1.2 widening.
    for src in PrimitiveType::ALL {
        for tgt in PrimitiveType::ALL {
            assert_eq!(
                chk.is_assignable(box_ty(src), prim_ty(tgt)),
                can_widen_primitive(src, tgt),
                "boxed {src:?} -> primitive {tgt:?}"
            );
            assert!(!chk.is_subtype(box_ty(src), prim_ty(tgt)));
        }
    }

    // 4. Boxing + widening reference conversion to Object, Number, Serializable, Comparable<Box>.
    let object_ty = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "java.lang", "Object").unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let number_ty = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "java.lang", "Number").unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let ser_ty = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "java.io", "Serializable").unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let comp_id = resolve_type_id_in_view(db, view, "java.lang", "Comparable").unwrap();

    for p in PrimitiveType::ALL {
        assert!(chk.is_assignable(prim_ty(p), object_ty));
        assert!(chk.is_assignable(prim_ty(p), ser_ty));
        let is_num = !matches!(p, PrimitiveType::Boolean | PrimitiveType::Char);
        assert_eq!(
            chk.is_assignable(prim_ty(p), number_ty),
            is_num,
            "{p:?} -> Number"
        );
        let comp_self = Type::new(
            db,
            TypeKind::Applied {
                base: comp_id,
                args: Box::new([TypeArg::Invariant(box_ty(p))]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert!(
            chk.is_assignable(prim_ty(p), comp_self),
            "{p:?} -> Comparable<{p:?}>"
        );
    }
}
