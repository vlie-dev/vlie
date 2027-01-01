// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The integration tests of the test helpers, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod config_home;
#[cfg(unix)]
mod programs;
