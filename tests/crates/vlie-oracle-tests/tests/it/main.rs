// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The oracle integration tests, built as one test binary so a change relinks
//! one executable instead of one per file.

use vlie_test_support as _;

mod kotlin_testdata;
mod out_flag;
#[cfg(unix)]
mod stand_in;
mod verdicts;

mod fixture_fixture;
mod fixture_inferred_types;
mod fixture_inferred_types_compact;
mod fixture_kotlin_testdata;
mod fixture_reference;
mod fixture_testing;
mod fixture_verdict;
