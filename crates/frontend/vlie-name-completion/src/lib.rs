// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Visible-name enumeration, candidate names, and completion query
//! capacity.

#[cfg(test)]
use vlie_test_support as _;

pub mod visible_names;
pub mod completion_types;

pub use visible_names::{visible_names_at};
pub use completion_types::{CompletionCandidate, CompletionCandidateKind};
