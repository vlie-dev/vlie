// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CI selection, test jobs and coverage, and nightly workflow contracts.

use vlie_test_support as _;

#[path = "xtask_contracts/caches.rs"]
mod caches;
#[path = "xtask_contracts/ci_select.rs"]
mod ci_select;
#[path = "xtask_contracts/cli.rs"]
mod cli;
#[path = "xtask_contracts/compiler_cache.rs"]
mod compiler_cache;
#[path = "xtask_contracts/coverage_combine.rs"]
mod coverage_combine;
#[path = "xtask_contracts/coverage_comparison.rs"]
mod coverage_comparison;
#[path = "xtask_contracts/coverage_export.rs"]
mod coverage_export;
#[path = "xtask_contracts/coverage_measure.rs"]
mod coverage_measure;
#[path = "xtask_contracts/coverage_render.rs"]
mod coverage_render;
#[path = "xtask_contracts/coverage_reuse.rs"]
mod coverage_reuse;
#[path = "xtask_contracts/coverage_source.rs"]
mod coverage_source;
#[path = "xtask_contracts/exact_build.rs"]
mod exact_build;
#[cfg(unix)]
#[path = "xtask_contracts/forwarded.rs"]
mod forwarded;
#[path = "xtask_contracts/fuzz.rs"]
mod fuzz;
#[path = "xtask_contracts/gate.rs"]
mod gate;
#[path = "xtask_contracts/hikaricp.rs"]
mod hikaricp;
#[path = "xtask_contracts/job_durations.rs"]
mod job_durations;
#[path = "xtask_contracts/mutation.rs"]
mod mutation;
#[path = "xtask_contracts/nightly_decide.rs"]
mod nightly_decide;
#[path = "xtask_contracts/nightly_gate.rs"]
mod nightly_gate;
#[path = "xtask_contracts/nightly_package.rs"]
mod nightly_package;
#[path = "xtask_contracts/nightly_parts.rs"]
mod nightly_parts;
#[path = "xtask_contracts/nightly_prune.rs"]
mod nightly_prune;
#[path = "xtask_contracts/nightly_publish.rs"]
mod nightly_publish;
#[path = "xtask_contracts/nightly_track.rs"]
mod nightly_track;
#[path = "xtask_contracts/oracle.rs"]
mod oracle;
#[path = "xtask_contracts/prepare_env.rs"]
mod prepare_env;
