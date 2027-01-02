// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public persistent workspace and shared library storage tests.

use vlie_test_support as _;

mod support;

mod archived_coordinates;
mod archives;
mod extent;
mod leases;
#[cfg(target_os = "linux")]
mod lost_pages;
mod maintenance;
mod map_growth;
mod old_locations;
mod opening;
mod processes;
mod publishers;
mod reclaim;
mod reclaim_schedule;
mod reclaim_steps;
mod references;
mod retention;
mod table;
#[cfg(unix)]
mod truncation_races;
mod values;
mod versions;
mod writer_lock;
