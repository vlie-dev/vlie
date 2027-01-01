// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class-file reader's integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod class_reader_properties;
mod jar_integration;
mod jimage;
mod kotlin_reader_properties;
mod library_symbols;
mod mutation;
