// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and property tests for [`BitSet`]: functional equivalence against a
//! reference model, structural sharing on no-ops and merges, canonicalization
//! across every tree height, out-of-range totality, mismatched widths,
//! iteration order, and formatting.

use vlie_cfg_model::BitSet;

/// Deterministic splitmix64 generator so every randomized property test is
/// completely reproducible across runs and platforms.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, upper: usize) -> usize {
        if upper == 0 {
            return 0;
        }
        (self.next_u64() as usize) % upper
    }
}

/// Build a [`BitSet`] of `width` bits containing every index in `bits`.
fn from_bits(width: usize, bits: impl IntoIterator<Item = usize>) -> BitSet {
    let mut set = BitSet::new_empty(width);
    for bit in bits {
        set.insert(bit);
    }
    set
}

/// Representative boundary bit indices for a given `width`, spanning word
/// (64), level-1 (512), level-2 (4096), and level-3 (32768) boundaries.
fn sample_indices(width: usize) -> Vec<usize> {
    if width == 0 {
        return Vec::new();
    }
    let candidates = [
        0,
        1,
        2,
        31,
        62,
        63,
        64,
        65,
        127,
        128,
        255,
        510,
        511,
        512,
        513,
        1024,
        4095,
        4096,
        4097,
        8192,
        32_767,
        32_768,
        32_769,
        width / 3,
        width / 2,
        width.saturating_sub(2),
        width - 1,
    ];
    let mut out: Vec<usize> = candidates.into_iter().filter(|&i| i < width).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Verify that `set` agrees with the boolean reference slice on every index
/// and on `iter_set`.
fn assert_matches_reference(set: &BitSet, reference: &[bool], context: &str) {
    let expected: Vec<usize> = reference
        .iter()
        .enumerate()
        .filter_map(|(i, &present)| present.then_some(i))
        .collect();
    let actual: Vec<usize> = set.iter_set().collect();
    assert_eq!(actual, expected, "iter_set mismatch: {context}");
    for (i, &present) in reference.iter().enumerate() {
        assert_eq!(
            set.contains(i),
            present,
            "contains({i}) mismatch: {context}"
        );
    }
    assert!(
        !set.contains(reference.len()),
        "contains(len) must be false: {context}"
    );
}

#[test]
fn an_operation_that_changes_nothing_keeps_what_is_shared() {
    let widths = [
        0, 1, 63, 64, 65, 511, 512, 513, 4095, 4096, 4097, 32_767, 32_768, 32_769, 33_000, 40_000,
    ];
    for width in widths {
        let indices = sample_indices(width);
        let mut base = BitSet::new_empty(width);
        for (pos, &idx) in indices.iter().enumerate() {
            if pos.is_multiple_of(2) {
                base.insert(idx);
            }
        }

        // Idempotent insert and remove on existing bits preserve root sharing.
        let snapshot = base.clone();
        for (pos, &idx) in indices.iter().enumerate() {
            if pos.is_multiple_of(2) {
                base.insert(idx);
                assert!(
                    base.shares(&snapshot),
                    "idempotent insert({idx}) broke sharing at width={width}"
                );
            } else {
                base.remove(idx);
                assert!(
                    base.shares(&snapshot),
                    "idempotent remove({idx}) broke sharing at width={width}"
                );
            }
        }

        // Union with empty, self, or a strict subset keeps `base`'s root.
        let empty = BitSet::new_empty(width);
        let full = BitSet::new_full(width);
        base.union_with(&empty);
        assert!(
            base.shares(&snapshot),
            "union_with(empty) broke sharing at width={width}"
        );
        base.union_with(&snapshot);
        assert!(
            base.shares(&snapshot),
            "union_with(clone) broke sharing at width={width}"
        );

        let mut subset = BitSet::new_empty(width);
        for (pos, &idx) in indices.iter().enumerate() {
            if pos.is_multiple_of(4) {
                subset.insert(idx);
            }
        }
        base.union_with(&subset);
        assert!(
            base.shares(&snapshot),
            "union_with(subset) broke sharing at width={width}"
        );

        // Intersect with full, self, or a strict superset keeps `base`'s root.
        base.intersect_with(&full);
        assert!(
            base.shares(&snapshot),
            "intersect_with(full) broke sharing at width={width}"
        );
        base.intersect_with(&snapshot);
        assert!(
            base.shares(&snapshot),
            "intersect_with(clone) broke sharing at width={width}"
        );

        let mut superset = BitSet::new_empty(width);
        for &idx in &indices {
            superset.insert(idx);
        }
        base.intersect_with(&superset);
        assert!(
            base.shares(&snapshot),
            "intersect_with(superset) broke sharing at width={width}"
        );
    }
}

#[test]
fn a_set_holds_the_bits_a_reference_set_holds_through_every_operation() {
    let widths = [
        0, 1, 7, 63, 64, 65, 128, 511, 512, 513, 4095, 4096, 4097, 32_767, 32_768, 32_769, 33_000,
    ];
    let mut rng = Rng::new(0x5eed_cafe_1234_5678);

    for width in widths {
        let mut pool: Vec<(BitSet, Vec<bool>)> = vec![
            (BitSet::new_empty(width), vec![false; width]),
            (BitSet::new_full(width), vec![true; width]),
            (BitSet::new_empty(width), vec![false; width]),
            (BitSet::new_full(width), vec![true; width]),
        ];

        let steps = if width > 4097 { 24 } else { 80 };
        for step in 0..steps {
            let slot = rng.next_usize(pool.len());
            let op = rng.next_usize(7);
            match op {
                0 => {
                    let idx = rng.next_usize(width);
                    pool[slot].0.insert(idx);
                    if idx < width {
                        pool[slot].1[idx] = true;
                    }
                }
                1 => {
                    let idx = rng.next_usize(width);
                    pool[slot].0.remove(idx);
                    if idx < width {
                        pool[slot].1[idx] = false;
                    }
                }
                2 => {
                    let other = rng.next_usize(pool.len());
                    let rhs_set = pool[other].0.clone();
                    let rhs_ref = pool[other].1.clone();
                    pool[slot].0.union_with(&rhs_set);
                    for (dst, src) in pool[slot].1.iter_mut().zip(rhs_ref.iter()) {
                        *dst |= *src;
                    }
                }
                3 => {
                    let other = rng.next_usize(pool.len());
                    let rhs_set = pool[other].0.clone();
                    let rhs_ref = pool[other].1.clone();
                    pool[slot].0.intersect_with(&rhs_set);
                    for (dst, src) in pool[slot].1.iter_mut().zip(rhs_ref.iter()) {
                        *dst &= *src;
                    }
                }
                4 => {
                    let other = rng.next_usize(pool.len());
                    pool[slot] = pool[other].clone();
                }
                5 if width > 0 => {
                    // Dense contiguous toggle across a boundary or random slice.
                    let start = rng.next_usize(width);
                    let len = (rng.next_usize(256) + 1).min(width - start);
                    let set_val = rng.next_usize(2) == 0;
                    for idx in start..start + len {
                        if set_val {
                            pool[slot].0.insert(idx);
                        } else {
                            pool[slot].0.remove(idx);
                        }
                        pool[slot].1[idx] = set_val;
                    }
                }
                _ => {
                    // Out-of-range insert/remove must leave state identical.
                    let oob = width + rng.next_usize(128);
                    pool[slot].0.insert(oob);
                    pool[slot].0.remove(oob);
                }
            }

            let context = format!("width={width}, step={step}, op={op}, slot={slot}");
            assert_matches_reference(&pool[slot].0, &pool[slot].1, &context);
        }

        // Pairwise equality agrees with the reference vectors.
        for (i, lhs) in pool.iter().enumerate() {
            for (j, rhs) in pool.iter().enumerate() {
                assert_eq!(
                    lhs.0 == rhs.0,
                    lhs.1 == rhs.1,
                    "PartialEq disagreement at width={width}, i={i}, j={j}"
                );
            }
        }
    }
}

#[test]
fn sets_of_the_same_bits_are_equal_however_they_were_built() {
    let widths = [
        0, 1, 63, 64, 65, 511, 512, 513, 4095, 4096, 4097, 32_767, 32_768, 32_769, 33_000,
    ];
    for width in widths {
        let indices = sample_indices(width);
        let chosen: Vec<usize> = indices
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(pos, bit)| pos.is_multiple_of(2).then_some(bit))
            .collect();

        let asc = from_bits(width, chosen.iter().copied());
        let desc = from_bits(width, chosen.iter().copied().rev());

        let mut left_half = BitSet::new_empty(width);
        let mut right_half = BitSet::new_empty(width);
        for (pos, &bit) in chosen.iter().enumerate() {
            if pos.is_multiple_of(2) {
                left_half.insert(bit);
            } else {
                right_half.insert(bit);
            }
        }
        let mut via_union = left_half;
        via_union.union_with(&right_half);

        let mut sup_a = asc.clone();
        let mut sup_b = asc.clone();
        for (pos, &bit) in indices.iter().enumerate() {
            if !pos.is_multiple_of(2) {
                if pos % 4 == 1 {
                    sup_a.insert(bit);
                } else {
                    sup_b.insert(bit);
                }
            }
        }
        let mut via_intersect = sup_a;
        via_intersect.intersect_with(&sup_b);

        let mut from_full = BitSet::new_full(width);
        for i in 0..width {
            if chosen.binary_search(&i).is_err() {
                from_full.remove(i);
            }
        }
        let variants = [
            ("asc", asc),
            ("desc", desc),
            ("union", via_union),
            ("intersect", via_intersect),
            ("from_full", from_full),
        ];

        for (lhs_name, lhs) in &variants {
            let bits: Vec<usize> = lhs.iter_set().collect();
            assert_eq!(
                bits, chosen,
                "iter_set mismatch for {lhs_name} at width={width}"
            );
            for (rhs_name, rhs) in &variants {
                assert_eq!(lhs, rhs, "{lhs_name} != {rhs_name} at width={width}");
            }
        }
    }
}

