// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::isolation::{catch, is_isolated};

#[test]
fn a_panic_inside_catch_is_isolated_and_the_mark_ends_with_it() {
    assert!(!is_isolated());
    let seen = catch(is_isolated);
    assert_eq!(seen.ok(), Some(true));
    assert!(catch(|| -> () { panic!("caught") }).is_err());
    assert!(!is_isolated());
}

#[test]
fn boundaries_nest() {
    let seen = catch(|| {
        let _ = catch(|| ());
        is_isolated()
    });
    assert_eq!(seen.ok(), Some(true));
}
