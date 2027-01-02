// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Repository verification, code generation, policy and test-selection
//! contracts.

use vlie_test_support as _;

#[path = "verify_contracts/accessors.rs"]
mod accessors;
#[path = "verify_contracts/changes.rs"]
mod changes;
#[path = "verify_contracts/check_jobs.rs"]
mod check_jobs;
#[path = "verify_contracts/codegen.rs"]
mod codegen;
#[path = "verify_contracts/coverage_plan.rs"]
mod coverage_plan;
#[path = "verify_contracts/editor_protocol.rs"]
mod editor_protocol;
#[path = "verify_contracts/emit.rs"]
mod emit;
#[path = "verify_contracts/fixture_programs.rs"]
mod fixture_programs;
#[path = "verify_contracts/graph.rs"]
mod graph;
#[path = "verify_contracts/jobs.rs"]
mod jobs;
#[path = "verify_contracts/license_headers.rs"]
mod license_headers;
#[path = "verify_contracts/naming.rs"]
mod naming;
#[path = "verify_contracts/policies.rs"]
mod policies;
#[path = "verify_contracts/runner.rs"]
mod runner;
#[path = "verify_contracts/scope.rs"]
mod scope;
#[path = "verify_contracts/selection.rs"]
mod selection;
#[path = "verify_contracts/split.rs"]
mod split;
#[path = "verify_contracts/tokens.rs"]
mod tokens;
#[path = "verify_contracts/toolchains.rs"]
mod toolchains;
#[path = "verify_contracts/verification_graph.rs"]
mod verification_graph;
#[path = "verify_contracts/verification_plan.rs"]
mod verification_plan;
#[path = "verify_contracts/verification_scope.rs"]
mod verification_scope;
#[path = "verify_contracts/verify.rs"]
mod verify;

#[path = "verify_contracts/coverage_workspace.rs"]
mod coverage_workspace;

#[path = "verify_contracts/editor_protocol_api.rs"]
mod editor_protocol_api;

#[path = "verify_contracts/server_notices.rs"]
mod server_notices;

#[path = "verify_contracts/license_headers_api.rs"]
mod license_headers_api;

#[path = "verify_contracts/contribution_api.rs"]
mod contribution_api;

#[path = "verify_contracts/policy_api.rs"]
mod policy_api;

#[path = "verify_contracts/jobs_plan.rs"]
mod jobs_plan;
