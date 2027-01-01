// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

use super::*;
use crate::type_arg::TypeArg;

/// The class `p.name`.
fn id<'db>(db: &'db dyn vlie_salsa::Db, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("p", &[name]),
    )
}

/// The bounds of a capture with no lower bound.
fn bound(index: u16, upper: Type<'_>) -> CaptureBounds<'_> {
    CaptureBounds {
        index,
        upper,
        lower: None,
    }
}

#[test]
fn placeholder_replacement_walks_an_array_but_preserves_a_capture() {
    let db = TestDb::default();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
    let param = Type::capture_self_placeholder(db, owner, 0);
    let array = |element| Type::new(db, TypeKind::Array(element), Nullability::NotNull);
    let capture = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 0,
            upper: array(param),
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(capture.captured_upper(db), Some(array(capture)));
    assert_eq!(
        capture.replace_capture_placeholders(db, owner, &|_| Some(Type::new_unit(db))),
        capture
    );
}

#[test]
fn capture_placeholders_are_replaced_at_any_depth_but_a_captures_own_stays() {
    let db = TestDb::default();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments("p", &["M"]));
    let other = TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments("p", &["N"]));
    let string = Type::new(
        db,
        TypeKind::Applied {
            base: TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments("p", &["S"])),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let ph = |index| Type::capture_self_placeholder(db, owner, index);
    let applied = |base, arg| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([arg]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let captured = |of, upper, lower| {
        Type::new(
            db,
            TypeKind::Captured {
                owner: of,
                index: 0,
                upper,
                lower,
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        )
    };
    let with = |i: u16| (i == 1).then_some(string);
    // Placeholder 1 under `? super`, in an array, and in another class's
    // capture's lower bound is replaced; placeholder 0 isn't mapped.
    let nested = applied(
        other,
        TypeArg::Contravariant(Type::new(db, TypeKind::Array(ph(1)), Nullability::NotNull)),
    );
    let expected = applied(
        other,
        TypeArg::Contravariant(Type::new(db, TypeKind::Array(string), Nullability::NotNull)),
    );
    assert_eq!(
        nested.replace_capture_placeholders(db, owner, &with),
        expected
    );
    let foreign = captured(other, ph(0), Some(ph(1)));
    assert_eq!(
        foreign.replace_capture_placeholders(db, owner, &with),
        captured(other, ph(0), Some(string))
    );
    // A capture of `owner` itself keeps its bounds as they are.
    let own = captured(owner, ph(1), None);
    assert_eq!(own.replace_capture_placeholders(db, owner, &with), own);
    // With no placeholder to replace, the type comes back as it is.
    let untouched = applied(other, TypeArg::Invariant(ph(0)));
    assert_eq!(
        untouched.replace_capture_placeholders(db, owner, &with),
        untouched
    );
}

/// The class type `base` with the arguments `args`.
fn applied_to<'db>(
    db: &'db dyn vlie_salsa::Db,
    base: TypeId<'db>,
    args: impl IntoIterator<Item = Type<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_iter().map(TypeArg::Invariant).collect(),
            outer: None,
        },
        Nullability::Unknown,
    )
}

#[test]
fn mutually_bounded_captures_read_through_each_other_as_themselves() {
    let db = TestDb::default();
    let db = db.db();
    let owner = id(db, "Show");
    let bounds = [id(db, "Shape"), id(db, "Para"), id(db, "Run")];
    // Each parameter's bound names all three, as `<S extends Shape<S, P,
    // R>, P extends Para<S, P, R>, R extends Run<S, P, R>>` declares.
    for count in 1..=bounds.len() {
        let placeholders =
            || (0..count).map(|i| Type::capture_self_placeholder(db, owner, i as u16));
        let group: Vec<CaptureBounds<'_>> = (0..count)
            .map(|i| bound(i as u16, applied_to(db, bounds[i], placeholders())))
            .collect();
        let captures = Type::capture_group(
            db,
            owner,
            CaptureSite::Receiver,
            &group,
            Nullability::Unknown,
        );
        assert_eq!(captures.len(), count);
        for (capture, base) in captures.iter().zip(bounds) {
            assert_eq!(
                capture.captured_upper(db),
                Some(applied_to(db, base, captures.iter().copied())),
                "{count} parameters"
            );
        }
    }
}

