// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public persistent workspace and shared library storage tests.

use vlie_test_support as _;

mod archived_coordinates;
mod processes;
mod store_observations;
mod reclaim;
mod references;
mod store_behavior;
mod table_keys;
#[cfg(unix)]
mod store_mapping_faults;
mod writer_lock_contract;
mod store_internals_contract;
mod reclaim_steps_contract;
