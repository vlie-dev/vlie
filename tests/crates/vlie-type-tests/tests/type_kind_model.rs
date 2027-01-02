// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{DeclOrigin, TypeId};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;
use vlie_type_model::*;

fn compound_bounds<'db>(db: &'db dyn vlie_salsa::Db, leaf: Type<'db>) -> Vec<TypeKind<'db>> {
    let owner = TypeId::new(db, DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
    let other = Type::new_unit(db);
    vec![
        TypeKind::Intersection(Box::new([other, leaf])),
        TypeKind::Captured {
            owner,
            index: 0,
            upper: leaf,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        TypeKind::Captured {
            owner,
            index: 0,
            upper: other,
            lower: Some(leaf),
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        TypeKind::Flexible {
            lower: leaf,
            upper: other,
        },
        TypeKind::Flexible {
            lower: other,
            upper: leaf,
        },
    ]
}

#[test]
fn compound_platform_nullability_checks_each_bound() {
    let db = TestDb::default();
    let db = db.db();
    let plain = class(db, vec![]);
    let platform = plain.with_top_nullability(db, Nullability::Unknown);
    for kind in compound_bounds(db, plain) {
        let ty = Type::new(db, kind, Nullability::NotNull);
        assert!(!ty.contains_platform_nullability(db), "{:?}", ty.kind(db));
    }
    for kind in compound_bounds(db, platform) {
        let ty = Type::new(db, kind, Nullability::NotNull);
        assert!(ty.contains_platform_nullability(db), "{:?}", ty.kind(db));
    }
}

#[test]
fn compound_platform_nullability_rewrites_each_bound() {
    let db = TestDb::default();
    let db = db.db();
    let plain = class(db, vec![]);
    let platform = plain.with_top_nullability(db, Nullability::Unknown);
    for (kind, expected) in compound_bounds(db, plain)
        .into_iter()
        .zip(compound_bounds(db, platform))
    {
        let ty = Type::new(db, kind, Nullability::NotNull);
        assert_eq!(
            ty.with_nullability_stripped(db),
            Type::new(db, expected, Nullability::Unknown),
            "{:?}",
            ty.kind(db)
        );
    }
}

#[test]
fn primitive_is_canonically_not_null() {
    let db = TestDb::default();
    let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
    assert_eq!(*ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int));
}

#[test]
fn unit_is_canonically_not_null() {
    let db = TestDb::default();
    let ty = Type::new_unit(db.db());
    assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
}

#[test]
fn error_is_canonically_not_null() {
    let db = TestDb::default();
    let ty = Type::new_error(db.db());
    assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
}

/// `x as? T` is a `T?`, except where the kind has one nullability only.
#[test]
fn adding_null_keeps_a_kind_with_one_nullability() {
    let db = TestDb::default();
    let error = Type::new_error(db.db());
    assert_eq!(error.or_null(db.db()), error);
    let never = Type::new_never(db.db(), Nullability::NotNull);
    assert_eq!(never.or_null(db.db()), Type::null_type(db.db()));
}

#[test]
fn warning_enhancement_substitutes_recursively_and_sets_flag() {
    let db = TestDb::default();
    let string_id = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        vlie_salsa::FqName::from_segments("kotlin", &["String"]),
    );
    let list_id = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        vlie_salsa::FqName::from_segments("java.util", &["List"]),
    );
    let flex_string = Type::new(
        db.db(),
        TypeKind::Applied {
            base: string_id,
            args: Box::default(),
            outer: None,
        },
        Nullability::Unknown,
    );
    let nullable_string = Type::new(
        db.db(),
        TypeKind::Applied {
            base: string_id,
            args: Box::default(),
            outer: None,
        },
        Nullability::Nullable,
    );
    assert!(!flex_string.has_enhanced_for_warning(db.db()));
    assert_eq!(flex_string.enhanced_for_warning(db.db()), flex_string);

    let warned_string = flex_string.with_warning_enhancement(
        db.db(),
        nullable_string,
        WarningEnhancementOrigin::JavaAnnotation,
    );
    assert!(warned_string.has_enhanced_for_warning(db.db()));
    assert_eq!(warned_string.nullability(db.db()), Nullability::Unknown);
    assert_eq!(warned_string.enhanced_for_warning(db.db()), nullable_string);

    let list_of_warned = Type::new(
        db.db(),
        TypeKind::Applied {
            base: list_id,
            args: Box::new([TypeArg::Invariant(warned_string)]),
            outer: None,
        },
        Nullability::Unknown,
    );
    assert!(list_of_warned.has_enhanced_for_warning(db.db()));
    let expected_list = Type::new(
        db.db(),
        TypeKind::Applied {
            base: list_id,
            args: Box::new([TypeArg::Invariant(nullable_string)]),
            outer: None,
        },
        Nullability::Unknown,
    );
    assert_eq!(list_of_warned.enhanced_for_warning(db.db()), expected_list);

    let explicit = flex_string.with_warning_enhancement(
        db.db(),
        nullable_string,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    );

    // Pure-nullability enhancement drops when top-level nullability settles
    // to the same non-null type, whereas an independent mutability
    // enhancement survives with its top-level nullability updated.
    let non_null_string = flex_string.with_top_nullability(db.db(), Nullability::NotNull);
    assert_eq!(
        warned_string.with_top_nullability(db.db(), Nullability::NotNull),
        non_null_string
    );
    let ro_list_id = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        vlie_salsa::FqName::from_segments("kotlin.collections", &["List"]),
    );
    let flex_list = Type::new(
        db.db(),
        TypeKind::Applied {
            base: list_id,
            args: Box::new([TypeArg::Invariant(flex_string)]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let ro_list_nullable = Type::new(
        db.db(),
        TypeKind::Applied {
            base: ro_list_id,
            args: Box::new([TypeArg::Invariant(flex_string)]),
            outer: None,
        },
        Nullability::Nullable,
    );
    let unmod_nullable = flex_list.with_warning_enhancement(
        db.db(),
        ro_list_nullable,
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let asserted = unmod_nullable.with_top_nullability(db.db(), Nullability::NotNull);
    assert_eq!(asserted.nullability(db.db()), Nullability::NotNull);
    let expected_ro_nn = ro_list_nullable.with_top_nullability(db.db(), Nullability::NotNull);
    assert_eq!(asserted.enhanced_for_warning(db.db()), expected_ro_nn);

    // Origin-filtered enhancement separates JavaAnnotation from ExplicitTypeArgument.
    let mixed = Type::new(
        db.db(),
        TypeKind::Applied {
            base: list_id,
            args: Box::new([TypeArg::Invariant(explicit)]),
            outer: None,
        },
        Nullability::Unknown,
    )
    .with_warning_enhancement(
        db.db(),
        Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(explicit)]),
                outer: None,
            },
            Nullability::Nullable,
        ),
        WarningEnhancementOrigin::JavaAnnotation,
    );
    assert_eq!(
        mixed
            .enhanced_for_warning_with_origin(db.db(), WarningEnhancementOrigin::JavaAnnotation)
            .nullability(db.db()),
        Nullability::Nullable
    );
    assert_eq!(
        mixed
            .enhanced_for_warning_with_origin(
                db.db(),
                WarningEnhancementOrigin::ExplicitTypeArgument
            )
            .nullability(db.db()),
        Nullability::Unknown
    );
}

