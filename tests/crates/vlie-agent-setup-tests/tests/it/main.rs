// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of agent configuration patching, adapters, commands, and skill
//! installation.

use vlie_test_support as _;

mod adapter_contract;
mod agent_setup_agents;
mod agent_setup_patch;
mod agent_setup_skills;
mod command_branches;
mod command_contract;
mod command_lifecycle;
mod daemon_passthrough;
mod patch_contract;
mod setup_records;
mod skills_contract;

mod patch_faults;
mod skills_faults;

mod skill_store;
