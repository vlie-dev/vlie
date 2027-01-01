// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::closest_name;

#[test]
fn picks_the_fewest_edits_and_the_first_of_equals() {
    assert_eq!(closest_name("Stlye", ["security", "style"]), Some("style"));
    assert_eq!(closest_name("ac", ["ab", "ad"]), Some("ab"));
    assert_eq!(closest_name("a", <[&str; 0]>::default()), None);
}
