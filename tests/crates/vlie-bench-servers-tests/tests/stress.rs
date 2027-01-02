// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edit and stress scenario contracts.

use vlie_test_support as _;

#[path = "stress/broken.rs"]
mod broken;
#[path = "stress/concurrency.rs"]
mod concurrency;
#[path = "stress/edit_operations.rs"]
mod edit_operations;
#[path = "stress/edit_scenarios.rs"]
mod edit_scenarios;
#[path = "stress/edits.rs"]
mod edits;
#[path = "stress/files.rs"]
mod files;
#[path = "stress/peer.rs"]
mod peer;
#[path = "stress/soak.rs"]
mod soak;
#[path = "stress/stress.rs"]
mod stress;