#[test]
fn a_set_with_no_bits_is_the_same_empty_or_full() {
    let mut empty = BitSet::new_empty(0);
    let mut full = BitSet::new_full(0);

    assert_eq!(empty, full);
    assert!(empty.shares(&full));
    assert_eq!(empty.iter_set().count(), 0);
    assert!(!empty.contains(0));
    assert!(!full.contains(0));

    empty.insert(0);
    empty.remove(0);
    full.insert(0);
    full.remove(0);
    assert_eq!(empty, full);
    assert!(empty.shares(&full));

    empty.union_with(&full);
    full.intersect_with(&empty);
    assert_eq!(empty, BitSet::new_empty(0));
    assert_eq!(full, BitSet::new_full(0));
    assert!(empty.shares(&full));
}

#[test]
fn out_of_range_queries_and_mutations_are_total_noops_preserving_sharing() {
    let widths = [
        0usize, 1, 63, 64, 65, 511, 512, 513, 4095, 4096, 4097, 32_767, 32_768, 32_769, 33_000,
    ];
    for width in widths {
        let oob_indices = [
            width,
            width.saturating_add(1),
            width.saturating_add(64),
            width.saturating_add(4096),
            usize::MAX,
        ];

        let mut full = BitSet::new_full(width);
        let full_snap = full.clone();
        for oob in oob_indices {
            assert!(
                !full.contains(oob),
                "full set of width={width} must not contain oob={oob}"
            );
            full.insert(oob);
            assert!(
                full.shares(&full_snap),
                "oob insert({oob}) on full width={width} disturbed sharing"
            );
            full.remove(oob);
            assert!(
                full.shares(&full_snap),
                "oob remove({oob}) on full width={width} disturbed sharing"
            );
        }
        assert_eq!(full.iter_set().count(), width);

        let present = sample_indices(width);
        let mut sparse = from_bits(width, present.iter().copied());
        let sparse_snap = sparse.clone();
        for oob in oob_indices {
            assert!(
                !sparse.contains(oob),
                "sparse set of width={width} must not contain oob={oob}"
            );
            sparse.insert(oob);
            assert!(
                sparse.shares(&sparse_snap),
                "oob insert({oob}) on sparse width={width} disturbed sharing"
            );
            sparse.remove(oob);
            assert!(
                sparse.shares(&sparse_snap),
                "oob remove({oob}) on sparse width={width} disturbed sharing"
            );
        }
        assert_eq!(sparse.iter_set().collect::<Vec<_>>(), present);
    }
}

