// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared JPMS fixture construction for graph and diagnostic companions.

/// Synthetic archives and class files.
pub mod archives;
/// Module graphs, compilation assignments, and query logs.
pub mod graphs;
mod project;

pub use project::Project;
