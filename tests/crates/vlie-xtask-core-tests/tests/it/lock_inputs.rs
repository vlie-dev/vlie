// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::Path;

use vlie_test_mocks::xtask_locks::{LockRequest, ScriptedLocks};
use vlie_xtask_core::locks::{LockAccess, LockError, LockMode, LockState};
use vlie_xtask_core::workspace::lock_profile_with;

#[test]
fn a_profile_without_cargo_locks_has_no_guards() {
    let port = ScriptedLocks::new([Ok(LockState::Missing), Ok(LockState::Missing)]);
    assert!(
        lock_profile_with(&port, Path::new("debug"), false)
            .unwrap()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        &*port.requests(),
        [
            LockRequest {
                path: "debug/.cargo-lock".into(),
                access: LockAccess::Existing,
                mode: LockMode::Try
            },
            LockRequest {
                path: "debug/.cargo-build-lock".into(),
                access: LockAccess::Existing,
                mode: LockMode::Try
            },
        ]
    );
}

#[test]
fn a_busy_second_profile_lock_releases_the_first() {
    let port = ScriptedLocks::new([Ok(LockState::Held(7)), Ok(LockState::Busy)]);
    assert!(
        lock_profile_with(&port, Path::new("debug"), false)
            .unwrap()
            .is_none()
    );
    assert_eq!(&*port.released(), [7]);
}

#[test]
fn profile_wait_holds_every_available_lock_until_the_caller_drops_them() {
    let port = ScriptedLocks::new([Ok(LockState::Held(1)), Ok(LockState::Held(2))]);
    let guards = lock_profile_with(&port, Path::new("release"), true)
        .unwrap()
        .unwrap();
    assert_eq!(
        guards.iter().map(|guard| guard.id()).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(
        port.requests()
            .iter()
            .all(|request| request.mode == LockMode::Wait)
    );
    assert!(port.released().is_empty());
    drop(guards);
    assert_eq!(&*port.released(), [1, 2]);
}

#[test]
fn profile_errors_include_the_failing_path_and_release_earlier_guards() {
    for failure in [
        LockError::Open(io::Error::other("open failed")),
        LockError::Acquire(io::Error::other("lock failed")),
    ] {
        let port = ScriptedLocks::new([Ok(LockState::Held(4)), Err(failure)]);
        let error = lock_profile_with(&port, Path::new("debug"), false)
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains(".cargo-build-lock"));
        assert_eq!(&*port.released(), [4]);
    }
}
