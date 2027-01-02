// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public fixture splitting, verdict hashing, reference compiler pins,
//! inferred type records, and Kotlin testdata tests.

use vlie_test_support as _;

mod fixture;
mod fixture_archives;
mod fixture_edges;
mod inferred_types;
mod inferred_types_compact;
mod inferred_types_compact_errors;
mod inferred_types_compact_shapes;
mod inferred_types_edges;
mod kotlin_testdata;
mod kotlin_testdata_edges;
mod kotlin_testdata_modules;
mod properties;
mod reference;
mod verdict;
mod verdict_edges;
mod verdict_encoding;
