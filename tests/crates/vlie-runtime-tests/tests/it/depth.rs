// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::depth::{MAX_DEPTH, MAX_NATIVE_DEPTH, current, enter, enter_native};

/// A guard counts its level until it drops (REQ-9889).
#[test]
fn guard_counts_until_dropped() {
    let before = current();
    let guard = enter().unwrap();
    assert_eq!(current(), before + 1);
    drop(guard);
    assert_eq!(current(), before);
}

/// The budget refuses a level past the limit, and gives levels back as
/// guards drop (REQ-9889).
#[test]
fn enter_refuses_past_the_limit() {
    let mut guards = Vec::new();
    while let Some(guard) = enter() {
        guards.push(guard);
    }
    assert_eq!(current(), MAX_DEPTH);
    assert!(enter().is_none());
    guards.pop();
    assert!(enter().is_some());
}

/// The native budget refuses a level past its own limit, gives levels
/// back as guards drop, and leaves the other budget alone (REQ-9889).
#[test]
fn enter_native_refuses_past_its_limit() {
    let walk_depth = current();
    let mut guards = Vec::new();
    while let Some(guard) = enter_native() {
        guards.push(guard);
    }
    assert_eq!(guards.len(), MAX_NATIVE_DEPTH as usize);
    assert_eq!(current(), walk_depth);
    guards.pop();
    let last = enter_native();
    assert!(last.is_some());
    assert!(enter_native().is_none());
}

/// An unwind through a walk gives its levels back, so a caught panic
/// doesn't shrink the budget for the rest of the thread (REQ-9889).
#[test]
fn unwind_gives_levels_back() {
    let before = current();
    let result = std::panic::catch_unwind(|| {
        let _guard = enter().unwrap();
        panic!("inside a walk");
    });
    assert!(result.is_err());
    assert_eq!(current(), before);
}

/// A value that isn't UTF-8 is as wrong as any other word, so it warns
/// too. The variable is read once, so another process sets it.
#[cfg(unix)]
#[test]
fn a_stack_size_that_is_not_unicode_warns() {
    use std::os::unix::ffi::OsStrExt;
    use vlie_runtime::depth::{DEFAULT_STACK_MIB, stack_size, stack_size_warning};
    const CHILD: &str = "VLIE_TEST_STACK_NOT_UNICODE";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(stack_size(), DEFAULT_STACK_MIB * 1024 * 1024);
        let warning = stack_size_warning().expect("a malformed value must warn");
        assert!(warning.contains("VLIE_STACK_SIZE=12"), "{warning}");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "depth::a_stack_size_that_is_not_unicode_warns"])
        .env(CHILD, "1")
        .env("VLIE_STACK_SIZE", std::ffi::OsStr::from_bytes(b"12\xff"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
