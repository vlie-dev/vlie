// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared workspace discovery, GitHub API, Actions annotations, reporting,
//! worktree seeding, slot budgeting, and build-directory sweeping for Vlie's
//! development automation tasks.

#[cfg(test)]
use vlie_test_support as _;

pub mod actions;
pub mod filesystem;
pub mod github;
pub mod process;
pub mod report;
pub mod slots;
pub mod sweep;
pub mod workspace;
pub mod worktree;

pub use workspace::universal_newlines;
