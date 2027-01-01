// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public workspace bootstrap, classpath, VFS bridge, writes, and
//! project lifecycle tests.

use vlie_test_support as _;

mod bazel_bootstrap;
mod changes;
mod kotlin_compilations;
mod lazy_text;
mod source_paths;
mod test_sources;
mod workspace_api;
mod write;
mod workspace_write_sharing_retry;
mod workspace_write_git_status;
mod workspace_write_recovery_contract;
