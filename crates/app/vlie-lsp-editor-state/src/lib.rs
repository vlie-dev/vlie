// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP document identity, connection-owned buffers, read selection, and versioned editor
//! edits.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Non-increasing document versions preserve the accepted text and revision. | incremental recomputation | REQ-8798 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::stale_document_changes_do_not_replace_newer_text` |
//! | Reload preserves another connection's editor-owned overlay. | concurrency or cancellation | REQ-1085 | `tests/crates/vlie-lsp-tests/tests/it/session_replay.rs::resync_after_indexing_preserves_another_connections_overlay` |

pub mod working_set;
pub mod format_configs;
pub mod document;
pub mod library_documents;
pub mod overlays;
pub mod poison;
pub mod versioned_edits;
pub mod read_selection;
pub mod document_text;
