// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::time::SystemTime;
use vlie_core::FileStamp;

/// A change time past what a clock can hold has not settled.
#[test]
fn a_change_time_out_of_range_never_settles() {
    let stamp = |changed| FileStamp::from_observation(0, SystemTime::UNIX_EPOCH, 0, 0, changed);
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10);
    assert!(stamp((8, 0)).settled_before(now));
    assert!(!stamp((9, 0)).settled_before(now));
    assert!(!stamp((-1, 0)).settled_before(now));
    assert!(!stamp((i64::MAX, 0)).settled_before(now));
}
