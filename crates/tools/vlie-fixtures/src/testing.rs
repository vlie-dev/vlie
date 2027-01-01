// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers that tests across the workspace share.

/// Whether a test that needs `what` has to skip because this machine lacks it.
///
/// Returns `false` when `found` holds. Otherwise it records that the test
/// skipped as a `tracing` warning, a library writing nothing to stdout or
/// stderr itself, and returns `true`, so the test can return early. Under
/// continuous integration, which sets `CI` and installs every tool the tests
/// need, it panics instead, because a test that passes unrun there ships with
/// no evidence.
///
/// # Panics
///
/// Panics when `found` is false and the `CI` environment variable is set.
pub fn lacks(what: &str, found: bool) -> bool {
    if found {
        return false;
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "CI found no {what}, which the test needs"
    );
    tracing::warn!(
        prerequisite = what,
        "test skipped: this machine lacks a prerequisite"
    );
    true
}
