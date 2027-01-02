// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call applicability and overload selection, retained argument facts, smartcast selection, diagnostics, and delegate operator selection.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Branch type facts identify unknown types, complete open type arguments, and combine attributed Kotlin/Java branch types consistently. | pure data structure or algorithm | REQ-2200 | `tests/it/branch_type_facts.rs::is_unknown_identifies_resolved_error_and_unified_error_vars` |
//! | Branch type join computes common inferred types across primitives, literals, references, nullability, and error absorption in Java and Kotlin. | pure data structure or algorithm | REQ-2200 | `tests/it/branch_type_join.rs::identical_operands_return_immediately_in_java_and_kotlin` |
//! | Delegate operator selection resolves member and extension convention operators, ranks overloads, detects cross-type ambiguity, and extracts constraints. | pure data structure or algorithm | REQ-6356 | `tests/it/delegate_operator_selection/applies_and_members.rs::applies_checks_exact_subtype_arity_nullability_varargs_and_generics` |
//! | Invoke modifier checks emit `KOperatorModifierRequired` for unmarked invoke declarations while staying silent on valid, missing, or ambiguous lookups. | pure data structure or algorithm | REQ-6455 | `tests/it/invoke_modifier_checks.rs::report_missing_modifier_emits_diagnostic_only_for_non_empty_range` |
//! | Java nullability SAM resolution applies explicit/expected types, enforces JDK SAM flexibility checks (`K12001`/`K12017`), and records lowering facts. | pure data structure or algorithm | REQ-6151 | `tests/it/java_nullability_sam/flexibility_checks.rs::language_version_and_feature_matrix_controls_k12001_vs_k12017_and_explicit_args` |
//! | Kotlin call applicability verifies concrete subtyping, SAM and reflection callable references, untyped lambdas, nested PCLA calls, and generic bounds. | pure data structure or algorithm | REQ-6103 | `tests/it/kotlin_call_applicability/callable_refs.rs::concrete_callable_ref_direct_match_vs_inapplicable_and_non_functional_target` |
//! | Kotlin call diagnostics decide unique/ambiguous/undecided calls and emit `K06008` and `K11002`–`K11011` with accurate argument-count and mapping rules. | pure data structure or algorithm | REQ-6102, REQ-6103 | `tests/it/kotlin_call_diagnostics/ambiguity.rs::ambiguity_emits_k06008_for_several_and_clears_undecided_set` |
//! | Kotlin call selection filters by visibility, priority, callable-ref adaptation, SAM conversion, and specificity, and recovers mapped candidates before arity fallback. | pure data structure or algorithm | REQ-6103 | `tests/it/kotlin_call_selection/api_and_recovery.rs::empty_candidate_pool_returns_none_and_false_across_queries` |
//! | Postponed argument facts unwrap lambda block tails, collect branching leaves with Elvis nullability, and build joint lambda/branch arguments. | pure data structure or algorithm | REQ-6103 | `tests/it/postponed_argument_facts/branch_leaves.rs::lambda_tail_unwraps_blocks_and_stops_at_non_block_or_tail_less_block` |
//! | Unstable smartcast selection tries declared types before narrowed types (including `UnstableTypeTest` in `search_known`) and settles per-argument demands cleanly. | pure data structure or algorithm | REQ-6401 | `tests/it/unstable_smartcast/declared_copied_asserted.rs::take_declared_reverts_member_chain_and_records_unstable_type_test` |

/// Combines attributed branch types and completes their open type arguments.
pub mod branch_type_facts;
/// Computes the common inferred type of two attributed branch values.
pub mod branch_type_join;
/// Selects Kotlin delegate and conventional operator members.
pub mod delegate_operator_selection;
/// Checks the required Kotlin operator modifier on invoke declarations.
pub mod invoke_modifier_checks;
/// Checks Java SAM-constructor types in Kotlin calls.
pub mod java_nullability_sam;
/// Checks argument applicability for a Kotlin call candidate.
pub(crate) mod kotlin_call_applicability;
/// Diagnoses Kotlin argument mapping and call applicability errors.
pub mod kotlin_call_diagnostics;
/// Ranks applicable Kotlin call candidates.
pub mod kotlin_call_selection;
/// Reads retained partially completed call and branch facts.
pub mod postponed_argument_facts;
/// The uses that decide a Kotlin smart cast that isn't stable (SPC-1680).
pub mod unstable_smartcast;
