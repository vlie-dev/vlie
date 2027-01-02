// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The test suite's record checks, built as one test binary so a change
//! relinks one executable instead of one per file. `diagnostics` stays its
//! own binary, because it runs its own harness, and so does `layers`.
//! `body_scaling`, `counts`, `disabled_checks` and `folder_diagnostics` stay
//! separate because each reads process-wide counters that another test in the
//! same process would raise.

mod compilation_views;
mod config_isolation;
mod counterparts;
mod coverage;
mod crate_graph;
mod crate_layering;
mod crate_size;
mod crate_testing_docs;
mod fixpoint_queries_never_evict;
mod gold_sidecars;
#[path = "../gold_trials/mod.rs"]
mod gold_trials;
mod gold_trials_checks;
mod harness_helpers;
mod kotlin_stdlib_contract;
mod ktor_dsl_receivers;
mod library_call_fixes;
mod markdown;
mod nullable_java_generic_call_chain;
mod port_boundaries;
mod projects;
mod requirements;
mod semantic_tier_reads_no_inference;
mod single_emitter;
mod sources;
mod template_arguments;
mod workspace_lints;

use vlie_test_support as _;
