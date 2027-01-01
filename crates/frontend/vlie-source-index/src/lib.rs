// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source word filters, declaration tokens, subtype edges, and
//! source-path diagnostics.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Stored subtype edges equal the live ones, and list every declared type. | incremental recomputation | REQ-8305 | `tests/crates/vlie-name-resolution-tests/tests/it/source_subtype_edges.rs::stored_edges_equal_the_live_ones` |
//! | Building a file's subtype edges runs no full parse. | incremental recomputation | REQ-1007 | `tests/crates/vlie-name-resolution-tests/tests/it/source_subtype_edges.rs::the_index_runs_no_full_parse` |

pub mod declaration_tokens;
pub mod source_path;
pub mod subtype_edges;
pub mod unresolved_type;
pub mod word_filter;

pub use declaration_tokens::{DeclarationPart, for_each_declaration_token, walk_declarations};
pub use unresolved_type::{WrittenTypeName, unresolved_type_name};
