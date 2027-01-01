// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_engine::watch::interrupt::Guard;

#[test]
fn only_one_watch_owns_the_process_interrupt_handler() {
    let _cache = crate::engine_test_cache();
    let _serial = vlied_engine::watch::TEST_INTERRUPT_LOCK.lock();
    let first = Guard::install().unwrap();
    assert!(Guard::install().is_err());
    drop(first);
    let replacement = Guard::install().unwrap();
    assert!(!replacement.is_interrupted());
}
