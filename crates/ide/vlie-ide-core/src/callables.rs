// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared callables used by editor features.

pub use vlie_analysis::callables::*;

#[cfg(test)]
pub mod tests;
#[cfg(all(not(test), feature = "test-utils"))]
/// Test-fixture archive helpers re-exported for downstream `vlie-ide-*` tests.
pub mod tests {
    pub use crate::test_fixtures::{use_archives, use_fixture_archives};
}
