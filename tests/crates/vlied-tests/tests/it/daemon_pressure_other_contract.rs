// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(not(any(target_os = "linux", target_os = "macos")))]

use tokio::sync::watch;
use vlied::daemon::pressure::watch as watch_pressure;

/// The budget is all such a system gets: nothing warns it.
#[test]
fn no_pressure_is_watched() {
    let _cache = crate::engine_test_cache();
    let (pressed, warning) = watch::channel(false);
    watch_pressure(pressed);
    assert!(!*warning.borrow());
}
