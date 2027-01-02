// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared public IDE queries, rendering, decorations, reports, indexes,
//! editing and refactoring tests and fixtures.

#[cfg(test)]
use vlie_test_support as _;

/// Raw class files and synthetic library archives.
pub mod library_jar;
/// Shared fixture archives and source snippets.
pub mod test_fixtures;
/// Synthetic libraries for parameter names and visibility checks.
pub mod test_jar;

/// Whether `diagnostic` stands at the edited position `at`. A diagnostic that
/// only touches it belongs to the neighboring text, such as the next unused
/// import after a removed one.
pub fn stands_at(diagnostic: rowan::TextRange, at: rowan::TextRange) -> bool {
    if diagnostic.is_empty() {
        at.contains_inclusive(diagnostic.start())
    } else if at.is_empty() {
        diagnostic.start() < at.start() && at.start() < diagnostic.end()
    } else {
        diagnostic.start() < at.end() && at.start() < diagnostic.end()
    }
}