#[test]
fn null_type_is_never_nullable() {
    let db = TestDb::default();
    let ty = Type::null_type(db.db());
    assert_eq!(*ty.kind(db.db()), TypeKind::Never);
    assert_eq!(ty.nullability(db.db()), Nullability::Nullable);
}

/// `T & Any` stays an intersection for a type variable alone; for the
/// type substitution puts in its place it is that type made non-null.
#[test]
fn a_definitely_non_null_type_is_one_for_a_type_variable_alone() {
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    let db = TestDb::default();
    let db = db.db();
    let class = |package: &str, name: &str| {
        TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments(package, &[name]),
        )
    };
    let applied = |base, nullability| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            nullability,
        )
    };
    let any = applied(class("kotlin", "Any"), Nullability::NotNull);
    let non_null = |ty| {
        let parts = Box::new([ty, any]);
        Type::new(db, TypeKind::Intersection(parts), Nullability::NotNull)
    };
    let owner = class("a", "Owner");
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    assert!(matches!(
        non_null(variable).kind(db),
        TypeKind::Intersection(_)
    ));
    let string = class("kotlin", "String");
    assert_eq!(
        non_null(applied(string, Nullability::Nullable)),
        applied(string, Nullability::NotNull)
    );
}

#[test]
fn a_bare_type_is_the_class_without_type_arguments() {
    use vlie_salsa::{DeclOrigin, FqName, TypeId, WellKnownType};
    fn applied<'db>(
        db: &'db dyn vlie_salsa::Db,
        package: &str,
        name: &str,
        args: Vec<TypeArg<'db>>,
        nullability: Nullability,
    ) -> Type<'db> {
        let base = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments(package, &[name]),
        );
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
    let db = TestDb::default();
    let db = db.db();
    let bare = applied(db, "java.lang", "Object", vec![], Nullability::Nullable);
    assert!(bare.is_bare(db, WellKnownType::JavaLangObject));
    assert!(!bare.is_bare(db, WellKnownType::KotlinAny));
    let string = applied(db, "java.lang", "String", vec![], Nullability::NotNull);
    let list_of_string = applied(
        db,
        "java.util",
        "List",
        vec![TypeArg::Invariant(string)],
        Nullability::NotNull,
    );
    assert!(!list_of_string.is_bare(db, WellKnownType::JavaUtilList));
    assert!(!Type::new_unit(db).is_bare(db, WellKnownType::KotlinUnit));
}

