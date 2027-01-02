// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type parameters of a declaration inside a type, replaced by type
//! arguments or renamed to those of another declaration.

use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind,
    WarningEnhancementOrigin,
};
use vlie_type_views::owner_subst::{rename_owner_type_params, substitute_owner_type_params};

/// A nullable type of each compound kind and each position in it, holding
/// `leaf` there.
fn compounds<'db>(db: &'db dyn Db, owner: TypeId<'db>, leaf: Type<'db>) -> Vec<Type<'db>> {
    let other = Type::new_unit(db);
    [
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: Some(leaf),
        },
        TypeKind::Applied {
            base: owner,
            args: Box::new([
                TypeArg::Invariant(leaf),
                TypeArg::Covariant(leaf),
                TypeArg::Contravariant(leaf),
                TypeArg::Star,
            ]),
            outer: None,
        },
        TypeKind::Array(leaf),
        TypeKind::Function {
            receiver: Some(leaf),
            params: Box::new([other]),
            ret: other,
            suspend: true,
        },
        TypeKind::Function {
            receiver: None,
            params: Box::new([leaf]),
            ret: other,
            suspend: false,
        },
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: leaf,
            suspend: false,
        },
        TypeKind::Intersection(Box::new([other, leaf])),
        TypeKind::Captured {
            owner,
            index: 1,
            upper: leaf,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        TypeKind::Captured {
            owner,
            index: 1,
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
    .into_iter()
    .map(|kind| Type::new(db, kind, Nullability::Nullable))
    .collect()
}

#[test]
fn owner_substitution_rewrites_every_position() {
    let db = TestDb::default();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
    let leaf = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Nullable,
    );
    let fixed = Type::new_never(db, Nullability::NotNull);
    for (ty, expected) in
        compounds(db, owner, leaf)
            .into_iter()
            .zip(compounds(db, owner, fixed.or_null(db)))
    {
        assert_eq!(
            substitute_owner_type_params(db, owner, ty, &[fixed], None),
            expected,
            "{:?}",
            ty.kind(db)
        );
    }
    let self_param = Type::capture_self_placeholder(db, owner, 1);
    let capture = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 1,
            upper: self_param,
            lower: Some(leaf),
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let expected = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 1,
            upper: self_param,
            lower: Some(fixed.or_null(db)),
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, capture, &[fixed], Some(Type::new_error(db))),
        expected
    );
}

