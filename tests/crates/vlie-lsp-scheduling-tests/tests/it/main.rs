// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP scheduling, budgeting, snapshot, and cancellation contract
//! tests.

use vlie_test_support as _;

mod budget;
mod execution;
mod jobs;
mod priority;
mod priority_scope;
mod retry;
mod revisions;
mod session_error;
mod snapshots;
mod superseding;
mod waiting;
