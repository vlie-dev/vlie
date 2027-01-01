// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library archive fixtures shared across IDE unit and integration tests.

#[cfg(test)]
use vlie_test_support as _;

/// Raw class files and synthetic library archives.
pub mod library_jar;
/// Synthetic libraries for parameter names and visibility checks.
pub mod test_jar;
