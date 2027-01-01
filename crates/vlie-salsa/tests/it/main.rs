// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The database crate's integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod availability_levels;
mod input_handle_guard;
mod partial_eq_guard;
mod rust_source;
mod salsa_value_guard;
