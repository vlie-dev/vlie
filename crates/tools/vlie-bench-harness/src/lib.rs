// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared LSP client, javac facts oracle, server installer, and
//! benchmark recording harness.
//!
//! Reusable benchmark harness: javac fact derivation, stdio LSP client,
//! language-server descriptions and installation, process sampling, answer
//! judging, result recording, and regression comparison.

#[cfg(test)]
use vlie_test_support as _;

pub mod budgets;
pub mod compare;
pub mod facts;
pub mod install;
pub mod judge;
pub mod lsp_client;
pub mod outcome;
pub mod record;
pub mod sampler;
pub mod servers;
pub mod soak;
pub mod stats;
pub mod summary;
