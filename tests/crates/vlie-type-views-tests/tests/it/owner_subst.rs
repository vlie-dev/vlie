// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_type_views::owner_subst`.

use vlie_salsa::{Db, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
    WarningEnhancementOrigin,
};
use vlie_type_views::owner_subst::{rename_owner_type_params, substitute_owner_type_params};

use crate::{applied, synthetic_id};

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
fn substitute_preserves_occurrence_nullability_warnings_and_placeholders() {
    let db = TestDb::new();
    let db = db.db();
    let owner = synthetic_id(db, "p", &["Box"]);
    let other_owner = synthetic_id(db, "p", &["Other"]);
    let str_nn = applied(
        db,
        synthetic_id(db, "p", &["Str"]),
        vec![],
        Nullability::NotNull,
    );
    let str_null = str_nn.or_null(db);
    let str_plat = str_nn.with_top_nullability(db, Nullability::Unknown);

    let tp_nn = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let tp_null = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Nullable,
    );
    let tp_plat = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let tp_other = Type::new(
        db,
        TypeKind::TypeParam {
            owner: other_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let self_ph = Type::capture_self_placeholder(db, owner, 0);

    // NotNull occurrence adopts solution nullability verbatim.
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_nn, &[str_nn], None),
        str_nn
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_nn, &[str_null], None),
        str_null
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_nn, &[str_plat], None),
        str_plat
    );

    // Nullable occurrence (`T?`) always produces a nullable result.
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_null, &[str_nn], None),
        str_null
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_null, &[str_plat], None),
        str_null
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_null, &[str_null], None),
        str_null
    );

    // Platform occurrence (`T!`): non-null becomes flexible/platform, nullable proper type stays nullable.
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_plat, &[str_nn], None),
        str_plat
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_plat, &[str_null], None),
        str_null
    );

    // Platform occurrence with an InferVar retains platform occurrence even if nullable.
    let nullable_var = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Nullable,
    );
    let subst_var = substitute_owner_type_params(db, owner, tp_plat, &[nullable_var], None);
    assert_eq!(subst_var.nullability(db), Nullability::Unknown);
    assert_eq!(subst_var.kind(db), nullable_var.kind(db));

    // Platform occurrence preserves WarningEnhancement.
    for origin in [
        WarningEnhancementOrigin::JavaAnnotation,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    ] {
        let enhanced = str_nn.with_warning_enhancement(db, str_null, origin);
        let expected = str_plat.with_warning_enhancement(db, str_null, origin);
        assert_eq!(
            substitute_owner_type_params(db, owner, tp_plat, &[enhanced], None),
            expected
        );
    }

    // Missing index uses `on_missing` when provided, else stays untouched.
    let tp_missing = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 2 },
        Nullability::Nullable,
    );
    let fallback = Type::new_error(db);
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_missing, &[str_nn], None),
        tp_missing
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_missing, &[str_nn], Some(fallback)),
        fallback.or_null(db)
    );

    // Foreign owner and capture self-placeholder stay untouched.
    assert_eq!(
        substitute_owner_type_params(db, owner, tp_other, &[str_nn], None),
        tp_other
    );
    assert_eq!(
        substitute_owner_type_params(db, owner, self_ph, &[str_nn], None),
        self_ph
    );
}

