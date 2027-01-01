// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code generation and repository verification commands for Vlie's development
//! automation tasks.

#[cfg(test)]
use vlie_test_support as _;

pub mod check_jobs;
pub mod check_python;
pub mod check_zed;
pub mod codegen;
pub mod contribution;
pub mod editor_protocol;
pub mod license_headers;
pub mod server_notices;
pub mod verify;
