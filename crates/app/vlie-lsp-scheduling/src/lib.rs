// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP admission priority, cancellation, snapshot leases, and
//! scheduling policy.

#[cfg(test)]
use vlie_test_support as _;

pub mod execution;
pub mod gates;
pub mod jobs;
pub mod priority;
pub mod revisions;
pub mod snapshots;
pub mod superseding;
