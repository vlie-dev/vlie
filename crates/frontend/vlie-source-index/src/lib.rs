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
//! | Warm-start subtype edge and link queries read persisted records without parsing. | incremental recomputation | REQ-8305 | `tests/crates/vlie-name-resolution-tests/tests/it/source_subtype_edges.rs::warm_start_reads_persisted_edges_and_links_without_parsing` |
//! | Declaration token walking visits signature tokens, expands Kotlin declaration stubs, and skips all block bodies. | pure data structure or algorithm | REQ-1831 | `tests/crates/vlie-name-resolution-tests/tests/it/source_declaration_tokens.rs::declaration_walk_covers_java_and_kotlin_bodies_and_stubs` |
//! | Source-path lookup handles root, trailing-slash, empty, and per-module entries, missing classes, and module descriptors. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/source_path_lookup.rs::source_path_covers_missing_classes_modules_and_root_entries` |
//! | Unresolved Java signature types classify `J06001`, `J06003`, `J06007`, and `J06010`, skipping restricted names. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/source_unresolved_type.rs::unresolved_type_name_classifies_simple_and_qualified_diagnostics` |
//! | Word filters accept every spelled identifier, Kotlin string-template reference, and convention, including zero-copy archived probes. | pure data structure or algorithm | REQ-1315 | `tests/crates/vlie-name-resolution-tests/tests/it/source_word_filter.rs::archived_word_filter_and_string_refs_match_without_deserializing` |

pub mod declaration_tokens;
pub mod source_path;
pub mod subtype_edges;
pub mod unresolved_type;
pub mod word_filter;

pub use declaration_tokens::{DeclarationPart, for_each_declaration_token, walk_declarations};
pub use unresolved_type::{WrittenTypeName, unresolved_type_name};
