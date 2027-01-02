// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Types with another nullability, at the top or throughout.

use vlie_salsa::TestDb;
use vlie_type_model::Nullability::{self, *};
use vlie_type_model::{
    IntegerConstant, PrimitiveType, Type, TypeArg, TypeKind, WarningEnhancementOrigin,
};

use super::{class, holders, infer_var, not_null, param};

const ORIGIN: WarningEnhancementOrigin = WarningEnhancementOrigin::ExplicitTypeArgument;
const ALL: [Nullability; 3] = [NotNull, Nullable, Unknown];

/// The kinds that have one nullability.
fn canonical(db: &dyn vlie_salsa::Db) -> [Type<'_>; 4] {
    let constant = IntegerConstant {
        value: Some(1),
        unsigned: false,
    };
    [
        Type::new_error(db),
        Type::new_unit(db),
        Type::new_primitive(db, PrimitiveType::Char),
        not_null(db, TypeKind::IntegerLiteral(constant)),
    ]
}

#[test]
fn a_kind_with_one_nullability_keeps_it() {
    let db = TestDb::default();
    let db = db.db();
    for ty in canonical(db) {
        for nullability in ALL {
            assert_eq!(ty.with_top_nullability(db, nullability), ty);
        }
        assert_eq!(ty.or_null(db), ty);
        assert_eq!(ty.with_platform_occurrence(db), ty);
        assert_eq!(ty.with_nullability_stripped(db), ty);
    }
}

#[test]
fn the_top_changes_and_the_arguments_stay() {
    let db = TestDb::default();
    let db = db.db();
    let argument = TypeArg::Invariant(class(db, "S", []).or_null(db));
    let list = class(db, "List", [argument]);
    for from in ALL {
        for to in ALL {
            let changed = list
                .with_top_nullability(db, from)
                .with_top_nullability(db, to);
            assert_eq!(changed.nullability(db), to, "{from:?} to {to:?}");
            assert_eq!(changed.kind(db), list.kind(db));
        }
    }
    assert_eq!(list.or_null(db), list.with_top_nullability(db, Nullable));
}

/// Java ignores nullness in every part of a type (JLS 4.10), but `null`
/// stays `null` and a variable keeps what it stands for.
#[test]
fn stripping_reaches_every_part_but_null_and_variables() {
    let db = TestDb::default();
    let db = db.db();
    let plain = class(db, "S", []);
    let platform = plain.with_top_nullability(db, Unknown);
    let stripped = holders(db, platform, platform);
    for ((place, holder), (_, expected)) in holders(db, plain.or_null(db), plain)
        .into_iter()
        .zip(stripped)
    {
        assert_eq!(
            holder.with_nullability_stripped(db),
            expected.with_top_nullability(db, Unknown),
            "{place}"
        );
    }
    for kept in [
        Type::null_type(db),
        Type::new_never(db, NotNull),
        infer_var(db),
        infer_var(db).or_null(db),
    ] {
        assert_eq!(kept.with_nullability_stripped(db), kept);
        let list = class(db, "List", [TypeArg::Invariant(kept)]);
        assert_eq!(
            list.with_nullability_stripped(db),
            list.with_top_nullability(db, Unknown)
        );
    }
    // A type parameter is no inference variable.
    let parameter = param(db, 0).with_nullability_stripped(db);
    assert_eq!(parameter.nullability(db), Unknown);
}

#[test]
fn stripping_removes_warning_enhancements() {
    let db = TestDb::default();
    let db = db.db();
    let plain = class(db, "S", []);
    let platform = plain.with_top_nullability(db, Unknown);
    let warned = platform.with_warning_enhancement(db, plain, ORIGIN);
    assert_eq!(warned.with_nullability_stripped(db), platform);
    let list = class(db, "List", [TypeArg::Invariant(warned)]);
    assert!(
        !list
            .with_nullability_stripped(db)
            .has_enhanced_for_warning(db)
    );
}

/// Narrowing a value narrows what is known of it in `warn` mode as well.
#[test]
fn an_enhancement_follows_the_top_and_goes_when_it_says_no_more() {
    let db = TestDb::default();
    let db = db.db();
    let platform = class(db, "S", []).with_top_nullability(db, Unknown);
    let read_only = class(db, "ReadOnly", []);
    let warned = platform.with_warning_enhancement(db, read_only.or_null(db), ORIGIN);
    for nullability in ALL {
        let expected = platform
            .with_top_nullability(db, nullability)
            .with_warning_enhancement(db, read_only.with_top_nullability(db, nullability), ORIGIN);
        assert_eq!(warned.with_top_nullability(db, nullability), expected);
    }
    let only_nullness = platform.with_warning_enhancement(db, platform.or_null(db), ORIGIN);
    let narrowed = only_nullness.with_top_nullability(db, NotNull);
    assert_eq!(narrowed, class(db, "S", []));
    assert!(narrowed.warning_enhancement(db).is_none());
}

/// Unlike narrowing, a platform occurrence says nothing about the enhanced
/// type, which stays.
#[test]
fn a_platform_occurrence_leaves_the_enhanced_type_alone() {
    let db = TestDb::default();
    let db = db.db();
    let plain = class(db, "S", []);
    let platform = plain.with_top_nullability(db, Unknown);
    for ty in [plain, plain.or_null(db), platform] {
        assert_eq!(ty.with_platform_occurrence(db), platform);
    }
    let warned = plain.with_warning_enhancement(db, plain.or_null(db), ORIGIN);
    let occurrence = warned.with_platform_occurrence(db);
    assert_eq!(occurrence.nullability(db), Unknown);
    let enhancement = occurrence.warning_enhancement(db).expect("an enhancement");
    assert_eq!(
        (enhancement.ty, enhancement.origin),
        (plain.or_null(db), ORIGIN)
    );
    assert_eq!(occurrence.with_platform_occurrence(db), occurrence);
    let variable = infer_var(db).with_platform_occurrence(db);
    assert_eq!(variable.nullability(db), Unknown);
}

#[test]
fn null_has_a_type_in_each_language() {
    let db = TestDb::default();
    let db = db.db();
    for (ty, nullability) in [
        (Type::null_type(db), Nullable),
        (Type::java_null_type(db), Unknown),
        (Type::new_never(db, NotNull), NotNull),
    ] {
        assert_eq!(*ty.kind(db), TypeKind::Never);
        assert_eq!(ty.nullability(db), nullability);
    }
}
