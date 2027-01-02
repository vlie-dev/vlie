// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`BitSet`] persistence, structural equality, and bounded
//! logarithmic work measured via [`vlie_cfg_model::bitset::take_work`].

use vlie_cfg_model::BitSet;
use vlie_cfg_model::bitset::take_work;

/// Width of the smaller benchmark set (256 words, tree height 3).
const NARROW_WIDTH: usize = 1 << 14;
/// Width of the wider benchmark set (16,384 words, 64x wider, tree height 5).
const WIDE_WIDTH: usize = 1 << 20;
/// Upper bound on tree node visits for combining two height-5 clones that
/// differ in a handful of bits (far below the 16,384 words of a flat scan).
const MAX_CLONE_COMBINE_WORK: u64 = 200;

/// Build a non-uniform set of `width` bits populated across several distant
/// subtrees so interior nodes exist at every level.
fn seeded_wide_set(width: usize) -> BitSet {
    let mut set = BitSet::new_empty(width);
    for bit in [0, 7, 65, 513, 4097, width / 2, width - 1] {
        if bit < width {
            set.insert(bit);
        }
    }
    set
}

#[test]
fn sets_that_differ_in_one_bit_or_in_width_are_unequal() {
    let widths = [1usize, 63, 64, 65, 511, 512, 513, 4097];
    for width in widths {
        let mut base = BitSet::new_empty(width);
        let probes: Vec<usize> = [0, 1, 63, 64, 511, 512, 4096, width - 1]
            .into_iter()
            .filter(|&i| i < width)
            .collect();
        for &bit in probes.iter().step_by(2) {
            base.insert(bit);
        }

        // Flipping any single bit yields an unequal set; restoring makes them equal.
        for &bit in &probes {
            let mut mutated = base.clone();
            if base.contains(bit) {
                mutated.remove(bit);
            } else {
                mutated.insert(bit);
            }
            assert_ne!(
                base, mutated,
                "flipping bit {bit} at width={width} must make sets unequal"
            );
            assert!(
                !base.shares(&mutated),
                "differing sets must not share root at width={width}, bit={bit}"
            );

            if base.contains(bit) {
                mutated.insert(bit);
            } else {
                mutated.remove(bit);
            }
            assert_eq!(
                base, mutated,
                "restoring bit {bit} at width={width} must restore equality"
            );
        }

        // Different widths are never equal or shared, even with identical set bits.
        let wider_empty = BitSet::new_empty(width + 1);
        let empty = BitSet::new_empty(width);
        assert_ne!(empty, wider_empty, "empty({width}) == empty({})", width + 1);
        assert!(!empty.shares(&wider_empty));

        let mut same_bits_wider = BitSet::new_empty(width + 1);
        for bit in base.iter_set() {
            same_bits_wider.insert(bit);
        }
        assert_ne!(
            base,
            same_bits_wider,
            "sets of width {width} and {} with the same bits must differ",
            width + 1
        );
        assert!(!base.shares(&same_bits_wider));
    }
}

#[test]
fn combining_sets_cloned_from_one_another_visits_only_where_they_differ() {
    let measure_combine_work = |width: usize| -> (u64, u64) {
        let base = seeded_wide_set(width);
        let mut left = base.clone();
        let mut right = base;
        // Diverge in two isolated paths near opposite ends of the bit space.
        left.insert(19);
        left.remove(width - 1);
        right.insert(width / 2 + 13);
        right.remove(7);

        let _ = take_work();
        let mut unioned = left.clone();
        unioned.union_with(&right);
        let union_work = take_work();

        let mut intersected = left;
        intersected.intersect_with(&right);
        let intersect_work = take_work();

        // Sanity-check that the combines actually merged the divergent bits.
        assert!(unioned.contains(19));
        assert!(unioned.contains(width / 2 + 13));
        assert!(!intersected.contains(19));
        assert!(!intersected.contains(width / 2 + 13));
        assert!(intersected.contains(0));

        (union_work, intersect_work)
    };

    let (narrow_union, narrow_intersect) = measure_combine_work(NARROW_WIDTH);
    let (wide_union, wide_intersect) = measure_combine_work(WIDE_WIDTH);

    assert!(
        wide_union > 0 && wide_union <= MAX_CLONE_COMBINE_WORK,
        "height-5 union visited {wide_union} nodes (limit {MAX_CLONE_COMBINE_WORK})"
    );
    assert!(
        wide_intersect > 0 && wide_intersect <= MAX_CLONE_COMBINE_WORK,
        "height-5 intersect visited {wide_intersect} nodes (limit {MAX_CLONE_COMBINE_WORK})"
    );

    // Going from 256 words (1<<14) to 16,384 words (1<<20) is 64x wider, yet
    // adds only two tree levels, so work grows by a small additive constant.
    assert!(
        wide_union <= narrow_union + 80,
        "union work grew super-logarithmically: narrow={narrow_union}, wide={wide_union}"
    );
    assert!(
        wide_intersect <= narrow_intersect + 80,
        "intersect work grew super-logarithmically: narrow={narrow_intersect}, wide={wide_intersect}"
    );
}

