// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-dependent branch coverage and exhaustiveness of Java switch and Kotlin when expressions.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Once every non-null value is covered, only an explicit null case or nullable positive type test covers null. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::negated_non_null_type_test_does_not_cover_null_case` |
//! | Coverage terminates on a cyclic sealed hierarchy and retains its self case. | pure data structure or algorithm | — | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::cyclic_sealed_hierarchy_coverage_terminates` |
//! | Deep or pattern checks without stack overflow. | pure data structure or algorithm | — | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::deep_or_pattern_checks_without_stack_overflow` |
//! | Boolean value conditions match their exact cases and unrelated positive type tests cover neither. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::value_conditions_match_only_the_exact_case` |
//! | A positive type test covers a leaf through its ancestor while a negated test excludes both ancestors and descendants. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::negated_type_condition_excludes_both_ancestor_and_descendant` |
//! | Domain distinguishes boolean enum sealed and open types. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::domain_distinguishes_boolean_enum_sealed_and_open_types` |
//! | Boolean coverage uses only recorded facts and unguarded arms. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::boolean_coverage_uses_only_recorded_facts_and_unguarded_arms` |
//! | Unresolved selector has no coverage and open selector requires a supertype. | error path that no source file can reach | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::unresolved_selector_has_no_coverage_and_open_selector_requires_a_supertype` |
//! | Switch expression, pattern labels, and selector types determine Java exhaustiveness obligations. | pure data structure or algorithm | REQ-5051 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::java_switch_exhaustiveness_depends_on_expression_labels_and_selector_type` |
//! | Null and record patterns require enhanced switch coverage. | pure data structure or algorithm | REQ-5051 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::java_null_and_record_patterns_make_a_switch_enhanced` |
//! | Only stable data-flow exclusions reduce the required coverage. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::data_flow_exclusions_are_counted_but_unstable_exclusions_are_not` |
//! | Nullable Boolean requires a null case or nullable type test. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::nullable_boolean_needs_null_case_or_nullable_type_test` |
//! | Compound subject obligations depend on component origin and Kotlin language and compiler versions, and implied sealed supertypes do not impose obligations. | configuration | REQ-1177 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::compound_subject_coverage_obligation_depends_on_component_origin_and_version` |
//! | Expect declarations and guarded entries do not establish exhaustiveness. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::expect_domains_and_guarded_arms_remain_uncovered` |
//! | Each enum branch covers its own entry. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::enum_entries_cover_only_their_own_case` |
//! | The published approximation of a captured subject keeps its component origin and compiler-specific obligation. | configuration | REQ-1177 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::finalized_subject_capture_origin_controls_statement_coverage_obligation` |
//! | Published exclusions and progress exclusions cover the same type and object cases. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::finalized_excluded_type_and_object_value_match_progress_coverage` |
//! | The progress and published enum or object definitions resolve to their own exact cases. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::enum_and_object_conditions_resolve_from_published_path_and_field_records` |
//! | The non-null bottom type has no cases and its nullable form has only null. | pure data structure or algorithm | — | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::bottom_subject_is_exhaustive_except_for_the_nullable_value` |
//! | An incomplete or empty sealed domain cannot prove required coverage. | pure data structure or algorithm | — | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::missing_permitted_children_and_empty_sealed_domains_are_unknown` |
//! | A non-null intersection component means no null case is required. | pure data structure or algorithm | REQ-7557 | `tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs::intersection_with_non_null_component_removes_nullable_case_requirement` |

/// Determines type-dependent branch coverage of Java switches and Kotlin when expressions.
pub mod flow_match;
