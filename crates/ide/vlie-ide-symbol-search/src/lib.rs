// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file declaration indexes, per-module FSTs, symbol match ranking,
//! and library symbol search.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An edit rebuilds only its module's declaration index. | a pure data structure or algorithm | REQ-8601 | `workspace_symbols::tests::an_edit_rebuilds_only_its_module` |
//! | Shared compilation files appear once in symbol results. | a pure data structure or algorithm | REQ-8600 | `workspace_symbols::tests::shared_file_across_compilations_appears_once_in_workspace_symbols` |

#[cfg(test)]
use vlie_test_support as _;

pub mod workspace_symbols;
