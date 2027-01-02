// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "macos")]

use tokio::sync::watch;
use vlied::daemon::pressure::{macos::signal_warning, watch as watch_pressure};

#[test]
fn a_pressure_event_sets_the_warning() {
    let (pressed, warning) = watch::channel(false);
    // The real source is created too, and the system stays silent.
    watch_pressure(pressed.clone());
    signal_warning(&pressed);
    assert!(*warning.borrow());
}
