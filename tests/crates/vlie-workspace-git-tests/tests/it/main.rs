// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Git source scope, worktree attachment, and read-only revision
//! overlay tests.

use vlie_test_support as _;

mod delta;
mod git_scope;
mod git_scope_command_recovery;
mod ref_overlay;
mod sibling_attach;
mod sibling_fast_attach_identity;
mod sibling_snapshot_publication_limits;
mod sibling_snapshot_recovery;
mod sibling_working_set_attach;
mod snapshot_identity;
