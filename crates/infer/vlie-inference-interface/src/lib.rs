// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cold-path body-inference provider registration and shared inference
//! work accounting.

/// Link-time cold-path callbacks into body inference.
pub mod body_inference_hooks;
/// Counters recording inference and type-system activity.
pub mod counters;
