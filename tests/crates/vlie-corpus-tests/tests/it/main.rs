// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The corpus command integration tests, built as one test binary so a change
//! relinks one executable instead of one per file.

use vlie_test_support as _;

mod cli;
mod compare_contract;
mod corpus_check;
mod project_catalog;
mod project_report_contract;
mod support;
