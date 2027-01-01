// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public persistent workspace and shared library storage tests.

use vlie_test_support as _;

mod archived_coordinates;
mod processes;
mod reclaim;
mod reclaim_steps_contract;
mod references;
mod store_behavior;
mod store_internals_contract;
#[cfg(unix)]
mod store_mapping_faults;
mod store_observations;
mod table_keys;
mod writer_lock_contract;
