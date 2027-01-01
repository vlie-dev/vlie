// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_references::references::{ReferenceKind, sort_references};

#[test]
fn reference_entries_are_sorted_deterministically_by_range_and_kind() {
    use rowan::{TextRange, TextSize};

    let at = |start, end| TextRange::new(TextSize::from(start), TextSize::from(end));
    let mut forward = vec![
        (at(10, 15), ReferenceKind::Operator),
        (at(10, 12), ReferenceKind::Write),
        (at(10, 12), ReferenceKind::Read),
    ];
    let mut reversed = forward.clone();
    reversed.reverse();
    sort_references(&mut forward);
    sort_references(&mut reversed);
    assert_eq!(forward, reversed);
    assert_eq!(
        forward,
        [
            (at(10, 12), ReferenceKind::Read),
            (at(10, 12), ReferenceKind::Write),
            (at(10, 15), ReferenceKind::Operator),
        ]
    );
}