#[test]
fn rename_owner_type_params_handles_fast_paths_bounds_nullability_and_missing() {
    let db = TestDb::new();
    let db = db.db();
    let from = synthetic_id(db, "p", &["From"]);
    let to = synthetic_id(db, "p", &["To"]);
    let other = synthetic_id(db, "p", &["Other"]);
    let int = Type::new_primitive(db, PrimitiveType::Int);

    let tp0_nn = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from,
            index: 0,
        },
        Nullability::NotNull,
    );
    let tp0_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from,
            index: 0,
        },
        Nullability::Nullable,
    );
    let tp1_plat = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from,
            index: 1,
        },
        Nullability::Unknown,
    );
    let tp2_nn = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from,
            index: 2,
        },
        Nullability::NotNull,
    );
    let self_ph = Type::capture_self_placeholder(db, from, 0);
    let foreign = Type::new(
        db,
        TypeKind::TypeParam {
            owner: other,
            index: 0,
        },
        Nullability::NotNull,
    );

    // Fast path: `from == to` or `count == 0` with `on_missing == None` returns unchanged.
    assert_eq!(
        rename_owner_type_params(db, from, from, 2, tp0_nn, None),
        tp0_nn
    );
    assert_eq!(
        rename_owner_type_params(db, from, to, 0, tp0_nn, None),
        tp0_nn
    );

    // `from == to` WITH `on_missing == Some(...)` still replaces indices >= count.
    assert_eq!(
        rename_owner_type_params(db, from, from, 1, tp2_nn, Some(int)),
        int
    );
    assert_eq!(
        rename_owner_type_params(db, from, from, 1, tp0_nn, Some(int)),
        tp0_nn
    );

    // Rename preserves nullability for indices < count and applies `on_missing` for >= count.
    assert_eq!(
        rename_owner_type_params(db, from, to, 2, tp0_null, None),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: to,
                index: 0
            },
            Nullability::Nullable
        )
    );
    assert_eq!(
        rename_owner_type_params(db, from, to, 2, tp1_plat, None),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: to,
                index: 1
            },
            Nullability::Unknown
        )
    );
    assert_eq!(
        rename_owner_type_params(db, from, to, 2, tp2_nn, None),
        tp2_nn
    );
    assert_eq!(
        rename_owner_type_params(db, from, to, 2, tp2_nn, Some(int)),
        int
    );

    // Capture self-placeholder and foreign owner stay untouched.
    assert_eq!(
        rename_owner_type_params(db, from, to, 2, self_ph, Some(int)),
        self_ph
    );
    assert_eq!(
        rename_owner_type_params(db, from, to, 2, foreign, Some(int)),
        foreign
    );
}

#[test]
fn substitute_and_rename_traverse_every_compound_position_and_deep_nesting() {
    let db = TestDb::new();
    let db = db.db();
    let owner = synthetic_id(db, "p", &["Owner"]);
    let target = synthetic_id(db, "p", &["Target"]);
    let str_ty = applied(
        db,
        synthetic_id(db, "p", &["Str"]),
        vec![],
        Nullability::NotNull,
    );

    let tp = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let self_ph = Type::capture_self_placeholder(db, owner, 0);
    let cap = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 0,
            upper: applied(
                db,
                owner,
                vec![TypeArg::Invariant(self_ph), TypeArg::Covariant(tp)],
                Nullability::NotNull,
            ),
            lower: Some(tp),
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(tp),
            params: Box::new([Type::new(db, TypeKind::Array(tp), Nullability::NotNull)]),
            ret: cap,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let substituted = substitute_owner_type_params(db, owner, fn_ty, &[str_ty], None);
    let TypeKind::Function {
        receiver: Some(recv),
        params,
        ret,
        suspend: true,
    } = substituted.kind(db)
    else {
        panic!("expected Function");
    };
    assert_eq!(*recv, str_ty);
    assert_eq!(params[0].kind(db), &TypeKind::Array(str_ty));
    let TypeKind::Captured { upper, lower, .. } = ret.kind(db) else {
        panic!("expected Captured");
    };
    assert_eq!(*lower, Some(str_ty));
    let TypeKind::Applied { args, .. } = upper.kind(db) else {
        panic!("expected Applied upper");
    };
    // Self-placeholder stays intact while regular TypeParam is substituted.
    assert_eq!(args[0], TypeArg::Invariant(self_ph));
    assert_eq!(args[1], TypeArg::Covariant(str_ty));

    // Deep nesting stack safety for both rename and substitute.
    let mut deep = tp;
    for _ in 0..500 {
        deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
    }
    let renamed = rename_owner_type_params(db, owner, target, 1, deep, None);
    let mut cursor = renamed;
    for _ in 0..500 {
        let TypeKind::Array(inner) = cursor.kind(db) else {
            panic!("expected Array");
        };
        cursor = *inner;
    }
    assert_eq!(
        cursor,
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: target,
                index: 0
            },
            Nullability::NotNull
        )
    );

    let deep_subst = substitute_owner_type_params(db, owner, deep, &[str_ty], None);
    let mut subst_cursor = deep_subst;
    for _ in 0..500 {
        let TypeKind::Array(inner) = subst_cursor.kind(db) else {
            panic!("expected Array after deep substitute");
        };
        subst_cursor = *inner;
    }
    assert_eq!(subst_cursor, str_ty);
}

#[test]
fn a_type_of_shared_parts_is_substituted_once_per_part() {
    let db = TestDb::new();
    let db = db.db();
    let from = synthetic_id(db, "test", &["From"]);
    let to = synthetic_id(db, "test", &["To"]);
    let pair = synthetic_id(db, "test", &["Pair"]);
    let pairs = |owner| {
        let variable = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        (0..64).fold(variable, |part, _| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: pair,
                    args: Box::new([TypeArg::Invariant(part), TypeArg::Covariant(part)]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        })
    };
    let renamed = rename_owner_type_params(db, from, to, 1, pairs(from), None);
    assert_eq!(renamed, pairs(to));
}

