// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic workspace writes, preflight, recovery, and dirty-path contract tests.

use vlie_test_support as _;

mod manifest;
mod workspace_write_git_status;
mod workspace_write_recovery_contract;
mod workspace_write_sharing_retry;
mod write;
mod write_batch;
