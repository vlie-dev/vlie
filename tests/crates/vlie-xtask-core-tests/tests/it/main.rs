// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared filesystem, process, report, workspace and resource
//! coordination contracts.

use vlie_test_support as _;

mod actions_api;
mod filesystem_api;
mod github_api;
mod lease_inputs;
mod lock_inputs;
mod process_api;
mod report_api;
mod report_publication;
mod resource_budget;
mod rpc_api;
mod seed_inputs;
mod slots_api;
mod sweep_api;
mod sweep_inputs;
mod workspace_api;
mod workspace_inputs;
mod worktree_api;

mod adapters;
