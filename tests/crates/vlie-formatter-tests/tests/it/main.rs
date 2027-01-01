// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The formatter integration tests, built as one test binary so a change
//! relinks one executable instead of one per file.

use vlie_test_support as _;

mod formatting;
mod printer;
mod properties;
mod range;
mod splice;
mod support;
