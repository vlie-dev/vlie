// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file declaration indexes, symbol match ranking, library symbol search, and importable type queries.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An edit rebuilds only its module's declaration index. | a pure data structure or algorithm | REQ-8601 | `tests/crates/vlie-ide-tests/tests/it/workspace_symbol_index_contract.rs::an_edit_rebuilds_only_its_module` |
//! | Shared compilation files appear once in symbol results. | a pure data structure or algorithm | REQ-8600 | `tests/crates/vlie-ide-tests/tests/it/workspace_symbols.rs::shared_file_across_compilations_appears_once_in_workspace_symbols` |
//! | Camel-case matching runs linearly on long repeated humps and folds expanding Unicode humps consistently. | a pure data structure or algorithm | REQ-1344 | `tests/crates/vlie-ide-tests/tests/it/workspace_symbol_index_contract.rs::camel_case_handles_adversarial_humps_without_backtracking` |
//! | Shared source-set files appear once across multi-compilation workspace symbol queries. | a pure data structure or algorithm | REQ-8600 | `tests/crates/vlie-ide-tests/tests/it/workspace_symbols.rs::shared_file_across_compilations_appears_once_in_workspace_symbols` |

pub mod importable;
pub mod workspace_symbols;