#[test]
fn mismatched_width_union_and_intersect_operate_over_receiver_width() {
    let pairs = [
        (0usize, 1usize),
        (0, 65),
        (1, 0),
        (65, 0),
        (13, 77),
        (77, 13),
        (63, 65),
        (65, 63),
        (70, 600),
        (600, 70),
        (70, 5000),
        (5000, 70),
        (4095, 4097),
        (4097, 4095),
        (32_767, 32_769),
        (32_769, 32_767),
        (70, 33_000),
        (33_000, 70),
    ];

    for (lhs_width, rhs_width) in pairs {
        let lhs_bits: Vec<usize> = sample_indices(lhs_width)
            .into_iter()
            .enumerate()
            .filter_map(|(i, b)| i.is_multiple_of(2).then_some(b))
            .collect();
        let rhs_bits: Vec<usize> = sample_indices(rhs_width)
            .into_iter()
            .enumerate()
            .filter_map(|(i, b)| (!i.is_multiple_of(3)).then_some(b))
            .collect();

        let rhs = from_bits(rhs_width, rhs_bits.iter().copied());

        // Union: keep receiver's width, include lhs bits and rhs bits `< lhs_width`.
        let mut unioned = from_bits(lhs_width, lhs_bits.iter().copied());
        unioned.union_with(&rhs);
        let mut expected_union: Vec<usize> = lhs_bits
            .iter()
            .copied()
            .chain(rhs_bits.iter().copied().filter(|&b| b < lhs_width))
            .collect();
        expected_union.sort_unstable();
        expected_union.dedup();
        assert_eq!(
            unioned.iter_set().collect::<Vec<_>>(),
            expected_union,
            "mismatched union failed for ({lhs_width}, {rhs_width})"
        );
        assert_eq!(
            unioned,
            from_bits(lhs_width, expected_union.iter().copied()),
            "mismatched union changed width for ({lhs_width}, {rhs_width})"
        );

        // Intersect: clear any receiver bit absent from rhs (including `>= rhs_width`).
        let mut intersected = from_bits(lhs_width, lhs_bits.iter().copied());
        intersected.intersect_with(&rhs);
        let expected_intersect: Vec<usize> = lhs_bits
            .iter()
            .copied()
            .filter(|b| rhs_bits.binary_search(b).is_ok())
            .collect();
        assert_eq!(
            intersected.iter_set().collect::<Vec<_>>(),
            expected_intersect,
            "mismatched intersect failed for ({lhs_width}, {rhs_width})"
        );
        assert_eq!(
            intersected,
            from_bits(lhs_width, expected_intersect.iter().copied()),
            "mismatched intersect changed width for ({lhs_width}, {rhs_width})"
        );
    }

    // Intersecting a full non-zero set with a zero-width set produces an empty
    // set of the receiver's width, not width 0.
    let mut full = BitSet::new_full(100);
    full.intersect_with(&BitSet::new_empty(0));
    assert_eq!(full, BitSet::new_empty(100));
    assert_ne!(full, BitSet::new_empty(0));
}

