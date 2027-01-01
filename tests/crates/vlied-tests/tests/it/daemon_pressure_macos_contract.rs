// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "macos")]

use tokio::sync::watch;
use vlied::daemon::pressure::{macos::test_pressure_event, watch as watch_pressure};

#[test]
fn a_pressure_event_sets_the_warning() {
    let _cache = crate::engine_test_cache();
    let (pressed, warning) = watch::channel(false);
    // The real source is created too, and the system stays silent.
    watch_pressure(pressed.clone());
    test_pressure_event(pressed);
    assert!(*warning.borrow());
}
