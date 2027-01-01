// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public virtual filesystem, editor overlays, change pipeline, and
//! watcher tests.
//!
//! The file system integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `confined_reader` stays its
//! own binary, because it confines its whole process to a few directories.

use vlie_test_support as _;

mod change_pipeline;
mod pipeline_ordering;
mod public_api;
mod vfs;