#[test]
fn filling_or_clearing_every_bit_canonicalizes_at_every_tree_height() {
    // Heights 0 (1..=64), 1 (65..=512), 2 (513..=4096), 3 (4097..=32768), and
    // 4 (32769..=262144), including every neighboring width around powers of 8.
    let exhaustive_widths = [
        1, 17, 63, 64, 65, 130, 511, 512, 513, 1000, 4095, 4096, 4097, 5000, 32_767, 32_768,
        32_769, 33_000,
    ];
    for width in exhaustive_widths {
        let mut set = BitSet::new_empty(width);
        let full = BitSet::new_full(width);
        let empty = BitSet::new_empty(width);

        for i in 0..width {
            set.insert(i);
        }
        assert_eq!(set, full, "filled set != new_full at width={width}");
        assert!(
            set.shares(&full),
            "filled set did not canonicalize to Uniform(true) at width={width}"
        );

        for i in (0..width).rev() {
            set.remove(i);
        }
        assert_eq!(set, empty, "cleared set != new_empty at width={width}");
        assert!(
            set.shares(&empty),
            "cleared set did not canonicalize to Uniform(false) at width={width}"
        );
    }

    // Sparse height-4 poke-and-restore across distinct top-level children and
    // the partial tail word also collapses back to Uniform.
    for width in [32_769usize, 33_000] {
        let probe = [0, 63, 64, 512, 4096, 32_767, 32_768, width - 1];
        let full = BitSet::new_full(width);
        let mut from_full = full.clone();
        for &idx in &probe {
            from_full.remove(idx);
        }
        assert!(!from_full.shares(&full));
        for &idx in &probe {
            from_full.insert(idx);
        }
        assert!(
            from_full == full && from_full.shares(&full),
            "height-4 full width={width}"
        );

        let empty = BitSet::new_empty(width);
        let mut from_empty = empty.clone();
        for &idx in &probe {
            from_empty.insert(idx);
        }
        assert!(!from_empty.shares(&empty));
        for &idx in &probe {
            from_empty.remove(idx);
        }
        assert!(
            from_empty == empty && from_empty.shares(&empty),
            "height-4 empty width={width}"
        );
    }
}