#[test]
fn take_work_resets_thread_local_counter_to_zero() {
    let a = seeded_wide_set(NARROW_WIDTH);
    let b = a.clone();

    let _ = take_work();
    assert_eq!(take_work(), 0, "freshly drained counter must read zero");

    assert!(a.shares(&b));
    assert_eq!(take_work(), 1, "shares must record a single root visit");
    assert_eq!(
        take_work(),
        0,
        "second take_work must observe reset to zero"
    );
}

#[test]
fn shares_and_equality_short_circuit_on_shared_roots_and_bound_diffs() {
    let a = seeded_wide_set(WIDE_WIDTH);
    let b = a.clone();

    // `shares` always visits exactly 1 node, whether shared or distinct.
    let _ = take_work();
    assert!(a.shares(&b));
    assert_eq!(take_work(), 1);

    let mut c = a.clone();
    c.insert(1023);
    let _ = take_work();
    assert!(!a.shares(&c));
    assert_eq!(take_work(), 1);

    // `PartialEq` on shared roots stops at the Arc pointer check (1 visit).
    let _ = take_work();
    assert_eq!(a, b);
    assert_eq!(take_work(), 1);

    // `PartialEq` on clones differing in 1 bit visits only the differing path.
    let _ = take_work();
    assert_ne!(a, c);
    let diff_work = take_work();
    assert!(
        diff_work > 1 && diff_work <= 64,
        "equality on 1-bit diff at width={WIDE_WIDTH} visited {diff_work} nodes"
    );

    // `PartialEq` on mismatched widths fails before entering either tree.
    let other_width = BitSet::new_empty(WIDE_WIDTH + 1);
    let _ = take_work();
    assert_ne!(a, other_width);
    assert_eq!(take_work(), 0);
}

#[test]
fn idempotent_insert_and_remove_pay_only_lookup_path_cost() {
    // On a uniform wide set, idempotent mutation stops immediately at the root.
    let mut empty = BitSet::new_empty(WIDE_WIDTH);
    let _ = take_work();
    empty.remove(12_345);
    assert_eq!(
        take_work(),
        1,
        "removing from uniform empty should visit root only"
    );

    let mut full = BitSet::new_full(WIDE_WIDTH);
    let _ = take_work();
    full.insert(12_345);
    assert_eq!(
        take_work(),
        1,
        "inserting into uniform full should visit root only"
    );

    // Out-of-range insert/remove returns before inspecting any tree node.
    let _ = take_work();
    empty.insert(WIDE_WIDTH);
    full.remove(usize::MAX);
    assert_eq!(
        take_work(),
        0,
        "out-of-range mutations must visit zero nodes"
    );

    // On a non-uniform height-5 set, lookup visits at most `height + 1` (6)
    // nodes, whereas a real mutation also walks back down to copy the path.
    let mut set = seeded_wide_set(WIDE_WIDTH);
    let _ = take_work();
    set.insert(0);
    let idempotent_insert_work = take_work();
    assert!(
        idempotent_insert_work <= 6,
        "idempotent insert visited {idempotent_insert_work} nodes at height 5"
    );

    let _ = take_work();
    set.remove(1);
    let idempotent_remove_work = take_work();
    assert!(
        idempotent_remove_work <= 6,
        "idempotent remove visited {idempotent_remove_work} nodes at height 5"
    );

    let _ = take_work();
    set.insert(1);
    let mutating_insert_work = take_work();
    assert!(
        mutating_insert_work > idempotent_remove_work && mutating_insert_work <= 12,
        "mutating insert visited {mutating_insert_work} vs idempotent {idempotent_remove_work}"
    );
}

#[test]
fn combining_with_uniform_or_shared_sets_takes_one_visit() {
    let base = seeded_wide_set(WIDE_WIDTH);
    let empty = BitSet::new_empty(WIDE_WIDTH);
    let full = BitSet::new_full(WIDE_WIDTH);

    let cases: [(&str, BitSet, &BitSet, bool); 10] = [
        ("base | empty", base.clone(), &empty, true),
        ("base | full", base.clone(), &full, true),
        ("empty | base", empty.clone(), &base, true),
        ("full | base", full.clone(), &base, true),
        ("base | base_clone", base.clone(), &base, true),
        ("base & full", base.clone(), &full, false),
        ("base & empty", base.clone(), &empty, false),
        ("full & base", full.clone(), &base, false),
        ("empty & base", empty.clone(), &base, false),
        ("base & base_clone", base.clone(), &base, false),
    ];

    for (label, mut lhs, rhs, is_union) in cases {
        let _ = take_work();
        if is_union {
            lhs.union_with(rhs);
        } else {
            lhs.intersect_with(rhs);
        }
        assert_eq!(
            take_work(),
            1,
            "{label} at width={WIDE_WIDTH} must short-circuit in 1 visit"
        );
    }
}
