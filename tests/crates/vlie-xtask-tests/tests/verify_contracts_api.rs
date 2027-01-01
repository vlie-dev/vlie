// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Verification and code generation contracts through their public APIs.

use vlie_test_support as _;

#[path = "verify_contracts/accessors.rs"]
mod accessors;
#[path = "verify_contracts/changes.rs"]
mod changes;
#[path = "verify_contracts/check_jobs.rs"]
mod check_jobs;
#[path = "verify_contracts/codegen.rs"]
mod codegen;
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
#[path = "verify_contracts/verify.rs"]
mod verify;
