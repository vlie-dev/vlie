// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated call completion, candidate targeting and postponed callback tests.

#[cfg(test)]
use vlie_inference_call_snapshots as _;
#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod branch_review_completion;
#[cfg(test)]
mod branches;
#[cfg(test)]
mod completion;
#[cfg(test)]
mod dispatch;
#[cfg(test)]
mod java_review_arguments;
#[cfg(test)]
mod java_review_cycles;
#[cfg(test)]
mod java_review_lambda_results;
#[cfg(test)]
mod java_review_references;
#[cfg(test)]
mod java_review_targets;
#[cfg(test)]
mod java_review_unchecked;
#[cfg(test)]
mod lambda_review_delegation;
#[cfg(test)]
mod lambda_review_flow;
#[cfg(test)]
mod lambda_review_results;
#[cfg(test)]
mod receiver_applicability;
#[cfg(test)]
mod receiver_boundaries;
#[cfg(test)]
mod receiver_review_bare;
#[cfg(test)]
mod receiver_review_extensions;
#[cfg(test)]
mod receiver_review_implicit;
#[cfg(test)]
mod receiver_review_mapping;
#[cfg(test)]
mod receiver_review_members;
#[cfg(test)]
mod receiver_review_values;
#[cfg(test)]
mod result_boundaries;
#[cfg(test)]
mod result_review_generic;
#[cfg(test)]
mod result_review_library;
#[cfg(test)]
mod result_review_members;
#[cfg(test)]
mod result_review_nested;
#[cfg(test)]
mod result_review_pcla;
#[cfg(test)]
mod result_review_recovery;
#[cfg(test)]
mod result_review_values;
#[cfg(test)]
mod scheduler_review_targets;
#[cfg(test)]
mod setup;
#[cfg(test)]
mod suspension;
#[cfg(test)]
mod targets;
