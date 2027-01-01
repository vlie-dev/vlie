// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Trigram indexes, regular expression filtering, and attached library
//! source search.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Search matches a complete scan while reading only the index candidates. | a pure data structure or algorithm | REQ-7433 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::a_search_equals_a_scan_and_reads_only_selected_files` |
//! | Shared attached source archives keep each classpath view's document path. | a pure data structure or algorithm | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes` |
//! | Library source text search preserves release suffixes across shared source archives with disjoint class views. | a pure data structure or algorithm | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes` |

#[cfg(test)]
use vlie_test_support as _;

pub mod text_search;
