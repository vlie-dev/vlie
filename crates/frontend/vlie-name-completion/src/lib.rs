// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Visible-name enumeration, candidate names, and completion query
//! capacity.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Candidate equality accounts for every declaration identity field. | pure data structure or algorithm | — | `tests/crates/vlie-name-completion-tests/tests/it/completion_types.rs::candidate_equality_includes_every_declaration_identity_field` |
//! | Every completion candidate resolves to the reported declaration. | pure data structure or algorithm | REQ-2520 | `tests/crates/vlie-name-completion-tests/tests/it/visible_agreement.rs::every_listed_name_resolves_to_what_is_listed` |
//! | A candidate list contains each visible name only once. | pure data structure or algorithm | REQ-2520 | `tests/crates/vlie-name-completion-tests/tests/it/visible_agreement.rs::a_list_repeats_no_name` |
//! | Prefix filtering preserves the whole list’s candidate order. | pure data structure or algorithm | REQ-2521 | `tests/crates/vlie-name-completion-tests/tests/it/visible_agreement.rs::a_prefix_keeps_the_order_of_the_whole_list` |
//! | Explicit import completion is ordered deterministically. | pure data structure or algorithm | REQ-2520 | `tests/crates/vlie-name-completion-tests/tests/it/visible_imports.rs::explicit_import_visible_names_are_sorted_deterministically` |
//! | Completion observes the introduction of pattern variables. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-completion-tests/tests/it/visible_locals.rs::visible_names_follow_pattern_introduction` |
//! | Completion lists inherited members of extension receivers. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-completion-tests/tests/it/visible_members.rs::visible_names_include_what_an_extension_receiver_inherits` |
//! | A Kotlin file facade is a type candidate in Java only. | pure data structure or algorithm | REQ-3005 | `tests/crates/vlie-name-completion-tests/tests/it/visible_types.rs::kotlin_lists_no_file_facade_as_a_type_and_java_does` |
//! | All prefixes of a scope share one memoized name list. | incremental recomputation | REQ-2521 | `tests/crates/vlie-name-completion-tests/tests/it/visible_reuse.rs::one_list_serves_every_prefix_of_a_scope` |
//! | Edits preserving visible names reuse a scope’s candidate list. | incremental recomputation | — | `tests/crates/vlie-name-completion-tests/tests/it/visible_reuse.rs::an_edit_that_changes_no_name_leaves_a_list_uncomputed` |
//! | An evicted name list recomputes to equal candidates. | incremental recomputation | — | `tests/crates/vlie-name-completion-tests/tests/it/visible_reuse.rs::an_evicted_list_computes_to_an_equal_list` |
//! | A cancelled completion query can be rerun. | concurrency or cancellation | — | `tests/crates/vlie-name-completion-tests/tests/it/visible_reuse.rs::a_cancelled_list_is_computed_again` |
//! | Inherited package-private members require a same-package path. | pure data structure or algorithm | REQ-2520 | `tests/crates/vlie-name-completion-tests/tests/it/visible_members.rs::java_completion_respects_package_private_inheritance_paths` |
//! | Static import completion obeys the same inheritance path rule. | pure data structure or algorithm | REQ-2520 | `tests/crates/vlie-name-completion-tests/tests/it/visible_imports.rs::static_import_completion_respects_package_private_inheritance_paths` |
//! | Nested and inherited aliases are visible classifier candidates. | pure data structure or algorithm | REQ-2520 | `tests/crates/vlie-name-completion-tests/tests/it/visible_types.rs::kotlin_nested_typealias_is_a_visible_classifier` |
//! | DSL markers suppress hidden dispatch receiver completion. | pure data structure or algorithm | REQ-2520 | `tests/crates/vlie-name-completion-tests/tests/it/visible_members.rs::kotlin_completion_preserves_dsl_receiver_suppression` |
//! | Outer nested classifiers shadow file aliases in completion. | pure data structure or algorithm | REQ-2520, REQ-6953 | `tests/crates/vlie-name-completion-tests/tests/it/visible_types.rs::kotlin_outer_classifier_precedes_a_file_alias_in_completion` |

pub mod completion_types;
pub mod visible_names;

pub use completion_types::{CompletionCandidate, CompletionCandidateKind};
pub use visible_names::visible_names_at;
