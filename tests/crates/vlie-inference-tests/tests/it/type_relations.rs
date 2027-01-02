// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod primitives {
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use vlie_type_model::PrimitiveType;
    use vlie_type_relations::subtype_checker::primitives::{
        binary_numeric_promotion, can_widen_primitive, common_primitive_widening, is_boxed_class,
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

mod functions {
    use vlie_declaration_index::ClassViewKey;
    use vlie_salsa::{Db, TestDb};
    use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
    use vlie_type_relations::SubtypeChecker;
    use vlie_type_relations::subtype_checker::functions::{
        function_class, function_value_signature, function_value_signature_in_view,
    };

    fn function<'db>(
        db: &'db dyn Db,
        receiver: Option<Type<'db>>,
        params: &[Type<'db>],
        ret: Type<'db>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Function {
                receiver,
                params: params.into(),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        )
    }

    fn with_suspend<'db>(db: &'db dyn Db, ty: Type<'db>, flag: bool) -> Type<'db> {
        let mut kind = ty.kind(db).clone();
        if let TypeKind::Function { suspend, .. } = &mut kind {
            *suspend = flag;
        }
        Type::new(db, kind, ty.nullability(db))
    }

    /// The receiver lines up with the first parameter, in both directions,
    /// with and without `suspend`, and no other parameter.
    #[test]
    fn a_receiver_is_the_first_parameter() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
            .map(|p| vlie_type_views::kotlin_view::value_type(db, view, p));
        let mut checker = SubtypeChecker::new(db, view);
        for suspend in [false, true] {
            let flagged = |ty| with_suspend(db, ty, suspend);
            let extension = flagged(function(db, Some(int), &[long], char));
            let plain = flagged(function(db, None, &[int, long], char));
            let swapped = flagged(function(db, None, &[long, int], char));
            assert!(checker.is_subtype(extension, plain));
            assert!(checker.is_subtype(plain, extension));
            assert!(!checker.is_subtype(extension, swapped));
            assert!(!checker.is_subtype(swapped, extension));
        }
    }

    /// `A.(B) -> C`, `(A, B) -> C` and `Function2<A, B, C>` are one type.
    #[test]
    fn a_function_type_is_its_class() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
            .map(|p| vlie_type_views::kotlin_view::value_type(db, view, p));
        let extension = function(db, Some(int), &[long], char);
        let plain = function(db, None, &[int, long], char);
        let class = function_class(db, view, plain).expect("Function2 is built in");
        let mut checker = SubtypeChecker::new(db, view);
        for (a, b) in [(extension, plain), (plain, class), (extension, class)] {
            assert!(checker.is_subtype(a, b));
            assert!(checker.is_subtype(b, a));
        }
        let other = function(db, None, &[int], char);
        assert!(!checker.is_subtype(other, class));
        assert!(!checker.is_assignable(other, class));
    }

    #[test]
    fn function_value_signature_rejects_malformed_and_overflowing_arities() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let int = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
        for (name, args) in [
            ("Function18446744073709551615", vec![]),
            (
                "Function18446744073709551615",
                vec![TypeArg::Invariant(int)],
            ),
            ("Function99", vec![TypeArg::Invariant(int)]),
            ("Function0", vec![]),
            (
                "Function+1",
                vec![TypeArg::Invariant(int), TypeArg::Invariant(int)],
            ),
        ] {
            let tid = vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Bytecode,
                vlie_salsa::FqName::from_segments("kotlin", &[name]),
            );
            let ty = Type::new(
                db,
                TypeKind::Applied {
                    base: tid,
                    args: args.into_boxed_slice(),
                    outer: None,
                },
                Nullability::NotNull,
            );
            assert!(
                function_value_signature(db, ty, true).is_none(),
                "malformed {name} must return None without panicking"
            );
        }
    }

    #[test]
    fn function_value_signature_in_view_unwraps_flexible_and_intersection() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let int = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
        let string = vlie_type_views::kotlin_view::builtin(db, view, "String");
        let fn_ty = function(db, None, &[int], string);
        let flex = Type::new(
            db,
            TypeKind::Flexible {
                lower: fn_ty,
                upper: Type::new(db, fn_ty.kind(db).clone(), Nullability::Nullable),
            },
            Nullability::NotNull,
        );
        let inter = Type::new(
            db,
            TypeKind::Intersection(Box::new([string, fn_ty])),
            Nullability::NotNull,
        );
        for candidate in [fn_ty, flex, inter] {
            let sig = function_value_signature_in_view(db, view, candidate, true);
            assert_eq!(sig, Some((vec![int], string, false)), "{candidate:?}");
        }
    }

    /// `(A) -> Out` and `(B) -> Out` are both an `(A & B) -> Out`, whichever
    /// comes first.
    #[test]
    fn the_common_supertype_of_two_function_types_takes_what_both_take() {
        let mut db = TestDb::new();
        db.add_kotlin("interface A\ninterface B\nclass Out");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let [a, b, out] = ["A", "B", "Out"].map(|name| {
            let base = vlie_declaration_index::resolve_type_id_in_view(db, view, "", name)
                .expect("a declared class");
            let kind = TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            };
            Type::new(db, kind, Nullability::NotNull)
        });
        let of = |parameter| function(db, None, &[parameter], out);
        let parts = Box::new([a, b]);
        let both = Type::new(db, TypeKind::Intersection(parts), Nullability::NotNull);
        for (first, second) in [(a, b), (b, a)] {
            let common = SubtypeChecker::new(db, view).common_supertype(of(first), of(second));
            assert_eq!(common, of(both), "{first:?} before {second:?}");
        }
    }
}