#[test]
fn compound_owner_substitution_rewrites_bounds() {
    let db = TestDb::new();
    let db = db.db();
    let owner = synthetic_id(db, "", &[]);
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
    let db = TestDb::new();
    let db = db.db();
    let from_owner = synthetic_id(db, "", &["From"]);
    let to_owner = synthetic_id(db, "", &["To"]);
    let other_owner = synthetic_id(db, "", &["Other"]);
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
    // Mixed occurrences of `from_owner#0` at NotNull, Nullable, and Unknown
    // alongside an untouched foreign `other_owner#0` inside one compound type.
    let from_nn = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let from_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from_owner,
            index: 0,
        },
        Nullability::Nullable,
    );
    let from_plat = Type::new(
        db,
        TypeKind::TypeParam {
            owner: from_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let to_nn = Type::new(
        db,
        TypeKind::TypeParam {
            owner: to_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let to_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: to_owner,
            index: 0,
        },
        Nullability::Nullable,
    );
    let to_plat = Type::new(
        db,
        TypeKind::TypeParam {
            owner: to_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let foreign = Type::new(
        db,
        TypeKind::TypeParam {
            owner: other_owner,
            index: 0,
        },
        Nullability::Nullable,
    );
    let mixed = applied(
        db,
        from_owner,
        vec![
            TypeArg::Invariant(from_nn),
            TypeArg::Covariant(from_null),
            TypeArg::Contravariant(from_plat),
            TypeArg::Invariant(foreign),
        ],
        Nullability::NotNull,
    );
    let expected_mixed = applied(
        db,
        from_owner,
        vec![
            TypeArg::Invariant(to_nn),
            TypeArg::Covariant(to_null),
            TypeArg::Contravariant(to_plat),
            TypeArg::Invariant(foreign),
        ],
        Nullability::NotNull,
    );
    assert_eq!(
        rename_owner_type_params(db, from_owner, to_owner, 1, mixed, None),
        expected_mixed
    );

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
    let base_and_enhanced =
        from_plat.with_warning_enhancement(db, from_nn, WarningEnhancementOrigin::JavaAnnotation);
    let expected_base_and_enhanced =
        to_plat.with_warning_enhancement(db, to_nn, WarningEnhancementOrigin::JavaAnnotation);
    assert_eq!(
        rename_owner_type_params(db, from_owner, to_owner, 1, base_and_enhanced, None),
        expected_base_and_enhanced
    );
    let concrete_base = applied(db, to_owner, vec![], Nullability::Unknown);
    let enhancement_only = concrete_base.with_warning_enhancement(
        db,
        from_null,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    );
    let expected_enhancement_only = concrete_base.with_warning_enhancement(
        db,
        to_null,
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
            lower: Some(from_plat),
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
            lower: Some(to_plat),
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
fn declaration_renaming_preserves_occurrence_nullability() {
    let db = TestDb::new();
    let db = db.db();
    let from = synthetic_id(db, "test", &["From"]);
    let to = synthetic_id(db, "test", &["To"]);
    let param =
        |owner, nullability| Type::new(db, TypeKind::TypeParam { owner, index: 0 }, nullability);
    let signature = |owner| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([
                    param(owner, Nullability::Unknown),
                    param(owner, Nullability::Nullable),
                    param(owner, Nullability::NotNull),
                ]),
                ret: Type::new(
                    db,
                    TypeKind::Array(param(owner, Nullability::Unknown)),
                    Nullability::Unknown,
                ),
                suspend: false,
            },
            Nullability::NotNull,
        )
    };
    let renamed = rename_owner_type_params(db, from, to, 1, signature(from), None);
    assert_eq!(renamed, signature(to));
    let mut owners = rustc_hash::FxHashSet::default();
    vlie_type_views::type_keys::collect_type_variable_owners(db, renamed, &mut owners);
    assert!(
        !owners.contains(&from),
        "old owner must not remain: {owners:?}"
    );
    assert!(owners.contains(&to));
    assert_eq!(
        rename_owner_type_params(db, from, to, 0, signature(from), None),
        signature(from)
    );
    assert_eq!(
        substitute_owner_type_params(
            db,
            from,
            param(from, Nullability::Unknown),
            &[param(to, Nullability::NotNull)],
            None,
        ),
        param(to, Nullability::Unknown)
    );
}