#[test]
fn a_type_parameter_is_found_under_every_kind_that_holds_types() {
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    let db = TestDb::default();
    let db = db.db();
    let class = |name: &str| {
        TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("p", &[name]),
        )
    };
    let (m, other, list) = (class("M"), class("O"), class("List"));
    let t = Type::new(
        db,
        TypeKind::TypeParam { owner: m, index: 0 },
        Nullability::Unknown,
    );
    let u = Type::new(
        db,
        TypeKind::TypeParam {
            owner: other,
            index: 0,
        },
        Nullability::Unknown,
    );
    fn list_of<'db>(
        db: &'db dyn vlie_salsa::Db,
        list: TypeId<'db>,
        args: Vec<TypeArg<'db>>,
        outer: Option<Type<'db>>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base: list,
                args: args.into(),
                outer,
            },
            Nullability::Unknown,
        )
    }
    let applied = |args, outer| list_of(db, list, args, outer);
    let outer_of_t = applied(vec![], Some(applied(vec![TypeArg::Invariant(t)], None)));
    let wildcard = applied(vec![TypeArg::Covariant(t)], None);
    let intersection = Type::new(
        db,
        TypeKind::Intersection([u, t].into()),
        Nullability::Unknown,
    );
    let array = Type::new(db, TypeKind::Array(wildcard), Nullability::Unknown);
    for holder in [t, outer_of_t, wildcard, intersection, array] {
        assert!(
            holder.mentions_type_param_of(db, m),
            "{:?}",
            holder.kind(db)
        );
    }
    assert!(!applied(vec![TypeArg::Invariant(u)], None).mentions_type_param_of(db, m));
    assert!(!Type::new_primitive(db, PrimitiveType::Int).mentions_type_param_of(db, m));
}

#[test]
fn equal_types_intern_to_same_id() {
    let db = TestDb::default();
    let a = Type::new_primitive(db.db(), PrimitiveType::Int);
    let b = Type::new_primitive(db.db(), PrimitiveType::Int);
    assert_eq!(a, b);
}

// `Type::new`'s canonical-nullability check is a `debug_assert!`, so the
// panic the next test asserts does not exist in a release build and
// neither can the test — without the gate `cargo test --release` reported permanent
// failures unrelated to the code under test.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "non-canonical nullability")]
fn new_rejects_nullable_primitive() {
    let db = TestDb::default();
    Type::new(
        db.db(),
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::Nullable,
    );
}

#[test]
fn postponed_is_canonically_not_null() {
    let db = TestDb::default();
    let ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
    assert_eq!(
        *ty.kind(db.db()),
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::BuilderReceiver
        }
    );
}

#[test]
fn a_deep_rewrite_leaves_an_inference_variable_off_platform_nullability() {
    let db = TestDb::default();
    let db = db.db();
    let kind = TypeKind::InferVar {
        id: InferVarId::new(0),
        flavour: InferVarFlavour::Invocation,
    };
    let var = Type::new(db, kind.clone(), Nullability::NotNull);
    assert_eq!(var.with_nullability_stripped(db), var);
    assert_eq!(
        var.with_top_nullability(db, Nullability::Unknown),
        Type::new(db, kind, Nullability::Unknown)
    );
}