#[test]
fn a_capture_no_cycle_leads_back_to_is_put_in_the_bounds_that_name_it() {
    let db = TestDb::default();
    let db = db.db();
    let (owner, state, opts) = (id(db, "Provider"), id(db, "State"), id(db, "Opts"));
    let ph = |i| Type::capture_self_placeholder(db, owner, i);
    // `<G extends State<O, C>, O extends Opts<O, C>, C extends Opts<C>>`,
    // `C` at index 3 behind an argument that is no wildcard.
    let group = [
        bound(0, applied_to(db, state, [ph(1), ph(3)])),
        bound(1, applied_to(db, opts, [ph(1), ph(3)])),
        bound(3, applied_to(db, opts, [ph(3)])),
    ];
    let captures = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &group,
        Nullability::Unknown,
    );
    let &[g, o, c] = captures.as_slice() else {
        panic!("three captures: {captures:?}");
    };
    for capture in [g, o, c] {
        assert!(matches!(
            capture.kind(db),
            TypeKind::Captured { siblings, .. } if siblings.is_empty()
        ));
    }
    assert_eq!(g.captured_upper(db), Some(applied_to(db, state, [o, c])));
    assert_eq!(o.captured_upper(db), Some(applied_to(db, opts, [o, c])));
    assert_eq!(c.captured_upper(db), Some(applied_to(db, opts, [c])));
}

#[test]
fn mapping_the_bounds_of_a_capture_keeps_its_cycle_one_group() {
    let db = TestDb::default();
    let db = db.db();
    let (owner, shape, para) = (id(db, "Show"), id(db, "Shape"), id(db, "Para"));
    let ph = |i| Type::capture_self_placeholder(db, owner, i);
    let group = [
        bound(0, applied_to(db, shape, [ph(0), ph(1)])),
        CaptureBounds {
            lower: Some(applied_to(db, para, [])),
            ..bound(1, applied_to(db, para, [ph(0), ph(1)]))
        },
    ];
    let captures = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &group,
        Nullability::Unknown,
    );
    assert_eq!(captures[0].kind(db).capture_bounds().count(), 3);
    let stripped = captures[0].with_nullability_stripped(db);
    let upper = stripped.captured_upper(db).expect("a capture");
    let TypeKind::Applied { args, .. } = upper.kind(db) else {
        panic!("a class type: {upper:?}");
    };
    let sibling = args[1].inner().expect("the sibling");
    assert_eq!(
        sibling.captured_upper(db),
        Some(applied_to(db, para, [stripped, sibling]))
    );
}

#[test]
fn a_capture_that_is_its_own_bound_is_bounded_by_the_error_type() {
    let db = TestDb::default();
    let db = db.db();
    let (owner, run) = (id(db, "Cyclic"), id(db, "Run"));
    let ph = |i| Type::capture_self_placeholder(db, owner, i);
    let error = Type::new_error(db);
    let both = |a, b| {
        Type::new(
            db,
            TypeKind::Intersection(Box::new([a, b])),
            Nullability::Unknown,
        )
    };
    // `A extends A`; `A extends B, B extends A`; the same with a
    // wildcard's own bound met with `B`.
    for group in [
        vec![bound(0, ph(0))],
        vec![bound(0, ph(1)), bound(1, ph(0))],
        vec![
            bound(0, both(applied_to(db, run, []), ph(1))),
            bound(1, ph(0)),
        ],
    ] {
        let captures = Type::capture_group(
            db,
            owner,
            CaptureSite::Receiver,
            &group,
            Nullability::Unknown,
        );
        assert_eq!(captures.len(), group.len());
        for capture in captures {
            assert_eq!(capture.captured_upper(db), Some(error), "{group:?}");
            assert_eq!(capture.capture_upper_bound(db), error);
        }
    }
    // `C` leads into the cycle and isn't on it; `D` only names it.
    let group = [
        bound(0, ph(1)),
        bound(1, ph(0)),
        bound(2, ph(0)),
        bound(3, applied_to(db, run, [ph(0)])),
    ];
    let captures = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &group,
        Nullability::Unknown,
    );
    assert_eq!(captures[2].captured_upper(db), Some(captures[0]));
    assert_eq!(captures[2].capture_upper_bound(db), error);
    assert_eq!(
        captures[3].captured_upper(db),
        Some(applied_to(db, run, [captures[0]]))
    );
}

