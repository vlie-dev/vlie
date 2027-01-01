// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Conformance oracle CLI, compiler fixture parsing, verdict hashing,
//! and type-record format tests.

use vlie_test_support as _;

mod kotlin_testdata;
mod out_flag;
#[cfg(unix)]
mod stand_in;
mod verdict_public;
mod verdicts;

mod fixture_fixture;
mod fixture_inferred_types;
mod fixture_inferred_types_compact;
mod fixture_kotlin_testdata;
mod fixture_reference;
mod fixture_testing;
mod fixture_verdict;
