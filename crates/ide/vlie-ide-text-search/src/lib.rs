// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Trigram indexes, regular expression filtering, and attached library
//! source search.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Search matches a complete scan while reading only the index candidates. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::a_search_equals_a_scan_and_reads_only_selected_files` |
//! | Shared attached source archives keep each classpath view's document path. | a pure data structure or algorithm | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes` |
//! | Library source text search preserves release suffixes across shared source archives with disjoint class views. | a pure data structure or algorithm | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes` |
//! | Trigrams are sorted, unique and ASCII-folded. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::trigrams_are_sorted_unique_and_ascii_folded` |
//! | Planner fallbacks agree with a full regex scan at expansion limits. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::planner_matches_full_scan_at_exact_class_and_alternation_boundaries` |
//! | Edits update trigram candidates without replacing unrelated file indexes. | incremental recomputation | REQ-8357 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::editing_one_file_rebuilds_its_trigrams_and_changes_candidates` |
//! | Whole-word matches honor character and identifier boundaries. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::whole_word_search_observes_identifier_boundaries_and_byte_offsets` |
//! | Persisted trigrams are reused only while their content is current and healthy. | a port contract or isolated crate boundary using vlie-test-mocks | REQ-8304 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::persisted_trigrams_are_read_only_for_the_matching_content` |
//! | An unavailable library archive adds no matches. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::dependency_search_skips_unavailable_source_archives` |
//! | Persisted postings filter out closed files without loading their text. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8304, REQ-8357 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::persisted_postings_exclude_closed_files_without_loading_their_text` |
//! | One result limit preserves complete UTF-8 ranges in workspace order. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::result_limits_keep_workspace_order_and_never_split_multibyte_matches` |
//! | Cancellation propagates instead of delivering a partial search. | concurrency or cancellation | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::cancellation_is_propagated_instead_of_returning_partial_matches` |
//! | Exact string expansion limits retain each necessary partial trigram condition. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::exact_product_limit_drops_only_cross_boundary_trigram_constraints` |
//! | Byte and Unicode class limits preserve every possible match. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::class_size_limit_applies_to_unicode_and_byte_classes_without_losing_matches` |
//! | Zero-width matches report only valid UTF-8 byte boundaries. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::empty_and_zero_width_regexes_report_only_utf8_boundaries` |
//! | Compilation views of one physical source are searched once in workspace order. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::multi_compilation_source_views_are_read_once_in_workspace_order` |
//! | Limits count confirmed matches and stop reading after reaching the bound. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::length_and_limit_count_matches_instead_of_candidate_files` |
//! | Malformed, empty and unreadable attachments preserve workspace matches. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::malformed_empty_and_unreadable_source_entries_leave_workspace_results_intact` |
//! | Source-root searches keep postings across unrelated module edits. | incremental recomputation | REQ-8357 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::a_scoped_text_search_reuses_its_postings_after_an_unrelated_module_edit` |
//! | Generated combinations of supported regex forms agree with an unfiltered scan. | a property over generated input | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::a_generated_small_regex_matrix_matches_an_unfiltered_scan` |
//! | Workspace limits and scopes avoid unnecessary source archive calls. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8609 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::limits_and_workspace_scopes_do_not_touch_the_source_reader` |
//! | A closed candidate that disappears during loading cancels the search. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::a_closed_candidate_that_disappears_cancels_the_whole_search` |
//! | Large literal alternations retain every branch across the exact expansion limit. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::large_literal_alternations_keep_every_branch_without_admitting_unrelated_files` |
//! | An unadvertised persisted trigram table cannot replace a current source index. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-8304 | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::an_unadvertised_trigram_table_is_ignored_even_when_matching_bytes_are_present` |
//! | Invalid patterns and zero limits do not read lazy sources or attached archives. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-ide-text-search-tests/tests/search.rs::invalid_regexes_and_zero_limits_perform_no_lazy_source_or_archive_reads` |

pub mod text_search;