mod integer_literal {
    use vlie_declaration_index::ClassViewKey;
    use vlie_salsa::{Db, TestDb};
    use vlie_type_model::{IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};
    use vlie_type_relations::SubtypeChecker;
    use vlie_type_relations::subtype_checker::integer_literal::{
        accepts_constant, common_constant,
    };
    use vlie_type_views::kotlin_view::{builtin, value_type};

    fn constant<'db>(db: &'db dyn Db, value: Option<i64>) -> Type<'db> {
        constant_of(db, value, false)
    }

    fn constant_of<'db>(db: &'db dyn Db, value: Option<i64>, unsigned: bool) -> Type<'db> {
        let constant = IntegerConstant { value, unsigned };
        Type::new(db, TypeKind::IntegerLiteral(constant), Nullability::NotNull)
    }

    /// A constant is each integer type that holds it, and an operator's
    /// result an `Int` or a `Long` alone.
    #[test]
    fn a_constant_is_each_integer_type_that_holds_it() {
        use PrimitiveType::{Byte, Char, Double, Int, Long, Short};
        let db = TestDb::new();
        let db = db.db();
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        for (value, accepted) in [
            (Some(1), &[Byte, Short, Int, Long][..]),
            (Some(-129), &[Short, Int, Long]),
            (Some(40_000), &[Int, Long]),
            (None, &[Int, Long]),
        ] {
            for target in [Byte, Short, Int, Long, Char, Double] {
                let ty = value_type(db, ClassViewKey::POOL, target);
                assert_eq!(
                    checker.is_subtype(constant(db, value), ty),
                    accepted.contains(&target),
                    "{value:?} as {target:?}"
                );
            }
        }
    }

    /// An unsigned constant is each unsigned type that holds it and no signed
    /// one, and has no integer type in common with a signed constant.
    #[test]
    fn an_unsigned_constant_is_each_unsigned_type_that_holds_it() {
        let db = TestDb::new();
        let db = db.db();
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        for (value, accepted) in [
            (Some(200), &["UByte", "UShort", "UInt", "ULong"][..]),
            (Some(300), &["UShort", "UInt", "ULong"]),
            (Some(70_000), &["UInt", "ULong"]),
            (None, &["UInt", "ULong"]),
        ] {
            for target in ["UByte", "UShort", "UInt", "ULong", "Int", "Long"] {
                assert_eq!(
                    checker.is_subtype(
                        constant_of(db, value, true),
                        builtin(db, ClassViewKey::POOL, target)
                    ),
                    accepted.contains(&target),
                    "{value:?} as {target}"
                );
            }
        }
        let (signed, unsigned) = (constant(db, Some(1)), constant_of(db, Some(1), true));
        assert!(!checker.is_subtype(signed, unsigned));
        assert!(!checker.is_subtype(unsigned, signed));
        let both = checker.jls_lub(&[signed, unsigned]);
        assert!(!matches!(both.kind(db), TypeKind::IntegerLiteral(_)));
    }

    /// Constants join to the one fewer types hold, and take the integer type
    /// beside them, in either order.
    #[test]
    fn a_constant_takes_the_integer_type_beside_it() {
        let db = TestDb::new();
        let db = db.db();
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        let long = value_type(db, ClassViewKey::POOL, PrimitiveType::Long);
        let byte = value_type(db, ClassViewKey::POOL, PrimitiveType::Byte);
        let (one, wide) = (constant(db, Some(1)), constant(db, Some(300)));
        assert_eq!(checker.common_supertype(one, wide), wide);
        assert_eq!(checker.common_supertype(wide, one), wide);
        assert_eq!(checker.common_supertype(one, long), long);
        assert_eq!(checker.jls_lub(&[long, one]), long);
        assert_eq!(checker.jls_lub(&[one, byte]), byte);
        assert_eq!(checker.jls_lub(&[one, wide]), wide);
    }

    #[test]
    fn common_constant_is_commutative_and_enforces_32_bit_bounds() {
        let db = TestDb::new();
        let db = db.db();
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        let one = IntegerConstant {
            value: Some(1),
            unsigned: false,
        };
        let two = IntegerConstant {
            value: Some(2),
            unsigned: false,
        };
        assert_eq!(common_constant(one, two), common_constant(two, one));
        assert_eq!(common_constant(one, two), Some(two));

        let big_signed = IntegerConstant {
            value: Some(i64::from(i32::MAX) + 1),
            unsigned: false,
        };
        let int_ty = value_type(db, ClassViewKey::POOL, PrimitiveType::Int);
        let long_ty = value_type(db, ClassViewKey::POOL, PrimitiveType::Long);
        assert!(!accepts_constant(db, int_ty, big_signed));
        assert!(accepts_constant(db, long_ty, big_signed));
        let big_ty = constant(db, big_signed.value);
        assert!(!checker.is_subtype(big_ty, int_ty));
        assert!(checker.is_subtype(big_ty, long_ty));

        let big_unsigned = IntegerConstant {
            value: Some(i64::from(u32::MAX) + 1),
            unsigned: true,
        };
        let uint_ty = builtin(db, ClassViewKey::POOL, "UInt");
        let ulong_ty = builtin(db, ClassViewKey::POOL, "ULong");
        assert!(!accepts_constant(db, uint_ty, big_unsigned));
        assert!(accepts_constant(db, ulong_ty, big_unsigned));
        let big_u_ty = constant_of(db, big_unsigned.value, true);
        assert!(!checker.is_subtype(big_u_ty, uint_ty));
        assert!(checker.is_subtype(big_u_ty, ulong_ty));

        // Fit-set containment on IntegerLiteral <: IntegerLiteral.
        let small_ty = constant(db, Some(1));
        let mid_ty = constant(db, Some(300));
        assert!(checker.is_subtype(small_ty, mid_ty));
        assert!(!checker.is_subtype(mid_ty, small_ty));
        assert!(checker.is_subtype(mid_ty, big_ty));
        assert!(!checker.is_subtype(big_ty, mid_ty));

        // Operator result (fits 32, 64) joined with 64-bit-only value keeps the
        // narrower 64-bit-only constant regardless of operand order.
        let op = IntegerConstant {
            value: None,
            unsigned: false,
        };
        assert_eq!(common_constant(op, big_signed), Some(big_signed));
        assert_eq!(common_constant(big_signed, op), Some(big_signed));
    }
}