#[test]
fn combine_identities_absorbing_elements_and_operand_sharing() {
    let widths = [
        1, 63, 64, 65, 511, 512, 513, 4095, 4096, 4097, 32_767, 32_768, 32_769, 33_000,
    ];
    for width in widths {
        let empty = BitSet::new_empty(width);
        let full = BitSet::new_full(width);
        let mut a = BitSet::new_empty(width);
        a.insert(0);
        if width > 1 {
            a.insert(width - 1);
        }

        // Union identity (empty) and absorbing element (full).
        let mut lhs = a.clone();
        lhs.union_with(&empty);
        assert!(lhs.shares(&a), "a | empty must keep a at width={width}");

        let mut lhs = empty.clone();
        lhs.union_with(&a);
        assert!(lhs.shares(&a), "empty | a must share a at width={width}");

        let mut lhs = a.clone();
        lhs.union_with(&full);
        assert!(
            lhs.shares(&full),
            "a | full must share full at width={width}"
        );

        let mut lhs = full.clone();
        lhs.union_with(&a);
        assert!(
            lhs.shares(&full),
            "full | a must keep full at width={width}"
        );

        // Intersect identity (full) and absorbing element (empty).
        let mut lhs = a.clone();
        lhs.intersect_with(&full);
        assert!(lhs.shares(&a), "a & full must keep a at width={width}");

        let mut lhs = full.clone();
        lhs.intersect_with(&a);
        assert!(lhs.shares(&a), "full & a must share a at width={width}");

        let mut lhs = a.clone();
        lhs.intersect_with(&empty);
        assert!(
            lhs.shares(&empty),
            "a & empty must share empty at width={width}"
        );

        let mut lhs = empty.clone();
        lhs.intersect_with(&a);
        assert!(
            lhs.shares(&empty),
            "empty & a must keep empty at width={width}"
        );

        // Disjoint intersection canonicalizes to empty; complementary union to full.
        if width > 1 {
            let mut comp = BitSet::new_full(width);
            comp.remove(0);
            comp.remove(width - 1);

            let mut inter = a.clone();
            inter.intersect_with(&comp);
            assert!(
                inter.shares(&empty),
                "disjoint intersection must collapse to empty at width={width}"
            );

            let mut uni = a;
            uni.union_with(&comp);
            assert!(
                uni.shares(&full),
                "complementary union must collapse to full at width={width}"
            );
        }
    }
}

