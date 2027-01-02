// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds a capture stores, and the placeholders in them.

use vlie_salsa::{TestDb, TypeId};
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeArg, TypeKind};

use super::{captured, class, class_id, not_null, param};

/// `<A extends Run<A, B>, B super L extends Run<A, B>>`, captured.
fn cycle<'db>(db: &'db dyn vlie_salsa::Db, owner: TypeId<'db>, lower: Type<'db>) -> [Type<'db>; 2] {
    let placeholder = |i| TypeArg::Invariant(Type::capture_self_placeholder(db, owner, i));
    let upper = class(db, "Run", [placeholder(0), placeholder(1)]);
    let bounds = [(0, None), (1, Some(lower))].map(|(index, lower)| CaptureBounds {
        index,
        upper,
        lower,
    });
    let site = CaptureSite::Receiver;
    let captures = Type::capture_group(db, owner, site, &bounds, Nullability::NotNull);
    captures.try_into().expect("two captures")
}

#[test]
fn a_placeholder_is_told_from_the_parameter_of_its_index() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    for index in [0, 1, 0x7FFF] {
        let placeholder = Type::capture_self_placeholder(db, owner, index);
        let TypeKind::TypeParam { index: tagged, .. } = *placeholder.kind(db) else {
            panic!("a type parameter: {placeholder:?}");
        };
        assert_eq!(Type::decode_capture_placeholder(tagged), Some(index));
        assert_eq!(Type::decode_capture_placeholder(index), None);
        assert!(placeholder.is_capture_placeholder_of(db, owner));
        let other = class_id(db, "p", "Other");
        assert!(!placeholder.is_capture_placeholder_of(db, other));
        assert!(!param(db, index).is_capture_placeholder_of(db, owner));
    }
    assert!(!class(db, "S", []).is_capture_placeholder_of(db, owner));
}

/// `M<? extends K>` inside `M<K>` names `K` itself, which a replacement
/// leaves alone.
#[test]
fn a_replacement_leaves_the_real_parameter_alone() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let string = class(db, "S", []);
    let run = |part| {
        class(
            db,
            "Run",
            [TypeArg::Invariant(param(db, 0)), TypeArg::Invariant(part)],
        )
    };
    let placeholder = Type::capture_self_placeholder(db, owner, 0);
    assert_eq!(
        run(placeholder).replace_capture_placeholders(db, owner, &|_| Some(string)),
        run(string)
    );
    let other = class_id(db, "p", "Other");
    assert_eq!(
        run(placeholder).replace_capture_placeholders(db, other, &|_| Some(string)),
        run(placeholder)
    );
}

#[test]
fn only_a_capture_has_bounds() {
    let db = TestDb::default();
    let db = db.db();
    let string = class(db, "S", []);
    for ty in [
        string,
        param(db, 0),
        not_null(db, TypeKind::Intersection(Box::new([string, string]))),
    ] {
        assert_eq!(ty.captured_upper(db), None);
        assert_eq!(ty.capture_upper_bound(db), ty);
        assert_eq!(ty.kind(db).capture_bounds().count(), 0);
        let mapped = ty.kind(db).map_capture_bounds(|_| panic!("no bound"));
        assert_eq!(mapped, *ty.kind(db));
        let replaced = ty.kind(db).replace_capture_bounds(|_| panic!("no bound"));
        assert_eq!(replaced, *ty.kind(db));
    }
}

/// The bounds come with the capture's own first, then its siblings'.
#[test]
fn the_bounds_of_a_cycle_are_listed_and_replaced_by_index() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let lower = class(db, "Lower", []);
    let [a, b] = cycle(db, owner, lower);
    let bounds = |ty: Type<'_>| ty.kind(db).capture_bounds().collect::<Vec<_>>().len();
    assert_eq!((bounds(a), bounds(b)), (3, 3));
    assert_eq!(b.kind(db).capture_bounds().nth(1), Some(lower));
    assert_eq!(a.kind(db).capture_bounds().nth(2), Some(lower));

    let mut seen = Vec::new();
    let string = class(db, "S", []);
    let replaced = b.kind(db).replace_capture_bounds(|bounds| {
        seen.push(bounds.index);
        CaptureBounds {
            upper: string,
            ..bounds
        }
    });
    assert_eq!(seen, [1, 0]);
    let listed: Vec<_> = replaced.capture_bounds().collect();
    assert_eq!(listed, [string, lower, string]);
    let mapped: Vec<_> = b
        .kind(db)
        .map_capture_bounds(|_| string)
        .capture_bounds()
        .collect();
    assert_eq!(mapped, [string; 3]);
}

