// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_cfg_model::bitset::{BitSet, take_work};

/// The widths that put the root at each level and a partial word or
/// node at the end.
const WIDTHS: &[usize] = &[0, 1, 63, 64, 65, 511, 512, 513, 4097, 40_000];

/// A deterministic sequence of indices below `len`.
fn indices(len: usize, count: usize, seed: u64) -> Vec<usize> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % len
        })
        .collect()
}

#[test]
fn sets_that_differ_in_one_bit_or_in_width_are_unequal() {
    for &len in WIDTHS.iter().filter(|&&len| len > 0) {
        let mut base = BitSet::new_empty(len);
        for idx in indices(len, 64, 11) {
            base.insert(idx);
        }
        for idx in indices(len, 200, 13).into_iter().chain([0, len - 1]) {
            let mut flipped = base.clone();
            let was_set = base.contains(idx);
            if was_set {
                flipped.remove(idx);
            } else {
                flipped.insert(idx);
            }
            assert_ne!(flipped, base, "width {len}, bit {idx}");
            if was_set {
                flipped.insert(idx);
            } else {
                flipped.remove(idx);
            }
            assert_eq!(flipped, base, "width {len}, bit {idx}");
        }
        assert_ne!(BitSet::new_empty(len), BitSet::new_empty(len + 1));
        assert_ne!(BitSet::new_full(len), BitSet::new_full(len + 1));
    }
}

#[test]
fn combining_sets_cloned_from_one_another_visits_only_where_they_differ() {
    let len = 1 << 20;
    let mut base = BitSet::new_empty(len);
    for idx in indices(len, 64, 7) {
        base.insert(idx);
    }
    let mut left = base.clone();
    let mut right = base.clone();
    left.insert(5);
    right.insert(len - 5);
    take_work();
    left.intersect_with(&right);
    let (depth, fanout) = base.work_tree_shape();
    assert!(take_work() <= 4 * depth * fanout);
    assert!(!left.contains(5) && !left.contains(len - 5));
}