#[test]
fn a_nullable_inference_variable_is_another_type_than_the_variable() {
    let db = TestDb::default();
    let of = |nullability| {
        let kind = TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::BuilderReceiver,
        };
        Type::new(db.db(), kind, nullability)
    };
    assert_ne!(of(Nullability::Nullable), of(Nullability::NotNull));
}

#[test]
fn distinct_postponed_ids_are_distinct_types() {
    let db = TestDb::default();
    let a = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let b = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    assert_ne!(a, b);
}

#[test]
fn applied_type_permits_any_nullability() {
    use vlie_salsa::{DeclOrigin, FqName, TypeId};

    let db = TestDb::default();
    let base = TypeId::new(db.db(), DeclOrigin::Error, FqName::empty());
    let ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    assert_eq!(ty.nullability(db.db()), Nullability::Unknown);
}

fn class<'db>(db: &'db dyn vlie_salsa::Db, args: Vec<TypeArg<'db>>) -> Type<'db> {
    use vlie_salsa::FqName;

    let base = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn infer_var(db: &dyn vlie_salsa::Db) -> Type<'_> {
    Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    )
}

#[test]
fn a_ground_class_type_carries_no_flag() {
    let db = TestDb::default();
    let string = class(db.db(), vec![]);
    let list = class(db.db(), vec![TypeArg::Covariant(string)]);
    assert_eq!(list.flags(db.db()), TypeFlags::NONE);
}

#[test]
fn a_variable_nested_in_type_arguments_flags_every_enclosing_type() {
    let db = TestDb::default();
    let string = class(db.db(), vec![]);
    let map = class(
        db.db(),
        vec![
            TypeArg::Invariant(infer_var(db.db())),
            TypeArg::Invariant(string),
        ],
    );
    let list = class(db.db(), vec![TypeArg::Invariant(map)]);
    assert!(list.has_infer_var(db.db()));
    assert!(list.has_solver_state(db.db()));
    assert!(!list.has_error(db.db()));
}

