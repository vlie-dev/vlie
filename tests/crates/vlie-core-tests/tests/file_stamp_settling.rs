// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::time::{Duration, SystemTime};

use vlie_core::FileStamp;

/// A change time past what a clock can hold has not settled.
#[test]
fn a_change_time_out_of_range_never_settles() {
    let stamp = |changed| FileStamp::from_observation(0, SystemTime::UNIX_EPOCH, 0, 0, changed);
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10);
    assert!(stamp((8, 0)).settled_before(now));
    assert!(!stamp((9, 0)).settled_before(now));
    assert!(!stamp((-1, 0)).settled_before(now));
    assert!(!stamp((i64::MAX, 0)).settled_before(now));
}

/// A stamp settles once more than a second lies between the change and the
/// hashing, to the nanosecond.
#[test]
fn a_stamp_settles_after_the_coarsest_tick_of_a_file_system() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10);
    for (changed, settled) in [
        ((8, 999_999_999), true),
        ((9, 0), false),
        ((9, 1), false),
        ((10, 0), false),
        ((11, 0), false),
        ((0, 0), true),
        // A time before the epoch or a fraction that is none says nothing.
        ((8, -1), false),
        ((8, i64::from(u32::MAX) + 1), false),
    ] {
        let stamp = FileStamp::from_observation(0, now, 0, 0, changed);
        assert_eq!(stamp.settled_before(now), settled, "{changed:?}");
    }
}

/// Each observation alone tells two stamps apart.
#[test]
fn a_stamp_is_all_its_observations() {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(5);
    let stamp = FileStamp::from_observation(1, time, 2, 3, (4, 5));
    assert_eq!(stamp, FileStamp::from_observation(1, time, 2, 3, (4, 5)));
    for other in [
        FileStamp::from_observation(9, time, 2, 3, (4, 5)),
        FileStamp::from_observation(1, SystemTime::UNIX_EPOCH, 2, 3, (4, 5)),
        FileStamp::from_observation(1, time, 9, 3, (4, 5)),
        FileStamp::from_observation(1, time, 2, 9, (4, 5)),
        FileStamp::from_observation(1, time, 2, 3, (9, 5)),
        FileStamp::from_observation(1, time, 2, 3, (4, 9)),
    ] {
        assert_ne!(stamp, other);
    }
}

/// A file put in the place of another has its own stamp, even with the size
/// and the modification time of the first.
#[cfg(unix)]
#[test]
fn a_replacement_with_the_same_size_and_time_has_another_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    let write = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, name).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
        path
    };
    let stamp = |path| FileStamp::of(&std::fs::metadata(path).unwrap()).unwrap();
    let (first, second) = (write("a"), write("b"));
    let before = stamp(&first);
    assert_eq!(stamp(&first), before);
    std::fs::rename(&second, &first).unwrap();
    assert_ne!(stamp(&first), before);
    // The modification time lies far back, and the change is a moment old.
    let now = SystemTime::now();
    assert!(!before.settled_before(now));
    assert!(before.settled_before(now + Duration::from_secs(5)));
}

/// Without a status-change time a file has no stamp to trust.
#[cfg(not(unix))]
#[test]
fn a_platform_without_a_change_time_has_no_stamp() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(FileStamp::of(&std::fs::metadata(dir.path()).unwrap()), None);
}
