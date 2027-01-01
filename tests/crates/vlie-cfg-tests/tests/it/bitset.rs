// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_cfg_model::BitSet;

/// The widths that put the root at each level and a partial word or node at the end.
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
fn an_operation_that_changes_nothing_keeps_what_is_shared() {
    for &len in WIDTHS.iter().filter(|&&len| len > 1) {
        let mut small = BitSet::new_empty(len);
        small.insert(0);
        let mut large = small.clone();
        large.insert(len - 1);
        for (a, b) in [(&small, &large), (&large, &small)] {
            let mut union = a.clone();
            union.union_with(b);
            assert!(union.shares(&large), "union at {len}");
            let mut meet = a.clone();
            meet.intersect_with(b);
            assert!(meet.shares(&small), "intersection at {len}");
        }
        assert!(!small.shares(&large), "different sets at {len}");
        let mut unchanged = small.clone();
        unchanged.insert(0);
        unchanged.remove(len - 1);
        assert!(
            unchanged.shares(&small),
            "setting a bit to its value at {len}"
        );
    }
}

#[test]
fn a_set_holds_the_bits_a_reference_set_holds_through_every_operation() {
    for &len in WIDTHS.iter().filter(|&&len| len > 0) {
        let mut set = BitSet::new_empty(len);
        let mut other = BitSet::new_full(len);
        let mut reference = vec![false; len];
        let mut reference_other = vec![true; len];
        for (step, idx) in indices(len, 400, len as u64).into_iter().enumerate() {
            match step % 5 {
                0 | 1 => {
                    set.insert(idx);
                    reference[idx] = true;
                }
                2 => {
                    other.remove(idx);
                    reference_other[idx] = false;
                }
                3 => {
                    let mut joined = set.clone();
                    joined.union_with(&other);
                    let expected: Vec<bool> = reference
                        .iter()
                        .zip(&reference_other)
                        .map(|(a, b)| *a || *b)
                        .collect();
                    assert_eq!(joined.iter_set().collect::<Vec<_>>(), set_bits(&expected));
                }
                _ => {
                    set.intersect_with(&other);
                    for (a, b) in reference.iter_mut().zip(&reference_other) {
                        *a = *a && *b;
                    }
                }
            }
            assert_eq!(
                set.contains(idx),
                reference[idx],
                "width {len}, step {step}"
            );
        }
        assert_eq!(set.iter_set().collect::<Vec<_>>(), set_bits(&reference));
        assert_eq!(
            other.iter_set().collect::<Vec<_>>(),
            set_bits(&reference_other)
        );
    }
}

fn set_bits(bits: &[bool]) -> Vec<usize> {
    bits.iter()
        .enumerate()
        .filter_map(|(i, b)| b.then_some(i))
        .collect()
}

#[test]
fn sets_of_the_same_bits_are_equal_however_they_were_built() {
    for &len in WIDTHS {
        let mut filled = BitSet::new_empty(len);
        for idx in 0..len {
            filled.insert(idx);
        }
        assert_eq!(filled, BitSet::new_full(len), "width {len}");
        let mut emptied = BitSet::new_full(len);
        for idx in (0..len).rev() {
            emptied.remove(idx);
        }
        assert_eq!(emptied, BitSet::new_empty(len), "width {len}");
        if len > 1 {
            let mut one = BitSet::new_full(len);
            one.remove(len - 1);
            let mut two = BitSet::new_empty(len);
            for idx in 0..len - 1 {
                two.insert(idx);
            }
            assert_eq!(one, two, "width {len}");
            assert_ne!(one, BitSet::new_full(len), "width {len}");
        }
    }
}

#[test]
fn a_set_with_no_bits_is_the_same_empty_or_full() {
    assert_eq!(BitSet::new_empty(0), BitSet::new_full(0));
    assert_eq!(BitSet::new_full(0).iter_set().count(), 0);
}
