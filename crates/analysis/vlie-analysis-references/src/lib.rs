// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked per-file reference indexes and use-site queries.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A diagnostic-stage query revalidates the shared reference index of another file after editing it. | incremental recomputation | REQ-9204 | `tests/it/reference_index_incremental.rs::diagnostic_stage_reads_and_revalidates_another_files_index` |
//! | Reference entries sort deterministically by range and kind. | pure data structure or algorithm | REQ-1332 | `tests/it/reference_ordering.rs::reference_entries_are_sorted_deterministically_by_range_and_kind` |
//! | Java `uses` and `provides` module directives index referenced types and qualifying packages. | pure data structure or algorithm | REQ-1332 | `tests/it/reference_index.rs::a_module_directive_references_the_types_it_names` |
//! | Static imports index inherited static members, overloads, and member types across Java and Kotlin. | pure data structure or algorithm | REQ-1332 | `tests/it/reference_index.rs::an_import_references_the_statics_its_class_inherits` |
//! | Shared file references index Javadoc `{@link}` and Markdown documentation links to declarations. | pure data structure or algorithm | — | `tests/it/reference_index.rs::shared_index_resolves_javadoc_references_to_declarations` |
//! | Usage contexts resolve receivers and expected types across Java and Kotlin edits. | incremental recomputation | — | `tests/it/reference_index_incremental.rs::usage_contexts_cross_file_java_and_kotlin_with_parity_and_invalidation` |

pub mod references;
