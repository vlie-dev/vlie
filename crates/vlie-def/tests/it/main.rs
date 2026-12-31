// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration index integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod view_queries;
mod warm_top_levels;
mod warm_types;
