// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The work that making a group of captures takes. A binary of its own,
//! because it installs an allocator that counts.

use vlie_test_support as _;

use vlie_test_support::allocations::{CountingAllocator, allocations_in};

use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

use vlie_type_model::TypeArg;
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeKind};

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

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

/// The group of `bounds`, and how often making it allocated.
fn counted<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: TypeId<'db>,
    bounds: &[CaptureBounds<'db>],
) -> (Vec<Type<'db>>, usize) {
    allocations_in(|| {
        Type::capture_group(
            db,
            owner,
            CaptureSite::Receiver,
            bounds,
            Nullability::Unknown,
        )
    })
}

/// Asserts that `work` of twice the size is about twice the work. Work in
/// the square of the size is four times as much.
#[track_caller]
fn assert_grows_with_its_input(size: u16, work: impl Fn(u16) -> usize) {
    let (once, twice) = (work(size), work(2 * size));
    assert!(once >= usize::from(size), "{once} allocations for {size}");
    assert!(
        twice * 2 <= once * 5,
        "{once} allocations for {size}, {twice} for twice as many"
    );
}

/// `<A0 extends Run<A1>, A1 extends Run<A2>, ...>`, read from either end.
#[test]
fn a_chain_of_captures_allocates_proportionally() {
    for reversed in [false, true] {
        assert_grows_with_its_input(1_000, |count| {
            let db = TestDb::default();
            let db = db.db();
            let (owner, run) = (id(db, "Wide"), id(db, "Run"));
            let next =
                |i| (i + 1 < count).then(|| Type::capture_self_placeholder(db, owner, i + 1));
            let mut chain: Vec<_> = (0..count)
                .map(|i| bound(i, applied_to(db, run, next(i))))
                .collect();
            if reversed {
                chain.reverse();
            }
            let (captures, work) = counted(db, owner, &chain);
            assert_eq!(captures.len(), chain.len());
            work
        });
    }
}

/// Every bound names one shared parameter and is a wildcard's.
#[test]
fn bounds_that_share_a_capture_allocate_proportionally() {
    assert_grows_with_its_input(1_000, |count| {
        let db = TestDb::default();
        let db = db.db();
        let (owner, run) = (id(db, "Wide"), id(db, "Run"));
        let first = Type::capture_self_placeholder(db, owner, 0);
        let shared: Vec<_> = (0..count)
            .map(|i| CaptureBounds {
                lower: Some(applied_to(db, run, [first])),
                ..bound(i, applied_to(db, run, [first, first]))
            })
            .collect();
        let (captures, work) = counted(db, owner, &shared);
        assert_eq!(
            captures[shared.len() - 1].captured_upper(db),
            Some(applied_to(db, run, [captures[0], captures[0]]))
        );
        work
    });
}

/// Capture construction with a shared external bound has approximately
/// linear allocation growth.
#[test]
fn a_cycle_with_a_shared_bound_allocates_proportionally() {
    assert_grows_with_its_input(40, |count| {
        let db = TestDb::default();
        let db = db.db();
        let (owner, run) = (id(db, "Round"), id(db, "Run"));
        let ph = |i| Type::capture_self_placeholder(db, owner, i);
        let round: Vec<_> = (0..count)
            .map(|i| bound(i, applied_to(db, run, [ph((i + 1) % count), ph(count)])))
            .chain([bound(count, applied_to(db, run, []))])
            .collect();
        let (captures, work) = counted(db, owner, &round);
        let count = usize::from(count);
        for (i, capture) in captures[..count].iter().enumerate() {
            let named = [captures[(i + 1) % count], captures[count]];
            assert_eq!(capture.captured_upper(db), Some(applied_to(db, run, named)));
        }
        work
    });
}