#[test]
fn a_chain_of_upper_bounds_that_never_ends_reads_as_the_error_type() {
    let db = TestDb::default();
    let db = db.db();
    let owner = id(db, "Cyclic");
    let capture = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 0,
            upper: Type::capture_self_placeholder(db, owner, 0),
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    assert_eq!(capture.capture_upper_bound(db), Type::new_error(db));
}

/// A bound that names a capture keeps the warnings of its other parts, as
/// one that names none does.
#[test]
fn replacing_a_placeholder_keeps_a_warning_enhancement_beside_it() {
    let db = TestDb::default();
    let db = db.db();
    let (owner, pair) = (id(db, "M"), id(db, "Pair"));
    let string = applied_to(db, id(db, "S"), []);
    let origin = crate::WarningEnhancementOrigin::JavaAnnotation;
    let placeholder = Type::capture_self_placeholder(db, owner, 0);
    let warned = |part| {
        let enhanced = applied_to(db, pair, [part]).or_null(db);
        applied_to(db, pair, [part]).with_warning_enhancement(db, enhanced, origin)
    };
    assert_eq!(
        applied_to(db, pair, [placeholder, warned(string), warned(placeholder)])
            .replace_capture_placeholders(db, owner, &|_| Some(string)),
        applied_to(db, pair, [string, warned(string), warned(string)])
    );
}

/// The group of `bounds`, and how many graph steps and bound
/// rewrites making the group took.
fn counted<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: TypeId<'db>,
    bounds: &[CaptureBounds<'db>],
) -> (Vec<Type<'db>>, usize, usize) {
    crate::graph::STEPS.set(0);
    SETTLED.set(0);
    let captures = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        bounds,
        Nullability::Unknown,
    );
    (captures, crate::graph::STEPS.get(), SETTLED.get())
}

/// Each parameter and each name in a bound is looked at a fixed number of
/// times: a class of 2,000 parameters has no 2,000 by 2,000 relation.
#[test]
fn a_capture_groups_work_grows_with_its_bounds() {
    let db = TestDb::default();
    let db = db.db();
    let (owner, run) = (id(db, "Wide"), id(db, "Run"));
    let ph = |i| Type::capture_self_placeholder(db, owner, i);
    let count = 2_000_u16;
    // `<A0 extends Run<A1>, A1 extends Run<A2>, ...>`, read from either end.
    for reversed in [false, true] {
        let mut chain: Vec<_> = (0..count)
            .map(|i| bound(i, applied_to(db, run, (i + 1 < count).then(|| ph(i + 1)))))
            .collect();
        if reversed {
            chain.reverse();
        }
        let (captures, steps, settled) = counted(db, owner, &chain);
        assert_eq!(captures.len(), chain.len());
        assert_eq!(settled, chain.len());
        // One step into and out of each parameter and one along each name,
        // in each of the two orders that are computed.
        assert!(steps <= 6 * chain.len(), "{steps} steps");
    }
    // Every bound names one shared parameter and is a wildcard's.
    let shared: Vec<_> = (0..count)
        .map(|i| CaptureBounds {
            lower: Some(applied_to(db, run, [ph(0)])),
            ..bound(i, applied_to(db, run, [ph(0), ph(0)]))
        })
        .collect();
    let (captures, steps, settled) = counted(db, owner, &shared);
    assert_eq!(
        captures[1_999].captured_upper(db),
        Some(applied_to(db, run, [captures[0], captures[0]]))
    );
    assert_eq!(settled, 2 * shared.len());
    assert!(steps <= 6 * shared.len(), "{steps} steps");
}

/// The bounds of a cycle are rewritten once for the cycle, not once for each
/// of its captures.
#[test]
fn the_bounds_of_a_cycle_are_rewritten_once() {
    let db = TestDb::default();
    let db = db.db();
    let (owner, run) = (id(db, "Round"), id(db, "Run"));
    let ph = |i| Type::capture_self_placeholder(db, owner, i);
    let count = 40_u16;
    let round: Vec<_> = (0..count)
        .map(|i| bound(i, applied_to(db, run, [ph((i + 1) % count), ph(count)])))
        .chain([bound(count, applied_to(db, run, []))])
        .collect();
    let (captures, _, settled) = counted(db, owner, &round);
    assert_eq!(settled, round.len());
    for (i, capture) in captures[..40].iter().enumerate() {
        assert_eq!(
            capture.captured_upper(db),
            Some(applied_to(db, run, [captures[(i + 1) % 40], captures[40]]))
        );
    }
}
