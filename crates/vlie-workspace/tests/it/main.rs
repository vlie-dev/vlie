// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace integration tests, built as one test binary so a change
//! relinks one executable instead of one per file.

use vlie_test_support as _;

mod bazel_bootstrap;
mod changes;
mod delta;
mod extensions;
mod kotlin_compilations;
mod lazy_text;
mod snapshot_identity;
mod source_paths;
mod test_sources;
mod wasm_extensions;
mod write;
