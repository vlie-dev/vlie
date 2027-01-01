// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared public IDE queries, rendering, decorations, reports, indexes,
//! editing and refactoring tests and fixtures.

#[cfg(test)]
use vlie_test_support as _;

/// Raw class files and synthetic library archives.
pub mod library_jar;
/// Synthetic libraries for parameter names and visibility checks.
pub mod test_jar;
/// Shared fixture archives and source snippets.
pub mod test_fixtures;
