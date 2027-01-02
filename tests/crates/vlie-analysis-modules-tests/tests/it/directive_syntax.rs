// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source range helper for module diagnostic assertions.

use crate::project::range_of;

#[test]
fn the_range_helper_reads_a_marked_part() {
    let range = range_of("requires a; requires b;", "requires ⟦b⟧;");
    assert_eq!((u32::from(range.start()), u32::from(range.end())), (21, 22));
}
