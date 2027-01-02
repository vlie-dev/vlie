// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cold-path body-inference provider registration and shared inference
//! work accounting.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Without a linked provider, cold-path hooks return empty defaults and `declared_member_function` falls back to `declared_member_loc`. | port contract or isolated crate boundary | REQ-9420 | `tests/hooks_unregistered.rs::unregistered_hooks_return_defaults_and_fallback_member_loc` |
//! | With a linked `BodyInferenceProvider`, every cold-path hook forwards all arguments verbatim and returns the registered provider's result. | port contract or isolated crate boundary | REQ-9420 | `tests/hooks_registered.rs::registered_provider_dispatches_all_hooks` |
//! | Every inference work counter increments only its own slot and snapshots in declaration order. | pure data structure or algorithm | REQ-9420 | `tests/counters.rs::each_recorder_increments_only_its_own_counter` |
//! | Inference work counters preserve exact totals under concurrent updates across threads. | concurrency or cancellation | REQ-9420 | `tests/counters.rs::concurrent_increments_across_threads_lose_no_counts` |

/// Link-time cold-path callbacks into body inference.
pub mod body_inference_hooks;
/// Counters recording inference and type-system activity.
pub mod counters;
