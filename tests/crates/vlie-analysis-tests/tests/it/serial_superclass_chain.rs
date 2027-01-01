// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_declarations_java::serial::constructor_owner;

#[test]
fn serial_superclass_cycles_stop_before_revisiting_an_owner() {
    let mut reads = [0; 3];
    let found = constructor_owner(
        0_usize,
        |owner| {
            reads[owner] += 1;
            assert_eq!(reads[owner], 1, "read the same superclass edge twice");
            Some([1, 2, 1][owner])
        },
        |_| true,
    );
    assert_eq!(found, None);
    assert_eq!(reads, [1, 1, 1]);
    assert_eq!(
        constructor_owner(0, |owner| Some(owner + 1), |owner| owner < 4),
        Some(4)
    );
}
