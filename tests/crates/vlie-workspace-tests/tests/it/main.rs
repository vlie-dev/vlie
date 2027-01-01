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
mod workspace_interner_partitions;
mod workspace_freshness_inputs;
mod workspace_baseline_reads;
mod workspace_kmp_visibility;
mod workspace_bootstrap_fixture;
mod workspace_source_walk;
mod workspace_copy_identity;
mod workspace_layout_claims;
mod workspace_model_discovery;
mod workspace_detected_versions;
mod workspace_platform_selection;
mod workspace_classpath_cache;
mod workspace_classpath_toolchains;