#[test]
fn rename_owner_type_params_preserves_nullability_and_captures() {
    let db = TestDb::default();
    let db = db.db();
    let from_owner = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::new("".into(), Box::new(["From".into()])),
    );
    let to_owner = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::new("".into(), Box::new(["To".into()])),
    );
    for nullability in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        let from_leaf = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 0,
            },
            nullability,
        );
        let to_leaf = Type::new(
            db,
            TypeKind::TypeParam {
                owner: to_owner,
                index: 0,
            },
            nullability,
        );
        assert_eq!(
            rename_owner_type_params(db, from_owner, to_owner, 1, from_leaf, None),
            to_leaf,
            "{nullability:?}"
        );
        for (ty, expected) in compounds(db, from_owner, from_leaf)
            .into_iter()
            .zip(compounds(db, from_owner, to_leaf))
        {
            assert_eq!(
                rename_owner_type_params(db, from_owner, to_owner, 1, ty, None),
                expected,
                "{nullability:?} in {:?}",
                ty.kind(db)
            );
        }
    }
    // Indices at or beyond `count` stay untouched under `on_missing = None`
    // and map to `on_missing` when supplied.
    let out_of_range = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from_owner,
            index: 1,
        },
        Nullability::Unknown,
    );
    assert_eq!(
        rename_owner_type_params(db, from_owner, to_owner, 1, out_of_range, None),
        out_of_range
    );
    assert_eq!(
        rename_owner_type_params(
            db,
            from_owner,
            to_owner,
            1,
            out_of_range,
            Some(Type::new_error(db))
        ),
        Type::new_error(db)
    );
    // Warning enhancements are renamed alongside the base type, preserving
    // each side's nullability and the original enhancement origin,
    // including when only the warning enhancement mentions a type parameter.
    let from_platform = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let to_platform = Type::new(
        db,
        TypeKind::TypeParam {
            owner: to_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let from_non_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let to_non_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: to_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let base_and_enhanced = from_platform.with_warning_enhancement(
        db,
        from_non_null,
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let expected_base_and_enhanced = to_platform.with_warning_enhancement(
        db,
        to_non_null,
        WarningEnhancementOrigin::JavaAnnotation,
    );
    assert_eq!(
        rename_owner_type_params(db, from_owner, to_owner, 1, base_and_enhanced, None),
        expected_base_and_enhanced
    );
    let concrete_base = Type::new(
        db,
        TypeKind::Applied {
            base: to_owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    let from_nullable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from_owner,
            index: 0,
        },
        Nullability::Nullable,
    );
    let to_nullable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: to_owner,
            index: 0,
        },
        Nullability::Nullable,
    );
    let enhancement_only = concrete_base.with_warning_enhancement(
        db,
        from_nullable,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    );
    let expected_enhancement_only = concrete_base.with_warning_enhancement(
        db,
        to_nullable,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    );
    assert_eq!(
        rename_owner_type_params(db, from_owner, to_owner, 1, enhancement_only, None),
        expected_enhancement_only
    );
    // Capture self-placeholders keep their identity while inner bounds rename.
    let self_param = Type::capture_self_placeholder(db, from_owner, 0);
    let capture = Type::new(
        db,
        TypeKind::Captured {
            owner: from_owner,
            index: 0,
            upper: self_param,
            lower: Some(from_platform),
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let expected_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: from_owner,
            index: 0,
            upper: self_param,
            lower: Some(to_platform),
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        rename_owner_type_params(db, from_owner, to_owner, 1, capture, None),
        expected_capture
    );
}
#[test]
fn a_platform_occurrence_keeps_the_warning_enhancement_of_its_argument() {
    use Nullability::{NotNull, Nullable, Unknown};

    let db = TestDb::new();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
    let parameter = Type::new(db, TypeKind::TypeParam { owner, index: 0 }, Unknown);
    let string = |nullability| {
        let base = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("p", &["String"]),
        );
        let kind = TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        };
        Type::new(db, kind, nullability)
    };
    for origin in [
        WarningEnhancementOrigin::JavaAnnotation,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    ] {
        let marked = |nullability| {
            string(nullability).with_warning_enhancement(db, string(Nullable), origin)
        };
        for nullability in [NotNull, Unknown] {
            assert_eq!(
                substitute_owner_type_params(db, owner, parameter, &[marked(nullability)], None),
                marked(Unknown),
                "a {nullability:?} argument, marked by {origin:?}",
            );
        }
    }
}

#[test]
fn an_occurrence_decides_the_nullability_of_its_argument() {
    // A platform `T!` is `T..T?`, so a nullable argument closes the range, an
    // inference variable too. `Nothing` opens it: kotlinc takes a call of
    // `T get()` on a `Box<Nothing>` for no end of its path.
    use Nullability::{NotNull, Nullable, Unknown};

    let db = TestDb::new();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
    let class = TypeKind::Applied {
        base: owner,
        args: Box::default(),
        outer: None,
    };
    let variable = TypeKind::InferVar {
        id: InferVarId(0),
        flavour: InferVarFlavour::Invocation,
    };
    for kind in [class, variable, TypeKind::Never] {
        for (occurrence, argument, expected) in [
            (NotNull, NotNull, NotNull),
            (NotNull, Nullable, Nullable),
            (NotNull, Unknown, Unknown),
            (Nullable, NotNull, Nullable),
            (Nullable, Nullable, Nullable),
            (Nullable, Unknown, Nullable),
            (Unknown, NotNull, Unknown),
            (Unknown, Nullable, Nullable),
            (Unknown, Unknown, Unknown),
        ] {
            let of = |nullability| Type::new(db, kind.clone(), nullability);
            let parameter = Type::new(db, TypeKind::TypeParam { owner, index: 0 }, occurrence);
            assert_eq!(
                substitute_owner_type_params(db, owner, parameter, &[of(argument)], None),
                of(expected),
                "{kind:?}: {argument:?} at {occurrence:?}",
            );
        }
    }
}
