// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use vlie_runtime::depth::*;

/// `VLIE_STACK_SIZE` sets the stack in MiB, a missing value keeps the
/// default, and a malformed, too small or too large one is ignored.
#[test]
fn the_stack_size_comes_from_its_variable() {
    assert_eq!(stack_mib(None), Some(DEFAULT_STACK_MIB));
    assert_eq!(stack_mib(Some("512")), Some(512));
    assert_eq!(stack_mib(Some(" 128 ")), Some(128));
    assert_eq!(stack_mib(Some("4096")), Some(MAX_STACK_MIB));
    assert_eq!(stack_mib(Some("8")), None);
    assert_eq!(stack_mib(Some("4097")), None);
    assert_eq!(stack_mib(Some(&usize::MAX.to_string())), None);
    assert_eq!(stack_mib(Some("big")), None);
}

#[test]
fn invalid_stack_size_records_warning_and_uses_default() {
    let valid = parse_stack_config(Some(OsStr::new("128")));
    assert_eq!(valid.bytes, 128 * 1024 * 1024);
    assert_eq!(valid.warning, None);

    let invalid = parse_stack_config(Some(OsStr::new("8")));
    assert_eq!(invalid.bytes, DEFAULT_STACK_MIB * 1024 * 1024);
    let warning = invalid.warning.expect("out-of-range value must warn");
    assert!(warning.contains("VLIE_STACK_SIZE=8"), "{warning}");
}
