// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;

use vlie_type_model::TypeArg;
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, SETTLED, Type, TypeKind};

fn id<'db>(db: &'db dyn vlie_salsa::Db, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("p", &[name]),
    )
}

fn bound(index: u16, upper: Type<'_>) -> CaptureBounds<'_> {
    CaptureBounds {
        index,
        upper,
        lower: None,
    }
}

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

/// The group of `bounds`, and how many graph steps and bound
/// rewrites making the group took.
fn counted<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: TypeId<'db>,
    bounds: &[CaptureBounds<'db>],
) -> (Vec<Type<'db>>, usize, usize) {
    vlie_type_model::graph::STEPS.set(0);
    SETTLED.set(0);
    let captures = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        bounds,
        Nullability::Unknown,
    );
    (captures, vlie_type_model::graph::STEPS.get(), SETTLED.get())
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
