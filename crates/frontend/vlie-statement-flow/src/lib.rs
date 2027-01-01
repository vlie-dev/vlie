// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java statement normal-completion graph traversal.

#[cfg(test)]
use vlie_test_support as _;

mod reader;
pub use reader::{CompletionReader, Liveness, RegionState, graph_for_body};
