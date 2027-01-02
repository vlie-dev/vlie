// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;

use vlie_runtime::depth::{
    MAX_DEPTH, MAX_NATIVE_DEPTH, current, enter, enter_native, stack_size, stack_size_warning,
};
use vlie_runtime_tests::{is_child, run_again};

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

/// An unwind gives back the native budget as well.
#[test]
fn unwind_gives_native_levels_back() {
    let result = std::panic::catch_unwind(|| {
        let _guards: Vec<_> = std::iter::from_fn(enter_native).collect();
        panic!("inside a walk");
    });
    assert!(result.is_err());
    let guards: Vec<_> = std::iter::from_fn(enter_native).collect();
    assert_eq!(guards.len(), MAX_NATIVE_DEPTH as usize);
}

/// What one thread has used up leaves another its whole budget.
#[test]
fn each_thread_has_a_budget_of_its_own() {
    let _levels: Vec<_> = std::iter::from_fn(enter).collect();
    let _native: Vec<_> = std::iter::from_fn(enter_native).collect();
    std::thread::spawn(|| {
        assert_eq!(current(), 0);
        let levels: Vec<_> = std::iter::from_fn(enter).collect();
        assert_eq!(levels.len(), MAX_DEPTH as usize);
        let native: Vec<_> = std::iter::from_fn(enter_native).collect();
        assert_eq!(native.len(), MAX_NATIVE_DEPTH as usize);
    })
    .join()
    .unwrap();
}

const MIB: usize = 1024 * 1024;

/// Checks the stack size that a process gets whose `VLIE_STACK_SIZE` is
/// `value`. It reads the variable once, so each value needs a process.
fn check_stack_size(value: Option<&OsStr>, mib: usize, warning: bool) {
    const TEST: &str = "depth::the_stack_size_comes_from_its_variable";
    run_again(TEST, |command| {
        command
            .env("EXPECTED", format!("{} {warning}", mib * MIB))
            .env_remove("VLIE_STACK_SIZE");
        if let Some(value) = value {
            command.env("VLIE_STACK_SIZE", value);
        }
    });
}

/// `VLIE_STACK_SIZE` sets the stack in MiB, a missing value keeps the
/// default of 256, and a malformed, too small or too large one is ignored
/// with a warning that names it.
#[test]
fn the_stack_size_comes_from_its_variable() {
    if is_child() {
        let warning = stack_size_warning();
        assert_eq!(
            format!("{} {}", stack_size(), warning.is_some()),
            std::env::var("EXPECTED").unwrap(),
            "{warning:?}"
        );
        if let Some(warning) = warning {
            let value = std::env::var_os("VLIE_STACK_SIZE").unwrap();
            assert!(
                warning.contains(&format!("VLIE_STACK_SIZE={}", value.to_string_lossy())),
                "{warning}"
            );
        }
        return;
    }
    check_stack_size(None, 256, false);
    for (value, mib) in [("512", 512), (" 128 ", 128), ("64", 64), ("4096", 4096)] {
        check_stack_size(Some(OsStr::new(value)), mib, false);
    }
    let huge = usize::MAX.to_string();
    for value in ["63", "4097", &huge, "big", "", "-128", "128.5", "128m"] {
        check_stack_size(Some(OsStr::new(value)), 256, true);
    }
}

/// A value that isn't UTF-8 is as wrong as any other word, so it warns
/// too.
#[cfg(unix)]
#[test]
fn a_stack_size_that_is_not_unicode_warns() {
    use std::os::unix::ffi::OsStrExt as _;

    check_stack_size(Some(OsStr::from_bytes(b"128\xff")), 256, true);
}
