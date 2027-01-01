// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::year_of;

#[test]
fn counts_utc_years_across_leap_days() {
    assert_eq!(year_of(0), 1970);
    assert_eq!(year_of(10_956), 1999);
    assert_eq!(year_of(10_957), 2000);
    assert_eq!(year_of(11_323), 2001);
}
