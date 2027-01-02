// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Warning enhancements: attaching, removing and applying them.

use vlie_salsa::TestDb;
use vlie_type_model::WarningEnhancementOrigin::{self, *};
use vlie_type_model::{Nullability, Type, TypeArg};

use super::{class, holders};

/// `S!`, and `S!` with the enhanced type `S?` of `origin`.
fn warned(db: &dyn vlie_salsa::Db, origin: WarningEnhancementOrigin) -> (Type<'_>, Type<'_>) {
    let base = class(db, "S", []).with_top_nullability(db, Nullability::Unknown);
    (
        base,
        base.with_warning_enhancement(db, base.or_null(db), origin),
    )
}

#[test]
fn an_enhancement_is_attached_beside_the_type_and_removed() {
    let db = TestDb::default();
    let db = db.db();
    let (base, ty) = warned(db, JavaAnnotation);
    assert_ne!(ty, base);
    assert_eq!(
        (ty.kind(db), ty.nullability(db)),
        (base.kind(db), base.nullability(db))
    );
    let enhancement = ty.warning_enhancement(db).expect("an enhancement");
    assert_eq!(
        (enhancement.ty, enhancement.origin),
        (base.or_null(db), JavaAnnotation)
    );
    assert_eq!(ty.without_warning_enhancement(db), base);
    assert_eq!(base.without_warning_enhancement(db), base);
}

#[test]
fn a_second_enhancement_replaces_the_first() {
    let db = TestDb::default();
    let db = db.db();
    let (base, ty) = warned(db, JavaAnnotation);
    let not_null = class(db, "S", []);
    let again = ty.with_warning_enhancement(db, not_null, ExplicitTypeArgument);
    assert_eq!(
        again,
        base.with_warning_enhancement(db, not_null, ExplicitTypeArgument)
    );
}

/// An enhancement that says what the type says already is none.
#[test]
fn an_enhancement_equal_to_the_type_changes_nothing() {
    let db = TestDb::default();
    let db = db.db();
    let (base, ty) = warned(db, JavaAnnotation);
    assert_eq!(
        base.with_warning_enhancement(db, base, JavaAnnotation),
        base
    );
    assert_eq!(ty.with_warning_enhancement(db, base, JavaAnnotation), ty);
}

#[test]
fn an_enhancement_is_applied_in_every_part() {
    let db = TestDb::default();
    let db = db.db();
    let (base, ty) = warned(db, JavaAnnotation);
    let plain = class(db, "Other", []);
    let applied = holders(db, base.or_null(db), plain);
    for ((place, holder), (_, expected)) in holders(db, ty, plain).into_iter().zip(applied) {
        assert!(holder.has_enhanced_for_warning(db), "{place}");
        assert_eq!(holder.enhanced_for_warning(db), expected, "{place}");
    }
    for (place, holder) in holders(db, base, plain) {
        assert_eq!(holder.enhanced_for_warning(db), holder, "{place}");
    }
}

/// An enhanced type may carry enhancements in its own arguments.
#[test]
fn an_enhancement_within_an_enhanced_type_is_applied_too() {
    let db = TestDb::default();
    let db = db.db();
    let (base, ty) = warned(db, JavaAnnotation);
    let list = |part| class(db, "List", [TypeArg::Invariant(part)]);
    let outer = list(base).with_warning_enhancement(db, list(ty).or_null(db), JavaAnnotation);
    assert_eq!(
        outer.enhanced_for_warning(db),
        list(base.or_null(db)).or_null(db)
    );
}

/// A mismatch is blamed on the one enhancement that causes it. What is
/// rebuilt around an unapplied one loses it, because only the applied type
/// is compared.
#[test]
fn only_the_enhancements_of_the_wanted_origin_are_applied() {
    let db = TestDb::default();
    let db = db.db();
    let (base, annotated) = warned(db, JavaAnnotation);
    let (_, explicit) = warned(db, ExplicitTypeArgument);
    let pair = |a, b| class(db, "Pair", [TypeArg::Invariant(a), TypeArg::Invariant(b)]);
    let both = pair(annotated, explicit);
    let enhanced = base.or_null(db);
    for (origin, expected) in [
        (JavaAnnotation, pair(enhanced, base)),
        (ExplicitTypeArgument, pair(base, enhanced)),
    ] {
        let applied = both.enhanced_for_warning_with_origin(db, origin);
        assert_eq!(applied, expected, "{origin:?}");
    }
    assert_eq!(both.enhanced_for_warning(db), pair(enhanced, enhanced));
}