#[test]
fn a_capture_carries_its_bounds_flags_and_its_site_decides_transience() {
    let db = TestDb::default();
    let owner = TypeId::new(db.db(), DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
    let capture = |site| {
        Type::new(
            db.db(),
            TypeKind::Captured {
                owner,
                index: 0,
                upper: Type::new(
                    db.db(),
                    TypeKind::TypeParam { owner, index: 1 },
                    Nullability::NotNull,
                ),
                lower: None,
                site,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        )
    };
    let at_expression = capture(CaptureSite::Expression(3));
    let at_argument = capture(CaptureSite::Argument(0));
    assert!(at_expression.has_type_param(db.db()));
    assert!(!at_expression.has_solver_state(db.db()));
    assert!(at_argument.has_solver_state(db.db()));
    assert!(!at_expression.has_transient_capture(db.db()));
    assert!(at_argument.has_transient_capture(db.db()));
    // An argument's capture inside a function type's parameter is found.
    let function = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([at_argument]),
            ret: Type::new_unit(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(function.has_transient_capture(db.db()));
}

#[test]
fn an_unresolved_class_or_a_nested_error_flags_the_type_as_error() {
    use vlie_salsa::FqName;

    let db = TestDb::default();
    let unresolved = TypeId::new(db.db(), DeclOrigin::Error, FqName::empty());
    let missing = Type::new(
        db.db(),
        TypeKind::Applied {
            base: unresolved,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let function = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([Type::new_error(db.db())]),
            ret: Type::new_unit(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(missing.has_error(db.db()));
    assert!(function.has_error(db.db()));
    assert!(!function.has_infer_var(db.db()));
}

/// kotlinc 2.5.0 reads a nullable `T & Any` as `T?`, so with `String` for
/// `T` it is `String?`. The null of the outer type is never lost.
#[test]
fn a_nullable_definitely_non_null_type_is_its_type_made_nullable() {
    let db = TestDb::default();
    let db = db.db();
    let any = named(db, "kotlin", "Any", vec![]);
    let string = named(db, "kotlin", "String", vec![]);
    let owner = TypeId::new(db, DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let non_null = |ty| TypeKind::Intersection(Box::new([ty, any]));
    let definite = Type::new(db, non_null(variable), Nullability::NotNull);
    assert_eq!(definite.or_null(db), variable.or_null(db));
    for nullability in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        assert_eq!(
            Type::new(db, non_null(string.or_null(db)), nullability),
            string.with_top_nullability(db, nullability),
            "{nullability:?}"
        );
    }
}

/// A warning enhancement on `T & Any` doesn't keep a settled `T` from being
/// interned as the one type it is.
#[test]
fn a_settled_non_null_type_carries_the_warning_enhancement() {
    let db = TestDb::default();
    let db = db.db();
    let any = named(db, "kotlin", "Any", vec![]);
    let string = named(db, "kotlin", "String", vec![]);
    let enhancement = WarningEnhancement {
        ty: string.or_null(db),
        origin: WarningEnhancementOrigin::JavaAnnotation,
    };
    let kind = TypeKind::Intersection(Box::new([string, any]));
    assert_eq!(
        Type::new_with_warning(db, kind, Nullability::NotNull, Some(enhancement)),
        string.with_warning_enhancement(db, enhancement.ty, enhancement.origin)
    );
}

/// The class type `package.name` with `args`.
fn named<'db>(
    db: &'db dyn vlie_salsa::Db,
    package: &str,
    name: &str,
    args: Vec<TypeArg<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: TypeId::new(
                db,
                DeclOrigin::Bytecode,
                vlie_salsa::FqName::from_segments(package, &[name]),
            ),
            args: args.into(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// `Pair<X, X>` of the same type `levels` times over, as `val b = a to a`
/// after `val a = x to x` infers it: `levels` types, and `2^levels` paths.
fn doubled<'db>(db: &'db dyn vlie_salsa::Db, leaf: Type<'db>, levels: usize) -> Type<'db> {
    (0..levels).fold(leaf, |part, _| {
        let args = vec![TypeArg::Invariant(part), TypeArg::Covariant(part)];
        named(db, "p", "Pair", args)
    })
}

#[test]
fn a_part_a_type_holds_many_times_is_walked_once() {
    let db = TestDb::default();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let asked = std::cell::Cell::new(0);
    let wanted = |_, _| {
        asked.set(asked.get() + 1);
        false
    };
    assert!(!doubled(db, variable, 12).mentions_type_param_where(db, &wanted));
    assert_eq!(asked.get(), 1);
}

/// Each walk ends for a type of 2^64 paths, whose parts are 64.
#[test]
fn a_type_with_more_paths_than_can_be_counted_is_walked() {
    let db = TestDb::default();
    let db = db.db();
    let string = named(db, "p", "S", vec![]);
    let platform = string.with_top_nullability(db, Nullability::Unknown);
    let origin = WarningEnhancementOrigin::JavaAnnotation;
    let warned = platform.with_warning_enhancement(db, string, origin);
    let of = |leaf| doubled(db, leaf, 64);
    assert!(!of(string).contains_platform_nullability(db));
    assert!(of(platform).contains_platform_nullability(db));
    assert_eq!(of(warned).enhanced_for_warning(db), of(string));
}

/// `leaf` in two hundred thousand arrays.
fn nested<'db>(db: &'db dyn vlie_salsa::Db, leaf: Type<'db>) -> Type<'db> {
    (0..200_000).fold(leaf, |part, _| {
        Type::new(db, TypeKind::Array(part), Nullability::NotNull)
    })
}

/// Two hundred thousand nested types, which a walk by recursion overflows a
/// thread's stack on.
#[test]
fn a_deeply_nested_type_is_walked_without_recursion() {
    let db = TestDb::default();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
    let variable = nested(db, Type::capture_self_placeholder(db, owner, 0));
    let string = named(db, "p", "S", vec![]);
    let platform = string.with_top_nullability(db, Nullability::Unknown);
    let origin = WarningEnhancementOrigin::JavaAnnotation;
    let warned = nested(db, platform.with_warning_enhancement(db, string, origin));
    assert!(variable.mentions_type_param_of(db, owner));
    assert!(
        variable.replace_capture_placeholders(db, owner, &|_| Some(string)) == nested(db, string)
    );
    assert!(warned.enhanced_for_warning(db) == nested(db, string));
    assert!(nested(db, platform).contains_platform_nullability(db));
    assert!(nested(db, string).is_reifiable(db));
}