#[test]
fn multi_level_combine_tracks_left_right_and_fresh_subtree_sharing() {
    let widths = [
        511usize, 512, 513, 600, 4095, 4096, 4097, 32_767, 32_768, 32_769, 33_000,
    ];
    for width in widths {
        let mid = width / 2;
        let hi = width - 1;
        // Build independent inner-node trees (never cloned from each other).
        let left_sup = from_bits(width, [1, 70, hi]);
        let right_sub = from_bits(width, [1, 70]);
        assert!(!left_sup.shares(&right_sub));

        // 1. Left dominates right in union -> keeps left's Arc root.
        let mut union_keep_left = left_sup.clone();
        union_keep_left.union_with(&right_sub);
        assert!(
            union_keep_left.shares(&left_sup),
            "superset | subset must keep left root at width={width}"
        );
        assert!(!union_keep_left.shares(&right_sub));

        // 2. Right dominates left in union -> adopts right's Arc root.
        let mut union_take_right = right_sub.clone();
        union_take_right.union_with(&left_sup);
        assert!(
            union_take_right.shares(&left_sup),
            "subset | superset must adopt right root at width={width}"
        );
        assert!(!union_take_right.shares(&right_sub));

        // 3. Left dominates right in intersect (subset & superset) -> keeps left.
        let mut inter_keep_left = right_sub.clone();
        inter_keep_left.intersect_with(&left_sup);
        assert!(
            inter_keep_left.shares(&right_sub),
            "subset & superset must keep left root at width={width}"
        );

        // 4. Right dominates left in intersect (superset & subset) -> adopts right.
        let mut inter_take_right = left_sup;
        inter_take_right.intersect_with(&right_sub);
        assert!(
            inter_take_right.shares(&right_sub),
            "superset & subset must adopt right root at width={width}"
        );

        // 5. Neither dominates: different subtrees contribute to the merged root,
        // so the result shares neither operand until combined again.
        let left_only = from_bits(width, [2, mid, hi - 1]);
        let right_only = from_bits(width, [3, mid, hi]);
        let mut merged = left_only.clone();
        merged.union_with(&right_only);
        assert!(!merged.shares(&left_only));
        assert!(!merged.shares(&right_only));
        assert_eq!(
            merged.iter_set().collect::<Vec<_>>(),
            vec![2, 3, mid, hi - 1, hi]
        );

        let merged_snap = merged.clone();
        merged.union_with(&left_only);
        assert!(merged.shares(&merged_snap));
        merged.union_with(&right_only);
        assert!(merged.shares(&merged_snap));
    }

    // Dense height-4 union, intersect, and structural sharing across all top-level subtrees.
    for width in [32_767usize, 32_768, 32_769, 33_000] {
        let evens = from_bits(width, (0..width).step_by(2));
        let odds = from_bits(width, (1..width).step_by(2));
        let low_half = from_bits(width, 0..width / 2);
        let mut full_union = evens.clone();
        full_union.union_with(&odds);
        assert!(
            full_union.shares(&BitSet::new_full(width)),
            "dense union w={width}"
        );
        let mut empty_inter = evens.clone();
        empty_inter.intersect_with(&odds);
        assert!(
            empty_inter.shares(&BitSet::new_empty(width)),
            "dense inter w={width}"
        );
        let mut sup = evens.clone();
        sup.union_with(&low_half);
        let sup_snap = sup.clone();
        sup.union_with(&evens);
        assert!(sup.shares(&sup_snap), "dense union sharing w={width}");
        let mut sub_inter = low_half.clone();
        sub_inter.intersect_with(&sup);
        assert!(
            sub_inter.shares(&low_half),
            "dense intersect sharing w={width}"
        );
    }
}

#[test]
fn iter_set_yields_bits_in_strictly_ascending_order() {
    assert!(BitSet::new_empty(0).iter_set().next().is_none());
    assert!(BitSet::new_empty(600).iter_set().next().is_none());

    let full_widths = [
        1usize, 63, 64, 65, 511, 512, 513, 4095, 4096, 4097, 32_767, 32_768, 32_769,
    ];
    for width in full_widths {
        let full_bits: Vec<usize> = BitSet::new_full(width).iter_set().collect();
        let expected: Vec<usize> = (0..width).collect();
        assert_eq!(full_bits, expected, "full iter_set at width={width}");
    }

    for idx in [0, 63, 64, 511, 512, 4095, 4096, 32_768] {
        let set = from_bits(32_769, [idx]);
        assert_eq!(
            set.iter_set().collect::<Vec<_>>(),
            vec![idx],
            "singleton {idx}"
        );
    }

    let scrambled = [32_768, 63, 4096, 0, 512, 64, 4095, 511, 1];
    assert_eq!(
        from_bits(32_769, scrambled).iter_set().collect::<Vec<_>>(),
        vec![0, 1, 63, 64, 511, 512, 4095, 4096, 32_768]
    );

    let dense_iter = (50..140)
        .chain(500..530)
        .chain(4090..4110)
        .chain(32_750..32_800);
    let dense = from_bits(33_000, dense_iter.clone());
    assert_eq!(
        dense.iter_set().collect::<Vec<_>>(),
        dense_iter.collect::<Vec<_>>()
    );
}

#[test]
fn debug_format_renders_set_notation_for_empty_singleton_and_multi_bit_sets() {
    assert_eq!(format!("{:?}", BitSet::new_empty(0)), "{}");
    assert_eq!(format!("{:?}", BitSet::new_empty(100)), "{}");

    let singleton = from_bits(100, [7]);
    assert_eq!(format!("{singleton:?}"), "{7}");

    let multi = from_bits(600, [512, 0, 64]);
    assert_eq!(format!("{multi:?}"), "{0, 64, 512}");
}