#[test]
fn a_capture_of_a_capture_has_the_bound_at_the_end_of_the_chain() {
    let db = TestDb::default();
    let db = db.db();
    let string = class(db, "S", []);
    let chain = (0..4).fold(string, |bound, i| {
        captured(db, CaptureSite::Argument(i), bound, None)
    });
    assert_eq!(chain.capture_upper_bound(db), string);
    // The capture's own nullability isn't that of its bound.
    assert_eq!(chain.or_null(db).capture_upper_bound(db), string);
}

/// Every capture of a group has the nullability asked for, wherever it
/// stands, and the site of its conversion.
#[test]
fn the_captures_of_a_group_share_site_and_nullability() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let placeholder = |i| TypeArg::Invariant(Type::capture_self_placeholder(db, owner, i));
    let bounds = [
        CaptureBounds {
            index: 0,
            upper: class(db, "Run", [placeholder(1)]),
            lower: None,
        },
        CaptureBounds {
            index: 1,
            upper: class(db, "S", []),
            lower: None,
        },
    ];
    let site = CaptureSite::Argument(3);
    let of = |nullability| Type::capture_group(db, owner, site, &bounds, nullability);
    let captures = of(Nullability::Nullable);
    for capture in &captures {
        assert_eq!(capture.nullability(db), Nullability::Nullable);
        assert!(matches!(capture.kind(db), TypeKind::Captured { site: s, .. } if *s == site));
    }
    assert_eq!(
        captures[0].captured_upper(db),
        Some(class(db, "Run", [TypeArg::Invariant(captures[1])]))
    );
    assert_ne!(of(Nullability::NotNull)[1], captures[1]);
    let none = Type::capture_group(db, owner, site, &[], Nullability::NotNull);
    assert!(none.is_empty());
}

/// A capture names its group through its lower bound as well.
#[test]
fn a_lower_bound_that_names_a_capture_is_filled_in() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let string = class(db, "S", []);
    let bounds = [
        CaptureBounds {
            index: 0,
            upper: string,
            lower: Some(Type::capture_self_placeholder(db, owner, 1)),
        },
        CaptureBounds {
            index: 1,
            upper: string,
            lower: None,
        },
    ];
    let site = CaptureSite::Receiver;
    let captures = Type::capture_group(db, owner, site, &bounds, Nullability::NotNull);
    let lower = captures[0].kind(db).capture_bounds().nth(1);
    assert_eq!(lower, Some(captures[1]));
}

/// A bound that names a parameter the conversion doesn't capture keeps the
/// placeholder.
#[test]
fn a_placeholder_without_a_capture_stays() {
    let db = TestDb::default();
    let db = db.db();
    let owner = class_id(db, "p", "Owner");
    let missing = Type::capture_self_placeholder(db, owner, 7);
    for upper in [missing, class(db, "Run", [TypeArg::Invariant(missing)])] {
        let bounds = [CaptureBounds {
            index: 0,
            upper,
            lower: None,
        }];
        let site = CaptureSite::Receiver;
        let captures = Type::capture_group(db, owner, site, &bounds, Nullability::NotNull);
        assert_eq!(captures[0].captured_upper(db), Some(upper));
    }
}

#[test]
fn a_shared_capture_placeholder_is_replaced_once_per_walk() {
    use std::cell::Cell;

    let fixture = TestDb::default();
    let db = fixture.db();
    let owner = class_id(db, "p", "Owner");
    let string = class(db, "S", []);
    let placeholder = Type::capture_self_placeholder(db, owner, 0);
    let pair = |part| {
        class(
            db,
            "Pair",
            [TypeArg::Invariant(part), TypeArg::Invariant(part)],
        )
    };
    let mut input = placeholder;
    let mut expected = string;
    for _ in 0..24 {
        input = pair(input);
        expected = pair(expected);
    }
    let reads = Cell::new(0);
    let result = input.replace_capture_placeholders(db, owner, &|index| {
        assert_eq!(index, 0);
        reads.set(reads.get() + 1);
        Some(string)
    });
    assert_eq!(result, expected);
    assert_eq!(
        reads.get(),
        2,
        "one search and one rewrite of the shared leaf"
    );
}

#[test]
fn each_capture_in_a_group_passes_its_bounds_to_the_rewrite_once() {
    let fixture = TestDb::default();
    let db = fixture.db();
    let owner = class_id(db, "p", "Owner");
    let string = class(db, "S", []);
    let captures = cycle(db, owner, string);
    for captured in captures {
        let kind = captured.kind(db);
        let mut positions = Vec::new();
        let unchanged = kind.replace_capture_bounds(|bound| {
            positions.push(bound.index);
            bound
        });
        assert_eq!(&unchanged, kind);
        positions.sort_unstable();
        assert_eq!(positions, [0, 1]);
        let mut reads = 0;
        let unchanged = kind.map_capture_bounds(|bound| {
            reads += 1;
            bound
        });
        assert_eq!(&unchanged, kind);
        assert_eq!(reads, 3, "two upper bounds and one lower bound");
    }
}
