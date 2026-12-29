// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The test suite's record checks, built as one test binary so a change
//! relinks one executable instead of one per file. `diagnostics` stays its
//! own binary, because it runs its own harness. `counts`, `disabled_checks`,
//! and `folder_diagnostics` stay separate because each reads process-wide counters
//! that another test in the same process would raise.

mod counterparts;
mod coverage;
mod crate_graph;
mod crate_layering;
mod crate_testing_docs;
mod fixpoint_queries_never_evict;
mod gold_sidecars;
mod markdown;
mod projects;
#[path = "../reachability_agreement/mod.rs"]
mod reachability_agreement;
mod reachability_agreement_checks;
mod requirements;
mod semantic_tier_reads_no_inference;
mod template_arguments;
mod workspace_lints;
