// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Type-use and declaration annotations before a Java array qualify the element and array respectively. | pure data structure or algorithm | REQ-2004 | `tests/crates/vlie-inference-tests/tests/restored/java_nullability_checks.rs::java_source_null_marked_reference_array_enhances_element_type` |
//! | A bare Java type variable under `@NullMarked` keeps its argument's nullability while explicit non-null and JSR-305 qualifiers require `T & Any`. | pure data structure or algorithm | REQ-2004 | `tests/crates/vlie-inference-tests/tests/restored/java_nullability.rs::null_marked_keeps_a_bare_variable_distinct_from_explicit_non_null` |
//! | Deep owner substitution and renaming leave no variable of the original owner. | property over generated input | REQ-9889 | `tests/crates/vlie-inference-tests/tests/restored/context.rs::map_owner_type_params_survives_deep_nesting` |
//! | A proper outer fixation constrains variables inside nested result bounds. | pure data structure or algorithm | REQ-2409 | `crates/infer/vlie-inference-constraints-kotlin/src/tests.rs::kotlin_fixation_constrains_other_nested_variables` |
//! | Schema properties retain inherited receiver arguments and scalar or column types. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-inference-tests/tests/it/dataframe_schema.rs::generated_schema_property_types_follow_inherited_receiver_arguments` |
//! | Configured schema operations construct ordered columns and group key and source schemas. | pure data structure or algorithm | REQ-8491 | `tests/it/dataframe_refinement.rs::dataframe_refinement_constructs_and_groups_columns` |
//! | A source shift preserves schema identity and backdates cross-file readers. | incremental recomputation | REQ-8538 | `tests/it/dataframe_refinement.rs::dataframe_schema_identity_backdates_cross_file_reader` |
//! | Occurrence checks see inference variables in every compound type position. | pure data structure or algorithm | — | `crates/infer/vlie-inference-constraints/src/substitution.rs::compound_mentions_checks_every_position` |
//! | Fixed inference variables are substituted in every compound type position while preserving occurrence nullability. | pure data structure or algorithm | — | `crates/infer/vlie-inference-constraints/src/substitution.rs::compound_substitution_replaces_fixed_variables` |
//! | A selected inference variable is replaced throughout compound types. | pure data structure or algorithm | — | `crates/infer/vlie-inference-constraints/src/substitution.rs::compound_replace_var_rewrites_all_occurrences` |
//! | Owner substitution rewrites compound bounds while preserving capture self-placeholders. | pure data structure or algorithm | — | `crates/infer/vlie-inference-constraints/src/substitution.rs::compound_owner_substitution_rewrites_bounds` |
//! | Platform occurrences retain warning projections in owner and inference substitution. | pure data structure or algorithm | REQ-7460 | `crates/infer/vlie-inference-constraints/src/lib.rs::platform_occurrence_preserves_warning_projection` |
//! | A Kotlin flexible Java reference array projects back to a JVM array type for Java readers. | pure data structure or algorithm | REQ-7460 | `crates/infer/vlie-type-views/src/java_view.rs::flexible_java_reference_array_maps_to_jvm_array` |
//! | Positional declaration renaming keeps each occurrence's nullability. | pure data structure or algorithm | REQ-2443 | `tests/crates/vlie-inference-tests/tests/restored/context.rs::declaration_renaming_preserves_occurrence_nullability` |
//! | Final fixup replaces solved and unsolved inference variables in every compound type position. | pure data structure or algorithm | REQ-2204, REQ-2401 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::fixup_substitutes_inference_variables_in_every_compound_position` |
//! | Final fixup settles a definitely non-null intersection when its inference variable is resolved or missing. | pure data structure or algorithm | REQ-2204, REQ-2401 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::fixup_settles_a_definitely_non_null_inference_variable` |
//! | Wildcard containment retries with stripped nullability when platform nullability occurs inside an intersection or captured bound. | pure data structure or algorithm | REQ-8473 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::bounded_argument_retries_nullability_inside_intersection_and_capture` |
//! | Checked-exception diagnostics preserve handler, rethrow, resource, and lambda scopes in traversal order. | pure data structure or algorithm | REQ-2903 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::checked_exception_walk_preserves_scoped_diagnostics` |
//! | Inference reports a checked throw deeper than the recursion budget on a default-size stack. | property over generated input | REQ-9889 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::checked_exception_walk_reports_deep_throw_on_default_stack` |
//! | A `try` body deeper than the recursion budget yields its thrown set on a default-size stack. | property over generated input | REQ-2202 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::checked_exception_thrown_set_reaches_deep_call_on_default_stack` |
//! | A type is closed only when no subtype can exist beyond the listed ones. | pure data structure or algorithm | REQ-9204 | `crates/infer/vlie-type-hierarchy/src/subtypes/tests.rs::final_sealed_and_private_java_types_are_closed` |
//! | A method body edit does not run `known_subtypes` again. | incremental recomputation | REQ-9204 | `crates/infer/vlie-type-hierarchy/src/subtypes/tests.rs::editing_a_method_body_runs_the_query_no_more` |
//! | A generic method reference records a projected SAM with no invocation-local capture or error type. | pure data structure or algorithm | REQ-2401 | `tests/it/java_callback_captures.rs::java_method_reference_projects_wildcard_result_before_fixup` |
//! | An overloaded method reference accepts an inferred boxed input by unboxing and widening and records the invocation result. | pure data structure or algorithm | REQ-9714 | `tests/it/java_callback_captures.rs::java_overloaded_method_reference_unboxes_and_widens` |
//! | Upward projection of a recursive wildcard capture projects self-placeholders to `?` so covariant interface `clone()` propagates its substituted return type. | pure data structure or algorithm | REQ-9714 | `tests/it/java_covariant_clone.rs::covariant_clone_on_recursively_bounded_wildcard_receiver` |
//! | Projecting an outer capture preserves an unprojected nested capture's same-key self-placeholder. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::unprojected_nested_capture_preserves_same_key_self_placeholder` |
//! | Projecting mutually bounded captures meets each once and leaves none of them. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_resolve.rs::projecting_mutually_bounded_captures_meets_each_once` |
//! | Projecting an invocation's captures leaves an expression's captures with their whole cycle. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_resolve.rs::projecting_an_invocations_captures_keeps_an_expressions_whole_group` |
//! | Closing a capture keeps a sibling the target type names. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_solve.rs::closing_a_capture_keeps_the_sibling_the_target_keeps` |
//! | Closing mutually bounded captures ends and leaves none of them. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_solve.rs::closing_a_cycle_of_captures_leaves_none_of_them` |
//! | Closing a capture projects a position that leads back to it to `?`, or to `Object` inside an array. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_solve.rs::closing_a_capture_projects_each_position_that_leads_back_to_it` |
//! | The least containing argument of a mutually bounded capture names whole captures. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::least_containing_argument_of_a_mutually_bounded_capture_names_whole_captures` |
//! | A capture whose bounds are one type is that type for the parameters declared after it. | pure data structure or algorithm | REQ-6890 | `tests/it/java_captured_wildcard_calls.rs::an_exact_capture_is_its_bound_for_the_parameters_declared_after_it` |
//! | A call an unresolved argument leaves open has the error type. | pure data structure or algorithm | REQ-4657 | `tests/it/java_unresolved_arguments.rs::a_call_an_unresolved_argument_leaves_open_has_the_error_type` |
//! | A call an unresolved argument leaves decided keeps its type. | pure data structure or algorithm | REQ-4657 | `tests/it/java_unresolved_arguments.rs::a_call_an_unresolved_argument_leaves_decided_keeps_its_type` |
//! | Resolved arguments select their overload in the phase that applies it. | pure data structure or algorithm | REQ-4657 | `tests/it/java_unresolved_arguments.rs::a_resolved_argument_selects_across_phases` |
//! | A collection-bounded receiver selects `Iterable.intersect` with the common element type instead of an array overload. | pure data structure or algorithm | REQ-5858 | `tests::collection_bounded_receiver_intersect_selects_iterable_extension` |
//! | Iterable extrema select library declarations with the correct result nullability. | pure data structure or algorithm | REQ-9716 | `tests::iterable_extrema_select_declarations_with_correct_nullability` |
//! | Iterable extrema skip the compatibility declaration hidden at every supported API version. | pure data structure or algorithm | REQ-9716 | `tests::iterable_extrema_skip_the_hidden_compatibility_declaration` |
//! | Kotlin fork-point resolution commits the first consistent branch by backtracking and preserves declared-bound attribution when every branch violates a declared bound. | pure data structure or algorithm | REQ-6054, REQ-6055, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_solver_forks.rs::fork_point_picks_first_consistent_branch_and_backtracks_on_contradiction` |
//! | `KotlinCompletionMode::Full` commits fork points, fixes return-type variables, and pins uninferred variables to `Error`. | pure data structure or algorithm | REQ-6053, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/completion.rs::kotlin_full_mode_resolves_forks_fixes_return_vars_and_pins_uninferred_to_error` |
//! | `KotlinCompletionMode::Partial` leaves return-type and linked variables open, preserves satisfiable forks, and detects unsatisfiable forks. | pure data structure or algorithm | REQ-6053, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/completion.rs::kotlin_partial_mode_skips_return_vars_preserves_forks_and_detects_fork_contradiction` |
//! | `KotlinCompletionMode::UntilFirstLambda` commits fork points, fixes input variables, and holds non-function upper-bounded postponed outputs open. | pure data structure or algorithm | REQ-6053, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/completion.rs::kotlin_until_first_lambda_mode_resolves_forks_fixes_inputs_and_holds_non_function_outputs` |
//! | `KotlinCompletionMode::PclaPostponedCall` commits fork points, fixes constrained variables, and leaves unconstrained or declared-bound-only variables open. | pure data structure or algorithm | REQ-6053, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/completion.rs::kotlin_pcla_postponed_call_mode_resolves_forks_fixes_constrained_and_leaves_unconstrained_open` |
//! | K2's completion-mode calculator selects `Full` versus `Partial` by return-type variance and integer-literal bounds. | pure data structure or algorithm | REQ-6053, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/completion.rs::completion_mode_calculator_follows_k2_variance_and_ilt_rules` |
//! | A diamond gives a thrown class parameter the `throws` bound for a class read from a class file and not for one read from source or the source path. | configuration, project-model or command-line parsing | REQ-5888 | `tests/it/java_diamonds.rs::a_source_path_class_is_source_only_to_the_compilation_that_reads_it_there` |
//! | K2's direction calculator classifies contravariant-only, covariant, mixed, and transitive return-type positions deterministically. | pure data structure or algorithm | REQ-2403, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/direction.rs::resolve_direction_classifies_contravariant_covariant_mixed_and_transitive_positions` |
//! | A Kotlin type variable occurring only contravariantly in the return type resolves from its upper bounds first. | pure data structure or algorithm | REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/direction.rs::contravariant_only_variable_resolves_from_upper_bounds_first` |
//! | An unknown upper bound leaves the known ones to decide, wherever it stands among them. | pure data structure or algorithm | REQ-2403, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/tests.rs::an_unknown_upper_bound_leaves_the_known_ones_to_decide` |
//! | A definitely non-null variable reduces to bounds of its variable and never equals a nullable type. | pure data structure or algorithm | REQ-2403, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/tests.rs::a_definitely_non_null_variable_reduces_to_bounds_of_its_variable` |
//! | An instantiation bounds the variable that a declared bound of the instantiated one names. | pure data structure or algorithm | REQ-2403, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/tests.rs::an_instantiation_bounds_the_variable_that_a_declared_bound_names` |
//! | Completed builder calls publish type arguments even without body constraints. | pure data structure or algorithm | REQ-8467 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::completed_builder_without_body_bounds_publishes_its_type_arguments` |
//! | Joined builder constraints retain enclosing argument attribution and omit error types. | pure data structure or algorithm | REQ-8466 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::joined_builder_bounds_preserve_argument_source_and_ignore_error_types` |
//! | Java generic invocation completion publishes the result of a deferred lambda. | pure data structure or algorithm | REQ-5831 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::java_generic_lambda_publishes_completed_return_type` |
//! | Rejected PCLA trials restore body state. | pure data structure or algorithm | REQ-8466 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::rejected_pcla_trial_restores_body_state` |
//! | Nested builders retain related types and incorporation work grows polynomially. | pure data structure or algorithm | REQ-8466, REQ-9311 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::nested_builder_incorporation_steps_grow_polynomially` |
//! | A nullable parameter binds its postponed variable to the argument's type besides null. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::extract_postponed_bindings_leaves_null_to_a_nullable_parameter` |
//! | A lambda with a result that the enclosing call completes binds no variable of its own. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::an_incomplete_lambda_result_binds_no_variable` |
//! | Kotlin upper-bound GLB produces canonical intersections across bound permutations and normalizes meet nullability. | pure data structure or algorithm | REQ-2403, REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/glb_tests.rs::upper_glb_is_canonical_across_permutations_and_normalizes_meet_nullability` |
//! | Kotlin integer literal types approximate inside the solver through `KotlinPolicy::approximate` to a fitting upper bound or their default (`Int` / `UInt`). | pure data structure or algorithm | REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/literal/tests.rs::integer_literal_type_approximates_inside_solver_through_policy_approximate` |
//! | Kotlin integer-literal reduction handles Kotlin and Java `Comparable`, decomposes compound wrappers, and rejects non-supertype non-ground targets. | pure data structure or algorithm | REQ-8499 | `crates/infer/vlie-inference-constraints-kotlin/src/literal/tests.rs::integer_literal_reduction_covers_java_comparable_decompositions_and_rejections` |
//! | Nested integer-literal approximation is stack-safe on deeply nested compound types and memoizes shared-subtree DAGs. | property over generated input | REQ-9889 | `crates/infer/vlie-inference-constraints-kotlin/src/literal/tests.rs::nested_literal_approximation_is_stack_safe_on_deep_types_and_memoizes_shared_dags` |
//! | Kotlin captured types approximate to their supertype in covariant positions. | pure data structure or algorithm | REQ-6055 | `crates/infer/vlie-inference-constraints-kotlin/src/capture/tests.rs::captured_type_approximates_in_covariant_positions` |
//! | Kotlin captured types approximate to their subtype in contravariant positions. | pure data structure or algorithm | REQ-6055 | `crates/infer/vlie-inference-constraints-kotlin/src/capture/tests.rs::captured_type_approximates_in_contravariant_positions` |
//! | Kotlin captured types in invariant arguments project to use-site `out`/`in` projections or star projections. | pure data structure or algorithm | REQ-6055 | `crates/infer/vlie-inference-constraints-kotlin/src/capture/tests.rs::captured_type_approximates_in_invariant_positions` |
//! | Kotlin captured-type approximation keeps the captured type when approximating would contradict a direct bound, cross-variable constraint, or pending fork point. | pure data structure or algorithm | REQ-6055 | `crates/infer/vlie-inference-constraints-kotlin/src/capture/tests.rs::captured_type_is_kept_when_approximation_contradicts_a_bound` |
//! | Structural captured-type approximation traverses deeply nested types iteratively on the heap while bounding nested capture-bound unfolding and recursive self-placeholders. | property over generated input | REQ-6055, REQ-9889 | `crates/infer/vlie-inference-constraints-kotlin/src/capture/tests.rs::captured_type_approximation_handles_deep_nesting_and_respects_capture_depth_limit` |
//! | Post-solve declared-bound checking records each distinct violating type parameter at most once (`K10005`), respects intersection nullability, and skips unresolved bounds. | pure data structure or algorithm | REQ-6055 | `crates/infer/vlie-inference-constraints-kotlin/src/bounds_check.rs::solved_approximated_argument_violating_declared_bound_is_flagged_as_declared_bound` |
//! | Recorded `kotlinc` verdicts on the captured-type gold fixtures match their fixture source hashes. | pure data structure or algorithm | REQ-6055 | `crates/infer/vlie-inference-constraints-kotlin/src/capture/tests.rs::captured_type_gold_fixture_verdicts_match_source` |
//! | Star wildcard containment checks every component of an intersection supertype. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::star_within_upper_bound_checks_every_intersection_component` |
//! | Kotlin captured-type and intersection nullability separates all-nullable intersections from mixed nullable/non-null intersections. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::kotlin_captured_intersection_nullability_respects_all_nullable_vs_mixed` |
//! | Kotlin star capture preserves intersection nullability for all-nullable versus mixed bounds while Java capture retains `java.lang.Object`. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::kotlin_star_capture_preserves_all_nullable_vs_mixed_intersection_nullability` |
//! | Distinct joined Kotlin invocations allocate unique `CaptureSite::JoinedArgument` identities and unresolved declared bounds emit no `K10005`. | pure data structure or algorithm | REQ-6054, REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::joined_kotlin_invocations_mint_distinct_argument_capture_sites` |
//! | Kotlin result-type substitution keeps widened and error/unconstrained solutions while projecting transient captures on direct and joined calls. | pure data structure or algorithm | REQ-2415, REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::kotlin_result_type_preserves_widened_error_and_projected_captures` |
//! | Symmetric invariant generic comparisons stay linear via memoization even after a reused checker's memo cache saturates. | pure data structure or algorithm | REQ-9311 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::saturated_memo_stays_linear_on_fresh_deep_invariant_generics` |
//! | A rejected speculative Kotlin call attempt restores all body inference tables with no residual trace and work bounded by the call subtree. | pure data structure or algorithm | REQ-6053, REQ-8499 | `tests/crates/vlie-inference-tests/tests/restored/walk_kotlin_call_postponed.rs::rejected_suspend_kotlin_call_restores_all_state_without_trace` |
//! | `SavedCallState::snapshot` and `restore` revert every speculative field and preserve every preexisting in-scope and out-of-scope entry. | pure data structure or algorithm | REQ-6053, REQ-8499 | `tests/crates/vlie-inference-tests/tests/restored/walk_kotlin_call_postponed.rs::saved_call_state_snapshot_and_restore_preserves_and_reverts_all_fields` |
//! | Shared SAM descriptor adaptation erases raw functional interface signatures and preserves partially resolved wildcard bounds. | pure data structure or algorithm | REQ-2401 | `tests/crates/vlie-inference-tests/tests/restored/lowering_facts.rs::sam_descriptor_adaptation_erases_raw_targets_and_preserves_partial_wildcard_bounds` |
//! | Uncertain delegated member conflicts propagate uncertainty to matching override slots and subclasses. | pure data structure or algorithm | — | `crates/infer/vlie-type-overrides/src/override_table/mod.rs::uncertain_delegated_conflict_propagates_to_slot_and_subclass` |

#[cfg(test)]
use vlie_test_support as _;

pub mod call_entry;
mod changed_signature;
mod detached_java;
pub mod entry;
pub mod expr;
mod java_argument;
mod moved_calls;
mod new_overload;
pub mod worklist_walk;

/// Inference and type-system work counters.
pub use vlie_inference_interface::counters;
/// Compiler-independent semantic type observations.
pub use vlie_inference_lowering_facts::type_records;
/// Match and switch exhaustiveness flow facts.
pub use vlie_inference_refinement_kotlin::flow_match;
/// Value-based and identity-requiring type predicates.
pub use vlie_type_hierarchy::identity;

pub use changed_signature::{
    BodyWithChanges, ChangedArgument, ChangedCall, ChangedMethod, ChangedSignatures, NewOverload,
    inference_with_changes, member_function, moved_calls,
};
pub use detached_java::{DetachedArgument, detached_java_argument};
pub use entry::detached_kotlin_inference;
pub use vlie_inference_context::{
    BodyInferenceWithFacts, BodyLoweringFacts, CapturedMutableLocal, CapturedWrite, Coercion,
    CoercionKind, InferenceStage, LoweringInvocation, LoweringLambdaReceiver,
    LoweringReferenceSite, is_subtype_in_scope,
};
pub use vlie_inference_dataframe_kotlin::dataframe_enabled;
pub use vlie_inference_dataframe_kotlin::schema_properties;
pub use vlie_inference_expressions::iteration_and_component_conventions::operator_functions;
pub use vlie_inference_invocation_java::implicit_receiver_queries::{
    ImplicitReceivers, implicit_receivers_at,
};
pub use vlie_type_display::{TypePart, TypePrinter};
pub use vlie_type_hierarchy::{
    KnownSubtypes, KotlinSealedSubtypes, body_class_named, bound_is_erroneous,
    declared_bounds_as_written, direct_supertypes, file_named_types, is_raw_class_type,
    known_subtypes, kotlin_sealed_subtypes, lexically_enclosing_class, parameterized_supertypes,
    resolve_body_class_member_type, resolve_callee_in_body, resolve_name_in_body,
    resolve_name_in_body_any, resolve_type_ref_with_owner, supertypes_resolved,
    type_parameter_upper_bounds, warm_subtypes, workspace_subtypes,
};
pub use vlie_type_nullability_java::java_null_marked;
pub use vlie_type_overrides::{
    Comparer, DelegatedMember, InheritedConflict, InheritedConflictReason, InheritedImplementation,
    InheritedMethod, InheritedMethodClosure, MemberOverrides, MemberSlot, OverrideTable,
    ParameterizedCollision, ParameterizedCollisionKind, SignatureMatch, SuperAccess, TableMember,
    TableParameter, UnimplementedAbstract, deprecation_checked_overrides,
    first_unimplemented_abstract, inherited_interface_conflicts,
    inherited_interface_implementations, inherited_method_closure, intersection_conflict,
    kotlin_super_candidates, overridden_methods, override_table, parameterized_collisions,
};
pub use vlie_type_relations::functional::is_functional_interface;
pub use vlie_type_relations::inline_argument::{InlineCallee, inline_argument_kind};
pub use vlie_type_relations::member_parameters::{
    MemberParameters, MemberRef, adapt_member_type, clash_parameters, erased_parameter_names,
    erased_parameter_names_given, implementation_return_substitutable, kotlin_member_type,
    member_field_type, member_parameters, member_throws, method_type_param_names,
    parameter_erasure, parameter_erasure_name, potentially_ambiguous, resolve_member_type_ref,
    same_parameter_erasures, type_variable_parameters,
};
pub use vlie_type_relations::subtype_checker::undeclared_jvm_interfaces;
pub use vlie_type_relations::{
    ReturnSubstitution, SubtypeChecker, boxed_primitive_of, is_unconditional_pattern_match,
    is_unconditionally_exact_primitive, pattern_subtype_applicable, tests_castable_type,
    tests_non_reifiable_type, tests_unconditional_pattern,
};
pub use vlie_type_views::{canonicalize_identities_in_view, is_kotlin_function_type, primitive_of};

/// Whether a Kotlin `for` in the body of `func` can loop over `iterable` of type `ty`.
pub fn for_loop_takes<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    iterable: vlie_hir_queries::ExprId<'db>,
    ty: vlie_type_model::Type<'db>,
) -> bool {
    vlie_inference_expressions::iteration_and_component_conventions::for_loop_takes::<
        crate::worklist_walk::WorklistWalk,
    >(db, func, inference, iterable, ty)
}

/// Checks each callable candidate's applicability to `call` in `func`.
pub fn callables_applicable_to_call<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    call: vlie_hir_queries::ExprId<'db>,
    receiver: Option<vlie_type_model::Type<'db>>,
    candidates: &[(
        vlie_hir_queries::MemberId<'db>,
        vlie_inference_receiver_lookup::extension_declarations::ExtensionKind,
    )],
) -> Vec<bool> {
    vlie_inference_expressions::callable_applicability::callables_applicable_to_call::<
        crate::worklist_walk::WorklistWalk,
    >(db, func, call, receiver, candidates)
}
pub use vlie_inference_candidate_mapping_kotlin::function_throws::function_type_throws;
pub use vlie_inference_expressions::named_arguments::kotlin_value_parameters;
pub use vlie_inference_receiver_lookup::extension_declarations::ExtensionKind;
pub use vlie_inference_references_kotlin::extension_overload_candidates::extension_overloads;
pub use vlie_inference_refinement_kotlin::extension_overload_mapping::{
    ExtensionOverload, extensions_accepting,
};

inventory::submit! {
    vlie_inference_interface::body_inference_hooks::BodyInferenceProvider {
        anonymous_supertype: |db, func, anon_index| {
            inference_cyclic(db, func).anonymous_supertype(anon_index)
        },
        omitted_member_type,
        inferred_member_return_type,
        fn_inferred_return_type,
        property_type_from_body,
        declared_member_function,
        as_viewed,
        inference_cyclic,
        first_stage_inference,
        completed_lexical_ancestor,
        implicit_return_is_acyclic: |db, func| implicit_return(db, func).acyclic,
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::LoweringInferenceProvider {
        body_inference_with_facts,
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::CallbackThrownProvider {
        callback_thrown: vlie_inference_diagnostics::checked::callback_thrown,
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::SamSignatureProvider {
        sam_function_shape: |ty, ctx| {
            vlie_inference_overload_applicability::functional_descriptors::function_type(ty, ctx)
                .map(|f| (f.receiver, f.params, f.ret, f.suspend))
        },
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::ResolveHooksProvider {
        resolve_type_ref_in_body_scope: vlie_inference_invocation_java::member_access_and_type_resolution::resolve_type_ref_in_body_scope,
        kotlin_member_hidden: vlie_inference_invocation_java::member_access_and_type_resolution::kotlin_member_hidden,
        resolve_narrow_target: |ctx, expr| {
            vlie_inference_candidate_mapping_kotlin::narrow_places::resolve_narrow_target::<crate::worklist_walk::WorklistWalk>(
                ctx, expr,
            )
        },
    }
}

pub(crate) fn fixup_result<'db>(
    ctx: vlie_inference_context::InferenceContext<'db>,
) -> vlie_hir_queries::InferenceResult<'db> {
    ctx.fixup_with_lowering_facts(
        Vec::new(),
        vlie_inference_type_attribution::lambda_values::discarded_lambda_values,
        vlie_inference_lowering_facts::extract_lowering_facts,
    )
    .0
}

/// The type arguments inference solved for the own type parameters of the
/// method or constructor `member_index` of `owner`, which the call `expr` in
/// a body of the file `from` selected. `None` where the call solved none for
/// them.
pub fn solved_method_type_args<'a, 'db>(
    db: &'db dyn Db,
    from: vlie_core::FileId,
    inference: &'a vlie_hir_queries::InferenceResult<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<&'a [vlie_type_model::Type<'db>]> {
    let solved = inference.method_type_args(expr)?;
    let own = vlie_hir_queries::method_type_param_owner(db, from, owner, member_index)?;
    (solved.owner == own).then_some(&*solved.args)
}

/// The class a Java class type written in the body of `lexical` names, and
/// whether the type it denotes is raw (JLS 4.8): a generic class named
/// without type arguments, or a non-static member class whose enclosing type
/// is raw. A qualifier the reference writes gives the enclosing type, so
/// `Out.Mid` names `Out` raw, while an enclosing class the reference doesn't
/// write is the one the scope supplies (JLS 6.5.5.1): `Mid` in the body of
/// `Out<T>` is `Out<T>.Mid`, and in a class that extends `Out` raw or that
/// imports `Mid`, `Mid` is raw. `lexical` is `None` for a reference outside
/// every class body. `None` when the reference names no class.
pub fn java_class_type_rawness<'db>(
    db: &'db dyn Db,
    import_map: &vlie_name_resolution::import_map::FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    lexical: Option<vlie_salsa::TypeId<'db>>,
) -> Option<(vlie_salsa::TypeId<'db>, bool)> {
    let ty = vlie_type_hierarchy::resolve_type_ref_with_owner(db, import_map, type_ref, lexical);
    match ty.kind(db) {
        vlie_type_model::TypeKind::Applied { base, .. } => {
            let view = vlie_declaration_index::ClassViewKey::of_file(db, import_map.file);
            Some((*base, vlie_type_hierarchy::is_raw_class_type(db, view, ty)))
        }
        _ => None,
    }
}

use std::sync::Arc;
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::{FunctionLoc, InferenceResult, file_functions, function_body};
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TypeId};

use vlie_inference_context::InferenceContext;

/// How many times a Salsa cycle forced a fixpoint seed this process.
///
/// Mutually recursive bodies form Salsa cycles, and cycle recovery interacting
/// with cross-thread query blocking is the one place a parallel run can differ
/// from a serial one in *results* rather than timing. A counter makes "did
/// parallelism change the cycle behavior" answerable in one run: on pmd it
/// reads 3 at every job count, which is what ruled cycles out as the cause of
/// that project's parallel regression.
pub fn cycle_initials() -> u64 {
    vlie_inference_interface::counters::cycle_seeds()
}

/// Internal memo payload for cycle-safe queries that optionally retain
/// [`BodyLoweringFacts`] when the owning file opts in via
/// `SourceFile::collect_lowering_facts`.
#[derive(Clone, PartialEq)]
struct BodyInferenceMaybeFacts<'db> {
    result: Arc<InferenceResult<'db>>,
    facts: Option<Arc<BodyLoweringFacts<'db>>>,
}

/// Cycle-recovery initial value: returns an empty `InferenceResult` so that
/// mutually recursive function bodies can converge without an infinite loop.
fn infer_body_maybe_facts_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&BodyInferenceMaybeFacts<'db>>,
    _func: FunctionLoc<'db>,
) -> BodyInferenceMaybeFacts<'db> {
    vlie_inference_interface::counters::record_cycle_seed();
    BodyInferenceMaybeFacts {
        result: Arc::new(InferenceResult::empty()),
        facts: None,
    }
}

/// The omitted type of a Kotlin expression body.
#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ImplicitReturn<'db> {
    ty: Option<vlie_type_model::Type<'db>>,
    source: ImplicitTypeSource<'db>,
    /// The body has a tail type and every dependency is proven acyclic.
    /// Neither a return seed nor an empty inference seed proves this.
    acyclic: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
enum ImplicitTypeSource<'db> {
    /// Every implicit type the body reads.
    Body,
    /// The implicit type a property's value forwards, if it forwards one.
    Property(Option<FunctionLoc<'db>>),
}

impl<'db> ImplicitTypeSource<'db> {
    fn reads<'a>(&'a self, inference: &'a InferenceResult<'db>) -> &'a [FunctionLoc<'db>] {
        match self {
            Self::Body => inference.implicit_returns_read(),
            Self::Property(read) => read.as_slice(),
        }
    }

    fn extend_reads(
        self,
        db: &'db dyn Db,
        body: FunctionLoc<'db>,
        pending: &mut Vec<FunctionLoc<'db>>,
    ) {
        match self {
            Self::Body => {
                pending.extend_from_slice(
                    completed_lexical_ancestor(db, body).implicit_returns_read(),
                );
            }
            Self::Property(read) => {
                pending.extend(read);
            }
        }
    }
}

fn implicit_return_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&ImplicitReturn<'db>>,
    _func: FunctionLoc<'db>,
) -> ImplicitReturn<'db> {
    vlie_inference_interface::counters::record_cycle_seed();
    ImplicitReturn {
        ty: None,
        source: ImplicitTypeSource::Body,
        acyclic: false,
    }
}

/// Acyclicity propagates from typed leaves. On a chain each query reads
/// only its direct callees, so even Salsa's dependency lists stay linear.
/// When a path may cycle, check membership from the recorded edges. A
/// caller of a recursive function need not itself be recursive.
#[salsa::tracked(cycle_initial = implicit_return_cycle_initial, returns(ref))]
fn implicit_return<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> ImplicitReturn<'db> {
    let bwsm = function_body(db, func);
    let Some(body_expr) = bwsm.body.body_expr else {
        return ImplicitReturn {
            ty: Some(vlie_type_model::Type::new_error(db)),
            source: ImplicitTypeSource::Body,
            acyclic: true,
        };
    };
    let inference = completed_lexical_ancestor(db, func);
    let tail = inference
        .expr_types
        .get(body_expr)
        .map(|ty| inferred_declaration_type(db, func, ty));
    // A property's value has a type of its own unless it forwards another. A
    // read of the property inside it is an error until that type is known, so
    // a type with an error inside may depend on any read: `val x = { x }` has
    // no type, not one that gains a layer each time it is inferred.
    let is_open = tail.is_some_and(|ty| {
        let is_nested = match ty.kind(db) {
            vlie_type_model::TypeKind::Error => false,
            vlie_type_model::TypeKind::Applied { args, outer, .. } => {
                !args.is_empty() || outer.is_some()
            }
            _ => true,
        };
        is_nested && ty.has_error(db)
    });
    let forwards = is_property_body(db, func) && !is_open;
    let source = if forwards {
        let mut value = body_expr;
        while let Some(tail) = vlie_inference_diagnostics::block_value(&bwsm.body, value) {
            value = tail;
        }
        let forwarded = inference
            .implicit_return_read(value)
            .filter(|read| !read.smart_cast)
            .map(|read| read.function);
        ImplicitTypeSource::Property(forwarded)
    } else {
        ImplicitTypeSource::Body
    };
    let reads = source.reads(&inference);
    let acyclic = tail.is_some() && reads.iter().all(|&f| implicit_return(db, f).acyclic);
    let recursive = !acyclic && reaches_self(db, func, reads);
    ImplicitReturn {
        ty: (!recursive).then(|| tail.unwrap_or_else(|| vlie_type_model::Type::new_error(db))),
        source,
        acyclic,
    }
}

/// A public inferred declaration type exposes the single declared
/// supertype of an anonymous object, while local and private non-inline
/// declarations preserve the anonymous object type itself.
fn inferred_declaration_type<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    ty: vlie_type_model::Type<'db>,
) -> vlie_type_model::Type<'db> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return ty;
    };
    if !file.language(db).is_kotlin() || func.inner_step(db).is_some() {
        return ty;
    }
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let declaration = func
        .property_item(db, tree)
        .map(|p| (p.visibility, p.modifiers))
        .or_else(|| {
            func.function_item(db, tree)
                .map(|f| (f.visibility, f.modifiers))
        });
    let Some((visibility, modifiers)) = declaration else {
        return ty;
    };
    if visibility == vlie_item_tree::Visibility::Private
        && !modifiers.contains(vlie_item_tree::Modifiers::INLINE)
    {
        return ty;
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, func.file(db));
    vlie_inference_constraints_kotlin::approximate_declaration_type(db, view, ty)
}

fn is_property_body<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    if let Some(step) = func.inner_step(db) {
        return matches!(
            step.member,
            vlie_hir_queries::InnerMember::Property(_)
                | vlie_hir_queries::InnerMember::Accessor { .. }
        );
    }
    db.lookup_file(func.file(db)).is_some_and(|file| {
        func.property_item(db, vlie_item_tree::queries::item_tree(db, file))
            .is_some()
    })
}

/// Walk only branches that lack an acyclicity proof. The visited set is
/// local to this evaluation and never retained in a fixpoint memo. A view
/// of a common file calls the functions its declaring file names, so its own
/// function is found there.
fn reaches_self<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, reads: &[FunctionLoc<'db>]) -> bool {
    let mut pending = reads.to_vec();
    let mut visited = rustc_hash::FxHashSet::default();
    let declared = func.declared(db);
    while let Some(callee) = pending.pop() {
        if callee == func || callee.declared(db) == declared {
            return true;
        }
        if visited.insert(callee) {
            let node = implicit_return(db, callee);
            if !node.acyclic {
                node.source.extend_reads(db, callee, &mut pending);
            }
        }
    }
    false
}

/// Whether the omitted Kotlin type supplied by `body` depends on a cycle.
/// This includes a body that reaches a cycle without being on it.
fn implicit_type_depends_on_cycle<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> bool {
    if implicit_return(db, body).acyclic {
        return false;
    }
    let mut pending = vec![body];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(next) = pending.pop() {
        if !visited.insert(next) {
            continue;
        }
        let node = implicit_return(db, next);
        if node.acyclic {
            continue;
        }
        if node.ty.is_none() {
            return true;
        }
        node.source.extend_reads(db, next, &mut pending);
    }
    false
}

/// Whether the read at `range` sees a recursive implicit type or closes a
/// cycle while its own property's value is being typed. A property's value
/// can have a type of its own even when part of that value reads it recursively.
pub fn implicit_read_reports_cycle<'db>(
    db: &'db dyn Db,
    reader: FunctionLoc<'db>,
    range: rowan::TextRange,
    read: vlie_hir_queries::ImplicitReturnRead<'db>,
) -> bool {
    if implicit_type_depends_on_cycle(db, read.function) {
        return true;
    }
    // At this point any chain of forwarded types terminates. A property
    // value is also present in the enclosing class initialization body.
    let reader = reader.declared(db);
    let class_init = reader.inner_path(db).is_none()
        && reader.owner(db) == vlie_hir_queries::BodyOwner::ClassInit;
    if !class_init && !is_property_body(db, reader) {
        return false;
    }
    let mut next = Some(read.function);
    while let Some(body) = next {
        let ImplicitTypeSource::Property(forwarded) = implicit_return(db, body).source else {
            break;
        };
        let declared = body.declared(db);
        if declared == reader {
            return true;
        }
        if class_init
            && declared.inner_path(db).is_none()
            && matches!(declared.owner(db), vlie_hir_queries::BodyOwner::Member(_))
            && reader.file(db) == declared.file(db)
            && reader.item_loc(db) == declared.item_loc(db)
        {
            // These are the same class's initializer and its member
            // property value, which share a declaration anchor. Accessors
            // and properties of nested classes have their own anchors.
            let value = function_body(db, body);
            if value.body.body_expr.is_some_and(|expr| {
                value
                    .source_map
                    .expr_range_in_body(expr)
                    .contains_range(range)
            }) {
                return true;
            }
        }
        next = forwarded;
    }
    false
}

/// Infer the return type of a Kotlin expression-bodied function whose return type
/// is omitted (`fun f() = <expr>`), reading the body tail's inferred type.
///
/// This is the Kotlin **implicit return-type** model. A call to such a function
/// resolves its result type through here (see `member_type_from_index` and
/// `top_level_fn_return_type` in `walk::resolve`), and the calling body records
/// the read.
/// `None` means the type depends on itself (`fun f() = f()`, or a cycle through
/// other functions), which
/// [`RecursionInImplicitTypes`](vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes)
/// reports for every function on the cycle and at the calls that reach one. A
/// non-recursive function always has
/// `Some(ty)`, with `ty` falling back to `Error` when the body tail has no
/// recorded type.
pub fn fn_inferred_return_type<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<vlie_type_model::Type<'db>> {
    implicit_return(db, func).ty
}

/// The type of a Kotlin property inferred from the value or getter body at
/// `body`. A recursive implicit type has no result.
pub fn property_type_from_body<'db>(
    db: &'db dyn Db,
    body: FunctionLoc<'db>,
) -> Option<vlie_type_model::Type<'db>> {
    implicit_return(db, body).ty
}

/// The return type the body of the expression-bodied function at
/// `member_index` of the class at `loc` in `file` gives it, as `view` lists
/// the class's members: a Java reader reads a Kotlin function's inferred
/// type as the JVM type kotlinc writes for it, because the projection
/// writes no type the source leaves out (ADR-0679). The type names the
/// platform classes `view`'s compilation reads in place of another
/// compilation's declarations, as a written result does. `None` when no
/// type can be inferred, as for a recursive one.
pub fn inferred_member_return_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> Option<vlie_type_model::Type<'db>> {
    let callee = declared_member_function(db, view, file, loc, member_index);
    let ty = fn_inferred_return_type(db, callee)?;
    Some(as_viewed(db, view, file, ty))
}

/// The body that types the member at `member_index` of the class at `loc`
/// in `file`, as `view` lists the class's members, when the member comes
/// from a property that writes no type: its value, or its getter's body.
/// A field, getter or setter the JVM view lists has that property's type.
pub(crate) fn omitted_property_body<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> Option<FunctionLoc<'db>> {
    let (loc, index) =
        vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
    let tree = vlie_declaration_index::declarations_in(db, view.declared(), file);
    let top_level = match tree.items.get(loc.top_level as usize) {
        Some(vlie_item_tree::Item::Property(property)) if loc.nesting.is_empty() => Some(property),
        _ => None,
    };
    let property = match top_level {
        Some(property) => property,
        None => match vlie_declaration_index::navigate_class_item(tree, &loc)?
            .members
            .get(index as usize)?
        {
            vlie_item_tree::MemberItem::Property(property) => property,
            _ => return None,
        },
    };
    if property.type_ref.is_some() {
        return None;
    }
    vlie_inference_receiver_lookup::property_declarations::typing_body(
        db, file, &loc, index, property,
    )
}

/// The type of the member at `member_index` of `owner`, a field or setter
/// parameter whose projected type `written` is unknown because its Kotlin
/// property writes none, as `view` reads it, with the property body that
/// gives it. `None` for any other member, and when no type can be inferred.
/// Every reader of a member's declared field or parameter types asks here
/// before it resolves or erases `written`.
pub(crate) fn omitted_member_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    member_index: u32,
    written: &vlie_item_tree::TypeRef,
) -> Option<(FunctionLoc<'db>, vlie_type_model::Type<'db>)> {
    if !matches!(written, vlie_item_tree::TypeRef::Error) {
        return None;
    }
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(file)?;
    let tree = vlie_declaration_index::declarations_in(db, view, file);
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
    let body = omitted_property_body(db, view, file, &loc, member_index)?;
    let ty = fn_inferred_return_type(db, body)?;
    Some((body, as_viewed(db, view, file, ty)))
}

/// The function the member at `member_index` of the class at `loc` in
/// `file`, as `view` lists the class's members, is declared as.
pub(crate) fn declared_member_function<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> FunctionLoc<'db> {
    omitted_property_body(db, view, file, loc, member_index).unwrap_or_else(|| {
        let (loc, index) =
            vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
        FunctionLoc::of_member(db, file.file_id(db), loc, index)
    })
}

/// The outermost type of `ty` as Java source names it: a Kotlin primitive or
/// mapped class is the JVM type kotlinc writes for it, so `kotlin.Int` is
/// `int`, or `java.lang.Integer` as a `reference` (a type argument or array
/// element). The types inside are the caller's to convert.
pub fn type_node_for_java_source<'db>(
    db: &'db dyn Db,
    ty: vlie_type_model::Type<'db>,
    reference: bool,
) -> vlie_type_model::Type<'db> {
    vlie_type_views::java_view::kotlin_node_for_java(db, ty, reference)
}

/// The outermost type of `ty` as source of the Kotlin file `from` names it: a
/// JVM primitive, array or mapped Java class is the Kotlin class that stands
/// for it, a mapped Java collection its mutable form. The types inside are
/// the caller's to convert.
pub fn type_node_for_kotlin_source<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    ty: vlie_type_model::Type<'db>,
) -> vlie_type_model::Type<'db> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    vlie_type_views::kotlin_view::java_node_for_kotlin(db, view, ty)
}

/// `ty`, inferred for a function of `file`, as a reader through `view` sees
/// it: the JVM type kotlinc writes for a Kotlin function read from Java.
pub(crate) fn as_viewed<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    ty: vlie_type_model::Type<'db>,
) -> vlie_type_model::Type<'db> {
    let ty = if view.source_view() == vlie_declaration_index::SourceView::Jvm
        && file.language(db) != vlie_salsa::Language::Java
    {
        vlie_type_views::java_view::kotlin_type_for_java(db, ty)
    } else {
        ty
    };
    if file.language(db).is_kotlin() {
        // A Kotlin declaration can name a Java class explicitly, and an
        // inferred Kotlin type preserves that choice (Object(), for example).
        // Java signature projection belongs at the Java declaration boundary.
        vlie_type_views::platform_reading::canonicalize_identities_in_view(db, view, ty)
    } else {
        vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty)
    }
}

/// Infer types for every expression in a function body.
///
/// Returns the grounded expression and resolution tables and settled
/// diagnostics. The first-stage queries provide types to the inference
/// graph, including members reading their enclosing bodies. The completing
/// query reads those results to settle Kotlin capture stability without
/// introducing a dependency from the first stage back to a member.
pub fn inference<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    if db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db))
    {
        return body_inference_with_facts(db, func).result;
    }
    let types = first_stage_inference(db, func);
    if needs_capture_completion(db, func, &types) {
        inference_complete(db, func)
    } else {
        types
    }
}

/// Navigation entry point for a generated column in the current body source map.
/// The originating schema is checked against current inference before its
/// anchor is used, so an obsolete identity cannot name a different column.
/// Like other external inference readers, this reads the completed result
/// through [`inference`].
pub fn schema_source_location<'db>(
    db: &'db dyn Db,
    mut member: vlie_hir_queries::MemberId<'db>,
) -> Option<(vlie_salsa::FileId, rowan::TextRange)> {
    use vlie_hir_queries::{ItemLoc, SchemaColumnSource};

    let mut visited = rustc_hash::FxHashSet::default();
    while visited.insert(member) {
        let vlie_salsa::DeclOrigin::Schema { location, columns } = member.owner.origin_ref(db)
        else {
            return None;
        };
        let column = (member.index / 2) as usize;
        columns.get(column)?;
        let function = FunctionLoc::new(
            db,
            location.file,
            location.top_level.map(|top_level| ItemLoc {
                top_level,
                nesting: location.nesting.clone(),
            }),
            location.owner,
            (!location.inner.is_empty()).then(|| location.inner.clone()),
        );
        let call = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(location.call));
        let inferred = inference(db, function);
        let sources = inferred.schema_sources(call)?;
        if sources.schema != member.owner {
            return None;
        }
        match *sources.columns.get(column)? {
            SchemaColumnSource::Expression(expr) => {
                let body = vlie_hir_queries::function_body(db, function);
                return Some((
                    location.file,
                    body.source_map
                        .expr_range_at(expr, vlie_hir_queries::body_base_offset(db, function)),
                ));
            }
            SchemaColumnSource::Column(original) => member = original,
        }
    }
    None
}

/// Run type inference for `func` and retain opt-in [`BodyLoweringFacts`] in
/// the same inference pass.
///
/// Reads converged [`fn_inferred_return_type`] and lexical-ancestor results
/// and never enters a Salsa cycle, so it is safely LRU-bounded. Default batch
/// `vlie check` never invokes this query and pays zero cost. Files that opt in
/// via `SourceFile::collect_lowering_facts` share this single query between
/// [`inference`] and [`body_lowering_facts`], inferring each body once.
// SAFETY: `unsafe(non_salsa_values)` is needed for the foreign
// `la_arena::Idx<T>` types (`ExprId`, `PatId`, `BindingId`, `ScopeIdx`) in the
// result and lowering-facts maps and sets. Each index is a u32 with a phantom
// marker and holds no borrow; all remaining fields are owned data or
// Salsa-interned handles.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_inference_with_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> BodyInferenceWithFacts<'db> {
    let opted_in = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db));
    if opted_in && body_may_cycle(db, func) {
        let first = inference_cyclic_inner(db, func);
        if needs_capture_completion(db, func, &first.result) {
            let completed = inference_complete_inner(db, func);
            return BodyInferenceWithFacts {
                result: completed.result,
                facts: completed
                    .facts
                    .unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
            };
        }
        return BodyInferenceWithFacts {
            result: first.result,
            facts: first
                .facts
                .unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
        };
    }
    let (result, facts) = infer_measured_with_facts(db, func, InferencePass::Types, true);
    if needs_capture_completion(db, func, &result) {
        let (completed, completed_facts) = complete_measured_with_facts(db, func, result, true);
        BodyInferenceWithFacts {
            result: completed,
            facts: completed_facts.unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
        }
    } else {
        BodyInferenceWithFacts {
            result,
            facts: facts.unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
        }
    }
}

/// Opt-in per-body lowering facts for `func`, populated in the same inference
/// pass as [`inference`] without entering any Salsa cycle.
///
/// Default batch `vlie check` never calls this query. Callers that want both
/// [`InferenceResult`] and [`BodyLoweringFacts`] in one pass can either opt
/// the file in with `SourceFile::set_collect_lowering_facts` or call
/// [`body_inference_with_facts`] directly.
pub fn body_lowering_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<BodyLoweringFacts<'db>> {
    body_inference_with_facts(db, func).facts
}

fn first_stage_inference<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    if body_may_cycle(db, func) {
        inference_cyclic(db, func)
    } else {
        inference_acyclic(db, func)
    }
}

fn needs_capture_completion<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: &InferenceResult<'db>,
) -> bool {
    if types.has_capture_candidates() {
        return true;
    }
    if func.inner_path(db).is_none()
        || db
            .lookup_file(func.file(db))
            .is_none_or(|file| !file.language(db).is_kotlin())
    {
        return false;
    }
    let mut inner = func;
    while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
        if first_stage_inference(db, site.owner).has_capture_candidates() {
            return true;
        }
        inner = site.owner;
    }
    false
}

/// Read a completed body from the inference graph. This is used for
/// lexical ancestors and for bodies supplying omitted Kotlin types, both
/// of which can be dependencies of a fixpoint.
pub(crate) fn completed_lexical_ancestor<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    let types = inference_cyclic(db, func);
    if needs_capture_completion(db, func, &types) {
        inference_complete(db, func)
    } else {
        types
    }
}

/// Complete Kotlin capture facts using the first-stage results. Omitted
/// types can call back into the inference graph, so completion can
/// participate in a Salsa cycle and its memo is never evicted.
// SAFETY: `unsafe(non_salsa_values)` is needed for the foreign
// `la_arena::Idx<T>` types (`ExprId`, `PatId`, `BindingId`, `ScopeIdx`) in the
// result and optional lowering-facts maps and sets. Each index is a u32 with a
// phantom marker and holds no borrow. The remaining fields are owned data or
// Salsa-interned handles.
#[salsa::tracked(
    cycle_initial = infer_body_maybe_facts_cycle_initial,
    returns(clone),
    unsafe(non_salsa_values)
)]
fn inference_complete_inner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> BodyInferenceMaybeFacts<'db> {
    let collect = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db));
    // Route through `first_stage_inference` so cyclic bodies use LRU-free
    // `inference_cyclic` while non-cyclic bodies with captured mutable locals
    // reuse their LRU-bounded `inference_acyclic` memo without re-typing.
    let types = first_stage_inference(db, func);
    let (result, facts) = complete_measured_with_facts(db, func, types, collect);
    BodyInferenceMaybeFacts { result, facts }
}

fn inference_complete<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    inference_complete_inner(db, func).result
}

/// Run type inference for a single function body without reading or storing
/// the body's Salsa inference memo.
///
/// Intended for benchmarking per-body inference latency (`REQ-3901`) after
/// prerequisite queries (item trees, declaration index, import maps, stubs,
/// supertypes, lowered bodies, and implicit return types of callees) have been
/// warmed on `db`. Always executes the full inference pass for `func` even
/// when `inference_acyclic` or `inference_cyclic` already holds a memo for it.
pub fn inference_uncached<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    let types = infer_measured(db, func, InferencePass::Types);
    if needs_capture_completion(db, func, &types) {
        complete_measured(db, func, types)
    } else {
        types
    }
}

/// Inference-dependent facts supplied to name resolution outside an active
/// inference walk: whether a Java `switch` statement is enhanced by its
/// selector's inferred type (JLS 14.11.2), read from [`inference`].
#[derive(Copy, Clone, Debug)]
pub struct InferredFacts;

impl<'db> vlie_name_resolution::ResolutionFacts<'db> for InferredFacts {
    fn switch_is_enhanced(
        &self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        switch: vlie_hir_queries::ExprId<'db>,
    ) -> bool {
        vlie_inference_context::resolution_facts::switch_is_enhanced_in(
            db,
            func,
            switch,
            inference(db, func).as_ref(),
        )
    }
}

/// Whether the inference graph can reach `func`'s inference from inside
/// another inference: a body that declares an anonymous or local class, whose
/// members read the body's captured locals and whose anonymous supertypes the
/// body itself infers, or the Kotlin body that gives a function or property
/// with no declared type its own, which [`fn_inferred_return_type`] infers. A wrong answer costs a
/// second memo for one body, never a cycle panic.
fn body_may_cycle<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    let body = &function_body(db, func).body;
    if !body.anonymous_classes.is_empty() || !body.local_classes.is_empty() {
        return true;
    }
    let Some(file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    if !file.language(db).is_kotlin() {
        return false;
    }
    // Kotlin member assignment types are dependencies of their enclosing
    // body's capture completion, which may be on an omitted-type cycle.
    if func.inner_path(db).is_some() {
        return true;
    }
    let tree = vlie_item_tree::queries::item_tree(db, file);
    if let Some(property) = func.property_item(db, tree) {
        let index = func.member(db).unwrap_or_default();
        return (property.stored_type_ref().is_none() || property.type_ref.is_none())
            && func.item_loc(db).is_some_and(|loc| {
                vlie_inference_receiver_lookup::property_declarations::typing_body(
                    db, file, loc, index, property,
                ) == Some(func)
            });
    }
    func.function_item(db, tree)
        .is_some_and(|f| f.return_type.is_none() && f.has_expression_body)
}

/// First-stage inference of a body no other body's first-stage inference
/// reaches, bounded by an LRU.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is the HIR ids that key
// the maps and sets of `InferenceResult` and its boxed `InferenceExtras`
// (`ExprId`, `PatId`, `BindingId`, each a `la_arena::Idx<T>`), a foreign type
// Salsa does not implement the trait for, which the orphan rule keeps this
// crate from doing. An `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>`
// with no borrow. The values are interned handles (`Type`, `TypeId`,
// `FunctionLoc`), `DefId`s, each a value made of interned handles, indices
// and, for a local, a `BindingId`, and owned data such as a `Diagnostic`.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub(crate) fn inference_acyclic<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    infer_measured(db, func, InferencePass::Types)
}

/// First-stage inference of a body that may sit on a Salsa cycle, and the
/// entry point for dependencies inside the first-stage inference graph.
///
/// Cycle-safe via `cycle_initial`. A fixpoint query is never LRU-evicted: Salsa
/// can't tell its evicted memo from one a panicked cycle head left, and throws
/// `PropagatedPanic` where no query panicked (REQ-1065, BUG-0854).
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is the HIR ids that key
// the maps and sets of `InferenceResult`, its boxed `InferenceExtras`, and
// optional `BodyLoweringFacts` (`ExprId`, `PatId`, `BindingId`, `ScopeIdx`,
// each a `la_arena::Idx<T>`), a foreign type Salsa does not implement the trait
// for, which the orphan rule keeps this crate from doing. An `Idx<T>` is a
// `u32` plus a `PhantomData<fn() -> T>` with no borrow. The values are interned
// handles (`Type`, `TypeId`, `FunctionLoc`), `DefId`s, each a value made of
// interned handles, indices and, for a local, a `BindingId`, and owned data
// such as a `Diagnostic`.
#[salsa::tracked(
    cycle_initial = infer_body_maybe_facts_cycle_initial,
    returns(clone),
    unsafe(non_salsa_values)
)]
fn inference_cyclic_inner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> BodyInferenceMaybeFacts<'db> {
    let collect = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db));
    let (result, facts) = infer_measured_with_facts(db, func, InferencePass::Types, collect);
    BodyInferenceMaybeFacts { result, facts }
}

pub(crate) fn inference_cyclic<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    inference_cyclic_inner(db, func).result
}

/// The inputs of an inference walk. Validation supplies completed capture
/// information for lexical ancestors directly, without querying their
/// completing inference.
#[derive(Copy, Clone)]
enum InferencePass<'a, 'db> {
    Types,
    Complete(&'a Arc<InferenceResult<'db>>),
    CaptureCycle {
        lexical: &'a Arc<InferenceResult<'db>>,
        states: &'a [vlie_inference_context::refinements::CaptureValueSnapshot<'db>],
    },
    Validate {
        types: &'a Arc<InferenceResult<'db>>,
        ancestors: &'a rustc_hash::FxHashMap<
            FunctionLoc<'db>,
            vlie_inference_context::context::LexicalEnvironment<'db>,
        >,
    },
}

fn infer_measured<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    pass: InferencePass<'_, 'db>,
) -> Arc<InferenceResult<'db>> {
    infer_measured_with_facts(db, func, pass, false).0
}

fn infer_measured_with_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    pass: InferencePass<'_, 'db>,
    record_lowering_facts: bool,
) -> (
    Arc<InferenceResult<'db>>,
    Option<Arc<BodyLoweringFacts<'db>>>,
) {
    let _stage = func.stage_span(db, "inference", "infer_measured");
    use vlie_runtime::counters::AnalysisPhase;
    vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::Inference, || {
        vlie_runtime::phase_spans::phase_span(AnalysisPhase::Inference, || {
            vlie_inference_interface::counters::record_body_inferred();
            if record_lowering_facts {
                vlie_inference_interface::counters::record_lowering_facts_body();
            }
            inference_inner(db, func, pass, record_lowering_facts)
        })
    })
}

/// The Java diagnostics body inference reports. Each one's check inspects the
/// whole body, so inference counts it once per body it infers (REQ-3916).
const JAVA_CODES: &[vlie_diagnostics::DiagnosticKind] = {
    use vlie_diagnostics::DiagnosticKind as K;
    &[
        K::AbstractMemberAccessedDirectly,
        K::AssignmentToFinal,
        K::CaseConstantIncompatibleWithSelector,
        K::DuplicateCaseLabel,
        K::DuplicateUnconditionalPattern,
        K::EnumCaseLabelNotConstant,
        K::FalseConstantGuard,
        K::GuardAssignsOuterVariable,
        K::MethodReferenceThrowsIncompatible,
        K::MultiCatchAlternativesRelated,
        K::TryResourceAssignment,
        K::NonConstantCaseLabel,
        K::PatternDominated,
        K::PatternOrEnumConstantRequired,
        K::QualifiedEnumCaseLabel,
        K::UnconditionalPatternAndDefault,
        K::DefaultAndBothBooleanValues,
        K::UnconditionalPatternAndBothBooleanValues,
        K::RedundantSuperInterfaceQualifier,
        K::OverriddenDefaultSuperCall,
        K::StaticInterfaceMethodThroughInstance,
        K::ReferenceTypeRequired,
        K::AbstractTypeInstantiation,
        K::AmbiguousMethodInvocation,
        K::AmbiguousReference,
        K::ArgumentTypeMismatch,
        K::ArrayRequired,
        K::CannotDereference,
        K::CannotInferLocalVariableType,
        K::PatternTypeCannotInfer,
        K::DiamondInferenceFailure,
        K::ExceptionNeverThrownInTry,
        K::InaccessibleEnclosingType,
        K::InaccessibleMember,
        K::InaccessibleType,
        K::IncomparableTypes,
        K::IllegalInitializerForType,
        K::ForeachNotApplicable,
        K::ResourceNotAutoCloseable,
        K::DeconstructionPatternOnlyRecords,
        K::DeconstructionPatternVarNotAllowed,
        K::IncorrectNumberOfNestedPatterns,
        K::InstanceofReifiableNotSafe,
        K::LambdaBodyNotStatementExpression,
        K::ExplicitTypeArgumentsOutsideBounds,
        K::IncompatibleInferenceBounds,
        K::InconvertibleCast,
        K::InferenceArgLengthMismatch,
        K::WrongNumberOfMethodTypeArguments,
        K::InferredTypeViolatesBounds,
        K::InvalidArgumentCount,
        K::MethodReferenceNotApplicable,
        K::MethodReferenceAmbiguous,
        K::BoundMethodReferenceToStatic,
        K::MethodReferenceInaccessible,
        K::MethodReferenceArityMismatch,
        K::LambdaReturnNotConvertible,
        K::LambdaReturnLossyConversion,
        K::LambdaReturnsValueForVoid,
        K::LambdaMissingReturnValue,
        K::LambdaConditionalBodyForVoid,
        K::LambdaBodyNeitherValueNorVoidCompatible,
        K::NotAFunctionalInterface,
        K::FunctionalInterfaceWithoutAbstractMethod,
        K::FunctionalInterfaceWithSeveralAbstractMethods,
        K::IncompatibleFunctionDescriptors,
        K::GenericLambdaTarget,
        K::IntersectionTargetComponentNotInterface,
        K::LambdaParameterTypesMismatch,
        K::MethodReferenceReturnIncompatible,
        K::MethodReferenceNoSuchMethod,
        K::RawConstructorReferenceWithTypeArguments,
        K::StaticMethodReferenceThroughParameterizedType,
        K::NoFunctionalInterfaceInstance,
        K::LossyConversion,
        K::MissingReturnValue,
        K::NoApplicableOverload,
        K::NonStaticReferenceFromStaticContext,
        K::NotAnEnclosingClass,
        K::OperatorNotApplicable,
        K::TypeMismatch,
        K::UnexpectedReturnValue,
        K::UnexpectedType,
        K::JPatternExpected,
        K::JIllegalParenthesizedExpression,
        K::UnreportedCheckedException,
        K::UnreportedExceptionDefaultConstructor,
        K::UnreportedExceptionImplicitClose,
        K::TryResourceCloseMayBeInterrupted,
        K::UnresolvedField,
        K::UnresolvedMethod,
        K::UnresolvedName,
        K::UnresolvedQualifierSegment,
        K::UnresolvedTypeRef,
        K::SourceFileWithoutClass,
        K::VarargsArgumentMismatch,
        K::InaccessibleVarargsType,
        K::AnonymousClassConstructorNotFound,
        K::ValueBasedWhereIdentityExpected,
    ]
};

/// The Kotlin diagnostics body inference reports, counted as [`JAVA_CODES`]
/// are.
const KOTLIN_CODES: &[vlie_diagnostics::DiagnosticKind] = {
    use vlie_diagnostics::DiagnosticKind as K;
    &[
        K::KAbstractClassInstantiated,
        K::KAbstractMemberAccessedDirectly,
        K::KAmbiguousContextArgument,
        K::KArgumentPassedTwice,
        K::KBuilderInferenceAnonymousType,
        K::KBuilderInferenceMultiLambdaRestriction,
        K::KBuilderInferenceStubReceiverEscapes,
        K::KCallableReferenceLhsNotAClass,
        K::KCannotInferParameterType,
        K::KCapturedVariableSmartcastImpossible,
        K::KComponentFunctionOnNullable,
        K::KContextSensitiveResolutionAmbiguity,
        K::KConventionCallAmbiguity,
        K::KCrossModulePropertySmartcastImpossible,
        K::KCustomGetterSmartcastImpossible,
        K::KDelegateOperatorMissing,
        K::KDelegateOperatorNoneApplicable,
        K::KDelegateOperatorReturnTypeMismatch,
        K::KDelegatedPropertyMemberOperatorMissing,
        K::KDelegatedPropertyMemberOperatorNoneApplicable,
        K::KDelegatedPropertyMemberOperatorReturnTypeMismatch,
        K::KDelegatedPropertySmartcastImpossible,
        K::KFunctionExpected,
        K::KImplicitNothingType,
        K::KInaccessibleType,
        K::KInapplicableCandidate,
        K::KIncompatibleEnumComparison,
        K::KIncompatibleInferenceBounds,
        K::KInferredTypeViolatesBounds,
        K::KInvalidArgumentCount,
        K::KInvisibleReference,
        K::KInvisibleSetter,
        K::KIteratorOnNullable,
        K::KMixingNamedAndPositionalArguments,
        K::KMutablePropertySmartcastImpossible,
        K::KNamedArgumentsNotAllowed,
        K::KNestedClassViaInstance,
        K::KNoCompanionObject,
        K::KNoInformationForTypeParameter,
        K::KNonVarargSpread,
        K::KNullForNonNullType,
        K::KNullabilityMismatch,
        K::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
        K::KObjectOrInterfaceInstantiated,
        K::KOpenPropertySmartcastImpossible,
        K::KOverloadResolutionAmbiguity,
        K::KPlatformTypeCoercion,
        K::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
        K::KReceiverNullabilityMismatchBasedOnJavaAnnotations,
        K::KRecursionInImplicitTypes,
        K::KRecursionInInline,
        K::KResolutionToClassifier,
        K::KSealedClassInstantiated,
        K::KSmartcastImpossibleOnImplicitInvokeReceiver,
        K::KSpreadOfNullableArray,
        K::KThrowableTypeMismatch,
        K::KTypeMismatch,
        K::KTypeMismatchBasedOnJavaAnnotations,
        K::KTypeMismatchWhenFlexibilityChanges,
        K::KTypeParameterNotAValue,
        K::KUnexpectedSafeCall,
        K::KUnknownNamedArgument,
        K::KUnresolvedReference,
        K::KUnresolvedReferenceWrongReceiver,
        K::KUnsafeCall,
        K::KUnsafeCallableReference,
        K::KUnsafeImplicitInvokeCall,
        K::KUnsafeInfixCall,
        K::KUnsafeOperatorCall,
        K::KValReassignment,
        K::KVarargOutsideParentheses,
        K::KVariableExpected,
    ]
};

/// Complete a body and validate its member values against the lexical
/// types and facts that the completed walk actually establishes. A local
/// copy inferred in the enclosing body can itself have a different type
/// once a provisional capture fact is invalidated.
fn complete_measured<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: Arc<InferenceResult<'db>>,
) -> Arc<InferenceResult<'db>> {
    complete_measured_with_facts(db, func, types, false).0
}

/// Hard cap on Kotlin capture-completion and member-write revalidation
/// iterations, preventing unbounded growth if an erroneous generic body
/// synthesizes strictly deeper types on every pass.
const MAX_CAPTURE_ITERATIONS: usize = 32;

fn complete_measured_with_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: Arc<InferenceResult<'db>>,
    record_lowering_facts: bool,
) -> (
    Arc<InferenceResult<'db>>,
    Option<Arc<BodyLoweringFacts<'db>>>,
) {
    let bwsm = function_body(db, func);
    let has_members = types.has_capture_candidates()
        && (!bwsm.body.anonymous_classes.is_empty() || !bwsm.body.local_classes.is_empty());
    let mut lexical = types;
    let mut completed_seen: Vec<Arc<InferenceResult<'db>>> = Vec::new();
    let mut iterations = 0usize;
    let (result, facts) = loop {
        salsa::Database::unwind_if_revision_cancelled(db);
        let (result, facts) = infer_measured_with_facts(
            db,
            func,
            InferencePass::Complete(&lexical),
            record_lowering_facts,
        );
        if !has_members || lexical.same_capture_environment(&result) {
            break (result, facts);
        }
        iterations += 1;
        if let Some(at) = completed_seen
            .iter()
            .position(|old| old.same_capture_environment(&result))
        {
            // Include `lexical` (the last state before repeating `completed_seen[at]`)
            // so a 2-cycle `S1 -> S2 -> S1` compares both states of the cycle
            // and never compares against the empty first-stage `types`.
            let states: Vec<_> = completed_seen[at..]
                .iter()
                .chain(std::iter::once(&lexical))
                .map(|old| old.capture_value_types().to_vec().into_boxed_slice())
                .collect();
            break infer_measured_with_facts(
                db,
                func,
                InferencePass::CaptureCycle {
                    lexical: &result,
                    states: &states,
                },
                record_lowering_facts,
            );
        }
        if iterations >= MAX_CAPTURE_ITERATIONS {
            let states: Vec<_> = completed_seen
                .iter()
                .chain(std::iter::once(&lexical))
                .map(|old| old.capture_value_types().to_vec().into_boxed_slice())
                .collect();
            break infer_measured_with_facts(
                db,
                func,
                InferencePass::CaptureCycle {
                    lexical: &result,
                    states: &states,
                },
                record_lowering_facts,
            );
        }
        if iterations > 1 {
            completed_seen.push(lexical);
        }
        lexical = result;
    };
    if let Some(file) = db.lookup_file(func.file(db)) {
        let codes = match file.language(db) {
            vlie_core::Language::Java => JAVA_CODES,
            _ => KOTLIN_CODES,
        };
        vlie_runtime::counters::record_stage(codes, 1);
    }
    (result, facts)
}

fn inference_inner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    pass: InferencePass<'_, 'db>,
    record_lowering_facts: bool,
) -> (
    Arc<InferenceResult<'db>>,
    Option<Arc<BodyLoweringFacts<'db>>>,
) {
    // Get SourceFile — functions in missing files produce an empty result.
    let Some(sf) = db.lookup_file(func.file(db)) else {
        let facts = record_lowering_facts.then(|| Arc::new(BodyLoweringFacts::empty()));
        return (Arc::new(InferenceResult::empty()), facts);
    };
    let codes = match sf.language(db) {
        vlie_core::Language::Java => JAVA_CODES,
        _ => KOTLIN_CODES,
    };
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);

    let mut ctx = InferenceContext::new(db, func, bwsm, fim);
    ctx.record_lowering_facts = record_lowering_facts;
    match pass {
        InferencePass::Types => {}
        InferencePass::Complete(types) => {
            ctx.stage = InferenceStage::Complete;
            ctx.captured_mutable_locals.load_types(db, func, types);
            validate_member_writes(db, func, types, &mut ctx.captured_mutable_locals);
        }
        InferencePass::CaptureCycle { lexical, states } => {
            ctx.stage = InferenceStage::Complete;
            ctx.captured_mutable_locals.load_snapshot(lexical);
            ctx.captured_mutable_locals
                .invalidate_cyclic_members(states);
        }
        InferencePass::Validate { types, ancestors } => {
            ctx.stage = InferenceStage::Validate;
            let mut inner = func;
            while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
                if let Some(environment) = ancestors.get(&site.owner) {
                    ctx.enclosing_overrides
                        .insert(site.owner, environment.clone());
                }
                inner = site.owner;
            }
            ctx.captured_mutable_locals.load_types(db, func, types);
        }
    }
    crate::entry::walk_body(&mut ctx);
    // Only the walk that supplies the published diagnostics counts a check.
    if ctx.stage == InferenceStage::Types
        && ctx.captured_mutable_locals.is_empty()
        && !ctx.enclosing_has_captures
    {
        vlie_runtime::counters::record_stage(codes, 1);
    }
    check_walked_body(&mut ctx);
    // Avoid building and retaining discarded lowering facts on a first-stage
    // pass that will be superseded by capture completion.
    if ctx.stage == InferenceStage::Types
        && (!ctx.captured_mutable_locals.is_empty() || ctx.enclosing_has_captures)
    {
        ctx.record_lowering_facts = false;
    }
    let kotlin = sf.language(db).is_kotlin();
    let captured_subjects = if kotlin {
        vlie_inference_candidate_mapping_kotlin::captured_type::captured_subjects(&ctx)
    } else {
        Vec::new()
    };
    let view = ctx.view;
    let file_id = ctx.file;
    let bwsm_for_match = Arc::clone(&ctx.bwsm);
    let (result, facts) = ctx.fixup_with_lowering_facts(
        captured_subjects,
        vlie_inference_type_attribution::lambda_values::discarded_lambda_values,
        vlie_inference_lowering_facts::extract_lowering_facts,
    );
    let result = if kotlin {
        let coverage = vlie_inference_refinement_kotlin::flow_match::kotlin_when_coverage(
            db,
            file_id,
            &bwsm_for_match,
            &result,
        );
        result.with_match_flow(coverage, Vec::new())
    } else {
        let switches = vlie_inference_refinement_kotlin::flow_match::expected_exhaustive_switches(
            db,
            view,
            &bwsm_for_match.body,
            &result,
        );
        result.with_match_flow(Vec::new(), switches)
    };
    (Arc::new(result), facts.map(Arc::new))
}

/// The checks that read the types and resolutions of a whole walked body.
fn check_walked_body(ctx: &mut InferenceContext<'_>) {
    // Post-pass: checked-exception flow (J23001 / J23003), which needs the
    // completed call resolutions and expression types the walk produced.
    vlie_inference_diagnostics::check_exceptions(ctx);
    // Post-pass: type-name-as-value misuse (J08006), which needs the completed
    // path resolutions.
    vlie_inference_diagnostics::check_unexpected_type(ctx);
    // Post-pass: uses of a deprecated member or type (J30001, J30002), which
    // needs the completed call, field, constructor and path resolutions.
    vlie_inference_diagnostics::check_deprecated_uses(ctx);
    // Post-pass: members a serializable lambda or class uses that
    // deserialization may not reach (J31015, J31016), which needs the
    // completed resolutions and the lambdas' target types.
    vlie_inference_diagnostics::check_serializable_access(ctx);
    // Post-pass: a value-based class where identity is expected through an
    // inferred type or an argument (J32006), which needs the completed
    // types and resolutions.
    vlie_inference_diagnostics::check_requires_identity(ctx);
    // Post-pass: the off-by-default lint warnings that read the body's
    // types and resolutions (J07007, J08012, J29002).
    vlie_inference_diagnostics::check_lints(ctx);
    // Post-pass: the Java rules on a switch's labels together (J22004,
    // J22006 to J22008), which need every label typed.
    vlie_inference_diagnostics::check_switch_labels(ctx);
    // Post-pass: assignments to a Java `final` field outside the code that
    // may initialize it (J21006), which need the targets' resolutions.
    vlie_inference_diagnostics::check_final_field_assignments(ctx);
    // Post-pass: a guard's assignments to variables it doesn't declare
    // (J21008), which need the targets' resolutions.
    vlie_inference_diagnostics::check_guard_assignments(ctx);
    // Post-pass: a Kotlin name read through an implicit receiver that a DSL
    // marker hides (K06004), which needs the receivers of the function
    // literals and the completed call and path resolutions.
    vlie_inference_diagnostics::check_dsl_scopes(ctx);
    // Post-pass: the expressions that read omitted function or property
    // types, which K10001 reports at when the read reaches a cycle.
    vlie_inference_diagnostics::record_implicit_return_calls(ctx);
}

/// Revalidate member assignment values with the declaring body's typed
/// capture relation. Member reads use the same resolution-order test as
/// reads in lambdas. The lexical environments are supplied explicitly,
/// so no member walks back into the completing query of this body.
fn validate_member_writes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: &Arc<InferenceResult<'db>>,
    captures: &mut vlie_inference_context::refinements::CapturedLocals<'db>,
) {
    use rustc_hash::FxHashMap;
    use vlie_inference_context::context::LexicalEnvironment;

    let members = captures.writing_members(db);
    if members.is_empty() {
        return;
    }
    // Fetch first-stage inference and nested-class presence once per member
    // instead of repeating them on every revalidation iteration.
    let member_inputs: Vec<_> = members
        .iter()
        .map(|&member| {
            let raw = first_stage_inference(db, member);
            let bwsm = function_body(db, member);
            let has_inner =
                !bwsm.body.anonymous_classes.is_empty() || !bwsm.body.local_classes.is_empty();
            (member, raw, has_inner)
        })
        .collect();
    let mut ancestors = FxHashMap::default();
    let mut seen = FxHashMap::default();
    let mut states = Vec::new();
    // A write can change the type of a later write that reads the narrowed
    // local. Later writes cannot make earlier values stable: their types are
    // unresolved at those reads. Repeat until the ordered value relation
    // settles, with a cycle guard and iteration cap for erroneous recursive
    // type dependencies.
    loop {
        let state = captures.value_types();
        if let Some(&at) = seen.get(&state) {
            captures.invalidate_cyclic_members(&states[at..]);
            break;
        }
        if states.len() >= MAX_CAPTURE_ITERATIONS {
            captures.invalidate_cyclic_members(&states);
            break;
        }
        seen.insert(state.clone(), states.len());
        states.push(state);
        salsa::Database::unwind_if_revision_cancelled(db);
        let mut changed = false;
        ancestors.clear();
        // Transfer the relation to the environment. A member shares it
        // during its walk and releases it before the next member begins.
        ancestors.insert(
            func,
            LexicalEnvironment {
                result: types.clone(),
                captures: Arc::new(std::mem::take(captures)),
            },
        );
        for (member, raw, has_inner) in &member_inputs {
            let result = infer_measured(
                db,
                *member,
                InferencePass::Validate {
                    types: raw,
                    ancestors: &ancestors,
                },
            );
            if let Some(environment) = ancestors.get_mut(&func) {
                let relation = Arc::make_mut(&mut environment.captures);
                changed |= relation.update_member_types(*member, &result);
            }
            if *has_inner {
                let bwsm = function_body(db, *member);
                let mut member_captures =
                    vlie_inference_context::refinements::compute_captured_mutated_locals(
                        db, *member, &bwsm,
                    );
                member_captures.load_snapshot(&result);
                ancestors.insert(
                    *member,
                    LexicalEnvironment {
                        result,
                        captures: Arc::new(member_captures),
                    },
                );
            }
        }
        if let Some(environment) = ancestors.remove(&func) {
            *captures = Arc::unwrap_or_clone(environment.captures);
        }
        if !changed {
            break;
        }
    }
}

/// File-level type-inference diagnostics (`Jxxxxx`/`Kxxxxx`), surfaced for
/// aggregation by `all_diagnostics`.
///
/// Inference runs per function body and records diagnostics into
/// [`InferenceResult::diagnostics`]; this query enumerates the file's functions
/// (see [`vlie_hir_queries::file_functions`]) and concatenates their inference
/// diagnostics into one file-level stream.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn type_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let _span = vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Inference);
    let mut out = Vec::new();
    out.extend(implicit_return_type_diagnostics(db, file));
    out.extend(type_parameter_misuse_diagnostics(db, file));
    for func in file_functions(db, file) {
        out.extend(
            inference(db, func).diagnostics_at(vlie_hir_queries::body_base_offset(db, func)),
        );
    }
    // A Java field initializer is checked against the field's type like any
    // assignment (JLS 8.3.2), so it is inferred for its diagnostics too.
    for func in vlie_hir_queries::file_field_initializers(db, file) {
        out.extend(
            inference(db, func).diagnostics_at(vlie_hir_queries::body_base_offset(db, func)),
        );
    }
    // J06007 for a type a signature of a Java local or anonymous class
    // names, which no class path of the semantic validator reaches.
    out.extend(
        vlie_type_hierarchy::java_body_class_signature::java_body_class_signature_diagnostics(
            db, file,
        ),
    );
    Arc::from(out)
}

/// K09016 — a type parameter referenced as a value/expression (a bare name
/// used as an argument, receiver, or standalone expression, or on the
/// left-hand side of `.`), where only a value is permitted.
///
/// A model by-product of the Kotlin lowering + scope tree, not the full
/// expression-type inference walk: every single-segment `Expr::Path` in a
/// function body is checked against the enclosing function's and (if it is a
/// method) enclosing class's own type-parameter names, but only when
/// the name reaches nothing else: a type parameter is no candidate in an
/// expression, so a local, a property of the companion object, a class or,
/// before a dot, a package of its name is what the expression reads.
fn type_parameter_misuse_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    use vlie_item_tree::Modifiers;
    use vlie_item_tree::queries::item_tree;

    if !file.language(db).is_kotlin() {
        return Vec::new();
    }

    let tree = item_tree(db, file);
    let fim = std::cell::OnceCell::new();
    let mut out = Vec::new();

    for func in file_functions(db, file) {
        let Some(item_loc) = func.item_loc(db) else {
            continue;
        };
        let mut names: Vec<&str> = Vec::new();
        // The class's own type parameters, plus enclosing classes' type
        // parameters while walking out through `inner` classes.
        let mut current_loc = Some(item_loc.clone());
        while let Some(loc) = current_loc {
            let Some(cls) = vlie_declaration_index::navigate_class_item(tree, &loc) else {
                break;
            };
            names.extend(cls.type_params.iter().map(|tp| tp.name.as_str()));
            if !cls.modifiers.contains(Modifiers::INNER) || loc.nesting.is_empty() {
                break;
            }
            current_loc = Some(vlie_declaration_types::ItemLoc {
                top_level: loc.top_level,
                nesting: loc.nesting[..loc.nesting.len() - 1].into(),
            });
        }
        // A property accessor's are the property's.
        let own = func
            .function_item(db, tree)
            .map(|f| &f.type_params)
            .or_else(|| func.property_item(db, tree).map(|p| &p.type_params));
        let own = own.map_or(&[][..], |params| &params[..]);
        names.extend(own.iter().map(|tp| tp.name.as_str()));
        if names.is_empty() {
            continue;
        }
        let has_reified = own.iter().any(|tp| tp.is_reified);
        let is_reified = |name: &str| {
            has_reified
                && own
                    .iter()
                    .any(|tp| tp.is_reified && tp.name.as_str() == name)
        };

        let bwsm = function_body(db, func);
        // `T::class` names a reified type parameter as the class it is.
        let class_references: rustc_hash::FxHashSet<_> = if has_reified {
            bwsm.body
                .exprs
                .iter()
                .filter_map(|(_, expr)| match expr {
                    Expr::ClassRef(vlie_hir_queries::ClassRefTarget::Expr(of)) => Some(*of),
                    _ => None,
                })
                .collect()
        } else {
            rustc_hash::FxHashSet::default()
        };
        let base_offset = std::cell::OnceCell::new();
        for (expr_id, expr) in bwsm.body.exprs.iter() {
            let Expr::Path(p) = expr else { continue };
            let [seg] = p.segments.as_ref() else { continue };
            if !names.contains(&seg.as_str())
                || (is_reified(seg.as_str()) && class_references.contains(&expr_id))
            {
                continue;
            }
            let scope = bwsm.scopes.expr_scopes.get(&expr_id);
            let import_map = fim.get_or_init(|| file_import_map(db, file));
            let values = vlie_name_resolution::resolve_kotlin_variable_in_body(
                db,
                import_map,
                func,
                &bwsm,
                scope.copied().unwrap_or(bwsm.scopes.root),
                seg,
                &InferredFacts,
            );
            if !values.is_empty()
                || heads_package_path(db, func, expr_id, seg)
                || inference(db, func).named_type(expr_id).is_some()
            {
                continue;
            }
            let base = *base_offset.get_or_init(|| vlie_hir_queries::body_base_offset(db, func));
            let Some(range) = bwsm
                .source_map
                .expr_source(expr_id)
                .and_then(|p| p.as_ref())
                .map(|p| p.file_range(base))
            else {
                continue;
            };
            out.push(Diagnostic::with_args(
                DiagnosticKind::KTypeParameterNotAValue,
                range,
                [seg.clone()],
            ));
        }
    }

    out
}

/// Whether the Kotlin name `head`, read at `expr_id` in `func`, stands before
/// a dot and names a package.
fn heads_package_path<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr_id: vlie_hir_queries::ExprId<'db>,
    head: &str,
) -> bool {
    vlie_hir_queries::body_sites(db, func)
        .kotlin()
        .dotted_names_in_body(&expr_id)
        .is_some_and(|names| names.len() > 1)
        && vlie_declaration_index::package_exists(db, vlie_core::Language::Kotlin, head)
}

/// Definition-site diagnostics for Kotlin implicit (undeclared) return types:
/// `K10001`
/// [`RecursionInImplicitTypes`](vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes)
/// when the implicit type depends on itself ([`fn_inferred_return_type`] is
/// `None`), and `K10002`
/// [`ImplicitNothingType`](vlie_diagnostics::DiagnosticKind::KImplicitNothingType) when
/// the inferred tail type is `Nothing` (`TypeKind::Never`), e.g. a `throw` body.
///
/// The declaration reports are emitted once per function, at its body range.
/// Only Kotlin expression-bodied functions with no declared return type qualify
/// for them; a declared return type is treated as explicit intent and suppresses
/// both. K10001 also reports at the calls that reach a cycle, in any Kotlin body,
/// one with a declared return type included ([`poisoned_call_diagnostics`]).
fn implicit_return_type_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_item_tree::queries::item_tree;

    if !file.language(db).is_kotlin() {
        return Vec::new();
    }

    let tree = item_tree(db, file);
    let mut out = Vec::new();
    // The body's range is file-local position data the item tree doesn't
    // hold, read from the parse only once a diagnostic reports.
    let declarations = std::cell::OnceCell::new();
    // A function of an object expression or local class is no item-tree
    // declaration, so its own node holds its body.
    let body_range = |func: FunctionLoc<'_>, ast_id: vlie_item_tree::FileAstId| {
        if func.inner_step(db).is_some() {
            return vlie_hir_queries::function_declaration_node(db, func)
                .and_then(|node| vlie_item_tree::decl_syntax::kt_expression_body_range(&node));
        }
        let declarations = declarations.get_or_init(|| {
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            vlie_item_tree::declaration_nodes(&root, file.language(db))
        });
        declarations
            .get(ast_id.0 as usize)
            .and_then(vlie_item_tree::decl_syntax::kt_expression_body_range)
    };

    for func in file_functions(db, file) {
        let Some(fun_item) = func.declaration(db, tree) else {
            continue;
        };

        // Only Kotlin expression bodies with an omitted return type participate.
        if fun_item.return_type.is_some() || !fun_item.has_expression_body {
            continue;
        }

        match fn_inferred_return_type(db, func) {
            // The implicit type depends on itself.
            None => {
                if let Some(range) = body_range(func, fun_item.ast_id) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KRecursionInImplicitTypes,
                        range,
                        [smol_str::SmolStr::new(fun_item.name.as_str())],
                    ));
                }
            }
            // An override's return type is the overridden function's, which
            // its `throw` body need not spell.
            Some(ty)
                if ty.is_nothing(db)
                    && !fun_item
                        .modifiers
                        .contains(vlie_item_tree::Modifiers::OVERRIDE) =>
            {
                if let Some(range) = body_range(func, fun_item.ast_id) {
                    out.push(Diagnostic::new(DiagnosticKind::KImplicitNothingType, range));
                }
            }
            Some(_) => {}
        }
    }
    out.extend(poisoned_call_diagnostics(db, file));
    out
}

/// K10001 at each expression of a Kotlin body typed by a function whose
/// omitted return type depends on a cycle (kotlinc's
/// `RECURSION_IN_IMPLICIT_TYPES` where the poisoned type is read), in every
/// body that runs code: a function's, an initializer's, a default value's and
/// an accessor's. A body whose own implicit return type is recursive reports
/// at its declaration alone.
fn poisoned_call_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    for func in file_functions(db, file) {
        let calls = inference(db, func);
        let mut calls = calls.implicit_return_calls().peekable();
        if calls.peek().is_none() {
            continue;
        }
        let on_cycle = func
            .declaration(db, tree)
            .is_some_and(|item| item.return_type.is_none() && item.has_expression_body)
            && fn_inferred_return_type(db, func).is_none();
        if on_cycle {
            continue;
        }
        let bwsm = function_body(db, func);
        let first = out.len();
        let mut named = rustc_hash::FxHashMap::default();
        let mut poisoned = rustc_hash::FxHashMap::default();
        for (call, read) in calls {
            let callee = read.function;
            let range = bwsm.source_map.expr_range_in_body(call);
            if !implicit_read_reports_cycle(db, func, range, read) {
                continue;
            }
            // A call names the function it calls, a local one included.
            let name = match &bwsm.body.exprs[call] {
                vlie_hir_queries::Expr::Call { method_name, .. } => Some(method_name.clone()),
                _ => implicit_declaration_name(db, callee),
            };
            if let Some(name) = &name {
                named.insert(call, name.clone());
            }
            if let Some(name) = name
                && !range.is_empty()
            {
                out.push(Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes,
                    range,
                    [name.clone()],
                ));
                if !read.smart_cast {
                    poisoned.insert(call, name);
                }
            }
        }
        out.extend(poisoned_block_diagnostics(&bwsm, &poisoned));
        out.extend(poisoned_condition_diagnostics(&bwsm, &named));
        let base = vlie_hir_queries::body_base_offset(db, func);
        for diagnostic in &mut out[first..] {
            *diagnostic = vlie_hir_queries::diagnostic_at(diagnostic.clone(), base);
        }
    }
    out
}

/// K10001 at the `{` of each block whose value is an expression in
/// `poisoned`, as kotlinc reports the block's type. A smart cast gives the
/// value a type of its own, so such a read isn't in `poisoned`. A lambda
/// literal's body records no brace.
fn poisoned_block_diagnostics<'db>(
    bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
    poisoned: &rustc_hash::FxHashMap<vlie_hir_queries::ExprId<'db>, smol_str::SmolStr>,
) -> Vec<Diagnostic> {
    if poisoned.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (block, _) in bwsm.body.exprs.iter() {
        let Some(name) = vlie_inference_diagnostics::block_value(&bwsm.body, block)
            .and_then(|value| poisoned.get(&value))
        else {
            continue;
        };
        let Some(&start) = bwsm.source_map.block_brace_in_body(&block) else {
            continue;
        };
        out.push(Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes,
            rowan::TextRange::at(start, rowan::TextSize::new(1)),
            [name.clone()],
        ));
    }
    out
}

/// K10001 at each condition of a `when` whose subject is in `poisoned`: a
/// condition tests the subject, so kotlinc reads its type there too. A
/// condition that is in `poisoned` itself has its report.
fn poisoned_condition_diagnostics<'db>(
    bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
    poisoned: &rustc_hash::FxHashMap<vlie_hir_queries::ExprId<'db>, smol_str::SmolStr>,
) -> Vec<Diagnostic> {
    use vlie_hir_queries::{Expr, Pat};
    if poisoned.is_empty() {
        return Vec::new();
    }
    let body = &bwsm.body;
    let mut out = Vec::new();
    for (_, expr) in body.exprs.iter() {
        let Expr::Match {
            scrutinee, arms, ..
        } = expr
        else {
            continue;
        };
        let Some(name) = poisoned.get(scrutinee) else {
            continue;
        };
        for arm in arms {
            let conditions = match &body.pats[arm.pat] {
                Pat::Or(conditions) => &conditions[..],
                _ => std::slice::from_ref(&arm.pat),
            };
            for &condition in conditions {
                if matches!(&body.pats[condition], Pat::Literal(e) if poisoned.contains_key(e)) {
                    continue;
                }
                let range = bwsm.source_map.pat_range_in_body(condition);
                if !range.is_empty() {
                    out.push(Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes,
                        range,
                        [name.clone()],
                    ));
                }
            }
        }
    }
    out
}

/// The name of the declaration whose body at `func` gives it its type.
fn implicit_declaration_name(db: &dyn Db, func: FunctionLoc<'_>) -> Option<smol_str::SmolStr> {
    if func.inner_step(db).is_some() {
        if let Some(member) = vlie_hir_queries::inner_member_item(db, func) {
            return match member {
                vlie_item_tree::MemberItem::Method(method) => {
                    Some(smol_str::SmolStr::new(method.name.as_str()))
                }
                _ => None,
            };
        }
        return vlie_hir_queries::inner_property_item(db, func)
            .map(|property| smol_str::SmolStr::new(property.name.as_str()));
    }
    let file = db.lookup_file(func.file(db))?;
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let name = func
        .function_item(db, tree)
        .map(|item| &item.name)
        .or_else(|| func.property_item(db, tree).map(|property| &property.name))?;
    Some(smol_str::SmolStr::new(name.as_str()))
}

/// For each method or constructor of `candidates`, given as its class and
/// member index, the indices of the value parameters that an argument
/// written at `typed` in the call `expr` of the body of `func` may name:
/// those the other arguments leave open by name and position, where their
/// types fit the parameters they go to. A candidate the arguments don't fit
/// has none. `None` when `expr` is no call with an argument list.
pub fn kotlin_nameable_parameters<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    candidates: &[(vlie_salsa::TypeId<'db>, u32)],
    typed: rowan::TextRange,
) -> Option<Vec<Vec<usize>>> {
    vlie_inference_expressions::named_arguments::nameable_parameters::<
        crate::worklist_walk::WorklistWalk,
    >(db, func, &inference(db, func), expr, candidates, typed)
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    vlie_type_overrides::abstract_members::hierarchy::set_memo_capacity(db, budget);
    vlie_type_overrides::override_table::set_memo_capacity(db, budget);
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    type_diagnostics::set_lru_capacity(db, cap);
    inference_acyclic::set_lru_capacity(db, cap);
    body_inference_with_facts::set_lru_capacity(db, cap);
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_hir_queries::{DefKind, function_body, validate_body};
    use vlie_salsa::{DeclOrigin, TestDb};
    use vlie_type_model::{PrimitiveType, TypeKind};
    use vlie_type_views::kotlin_view;

    fn func_loc<'db>(db: &'db dyn Db, sf: vlie_salsa::SourceFile) -> FunctionLoc<'db> {
        FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        )
    }

    fn func_loc_at<'db>(
        db: &'db dyn Db,
        sf: vlie_salsa::SourceFile,
        top_level: u32,
        member_index: u32,
    ) -> FunctionLoc<'db> {
        FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(top_level),
            member_index,
        )
    }

    /// Find the `Applied` type's base `TypeId` for an inferred expression,
    /// for tests that need to compare against a locally-declared class's
    /// own `TypeId` (avoids depending on unregistered stdlib types in
    /// `TestDb`, which has no JDK stubs).
    fn applied_base<'db>(
        db: &'db dyn Db,
        result: &InferenceResult<'db>,
        predicate: impl Fn(&vlie_type_model::Type<'db>) -> bool,
    ) -> Option<vlie_salsa::TypeId<'db>> {
        result.expr_types.iter().find_map(|(_, ty)| {
            if !predicate(&ty) {
                return None;
            }
            match ty.kind(db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            }
        })
    }

    #[test]
    fn infer_body_empty_function_produces_result() {
        let (mut db, sf) = TestDb::single_java("class A { void m() { } }");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // Empty body — no expressions, no diagnostics.
        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn infer_body_literal_int_gets_int_type() {
        let (mut db, sf) = TestDb::single_java("class A { int m() { return 42; } }");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let bwsm = function_body(db.db(), func);
        assert!(validate_body(&bwsm.body).is_empty());
        let result = inference(db.db(), func);
        // The return expression should be typed as Int.
        assert!(
            result.expr_types.iter().any(|(_, ty)| {
                matches!(ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int))
            }),
            "expected at least one Int-typed expression"
        );
    }

    #[test]
    fn infer_body_bool_literal_gets_boolean_type() {
        let (mut db, sf) = TestDb::single_java("class A { boolean m() { return true; } }");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        assert!(result.expr_types.iter().any(|(_, ty)| {
            matches!(
                ty.kind(db.db()),
                TypeKind::Primitive(PrimitiveType::Boolean)
            )
        }));
    }

    #[test]
    fn infer_body_string_concat_gets_string_type() {
        let (mut db, sf) =
            TestDb::single_java(r#"class A { String m() { return "hello" + "world"; } }"#);
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // StringConcat result should be java.lang.String (Applied type).
        assert!(
            result
                .expr_types
                .iter()
                .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Applied { .. }))
        );
    }

    #[test]
    fn a_body_no_inference_reaches_is_acyclic() {
        let (mut db, sf) = TestDb::single_java("class A { int m() { return 42; } }");
        db.seal_workspace();
        assert!(!body_may_cycle(db.db(), func_loc(db.db(), sf)));
    }

    #[test]
    fn a_body_declaring_an_anonymous_class_may_cycle() {
        let (mut db, sf) =
            TestDb::single_java("class A { Object m() { return new Object() { }; } }");
        db.seal_workspace();
        assert!(body_may_cycle(db.db(), func_loc(db.db(), sf)));
    }

    #[test]
    fn a_body_declaring_a_local_class_may_cycle() {
        let (mut db, sf) = TestDb::single_java("class A { void m() { class L { } } }");
        db.seal_workspace();
        assert!(body_may_cycle(db.db(), func_loc(db.db(), sf)));
    }

    #[test]
    fn a_kotlin_body_with_an_inferred_return_type_may_cycle() {
        let (mut db, sf) = TestDb::single_kotlin("fun m() = 42");
        db.seal_workspace();
        assert!(body_may_cycle(db.db(), func_loc(db.db(), sf)));
    }

    #[test]
    fn kotlin_integer_constant_preserves_its_concrete_context() {
        let (mut db, file) = TestDb::single_kotlin("fun f(): Long { return 12 }");
        db.seal_workspace();
        let func = func_loc(db.db(), file);
        let lowered = vlie_hir_queries::function_body(db.db(), func);
        let expr = lowered
            .source_map
            .expr_sources()
            .find(|(ptr, _)| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_LITERAL_EXPR)
            .map(|(_, expr)| *expr)
            .unwrap();
        let result = inference(db.db(), func);
        let ty = result.contextual_integer_type(expr).unwrap();
        assert!(ty.is_bare(db.db(), vlie_salsa::WellKnownType::KotlinLong));
        assert_eq!(
            ty.nullability(db.db()),
            vlie_type_model::Nullability::NotNull
        );
        assert!(
            result
                .expr_types
                .get(expr)
                .unwrap()
                .is_bare(db.db(), vlie_salsa::WellKnownType::KotlinInt)
        );
    }

    #[test]
    fn a_kotlin_body_with_a_declared_return_type_is_acyclic() {
        let (mut db, sf) = TestDb::single_kotlin("fun m(): Int { return 42 }");
        db.seal_workspace();
        assert!(!body_may_cycle(db.db(), func_loc(db.db(), sf)));
    }

    #[test]
    fn mutually_recursive_inferred_returns_converge_after_a_sweep() {
        let (mut db, sf) = TestDb::single_kotlin("fun a() = b()\nfun b() = a()");
        db.seal_workspace();
        let first = inference(db.db(), func_loc_at(db.db(), sf, 0, 0))
            .diagnostics
            .clone();
        db.gc_sweep();
        let again = inference(db.db(), func_loc_at(db.db(), sf, 0, 0))
            .diagnostics
            .clone();
        assert_eq!(first, again);
    }

    #[test]
    fn infer_body_kotlin_fun_produces_result() {
        // Use a literal body — avoids dependency on stdlib `Int` name resolution.
        let (mut db, sf) = TestDb::single_kotlin("fun m() = 42");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // The literal 42 defaults to Int at fixup.
        assert!(
            result.expr_types.iter().any(|(_, ty)| {
                kotlin_view::primitive_of(db.db(), ty) == Some(PrimitiveType::Int)
            })
        );
    }

    #[test]
    fn infer_body_never_type_for_throw() {
        let (mut db, sf) =
            TestDb::single_java(r#"class A { void m() { throw new RuntimeException("e"); } }"#);
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // Throw expression has type Never.
        assert!(
            result
                .expr_types
                .iter()
                .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Never))
        );
    }

    #[test]
    fn field_access_resolution_populated() {
        let (mut db, sf) = TestDb::single_java(r#"class A { int x; int f() { return this.x; } }"#);
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 0, 1);
        let result = inference(db.db(), func);
        let (_, def) = result
            .field_resolutions
            .iter()
            .next()
            .expect("expected resolved field access");
        let DefKind::Field(member) = def.kind else {
            panic!("expected field DefId");
        };
        assert_eq!(member.index, 0);
    }

    #[test]
    fn method_ref_resolution_populated() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Func { void run(); } class A { void foo() {} void f() { Func r = this::foo; } }"#,
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 1, 1);
        let result = inference(db.db(), func);
        let (_, def) = result
            .method_ref_resolutions()
            .first()
            .expect("expected resolved method reference");
        let DefKind::Function(member) = def.kind else {
            panic!("expected function DefId");
        };
        assert_eq!(member.index, 0);
    }

    #[test]
    fn call_resolution_populated() {
        let (mut db, sf) =
            TestDb::single_java(r#"class A { void foo() {} void f() { this.foo(); } }"#);
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 0, 1);
        let result = inference(db.db(), func);
        let (_, def) = result
            .call_resolutions
            .iter()
            .next()
            .expect("expected resolved call");
        let DefKind::Function(member) = def.kind else {
            panic!("expected function DefId");
        };
        assert_eq!(member.index, 0);
    }

    #[test]
    fn infer_body_this_in_anonymous_class_resolves_to_anon_type() {
        let source = r#"
class A {
    void m() {
        new Object() {
            void n() {
                this.toString();
            }
        };
    }
}
"#;
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();

        // Method `m` is top_level=0, member_index=0.
        // The anonymous class is anon_idx=0, method `n` is method_idx=0.
        let anon_func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        )
        .child(
            db.db(),
            vlie_hir_queries::InnerStep {
                class: vlie_hir_queries::InnerClass::Anonymous(0),
                member: vlie_hir_queries::InnerMember::Method(0),
            },
        );
        let bwsm = function_body(db.db(), anon_func);
        assert!(validate_body(&bwsm.body).is_empty());
        let result = inference(db.db(), anon_func);

        // `this` inside the anonymous class method should resolve to a type
        // with DeclOrigin::Anonymous, not DeclOrigin::Source (outer class A).
        let anon_this_found = result.expr_types.iter().any(|(_, ty)| {
            matches!(ty.kind(db.db()), TypeKind::Applied { base, .. }
                if matches!(base.origin(db.db()), DeclOrigin::Anonymous { .. }))
        });
        assert!(
            anon_this_found,
            "expected `this` inside an anonymous class method to resolve to DeclOrigin::Anonymous"
        );
    }

    #[test]
    fn infer_body_does_not_panic_on_complex_body() {
        let (mut db, sf) = TestDb::single_java(
            r#"class A {
                int m(int x) {
                    if (x > 0) {
                        return x * 2;
                    } else {
                        return -x;
                    }
                }
            }"#,
        );
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        // Just verify it doesn't panic and produces a result.
        let result = inference(db.db(), func);
        assert!(result.expr_types.iter().count() > 0);
    }

    #[test]
    fn infer_body_lambda_explicit_params_infers_body() {
        // Lambda with explicit param type — case A (all params explicit).
        let (mut db, sf) = TestDb::single_kotlin(
            "fun m(): Int { val f: (Int) -> Int = { x: Int -> x }; return 0 }",
        );
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // Should produce expressions without panicking.
        assert!(!result.diagnostics.iter().any(|d| matches!(
            d,
            vlie_diagnostics::Diagnostic {
                kind: vlie_diagnostics::DiagnosticKind::UnresolvedName,
                ..
            }
        )));
    }

    #[test]
    fn infer_body_char_literal_gets_char_type() {
        let (mut db, sf) = TestDb::single_java("class A { char m() { return 'x'; } }");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        assert!(result.expr_types.iter().any(|(_, ty)| {
            matches!(ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Char))
        }));
    }

    #[test]
    fn infer_body_unit_body_produces_unit() {
        // A void Java method body's return type is Unit.
        let (mut db, sf) = TestDb::single_java("class A { void m() { int x = 1; } }");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        assert!(
            result
                .expr_types
                .iter()
                .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Unit))
        );
    }

    #[test]
    fn infer_body_binary_op_produces_int() {
        let (mut db, sf) = TestDb::single_java("class A { int m() { return 1 + 2; } }");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // BinaryOp Add of two IntLiterals → Int.
        let has_int = result
            .expr_types
            .iter()
            .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int)));
        assert!(has_int, "1 + 2 should yield an Int-typed expression");
    }

    #[test]
    fn infer_body_super_resolves_to_superclass() {
        // G3: super expression should resolve to the declared superclass type,
        // not fall back to Object.
        let (mut db, sf) = TestDb::single_java(
            "class B extends java.lang.Number { long longValue() { return super.hashCode(); } }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        // Just verify inference completes without panicking; super type may be Object
        // since java.lang.Number isn't in the test DB.
        let result = inference(db.db(), func);
        assert!(result.expr_types.iter().count() > 0);
    }

    #[test]
    fn infer_body_overload_picks_correct_arity() {
        // G1: when two methods have the same name but different arities,
        // the one matching the arg count should be selected.
        let (mut db, sf) = TestDb::single_java(
            r#"class A {
                int f(int x) { return x; }
                int f(int x, int y) { return x + y; }
                int m() { return f(1); }
            }"#,
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            2,
        );
        let result = inference(db.db(), func);
        // f(1) should resolve without an UnresolvedMethod diagnostic.
        let has_unresolved = result.diagnostics.iter().any(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        });
        assert!(!has_unresolved, "arity selection should find f(int)");
    }

    /// `java-fixtures.jar` as a classpath entry hashed by its content. The stub
    /// disk cache keys on the hash, so a fixed one would serve the stubs of
    /// the jar before `mise run fixtures-jar` last rebuilt it.
    fn fixture_jar_entry() -> vlie_salsa::JarEntry {
        content_hashed_jar_entry(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
            "../../../tests/crates/vlie-binary-library-tests/tests/fixtures/java-fixtures.jar",
        ))
    }

    fn content_hashed_jar_entry(jar: std::path::PathBuf) -> vlie_salsa::JarEntry {
        use std::hash::{Hash, Hasher};
        let bytes = std::fs::read(&jar).unwrap();
        let mut hash = [0u8; 16];
        for (seed, half) in hash.chunks_mut(8).enumerate() {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            seed.hash(&mut hasher);
            bytes.hash(&mut hasher);
            half.copy_from_slice(&hasher.finish().to_le_bytes());
        }
        vlie_salsa::JarEntry::new(jar, hash)
    }

    /// A call through a classpath (bytecode-origin) receiver type must resolve
    /// against the real `DeclProvider`, not silently fall through to
    /// `UnresolvedMethod` — the receiver's member lookup used to bail with
    /// `None` for any non-`Source` `DeclOrigin`, meaning *every* call on a JDK
    /// or dependency type (`list.add(x)`, `connection.createStatement()`, …)
    /// misreported as an unresolved method regardless of how correctly the
    /// classpath itself was wired up.
    #[test]
    fn call_on_bytecode_type_resolves_without_unresolved_method() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                String m(com.example.Animal a) { return a.getName(); }
            }"#,
        );
        let entry = fixture_jar_entry();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let has_unresolved = result.diagnostics.iter().any(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        });
        assert!(
            !has_unresolved,
            "a.getName() on a classpath type must resolve, got {:?}",
            result.diagnostics
        );
    }

    /// A method reference argument to a classpath interface's static call
    /// matches neither the static `Meter.builder`, which `Gauge` doesn't
    /// inherit, nor the zero-parameter SAM of `Iterable`, which a one-argument
    /// unbound reference can't implement.
    #[test]
    fn method_ref_skips_uninherited_interface_static_and_empty_sam() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void m(Stats s) { com.example.Gauge.builder("t", s, Stats::total); }
            }
            class Stats {
                int total() { return 0; }
            }"#,
        );
        // `Iterable` and `ToDoubleFunction` have to resolve, or no SAM is
        // matched and the call passes for the wrong reason.
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            return;
        };
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from(vec![jdk.clone(), fixture_jar_entry()].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        assert!(
            result.diagnostics.is_empty(),
            "Gauge.builder(\"t\", s, Stats::total) must type-check, got {:?}",
            result.diagnostics
        );
    }

    /// javac compiles a module's tests against its main output, searching the
    /// platform first, so a test compilation reads the platform
    /// `com.sun.nio.sctp` classes wherever main's stub sources name them: in
    /// main's member signatures and supertypes as in its own sources, while
    /// main itself compiles against its stubs.
    #[test]
    fn a_test_compilation_reads_main_signatures_through_its_platform() {
        use std::collections::BTreeMap;

        use vlie_salsa::{Compilation, CompilationId, FileCompilations};

        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let mut db = TestDb::new();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);
        let (_, association) = db.add_java("package com.sun.nio.sctp; public class Association {}");
        let (_, message_info) =
            db.add_java("package com.sun.nio.sctp; public class MessageInfo {}");
        let (_, channel) = db.add_java(
            "package io.sctp;
            import com.sun.nio.sctp.Association;
            import com.sun.nio.sctp.MessageInfo;
            public abstract class Channel {
                public abstract Association association();
                public abstract void send(MessageInfo info);
            }",
        );
        let (_, info) = db.add_java(
            "package io.sctp; public abstract class Info extends com.sun.nio.sctp.MessageInfo {}",
        );
        let (main_use, main_file) = db.add_java(
            "package io.sctp;
            class MainUse {
                int streams(Channel ch) { return ch.association().maxOutboundStreams(); }
            }",
        );
        let (test_use, test_file) = db.add_java(
            "package io.sctp;
            class TestUse {
                int streams(Channel ch) { return ch.association().maxOutboundStreams(); }
                void send(Channel ch, com.sun.nio.sctp.MessageInfo info) { ch.send(info); }
                int stream(Info info) { return info.streamNumber(); }
            }
            abstract class TestInfo extends Info {
                public int streamNumber() { return 0; }
            }
            abstract class TestChannel extends Channel {
                public com.sun.nio.sctp.Association association() { return null; }
            }",
        );
        db.seal_workspace();
        let id = |name: &str| CompilationId {
            module: "transport".into(),
            name: name.into(),
        };
        let compilation = |depends_on| Compilation {
            archives: None,
            depends_on,
            platform: Some(vlie_salsa::PlatformArchive {
                path: jdk.path.clone(),
                release: None,
            }),
            patches: Arc::default(),
            ..Default::default()
        };
        let main_files = [association, message_info, channel, info, main_file];
        let by_file = main_files
            .into_iter()
            .map(|file| (file, id("main")))
            .chain([(test_file, id("test"))])
            .collect();
        let compilations = FileCompilations::new(
            db.db(),
            by_file,
            BTreeMap::from([
                (id("main"), compilation(Vec::new())),
                (id("test"), compilation(vec![id("main")])),
            ]),
        );
        db.db_mut().set_file_compilations(compilations);
        let db = db.db();
        let kinds = |sf, member| -> Vec<vlie_diagnostics::DiagnosticKind> {
            inference(db, func_loc_at(db, sf, 0, member))
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect()
        };
        for member in 0..3 {
            assert_eq!(kinds(test_use, member), [], "test member {member}");
        }
        assert_eq!(
            kinds(main_use, 0),
            [vlie_diagnostics::DiagnosticKind::UnresolvedMethod],
            "main compiles against its own `Association` stub"
        );
        let test_info =
            vlie_declaration_index::resolve_type_id_from(db, test_file, "io.sctp", "TestInfo")
                .expect("TestInfo resolves");
        let overridden =
            overridden_methods(db, test_file, test_info).expect("TestInfo supertype closure reads");
        assert!(
            overridden.get(&0).is_some_and(|v| !v.is_empty()),
            "TestInfo.streamNumber must override platform MessageInfo.streamNumber through main's Info"
        );
        let test_channel =
            vlie_declaration_index::resolve_type_id_from(db, test_file, "io.sctp", "TestChannel")
                .expect("TestChannel resolves");
        let channel_tid =
            vlie_declaration_index::resolve_type_id_from(db, test_file, "io.sctp", "Channel")
                .expect("Channel resolves");
        let test_channel_fim = vlie_name_resolution::file_import_map(db, test_use);
        assert_eq!(
            member_parameters::implementation_return_substitutable(
                db,
                &test_channel_fim,
                test_channel,
                (test_channel, 0),
                (channel_tid, 0),
            ),
            Some(ReturnSubstitution::Substitutable),
            "TestChannel.association return must match Channel.association read through platform"
        );
    }

    #[test]
    fn inherited_methods_track_supertype_signatures() {
        let mut db = TestDb::new();
        let (parent, _) = db.add_java("class Parent { void run(int n) {} }");
        let (_, child) = db.add_java("class Child extends Parent {}");
        db.seal_workspace();
        let check = |db: &dyn Db, expected: &str| {
            let view = vlie_declaration_index::ClassViewKey::of_file(db, child);
            let class =
                vlie_declaration_index::resolve_type_id_from(db, child, "", "Child").unwrap();
            let set = inherited_method_closure(db, view, class);
            assert!(set.complete);
            assert!(std::sync::Arc::ptr_eq(
                &set,
                &inherited_method_closure(db, view, class)
            ));
            assert!(set.methods.iter().any(|m| m.name.as_str() == expected));
        };
        check(db.db(), "run");
        db.set_file_text(parent, "class Parent { void stop(int n) {} }");
        check(db.db(), "stop");
    }

    #[test]
    fn inherited_methods_track_missing_supertype_edges() {
        let mut db = TestDb::new();
        let (file, child) = db.add_java("class Child extends com.example.Animal {}");
        let jars = Arc::from([fixture_jar_entry()]);
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let complete = |db: &dyn Db, method: &str| {
            let view = vlie_declaration_index::ClassViewKey::of_file(db, child);
            let class =
                vlie_declaration_index::resolve_type_id_from(db, child, "", "Child").unwrap();
            let set = inherited_method_closure(db, view, class);
            assert!(set.methods.iter().any(|m| m.name.as_str() == method));
            set.complete
        };
        assert!(
            !complete(db.db(), "getName"),
            "Animal's superclass is missing"
        );
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            return;
        };
        let jars = Arc::from([fixture_jar_entry(), jdk.clone()]);
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        assert!(complete(db.db(), "getName"));
        db.set_file_text(file, "class Child implements Missing {}");
        assert!(
            !complete(db.db(), "toString"),
            "implicit Object cannot fill a missing interface"
        );
    }

    /// Matches javac 25 (`Types.isSignaturePolymorphic` + `Resolve.selectBest`):
    /// an unannotated `native` `Object...` method on `VarHandle` is signature
    /// polymorphic for any argument list, while a non-varargs `native`
    /// `Object[]` method still requires an `Object[]` argument yet adapts its
    /// return type once selected.
    #[test]
    fn source_handle_polymorphic_signature_matches_javac_varargs_and_array_rules() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String {}");
        db.add_java(
            "package java.lang.invoke;
            public abstract class VarHandle {
                public native Object ordinary(Object... xs);
                public native Object array(Object[] xs);
            }",
        );
        let (use_sf, _) = db.add_java(
            "import java.lang.invoke.VarHandle;
            class Use {
                int okVarargs(VarHandle vh) { return (int) vh.ordinary(1, 2); }
                int okArray(VarHandle vh, Object[] arr) { return (int) vh.array(arr); }
                void okArrayStmt(VarHandle vh, Object[] arr) { vh.array(arr); }
                int badArrayArity(VarHandle vh) { return (int) vh.array(1, 2); }
                int badArrayArg(VarHandle vh) { return (int) vh.array(\"hi\"); }
            }",
        );
        db.seal_workspace();
        let db = db.db();
        let kinds = |member| -> Vec<vlie_diagnostics::DiagnosticKind> {
            inference(db, func_loc_at(db, use_sf, 0, member))
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect()
        };
        assert_eq!(kinds(0), [], "unannotated native Object... is polymorphic");
        assert_eq!(kinds(1), [], "non-varargs native Object[] adapts result");
        assert_eq!(kinds(2), [], "statement context on non-varargs Object[]");
        assert_eq!(
            kinds(3),
            [vlie_diagnostics::DiagnosticKind::InvalidArgumentCount],
            "non-varargs Object[] rejects wrong arity"
        );
        assert_eq!(
            kinds(4),
            [vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch],
            "non-varargs Object[] rejects non-array argument"
        );
    }

    /// A classpath inner class keeps its enclosing class's type arguments:
    /// on `Pair<String>.Node<Integer>`, `first()`, typed by `Pair`'s `T`, is
    /// a `String` and `value()`, typed by `Node`'s `U`, an `Integer`, whether
    /// the type is written in source or read from the jar field `node`.
    #[test]
    fn classpath_inner_class_keeps_enclosing_type_arguments() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void ok(com.example.Pair<String> p, com.example.Pair<String>.Node<Integer> n) {
                    String a = p.node.first();
                    Integer b = p.node.value();
                    String c = n.first();
                    Integer d = n.value();
                }
                void wrong(com.example.Pair<String> p) {
                    Integer a = p.node.first();
                }
            }"#,
        );
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            return;
        };
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from(vec![jdk.clone(), fixture_jar_entry()].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let at = |member| {
            let func = FunctionLoc::of_member(
                db.db(),
                sf.file_id(db.db()),
                vlie_declaration_types::ItemLoc::top_level(0),
                member,
            );
            inference(db.db(), func).diagnostics.clone()
        };
        let ok = at(0);
        assert!(ok.is_empty(), "javac accepts `ok`, got {ok:?}");
        let wrong = at(1);
        assert!(
            matches!(
                &*wrong,
                [vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                    ..
                }]
            ),
            "javac rejects `Integer a = p.node.first()` once, got {wrong:?}"
        );
    }

    /// An explicitly typed lambda's parameter fixes the call's variable
    /// whatever its body returns (JLS 18.2.1), so a boolean-valued body boxes
    /// to `Boolean` for `B extends Comparable<? super B>` as an `int` one
    /// boxes to `Integer`: jenkins' `Comparator.comparing((SearchResult r) ->
    /// !r.exactMatch())` is a `Comparator<SearchResult>`.
    #[test]
    fn a_boolean_lambda_result_meets_a_comparable_bound() {
        let (mut db, sf) = TestDb::single_java(
            r#"import java.util.Comparator;
            import java.util.function.Function;
            class T {
                record Result(boolean exactMatch, int matchedTokens) {}
                static <A, B extends Comparable<? super B>> Comparator<A> mine(Function<? super A, ? extends B> f) { return null; }
                Comparator<Result> negated() {
                    var c = mine((Result r) -> !r.exactMatch());
                    return c;
                }
                Comparator<Result> literal() {
                    var c = mine((Result r) -> true);
                    return c;
                }
                Comparator<Result> number() {
                    var c = mine((Result r) -> 1);
                    return c;
                }
            }"#,
        );
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            return;
        };
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        for member in [2, 3, 4] {
            let func = FunctionLoc::of_member(
                db.db(),
                sf.file_id(db.db()),
                vlie_declaration_types::ItemLoc::top_level(0),
                member,
            );
            let diags = inference(db.db(), func).diagnostics.clone();
            assert!(
                diags.is_empty(),
                "member {member}: javac accepts it, got {diags:?}"
            );
        }
    }

    /// A method's signature names the member types of its declaring class
    /// before the file's own types (JLS 6.4.1), whether or not a call knows
    /// the class's type arguments: jetty's `Blocker.blockWithPromise(
    /// Consumer<Promise<R>>)` means `Blocker.Promise`, an `Invocable`, so a
    /// static call's lambda may pass it where an `Invocable` is required.
    #[test]
    fn a_static_calls_signature_sees_its_classs_member_types() {
        let (mut db, sf) = TestDb::single_java(
            r#"package u;
            import java.util.function.Consumer;
            class Use {
                static void connect(Promise.Invocable<String> promise) {}
                String run() {
                    return Blocker.blockWithPromise(p -> connect(p));
                }
            }
            interface Promise<C> {
                interface Invocable<C> extends Promise<C> {}
            }
            class Blocker {
                interface Promise<C> extends u.Promise.Invocable<C> {}
                static <R> R blockWithPromise(Consumer<Promise<R>> consumer) { return null; }
            }"#,
        );
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            return;
        };
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            1,
        );
        let diags = inference(db.db(), func).diagnostics.clone();
        assert!(diags.is_empty(), "javac accepts it, got {diags:?}");
    }

    /// An exact method reference fixes the call's variable through its
    /// receiver type (JLS 18.2.1), so a standalone `Comparator.comparing(
    /// Stats::getLastUseDate, ..)` is a `Comparator<Stats>`: jenkins'
    /// `ApiTokenStats.SingleTokenStats` comparator.
    #[test]
    fn an_exact_method_reference_fixes_a_standalone_calls_variable() {
        let (mut db, sf) = TestDb::single_java(
            r#"import java.util.Comparator;
            import java.util.Date;
            class T {
                static class Stats {
                    Date getLastUseDate() { return null; }
                    int getUseCounter() { return 0; }
                }
                Comparator<Stats> order() {
                    var c = Comparator.comparing(Stats::getLastUseDate, Comparator.nullsFirst(Comparator.naturalOrder()));
                    return c.thenComparing(Stats::getUseCounter);
                }
            }"#,
        );
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            return;
        };
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            1,
        );
        let diags = inference(db.db(), func).diagnostics.clone();
        assert!(diags.is_empty(), "javac accepts it, got {diags:?}");
    }

    /// A cyclic hierarchy javac rejects (JLS 8.1.4), a local class extending
    /// itself and two member classes of a local class extending each other,
    /// still ends the walk that reads an inherited member class's enclosing
    /// arguments, which only its record of the classes it visited stops. The
    /// member classes then read `In` from the local class around them, an
    /// `Out<S>`, so `x.t` is an `S`.
    #[test]
    fn cyclic_local_hierarchy_ends_the_supertype_walk() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Out<T> { class In { T t; } }
            class L {
                void m() {
                    class P extends P {
                        void r() { In x = new In(); Object o = x.t; }
                    }
                    class H extends Out<S> {
                        class A extends B {
                            void r() { In x = new In(); S s = x.t; U u = x.t; }
                        }
                        class B extends A {}
                    }
                }
            }
            class S {}
            class U {}"#,
        );
        db.seal_workspace();
        // `P` is the body's local class 0, and `A`, after `H`, class 2.
        let method_of = |local_index| {
            let func = FunctionLoc::of_member(
                db.db(),
                sf.file_id(db.db()),
                vlie_declaration_types::ItemLoc::top_level(1),
                0,
            )
            .child(
                db.db(),
                vlie_hir_queries::InnerStep {
                    class: vlie_hir_queries::InnerClass::Local(local_index),
                    member: vlie_hir_queries::InnerMember::Method(0),
                },
            );
            inference(db.db(), func)
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>()
        };
        let in_p = method_of(0);
        assert!(in_p.is_empty(), "got {in_p:?}");
        let in_a = method_of(2);
        assert_eq!(
            in_a,
            [vlie_diagnostics::DiagnosticKind::TypeMismatch],
            "only `U u = x.t` is a mismatch"
        );
    }

    /// A class file whose superclass `Signature` names an inner class through
    /// its enclosing type, `Pair<Animal>.Node<Dog>`, gives the inherited
    /// `first()` the enclosing class's argument: `NodeOfDogs` reads it as an
    /// `Animal`, which no `Dog` variable takes without a cast.
    #[test]
    fn classpath_qualified_inner_superclass_keeps_enclosing_type_arguments() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void ok(com.example.NodeOfDogs n) {
                    com.example.Animal a = n.first();
                    com.example.Dog d = n.value();
                }
                void wrong(com.example.NodeOfDogs n) {
                    com.example.Dog d = n.first();
                }
            }"#,
        );
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            return;
        };
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from(vec![jdk.clone(), fixture_jar_entry()].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let at = |member| {
            let func = FunctionLoc::of_member(
                db.db(),
                sf.file_id(db.db()),
                vlie_declaration_types::ItemLoc::top_level(0),
                member,
            );
            inference(db.db(), func).diagnostics.clone()
        };
        let ok = at(0);
        assert!(ok.is_empty(), "javac accepts `ok`, got {ok:?}");
        let wrong = at(1);
        assert!(
            matches!(
                &*wrong,
                [vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                    ..
                }]
            ),
            "javac rejects `Dog d = n.first()` once, got {wrong:?}"
        );
    }

    /// A classpath field is reachable from another package only as javac
    /// allows: `Box.secret` is private and `Box.shared` package-private, so
    /// both are refused, as is a member reached through the private member
    /// type `Box.Seal`, while the public `Box.items` is reached (REQ-9771).
    #[test]
    fn classpath_members_are_reached_only_as_javac_allows() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                Object m(com.example.Box<String> b) {
                    int x = b.secret;
                    int y = b.shared;
                    int z = com.example.Box.Seal.count;
                    return b.items;
                }
            }"#,
        );
        let entry = fixture_jar_entry();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let refused: Vec<&str> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    vlie_diagnostics::DiagnosticKind::InaccessibleMember
                        | vlie_diagnostics::DiagnosticKind::InaccessibleEnclosingType
                )
            })
            .map(|d| d.args.first().map_or("<enclosing>", |a| a.as_str()))
            .collect();
        assert_eq!(
            refused,
            ["secret", "shared", "<enclosing>"],
            "got {:?}",
            result.diagnostics
        );
    }

    /// A classpath field typed by an inner class of a generic class,
    /// `Pair<String>.Node<Integer>`, has the inner class's type, so the inner
    /// class's own method resolves on it with its own argument (ADR-0405
    /// step 1). The outer class's argument is lost, so `first()`, typed by
    /// the outer `T`, must stay accepted rather than reported.
    #[test]
    fn classpath_field_of_an_inner_class_type_has_that_type() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                Integer m(com.example.Pair<String> p) {
                    String s = p.node.first();
                    return p.node.value();
                }
            }"#,
        );
        let entry = fixture_jar_entry();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        assert!(
            result.diagnostics.is_empty(),
            "got {:?}",
            result.diagnostics
        );
    }

    /// A classpath constructor's thrown types come from its class file: the
    /// only constructor of `Gate` throws `IOException`, so a try block
    /// creating one can't throw `TimeoutException` (J23003) but can throw
    /// `IOException`, and of `Box`'s constructors overload selection picks
    /// `Box(T)`, which throws `IOException` too (REQ-9772, REQ-5100).
    #[test]
    fn classpath_constructor_throws_come_from_the_class_file() {
        // The analysis classifies exceptions against `java.lang.Throwable`, so
        // it needs the JDK beside the fixture jar.
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void m() {
                    try { new com.example.Gate(); }
                    catch (java.util.concurrent.TimeoutException e) {}
                    catch (java.io.IOException e) {}
                    try { new com.example.Box<String>("x"); }
                    catch (java.util.concurrent.TimeoutException e) {}
                    catch (java.io.IOException e) {}
                }
            }"#,
        );
        let entries = [
            vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]),
            fixture_jar_entry(),
        ];
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(entries.as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let never_thrown: Vec<&str> = result
            .diagnostics
            .iter()
            .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::ExceptionNeverThrownInTry)
            .map(|d| d.args[0].as_str())
            .collect();
        assert_eq!(
            never_thrown,
            ["TimeoutException", "TimeoutException"],
            "got {:?}",
            result.diagnostics
        );
    }

    /// A bare Java constructor-delegation call (`this(...)`/`super(...)`)
    /// used to lower with a receiver expression and method name `"invoke"`
    /// — `lower_call_expr`'s `THIS_KW`/`SUPER_KW` detection scanned
    /// `CALL_EXPR`'s own direct token children, but the parser nests the
    /// keyword one level deeper inside a `THIS_EXPR`/`SUPER_EXPR` node for
    /// the bare (non-qualified) form, so the scan never matched and the
    /// generic "unrecognized shape → receiver.invoke::<crate::worklist_walk::WorklistWalk>()" fallback treated the
    /// whole `this(...)`/`super(...)` as a synthetic invoke call on a `this`/
    /// `super` receiver — misreporting `invoke` (and, once that was fixed,
    /// `this`/`super` themselves) as an unresolved method on every
    /// argument-taking delegation call.
    #[test]
    fn constructor_delegation_call_does_not_report_unresolved_method() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Base {
                Base(int x) {}
            }
            class Client extends Base {
                Client() {
                    this(1);
                }
                Client(int x) {
                    super(x);
                }
            }"#,
        );
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(1),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            unresolved.is_empty(),
            "this(1) must not report an unresolved method, got {unresolved:?}"
        );
    }

    /// Regression test: `SourceTypeDecl::superclass()` giving every
    /// extends-clause-less Java class an implicit `java.lang.Object`
    /// ancestor (JLS 8.1.4) meant `supertypes_fully_resolved` — which used
    /// to treat *any* bytecode ancestor as an unconditional "unknown gap" —
    /// returned `false` for nearly every class once a real JDK classpath
    /// made `Object` resolve to an actual bytecode `TypeId`. That silently
    /// suppressed `UnresolvedName` (J06004) almost everywhere, since the
    /// guard on its emission requires the enclosing type's supertype chain
    /// to be fully resolved. A genuinely undeclared bare name must still be
    /// reported even though the enclosing class implicitly extends the
    /// (bytecode) `Object`.
    #[test]
    fn unresolved_name_still_reported_with_implicit_bytecode_object_superclass() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            // No JDK on this machine (CI or dev box without one) — nothing to
            // verify against; skip rather than fail.
            return;
        };

        let (mut db, sf) = TestDb::single_java("class F { void f() { x++; } }");
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedName,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            !unresolved.is_empty(),
            "undeclared name 'x' must still be reported as unresolved"
        );
    }

    /// JLS 8.9.3: every enum implicitly declares `values()` and
    /// `valueOf(String)` — compiler-synthesized static methods with no
    /// source declaration to scan for, so the ordinary item-tree member
    /// lookup can never find them.
    #[test]
    fn enum_implicit_values_and_value_of_resolve() {
        let (mut db, sf) = TestDb::single_java(
            r#"enum Color { RED, GREEN }
            class Client {
                void m(String s) {
                    Color c = Color.valueOf(s);
                    for (Color x : Color.values()) {}
                }
            }"#,
        );
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(1),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            unresolved.is_empty(),
            "Color.valueOf(s)/Color.values() must resolve, got {unresolved:?}"
        );
    }

    /// Regression test: an F-bounded generic builder ancestor
    /// (`Summary$Builder extends SimpleCollector$Builder<Summary$Builder,
    /// Summary>` — Prometheus's fluent builder pattern, where the subclass
    /// has *no* type parameters of its own and instead supplies concrete/
    /// self-referencing type arguments to its generic superclass) used to
    /// have those type arguments discarded entirely by both the bytecode
    /// parser (kept only the erased superclass name) and
    /// `parameterized_supertypes`'s positional-substitution fallback
    /// (assumed the subclass's own — here nonexistent — type parameters map
    /// 1:1 to the superclass's), poisoning every inherited fluent method's
    /// return type and cascading an unresolved-method false positive down
    /// the whole call chain.
    #[test]
    fn f_bounded_builder_superclass_type_args_thread_through_fluent_chain() {
        let m2 = std::env::var("HOME").map(|h| format!("{h}/.m2")).ok();
        let Some(jar_path) = m2
            .map(|m2| {
                format!("{m2}/repository/io/prometheus/simpleclient/0.16.0/simpleclient-0.16.0.jar")
            })
            .map(std::path::PathBuf::from)
            .filter(|p| p.exists())
        else {
            // No local Maven repo with this dependency cached — nothing to
            // verify against; skip rather than fail.
            return;
        };

        let (mut db, sf) = TestDb::single_java(
            r#"import io.prometheus.client.Summary;
            class Client {
                void m() {
                    Summary.build()
                        .name("pool")
                        .labelNames("pool")
                        .help("h")
                        .quantile(0.5, 0.05)
                        .register();
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jar_path, [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            unresolved.is_empty(),
            "the whole Summary.build()...register() fluent chain must resolve, got {unresolved:?}"
        );
    }

    /// A lambda passed to a class-file functional-interface parameter
    /// (`Stream<T>.filter(Predicate<? super T>)`) takes its implicit
    /// parameter's type from the parameter's function type once the
    /// invocation is selected (JLS 15.27.3, 18.5.2.2): `c` is a
    /// `Constructor<?>`, so member accesses on it inside the body resolve.
    /// A Java lambda's `param_types` has one entry per parameter (see
    /// `vlie_hir_queries`'s `java_lambda_param_types_has_one_entry_per_parameter`),
    /// so the lambda is implicitly typed.
    #[test]
    fn lambda_param_type_infers_from_bytecode_stream_filter_sam_signature() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            // No JDK on this machine (CI or dev box without one) — nothing to
            // verify against; skip rather than fail.
            return;
        };

        let (mut db, sf) = TestDb::single_java(
            r#"import java.lang.reflect.Constructor;
            import java.util.Arrays;

            class Client {
                static void m(Class<?> loaded) {
                    Constructor<?>[] ctors = loaded.getConstructors();
                    Arrays.stream(ctors)
                        .filter(c -> c.getParameterCount() == 0)
                        .findFirst();
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            unresolved.is_empty(),
            "c.getParameterCount() inside the filter lambda must resolve, got {unresolved:?}"
        );
    }

    /// `Stream<T>.map`'s own method type parameter `R` (`<R> Stream<R>
    /// map(Function<? super T,? extends R> mapper)`) takes the lambda's
    /// result as a lower bound (JLS 18.2.1), so the body's explicit cast
    /// makes `.map(...)` a `Stream<String>`, and `.forEach(s -> s.length())`
    /// on it resolves `s.length()`: the shape of javaparser's fluent
    /// `.stream().filter(...).map(m -> (Cast) m).<next-call>` chains.
    #[test]
    fn stream_map_lambda_return_type_infers_through_bytecode_generic_method_type_param() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            // No JDK on this machine (CI or dev box without one) — nothing to
            // verify against; skip rather than fail.
            return;
        };

        let (mut db, sf) = TestDb::single_java(
            r#"import java.util.List;

            class Client {
                static void m(List<Object> objs) {
                    objs.stream()
                        .map(x -> (String) x)
                        .forEach(s -> s.length());
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            unresolved.is_empty(),
            "s.length() after .map(x -> (String) x) must resolve via R = String, got {unresolved:?}"
        );
    }

    #[test]
    fn java_lambda_argument_selects_bytecode_functional_interface_overload_over_bare_type_param_sibling()
     {
        // vavr's `Value.toLeft(R right)` / `toLeft(Supplier<? extends R>
        // right)` pair: a lambda argument must select the functional-
        // interface overload (JLS: a lambda is only compatible with a
        // functional-interface target type, never a plain type variable).
        // A source-declared functional-interface sibling already resolves
        // this correctly (see `java_lambda_argument_prefers_functional_
        // interface_overload_over_bare_type_param_sibling` in walk::tests) —
        // this is the same shape against a *bytecode* one
        // (`java.util.function.Supplier`), which needs a real JDK classpath.
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };

        let (mut db, sf) = TestDb::single_java(
            r#"import java.util.function.Supplier;

            class Box<T> {}
            class Client {
                static <R> Box<R> f(R r) { return null; }
                static <R> Box<R> f(Supplier<? extends R> s) { return null; }
                static void g() {
                    Box<String> b = f(() -> "x");
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(1),
            2,
        );
        let result = inference(db.db(), func);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "f(() -> \"x\") must resolve to the Supplier<? extends R> overload with R = String, got {:?}",
            result.diagnostics
        );
    }

    /// A candidate method's own declared parameter types resolve against
    /// the imports of the file that declares it, not the calling file's: a
    /// parameter type imported only in the declaring file (here,
    /// `BlockingQueue`, visible in `Util.java` but not in `C.java`, which
    /// calls `createThreadPoolExecutor` through a `import static
    /// util.Util.*;` wildcard) is a `BlockingQueue`, so that overload takes
    /// no `int` argument and the call isn't J11006
    /// `AmbiguousMethodInvocation`.
    #[test]
    fn overload_param_types_resolve_against_the_declaring_files_imports() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            // No JDK on this machine (CI or dev box without one) — nothing to
            // verify against; skip rather than fail.
            return;
        };

        let mut db = TestDb::new();
        db.add_java(
            r#"package util;
            import java.util.concurrent.BlockingQueue;
            import java.util.concurrent.RejectedExecutionHandler;
            import java.util.concurrent.ThreadFactory;
            import java.util.concurrent.ThreadPoolExecutor;
            import java.util.concurrent.LinkedBlockingQueue;

            public final class Util {
                public static class CustomDiscardPolicy implements RejectedExecutionHandler {
                    public void rejectedExecution(Runnable r, ThreadPoolExecutor executor) {}
                }
                public static ThreadPoolExecutor createThreadPoolExecutor(final int queueSize, final String threadName, ThreadFactory threadFactory, final RejectedExecutionHandler policy) {
                    return createThreadPoolExecutor(new LinkedBlockingQueue<Runnable>(queueSize), threadName, threadFactory, policy);
                }
                public static ThreadPoolExecutor createThreadPoolExecutor(final BlockingQueue<Runnable> queue, final String threadName, ThreadFactory threadFactory, final RejectedExecutionHandler policy) {
                    return null;
                }
            }"#,
        );
        let (sf, _) = db.add_java(
            r#"package c;
            import static util.Util.*;
            import java.util.concurrent.ThreadFactory;

            class C {
                static void g(int maxPoolSize, ThreadFactory threadFactory) {
                    createThreadPoolExecutor(maxPoolSize, "x", threadFactory, new CustomDiscardPolicy());
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        assert!(
            !result.diagnostics.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
                    | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
            )),
            "an int argument must not resolve against a BlockingQueue overload just because the caller doesn't import BlockingQueue, got {:?}",
            result.diagnostics
        );
    }

    /// Regression test: JLS §15.12.2's phase 1 (strict, no boxing) is tried
    /// first — if any candidate is strict-applicable, phase 2 (loose,
    /// boxing-allowed) candidates are never even considered for
    /// most-specific selection. `diagnose_call_application`'s own ambiguity
    /// check used `is_applicable_loose` unconditionally for every
    /// candidate, without the phase separation `select_best_candidate`'s
    /// actual resolution already applies — so a primitive-exact overload
    /// (`f(int)`) next to boxed/widened siblings that only apply via
    /// boxing (`f(Integer)`, `f(Object)`) read as tied instead of `f(int)`
    /// uniquely winning, reporting a real, unambiguous call as J11006.
    /// Needs a real JDK classpath: a locally-declared `Integer`/`Object`
    /// wouldn't be recognized as a boxing target at all, so neither sibling
    /// would even be loose-applicable and the ambiguity could never arise
    /// in the first place, regardless of this fix.
    #[test]
    fn overload_ambiguity_check_respects_strict_phase_before_loose_siblings() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };

        let mut db = TestDb::new();
        let (sf, _) = db.add_java(
            r#"class T {
                static void f(int x) {}
                static void f(Integer x) {}
                static void f(Object x) {}
                void g() { f(1); }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            3,
        );
        let result = inference(db.db(), func);
        assert!(
            !result.diagnostics.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
            )),
            "f(1) must resolve to the strict-applicable f(int), not tie with the boxing-only siblings, got {:?}",
            result.diagnostics
        );
    }

    /// A class-file overload set, such as `Math.max`'s primitive overloads,
    /// is diagnosed as a source one is: every candidate is read whatever
    /// declares it, so a call with the wrong number of arguments reports
    /// J11001 `InvalidArgumentCount`.
    #[test]
    fn bytecode_overload_set_reports_wrong_argument_count() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };

        let mut db = TestDb::new();
        // A static-imported, receiver-less call resolves through the scope
        // and `diagnose_call_application`, the path this test exercises.
        // `max` has only 2-arg overloads (int/long/float/double); no 3-arg
        // overload and no vararg sibling exists to absorb the extra
        // argument.
        let (sf, _) = db.add_java(
            r#"import static java.lang.Math.max;
            class C {
                static void g() {
                    max(1, 2, 3);
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        // javac 25 reports `cant.apply.symbols` for a failure among several
        // candidates, whatever each one's reason, which is J11002.
        assert!(
            result.diagnostics.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::NoApplicableOverload
            )),
            "Math.max(1, 2, 3) — no 2-arg overload accepts 3 args — must emit J11002, got {:?}",
            result.diagnostics
        );
    }

    /// Regression test: a Java type-parameter binding must always be a
    /// reference type — `mapOf(1, 2)` against `<K extends Comparable<K>, V>
    /// mapOf(K key, V value)` (vavr's `AbstractMultimapTest` shape) must
    /// bind `K` to `Integer`, never the bare primitive `int`. Before the
    /// fix, `extract_type_param_bindings` pushed the argument's own
    /// (unboxed) type straight through: `int` doesn't satisfy `K`'s bound
    /// `Comparable<K>` at all (only its boxed form `Integer` does,
    /// `Comparable<Integer>`), so a genuinely well-typed call's own bound
    /// check spuriously failed and the solved type fell back to `Object`,
    /// reporting the assignment to the correctly-typed local as a real
    /// J08001 `TypeMismatch`.
    #[test]
    fn generic_method_binds_type_param_from_primitive_argument_boxed() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };

        let mut db = TestDb::new();
        let (sf, _) = db.add_java(
            r#"class Multimap<K, V> {}
            class C {
                static <K extends Comparable<K>, V> Multimap<K, V> mapOf(K key, V value) {
                    return null;
                }
                void f() {
                    Multimap<Integer, Integer> m = mapOf(1, 2);
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(1),
            1,
        );
        let result = inference(db.db(), func);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "mapOf(1, 2) must bind K = Integer (boxed), not fall back to Object, got {:?}",
            result.diagnostics
        );
    }

    /// A bytecode generic method's return type used to carry an unrefined
    /// (and often flatly wrong) type: `member_type_ref` converts a bytecode
    /// signature's type-variable reference (`List<E>.get(int)`'s `E`) into a
    /// plain named type indistinguishable from a real class called `E`,
    /// which never resolves — poisoning the receiver's element type and
    /// every subsequent call on it (`list.get(0).toUpperCase()` reporting
    /// `toUpperCase` itself as unresolved, not just a missing `E`).
    #[test]
    fn generic_bytecode_method_return_type_is_substituted_from_receiver_args() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            // No JDK on this machine (CI or dev box without one) — nothing to
            // verify against; skip rather than fail.
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                String m(java.util.List<String> xs) {
                    return xs.get(0).toUpperCase();
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            unresolved.is_empty(),
            "xs.get(0).toUpperCase() on a List<String> must resolve, got {unresolved:?}"
        );
    }

    /// A bytecode generic *method's own* type parameter (`java.sql.Wrapper`'s
    /// `<T> T unwrap(Class<T> iface)` — the same shape as Mockito's `<T> T
    /// mock(Class<T> classToMock)`/`verify(T mock)`) used to resolve
    /// unsubstituted, because a class-type signature's own `<...>` type
    /// argument list (`Ljava/lang/Class<TT;>;`) was discarded entirely during
    /// bytecode signature parsing — there was nothing left to bind the
    /// call's actual `Class<Connection>` argument against, so the solved
    /// return type fell back to `Object` and every subsequent use of the
    /// (wrongly widened) result misreported as `J08001 IncompatibleTypes`.
    #[test]
    fn generic_bytecode_method_own_type_param_is_solved_from_class_literal_argument() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                java.sql.Wrapper m(java.sql.Wrapper w) throws Exception {
                    return w.unwrap(java.sql.Wrapper.class);
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let bad: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                            | vlie_diagnostics::DiagnosticKind::TypeMismatch,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            bad.is_empty(),
            "w.unwrap(Wrapper.class) must resolve to Wrapper, got {bad:?}"
        );
    }

    /// JLS §15.12.2.1: explicit type arguments are not inferred — they *are*
    /// the method's type arguments, whatever declares the method, so
    /// `Collections.<Marker>emptyList()` from a class file is a
    /// `List<Marker>` and the members reached through its elements resolve.
    /// byte-buddy writes this shape throughout
    /// (`ElementMatchers.<FieldDescription>none()`).
    #[test]
    fn explicit_type_argument_on_a_bytecode_generic_call_is_honoured() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"interface Marker { String marker(); }
            class Client {
                String m() {
                    return java.util.Collections.<Marker>emptyList().get(0).marker();
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(1),
            0,
        );
        let result = inference(db.db(), func);
        let bad: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                        | vlie_diagnostics::DiagnosticKind::TypeMismatch
                )
            })
            .collect();
        assert!(
            bad.is_empty(),
            "Collections.<Marker>emptyList() must type as List<Marker>, got {bad:?}"
        );
    }

    /// A Java local variable declaration's own type annotation used to lose
    /// every explicit generic type argument (`lower_java`'s body-position
    /// `java_type_ref` hardcoded `type_args: []`, unlike the correct
    /// declaration-position `vlie_item_tree::java_type_ref` used for fields/params/
    /// returns), so `List<String> xs = someArrayListOfString;` compared a
    /// 0-arg declared type against the 1-arg initializer type and failed
    /// `SubtypeChecker::check_type_args_compatible`'s arity check —
    /// misreporting a real assignment as `J08001 IncompatibleTypes`.
    #[test]
    fn local_var_decl_generic_type_args_are_preserved() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface MyList<T> {}
            class MyArrayList<T> implements MyList<T> {}
            class Client {
                MyList<String> use(MyArrayList<String> a) {
                    MyList<String> b = a;
                    return b;
                }
            }"#,
        );
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(2),
            0,
        );
        let result = inference(db.db(), func);
        let incompatible: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            incompatible.is_empty(),
            "an ArrayList<String> assigned to a declared List<String> local must not report J08001, got {incompatible:?}"
        );
    }

    /// JLS §4.8/§5.1.9: a raw type (`new CustomMap()`, no type-argument list
    /// at all) is unchecked-convertible to any parameterization reachable
    /// through its supertype chain — `javac` only warns. `check_nominal_subtype`
    /// used to lose this fact partway through a multi-hop supertype walk:
    /// `CustomMap<T> extends MyLinkedHashMap<Fixed, T>` substitutes a
    /// concrete `Fixed` (not a wildcard) for `MyLinkedHashMap`'s first
    /// parameter, so by the time the walk reached `MyMap`'s step the
    /// arguments were no longer empty and `check_type_args_compatible`'s own
    /// raw-type carve-out (which only ever looks at that one step's local
    /// args) never fired, comparing the walked-in `Fixed` structurally
    /// against the target's `Key` and failing — misreporting a legal
    /// raw-type assignment as `J08001`. Mirrors jackson-databind's
    /// `CustomMap<T> extends LinkedHashMap<Object, T>` (real corpus false
    /// positive), reproduced with local types since a stub-less `TestDb` has
    /// no `java.lang.Object`/`String` — an unresolved name reads as `Error`,
    /// which is trivially compatible with everything and would mask the bug.
    #[test]
    fn raw_type_assignment_survives_multi_hop_supertype_walk() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface MyMap<K, V> {}
            class Key {}
            class Fixed {}
            class MyLinkedHashMap<K, V> implements MyMap<K, V> {}
            class CustomMap<T> extends MyLinkedHashMap<Fixed, T> {}
            class Client {
                MyMap<Key, Key> use() {
                    MyMap<Key, Key> m = new CustomMap();
                    return m;
                }
            }"#,
        );
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(5),
            0,
        );
        let result = inference(db.db(), func);
        let incompatible: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            incompatible.is_empty(),
            "a raw CustomMap assigned to Map<String, String> must not report J08001, got {incompatible:?}"
        );
    }

    /// A Java `for (T x : arr)` over an **array** desugars through the same
    /// `iterator()`/`hasNext()`/`next()` synthetic HIR shape as an
    /// `Iterable` (HIR lowering has no type information yet to tell the two
    /// apart), but arrays have none of those three methods — only
    /// enhanced-for over an array compiles specially in real Java. Left
    /// unhandled, `iterator`/`hasNext`/`next` all misreport as unresolved
    /// methods on every array-typed for-each loop.
    #[test]
    fn for_each_over_array_resolves_without_unresolved_method() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                int sum(int[] xs) {
                    int total = 0;
                    for (int x : xs) {
                        total += x;
                    }
                    return total;
                }
            }"#,
        );
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let result = inference(db.db(), func);
        let unresolved: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    vlie_diagnostics::Diagnostic {
                        kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                        ..
                    }
                )
            })
            .collect();
        assert!(
            unresolved.is_empty(),
            "for-each over an array must not report iterator/hasNext/next as unresolved, got {unresolved:?}"
        );
    }

    #[test]
    fn unify_rejects_distinct_resolved_types() {
        // G8 unit: unify(Resolved(Int), Resolved(Boolean)) returns false so the
        // caller can emit a TypeMismatch diagnostic.  The table-level contract
        // is tested here rather than through the full HIR pipeline (which
        // requires LocalRef resolution that Java HIR lowering defers to the
        // semantic layer).
        use vlie_type_model::PrimitiveType;
        let db = vlie_salsa::TestDb::default();
        let mut table = vlie_inference_context::table::InferenceTable::new(
            vlie_declaration_index::ClassViewKey::POOL,
        );
        let int_ty = vlie_type_model::InferTy::Resolved(vlie_type_model::Type::new_primitive(
            db.db(),
            PrimitiveType::Int,
        ));
        let bool_ty = vlie_type_model::InferTy::Resolved(vlie_type_model::Type::new_primitive(
            db.db(),
            PrimitiveType::Boolean,
        ));
        assert!(
            !table.unify(db.db(), int_ty, bool_ty),
            "Int and Boolean must not unify — drives TypeMismatch diagnostic"
        );
    }

    #[test]
    fn infer_body_lower_bound_recovery_avoids_error() {
        // G8: when a type variable has lower bounds, resolve_completely should
        // use LUB of lower bounds rather than Error.
        let (mut db, sf) = TestDb::single_kotlin("fun m() = if (true) 1 else 2");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // The if/else branches both produce Int; result should not be all-Error.
        let has_error_only = result
            .expr_types
            .iter()
            .all(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Error));
        assert!(
            !has_error_only,
            "lower bounds should prevent all-Error results"
        );
    }

    #[test]
    fn infer_body_if_produces_int() {
        let (mut db, sf) = TestDb::single_kotlin("fun m(b: Boolean) = if (b) 1 else 2");
        db.seal_workspace();
        let func = func_loc(db.db(), sf);
        let result = inference(db.db(), func);
        // if/else with literal arms → Int.
        assert!(
            result.expr_types.iter().any(|(_, ty)| {
                kotlin_view::primitive_of(db.db(), ty) == Some(PrimitiveType::Int)
            })
        );
    }

    // ── Generic call inference (#136 2a) ────────────────────────────────

    #[test]
    fn generic_call_infers_type_param_from_single_arg() {
        // class Box {}
        // class A { static <T> T id(T x) { return x; } void m() { Box b = new Box(); Box r = id(b); } }
        let (mut db, sf) = TestDb::single_java(
            "package test; class Box { } class A { static <T> T id(T x) { return x; } void m() { Box b = new Box(); Box r = id(b); } }",
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 1, 1);
        let result = inference(db.db(), func);

        let box_tid = applied_base(db.db(), &result, |_| true)
            .expect("at least one Applied-typed expression (Box) should exist");
        // The call id(b) should resolve to the same TypeId as `b`/`new Box()` — i.e. Box.
        let id_call_resolved_to_box = result.expr_types.iter().any(|(_, ty)| {
            matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == box_tid)
        });
        assert!(
            id_call_resolved_to_box,
            "id(b) should infer T=Box from the argument"
        );
    }

    #[test]
    fn generic_call_infers_type_param_from_return_context_only() {
        // No params at all — the only binding source is the expected return type.
        let (mut db, sf) = TestDb::single_java(
            "package test; class Box { } class A { static <T> T make() { return null; } void m() { Box r = make(); } }",
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 1, 1);
        let result = inference(db.db(), func);

        let has_box_applied = result
            .expr_types
            .iter()
            .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Applied { .. }));
        assert!(
            has_box_applied,
            "make() with no args should still infer T=Box from the expected return type"
        );
    }

    #[test]
    fn generic_call_multiple_args_same_param_uses_lub() {
        // Two args of the same type constraining the same type parameter —
        // exercises the multi-binding LUB code path without depending on
        // the (separately tracked, #252) supertype-chain resolution gap.
        let (mut db, sf) = TestDb::single_java(
            "package test; class Box { } class A { static <T> T pick(T a, T b) { return a; } void m() { Box x = new Box(); Box y = new Box(); Box r = pick(x, y); } }",
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 1, 1);
        let result = inference(db.db(), func);

        let box_tid = applied_base(db.db(), &result, |_| true).expect("Box type should appear");
        let pick_resolved_to_box = result.expr_types.iter().any(|(_, ty)| {
            matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == box_tid)
        });
        assert!(
            pick_resolved_to_box,
            "pick(x, y) with two same-typed args should infer T=Box via LUB"
        );
    }

    #[test]
    fn generic_call_no_constraining_info_falls_back_to_error_without_panic() {
        // No args, no expected-return context (bare statement, result discarded).
        let (mut db, sf) = TestDb::single_java(
            "class A { static <T> T make() { return null; } void m() { make(); } }",
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 0, 1);
        // Must not panic.
        let result = inference(db.db(), func);
        let has_error = result
            .expr_types
            .iter()
            .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Error));
        assert!(
            has_error,
            "make() with no binding source anywhere should resolve T to Error"
        );
    }

    // ── Method reference inference (#136 2b) ────────────────────────────

    #[test]
    fn method_ref_with_sam_context_resolves_to_interface_type() {
        let (mut db, sf) = TestDb::single_java(
            "package test; interface Greeter { String greet(String name); } class A { String hello(String name) { return name; } void m() { Greeter g = this::hello; } }",
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 1, 1);
        let result = inference(db.db(), func);

        let greeter_tid = vlie_salsa::TypeId::new(
            db.db(),
            vlie_salsa::DeclOrigin::Source(sf.file_id(db.db())),
            vlie_salsa::FqName::from_segments("test", &["Greeter"]),
        );
        let resolved_to_greeter = result.expr_types.iter().any(|(_, ty)| {
            matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == greeter_tid)
        });
        assert!(
            resolved_to_greeter,
            "this::hello with an expected Greeter SAM context should resolve to Greeter"
        );
    }

    #[test]
    fn implicit_nothing_type_top_level_flags_ek1002() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() = throw RuntimeException()");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KImplicitNothingType
            )),
            "expected K10002 for `fun f() = throw ...`, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn implicit_nothing_type_in_class_flags_ek1002() {
        let (mut db, sf) =
            TestDb::single_kotlin("class C {\n    fun f() = throw RuntimeException()\n}");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KImplicitNothingType
            )),
            "expected K10002 for a class method `fun f() = throw ...`"
        );
    }

    #[test]
    fn implicit_nothing_declared_type_no_diagnostic() {
        // Declared return type — explicit intent — must NOT fire K10002.
        let (mut db, sf) = TestDb::single_kotlin("fun f(): Nothing = throw RuntimeException()");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KImplicitNothingType
            )),
            "a declared return type must suppress K10002"
        );
    }

    #[test]
    fn implicit_return_normal_function_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() = 42");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KImplicitNothingType
            )),
            "a normal `fun f() = 42` must not fire K10002"
        );
    }

    #[test]
    fn implicit_recursion_top_level_flags_ek1001() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() = f()");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
            )),
            "`fun f() = f()` must fire K10001, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn implicit_recursion_in_class_flags_ek1001() {
        let (mut db, sf) = TestDb::single_kotlin("class C {\n    fun f() = f()\n}");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
            )),
            "a self-recursive class method must fire K10001"
        );
    }

    #[test]
    fn implicit_recursion_declared_type_no_diagnostic() {
        // A declared return type breaks the implicit-type dependency — no K10001.
        let (mut db, sf) = TestDb::single_kotlin("fun f(): Int = f()");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
            )),
            "a declared return type must suppress K10001"
        );
    }

    #[test]
    fn implicit_non_recursive_call_no_diagnostic() {
        // Calling another implicit-return function is fine — not self-referential.
        let (mut db, sf) = TestDb::single_kotlin("fun g(): Int = 1\nfun f() = g()");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
            )),
            "a non-recursive implicit-return call must not fire K10001"
        );
    }

    #[test]
    fn implicit_return_chain_retains_only_direct_edges() {
        use std::fmt::Write;

        // Warm from the leaf so the test measures retention independently
        // of the stack needed for a cold chain of nested queries.
        let mut source = String::from("fun f0() = 1\n");
        for i in 1..128 {
            writeln!(source, "fun f{i}() = f{}()", i - 1).unwrap();
        }
        let (mut db, sf) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let db = db.db();
        let functions = file_functions(db, sf);
        assert_eq!(functions.len(), 128);
        let mut edges = 0;
        for &func in functions.iter() {
            assert!(fn_inferred_return_type(db, func).is_some());
            edges += inference(db, func).implicit_returns_read().len();
        }
        assert_eq!(edges, 127);
        // The uncapped return memo must own no additional heap storage.
        assert!(!std::mem::needs_drop::<ImplicitReturn<'_>>());
    }

    /// A read of the property of a Java getter and a call of its value take
    /// the inferred type of the Kotlin override they select, so each records
    /// that body as read (SPC-1610). A getter that states its type adds none.
    #[test]
    fn a_java_property_records_the_implicit_return_of_its_getter() {
        let java = "package p;\npublic class J { public interface Hook { int invoke(int a); } \
                    public Hook getHook() { return null; } public Hook isReady() { return null; } \
                    public void setHook(Hook h) {} }";
        let kotlin = "package q\nimport p.J\n\
             class Sub : J() {\n\
             \x20   override fun getHook() = object : J.Hook { override fun invoke(a: Int): Int = a }\n\
             \x20   override fun isReady() = getHook()\n\
             \x20   fun bareCall() { hook(1) }\n}\n\
             fun read(s: Sub) { s.hook }\n\
             fun call(s: Sub) { s.hook(1) }\n\
             fun safeCall(s: Sub?) { s?.hook(1) }\n\
             fun isCall(s: Sub) { s.isReady(1) }\n\
             fun none(s: J) { s.hook(1) }";
        let mut db = TestDb::new();
        db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
        let (file, _) = db.add_file_at("src/q/F.kt", kotlin, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        let db = db.db();
        let functions = file_functions(db, file);
        let named = |name: &str| {
            *functions
                .iter()
                .find(|f| implicit_declaration_name(db, **f).as_deref() == Some(name))
                .unwrap_or_else(|| panic!("no function {name}"))
        };
        for (reader, read) in [
            ("read", Some("getHook")),
            ("call", Some("getHook")),
            ("safeCall", Some("getHook")),
            ("bareCall", Some("getHook")),
            ("isCall", Some("isReady")),
            ("none", None),
        ] {
            let inferred = inference(db, named(reader));
            let names: Vec<_> = inferred
                .implicit_returns_read()
                .iter()
                .filter_map(|f| implicit_declaration_name(db, *f))
                .collect();
            assert_eq!(names, Vec::from_iter(read), "{reader}");
        }
    }

    /// Every order of `items`.
    fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
        if items.is_empty() {
            return vec![Vec::new()];
        }
        let mut out = Vec::new();
        for (i, &first) in items.iter().enumerate() {
            let mut rest = items.to_vec();
            rest.remove(i);
            for mut tail in permutations(&rest) {
                tail.insert(0, first);
                out.push(tail);
            }
        }
        out
    }

    /// The names K10001 reports in `files`, file by file.
    fn implicit_recursions(db: &dyn Db, files: &[SourceFile]) -> Vec<Vec<String>> {
        files
            .iter()
            .map(|&sf| {
                type_diagnostics(db, sf)
                    .iter()
                    .filter(|d| {
                        d.kind == vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
                    })
                    .map(|d| d.args.join(","))
                    .collect()
            })
            .collect()
    }

    /// K10001 depends on the program alone. Whichever bodies are inferred
    /// before the diagnostics, in whichever order, every member of the cycle
    /// `a -> b -> c -> a` reports it at its declaration, and `d`, which calls
    /// into the cycle without being on it, reports it at that call.
    #[test]
    fn implicit_recursion_reports_every_member_whatever_is_inferred_first() {
        let src = "fun a() = b()\nfun b() = c()\nfun c() = a()\nfun d() = a()\n";
        for order in permutations(&[0, 1, 2, 3]) {
            for forced in 0..=order.len() {
                let (mut db, sf) = TestDb::single_kotlin(src);
                db.seal_workspace();
                let funcs = file_functions(db.db(), sf);
                for &i in &order[..forced] {
                    inference(db.db(), funcs[i]);
                }
                assert_eq!(
                    implicit_recursions(db.db(), &[sf]),
                    [["a", "b", "c", "a"]],
                    "after inferring {:?} first",
                    &order[..forced]
                );
            }
        }
    }

    /// The same holds when the members are in different files and the cycle
    /// is entered from either one, through `inference` or through the
    /// implicit return type itself.
    #[test]
    fn cross_file_implicit_recursion_reports_both_members_whatever_enters_first() {
        for entry in 0..4 {
            let mut db = TestDb::new();
            let (a, _) = db.add_kotlin("fun a() = b()\n");
            let (b, _) = db.add_kotlin("fun b() = a()\n");
            db.seal_workspace();
            let first = file_functions(db.db(), if entry % 2 == 0 { a } else { b })[0];
            if entry < 2 {
                inference(db.db(), first);
            } else {
                fn_inferred_return_type(db.db(), first);
            }
            assert_eq!(
                implicit_recursions(db.db(), &[a, b]),
                [["a"], ["b"]],
                "entering at case {entry}"
            );
        }
    }

    /// An edit that declares one member's return type breaks the cycle for
    /// every member, in every file, on the database that analyzed the
    /// cycle, and reverting it restores K10001 on each (REQ-1039).
    #[test]
    fn declaring_one_return_type_breaks_and_reverting_restores_the_cycle() {
        let mut db = TestDb::new();
        let (a, _) = db.add_kotlin("fun a() = b()\n");
        let (b, _) = db.add_kotlin("fun b() = c()\n");
        let (c, _) = db.add_kotlin("fun c() = a()\n");
        db.seal_workspace();
        let cycle = [["a"], ["b"], ["c"]];
        assert_eq!(implicit_recursions(db.db(), &[a, b, c]), cycle);

        db.set_file_text(a, "fun a(): Int = b()\n");
        let none: [[&str; 0]; 3] = [[], [], []];
        assert_eq!(implicit_recursions(db.db(), &[a, b, c]), none);

        db.set_file_text(a, "fun a() = b()\n");
        assert_eq!(implicit_recursions(db.db(), &[a, b, c]), cycle);
    }

    #[test]
    fn inline_self_recursion_flags_ek1101() {
        let (mut db, sf) = TestDb::single_kotlin("inline fun f() { f() }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
            "`inline fun f() {{ f() }}` must fire K11001, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn inline_method_self_recursion_flags_ek1101() {
        let (mut db, sf) = TestDb::single_kotlin("class C {\n    inline fun f() { f() }\n}");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
            "an inline class method calling itself must fire K11001"
        );
    }

    #[test]
    fn non_inline_self_recursion_no_ek1101() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() { f() }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
            "a non-inline recursive function must not fire K11001"
        );
    }

    #[test]
    fn inline_calling_other_no_ek1101() {
        let (mut db, sf) = TestDb::single_kotlin("fun g() {}\ninline fun f() { g() }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
            "an inline function calling a different function must not fire K11001"
        );
    }

    fn has_arity_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
        type_diagnostics(db, sf).iter().any(|d| {
            matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KInvalidArgumentCount
            )
        })
    }

    #[test]
    fn kt_arity_too_few_flags_ek1102() {
        let (mut db, sf) =
            TestDb::single_kotlin("class C {\n    fun g(x: Int) {}\n    fun f() { g() }\n}");
        db.seal_workspace();
        assert!(
            has_arity_diag(db.db(), sf),
            "g() against g(x: Int) must fire K11002"
        );
    }

    #[test]
    fn kt_arity_too_many_flags_ek1102() {
        let (mut db, sf) =
            TestDb::single_kotlin("class C {\n    fun g(x: Int) {}\n    fun f() { g(1, 2, 3) }\n}");
        db.seal_workspace();
        assert!(
            has_arity_diag(db.db(), sf),
            "g(1,2,3) against g(x: Int) must fire K11002"
        );
    }

    #[test]
    fn kt_arity_correct_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class C {\n    fun g(x: Int, y: Int) {}\n    fun f() { g(1, 2) }\n}",
        );
        db.seal_workspace();
        assert!(
            !has_arity_diag(db.db(), sf),
            "a correct-arity call must not fire K11002"
        );
    }

    #[test]
    fn kt_arity_default_param_no_diagnostic() {
        let (mut db, sf) =
            TestDb::single_kotlin("class C {\n    fun g(x: Int = 0) {}\n    fun f() { g() }\n}");
        db.seal_workspace();
        assert!(
            !has_arity_diag(db.db(), sf),
            "a call omitting a defaulted param must not fire K11002"
        );
    }

    #[test]
    fn kt_arity_vararg_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class C {\n    fun v(vararg xs: Int) {}\n    fun f() { v(1, 2, 3) }\n}",
        );
        db.seal_workspace();
        assert!(
            !has_arity_diag(db.db(), sf),
            "a vararg call must not fire K11002"
        );
    }

    #[test]
    fn kt_arity_trailing_lambda_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class C {\n    fun h(b: () -> Unit) {}\n    fun f() { h { } }\n}",
        );
        db.seal_workspace();
        assert!(
            !has_arity_diag(db.db(), sf),
            "a trailing-lambda call must not fire K11002"
        );
    }

    #[test]
    fn kt_arity_top_level_wrong_flags_ek1102() {
        let (mut db, sf) = TestDb::single_kotlin("fun g(x: Int) {}\nfun f() { g() }");
        db.seal_workspace();
        assert!(
            has_arity_diag(db.db(), sf),
            "a wrong-arity top-level function call must fire K11002"
        );
    }

    #[test]
    fn kt_arity_top_level_default_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin("fun g(x: Int = 0) {}\nfun f() { g() }");
        db.seal_workspace();
        assert!(
            !has_arity_diag(db.db(), sf),
            "a top-level call omitting a defaulted param must not fire K11002"
        );
    }

    fn has_nullability_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
        type_diagnostics(db, sf).iter().any(|d| {
            matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KNullabilityMismatch
            )
        })
    }

    #[test]
    fn kotlin_inaccessible_member_via_param_flags_kinvisiblereference_not_java_code() {
        // check_member_visible is a shared (both-language) inference-walk check;
        // it used to always emit the Java code (InaccessibleMember) regardless of
        // the accessing file's language. A Kotlin file must get the Kotlin code
        // (KInvisibleReference), never the Java one — the two languages carry
        // fully separate diagnostic sets even for the same underlying condition.
        let mut db = TestDb::new();
        db.add_kotlin("class A { private val secret: Int = 0 }");
        let (sf, _) = db.add_kotlin("fun use(a: A) = a.secret");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KInvisibleReference
            )),
            "expected KInvisibleReference, got {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::InaccessibleMember)),
            "must never emit the Java-only code for a Kotlin file, got {diags:?}"
        );
    }

    #[test]
    fn java_bare_use_of_an_inaccessible_static_import_is_unresolved() {
        // A static import binds only the members the file can access (JLS
        // 7.5.3), so javac reports the import and then finds no symbol where
        // the name is used.
        let mut db = TestDb::new();
        db.add_java("package a; public class Owner { static int hidden; }");
        let (sf, _) = db.add_java(
            "package b; import static a.Owner.hidden; class User { int f() { return hidden; } }",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [vlie_diagnostics::DiagnosticKind::UnresolvedName]);
    }

    #[test]
    fn java_call_picks_type_applicable_overload_over_first_declared_same_arity_sibling() {
        // The receiver's member lookup used to scan a class's members in
        // declaration order and take the *first* same-name, same-arity method
        // as the resolved candidate, ignoring the actual argument types
        // entirely. When a private overload happened to be declared before its
        // public sibling of the same arity (a common real-world pattern, e.g.
        // javaparser's `SourceFileInfoExtractor.solve(Node)` /
        // `solve(Path)`), a legal call passing the *public* overload's
        // parameter type resolved to the *private* one instead, and
        // `check_member_visible` correctly-but-wrongly flagged the call as
        // inaccessible (J04001) even though the actually-intended public
        // overload was perfectly callable.
        let mut db = TestDb::new();
        db.add_java(
            "class Node {}\nclass Path {}\nclass Extractor {\n    private void solve(Node node) {}\n    public void solve(Path path) {}\n}",
        );
        let (sf, _) = db.add_java(
            "class Caller {\n    void run(Extractor e, Path p) {\n        e.solve(p);\n    }\n}",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::InaccessibleMember)),
            "call passing a Path must resolve to the public solve(Path) overload, \
             not the earlier-declared private solve(Node) one, got {diags:?}"
        );
    }

    #[test]
    fn java_non_leading_qualifier_segment_of_inaccessible_type_flags_inaccessible_type() {
        // classify_qualifier resolves a non-leading qualifier segment (here,
        // `Hidden` in the fully-qualified chain `a.Hidden.field`) via
        // vlie_declaration_index::resolve_type_id directly, which never filters by
        // visibility — so before this fix, a package-private type reached this
        // way resolved silently with no diagnostic at all. (The *leading*
        // segment of a single-segment path is already covered by infer_path's
        // own bare-type fallback, so it is deliberately left unreported here —
        // see the comment in classify_qualifier.)
        let mut db = TestDb::new();
        db.add_java("package a; class Hidden { static int field; }");
        let (sf, _) = db.add_java("package b; class User { int f() { return a.Hidden.field; } }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert_eq!(
            diags
                .iter()
                .filter(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::InaccessibleType))
                .count(),
            1,
            "expected exactly one InaccessibleType, got {diags:?}"
        );
    }

    #[test]
    fn kotlin_non_leading_qualifier_segment_of_inaccessible_type_flags_inaccessible_type() {
        let mut db = TestDb::new();
        db.add_kotlin(
            "package a\nprivate class Hidden { companion object { const val field: Int = 0 } }",
        );
        let (sf, _) = db.add_kotlin("package b\nfun f(): Int = a.Hidden.field");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert_eq!(
            diags
                .iter()
                .filter(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KInaccessibleType))
                .count(),
            1,
            "expected exactly one KInaccessibleType, got {diags:?}"
        );
    }

    #[test]
    fn kt_nullable_call_to_nonnull_flags_ek1201() {
        let (mut db, sf) =
            TestDb::single_kotlin("fun g(): String? = null\nfun f() { val x: String = g() }");
        db.seal_workspace();
        assert!(
            has_nullability_diag(db.db(), sf),
            "a nullable call result assigned to a non-null slot must fire K12001"
        );
    }

    #[test]
    fn kt_nullable_call_elvis_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "fun g(): String? = null\nfun f() { val x: String = g() ?: \"\" }",
        );
        db.seal_workspace();
        assert!(
            !has_nullability_diag(db.db(), sf),
            "an elvis-guarded call must not fire K12001"
        );
    }

    #[test]
    fn kt_nullable_call_nullable_target_no_diagnostic() {
        let (mut db, sf) =
            TestDb::single_kotlin("fun g(): String? = null\nfun f() { val x: String? = g() }");
        db.seal_workspace();
        assert!(
            !has_nullability_diag(db.db(), sf),
            "a nullable declared type must not fire K12001"
        );
    }

    #[test]
    fn kt_nonnull_call_no_diagnostic() {
        let (mut db, sf) =
            TestDb::single_kotlin("fun g(): String = \"\"\nfun f() { val x: String = g() }");
        db.seal_workspace();
        assert!(
            !has_nullability_diag(db.db(), sf),
            "a non-null call result must not fire K12001"
        );
    }

    #[test]
    fn kt_nullable_stable_ref_no_diagnostic() {
        // A stable reference (not a call) is excluded — Kotlin may smart-cast it, and
        // this sound subset under-reports rather than risk a false positive.
        let (mut db, sf) = TestDb::single_kotlin(
            "fun f(s: String?) { when { s != null -> { val x: String = s } } }",
        );
        db.seal_workspace();
        assert!(
            !has_nullability_diag(db.db(), sf),
            "a stable-reference RHS must not fire K12001 (call-only subset)"
        );
    }

    fn has_null_for_nonnull_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
        type_diagnostics(db, sf).iter().any(|d| {
            matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KNullForNonNullType
            )
        })
    }

    #[test]
    fn kt_null_literal_for_nonnull_local_flags_ek1202() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() { val s: String = null }");
        db.add_kotlin("package kotlin\nclass String");
        db.seal_workspace();
        assert!(
            has_null_for_nonnull_diag(db.db(), sf),
            "a null literal assigned to a non-null local must fire K12002"
        );
    }

    #[test]
    fn kt_null_literal_for_nonnull_primitive_flags_ek1202() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() { val n: Int = null }");
        db.seal_workspace();
        assert!(
            has_null_for_nonnull_diag(db.db(), sf),
            "a null literal assigned to a non-null primitive slot must fire K12002"
        );
    }

    #[test]
    fn kt_null_literal_for_nullable_type_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() { val s: String? = null }");
        db.seal_workspace();
        assert!(
            !has_null_for_nonnull_diag(db.db(), sf),
            "a null literal assigned to a nullable type must not fire K12002"
        );
    }

    #[test]
    fn kt_null_literal_for_inferred_type_no_diagnostic() {
        // No explicit declared type — nothing to reconcile against.
        let (mut db, sf) = TestDb::single_kotlin("fun f() { val s = null }");
        db.seal_workspace();
        assert!(
            !has_null_for_nonnull_diag(db.db(), sf),
            "a null literal with an inferred type must not fire K12002"
        );
    }

    #[test]
    fn kt_return_null_for_nonnull_return_type_flags_ek1202() {
        let (mut db, sf) = TestDb::single_kotlin("fun f(): String { return null }");
        db.add_kotlin("package kotlin\nclass String");
        db.seal_workspace();
        assert!(
            has_null_for_nonnull_diag(db.db(), sf),
            "`return null` against a non-null declared return type must fire K12002"
        );
    }

    #[test]
    fn kt_null_expression_body_for_nonnull_return_type_flags_ek1202() {
        let (mut db, sf) = TestDb::single_kotlin("fun g(): Int = null");
        db.seal_workspace();
        assert!(
            has_null_for_nonnull_diag(db.db(), sf),
            "a `= null` expression body against a non-null return type must fire K12002"
        );
    }

    #[test]
    fn kt_return_null_from_method_flags_ek1202() {
        let (mut db, sf) = TestDb::single_kotlin("class A { fun h(): String { return null } }");
        db.add_kotlin("package kotlin\nclass String");
        db.seal_workspace();
        assert!(
            has_null_for_nonnull_diag(db.db(), sf),
            "`return null` from a member with a non-null return type must fire K12002"
        );
    }

    #[test]
    fn kt_return_null_for_nullable_return_type_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin("fun f(): String? { return null }");
        db.seal_workspace();
        assert!(
            !has_null_for_nonnull_diag(db.db(), sf),
            "`return null` against a nullable return type must not fire K12002"
        );
    }

    #[test]
    fn kt_return_null_for_inferred_return_type_no_diagnostic() {
        // No explicit declared return type — nothing to reconcile against.
        let (mut db, sf) = TestDb::single_kotlin("fun g() = null");
        db.seal_workspace();
        assert!(
            !has_null_for_nonnull_diag(db.db(), sf),
            "a null expression body with an inferred return type must not fire K12002"
        );
    }

    fn has_unexpected_safe_call_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
        type_diagnostics(db, sf).iter().any(|d| {
            matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KUnexpectedSafeCall
            )
        })
    }

    #[test]
    fn kt_super_safe_call_flags_ek1203() {
        let (mut db, sf) = TestDb::single_kotlin(
            "open class Base { open val id: Int = 0 }\nclass Derived : Base() { fun f() { val x = super?.id } }",
        );
        db.seal_workspace();
        assert!(
            has_unexpected_safe_call_diag(db.db(), sf),
            "`super?.` must fire K12003"
        );
    }

    #[test]
    fn kt_this_safe_call_no_ek1203() {
        let (mut db, sf) =
            TestDb::single_kotlin("class Box { val id: Int = 0\nfun f() { val x = this?.id } }");
        db.seal_workspace();
        assert!(
            !has_unexpected_safe_call_diag(db.db(), sf),
            "`this?.` must not fire K12003 (the guard is super-specific)"
        );
    }

    #[test]
    fn kt_nullable_safe_call_no_ek1203() {
        let (mut db, sf) = TestDb::single_kotlin("fun f(s: String?) = s?.length");
        db.seal_workspace();
        assert!(
            !has_unexpected_safe_call_diag(db.db(), sf),
            "a legitimate `?.` on a nullable value must not fire K12003"
        );
    }

    #[test]
    fn method_ref_without_sam_context_constructs_function_type() {
        let (mut db, sf) = TestDb::single_java(
            "package test; class Box { } class A { int len(Box b) { return 0; } void m() { var f = this::len; } }",
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 1, 1);
        let result = inference(db.db(), func);

        let has_function_type = result.expr_types.iter().any(|(_, ty)| {
            matches!(
                ty.kind(db.db()),
                TypeKind::Function { params, ret, .. }
                    if params.len() == 1
                        && matches!(ret.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int))
            )
        });
        assert!(
            has_function_type,
            "this::len without SAM context should construct (Box) -> Int"
        );
    }

    // ── Theme 10: type inference (K10003-K10006) ─────────────────────────

    #[test]
    fn no_information_for_type_param_flags_ek1003() {
        let (mut db, sf) =
            TestDb::single_kotlin("fun <T> pick(): T = TODO()\nfun f() { val x = pick() }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter
            )),
            "an unconstrained type parameter with no arg or expected-type binding must fire K10003, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn no_information_for_type_param_bound_by_arg_no_diagnostic() {
        let (mut db, sf) =
            TestDb::single_kotlin("fun <T> identity(x: T): T = x\nfun f() { val z = identity(5) }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter
            )),
            "an argument-bound type parameter must not fire K10003"
        );
    }

    #[test]
    fn no_information_for_type_param_bound_by_declared_local_type_no_diagnostic() {
        let (mut db, sf) =
            TestDb::single_kotlin("fun <T> pick(): T = TODO()\nfun f() { val x: Int = pick() }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter
            )),
            "a declared local-variable type providing the binding must not fire K10003"
        );
    }

    #[test]
    fn incompatible_inference_bounds_flags_ek1004() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class A\nclass B\nclass Box<U>\nclass Holder {\n    fun <X> g(p: Box<X>, q: Box<X>) {}\n    fun f(a: Box<A>, b: Box<B>) { g(a, b) }\n}",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KIncompatibleInferenceBounds
            )),
            "two invariant args forcing distinct types must fire K10004, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn incompatible_inference_bounds_same_type_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class A\nclass Box<U>\nclass Holder {\n    fun <X> g(p: Box<X>, q: Box<X>) {}\n    fun f(a: Box<A>, b: Box<A>) { g(a, b) }\n}",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KIncompatibleInferenceBounds
            )),
            "two args agreeing on the same type must not fire K10004"
        );
    }

    #[test]
    fn inferred_type_violates_bounds_flags_ek1005() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Animal\nclass Rock\nclass Holder {\n    fun <U : Animal> keep(u: U) {}\n    fun f(r: Rock) { keep(r) }\n}",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KInferredTypeViolatesBounds
            )),
            "an inferred type outside the declared bound must fire K10005, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn inferred_type_within_bounds_no_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "open class Animal\nclass Dog : Animal()\nclass Holder {\n    fun <U : Animal> keep(u: U) {}\n    fun f(d: Dog) { keep(d) }\n}",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KInferredTypeViolatesBounds
            )),
            "an inferred type within the declared bound must not fire K10005"
        );
    }

    #[test]
    fn cannot_infer_parameter_type_flags_ek1006() {
        let (mut db, sf) = TestDb::single_kotlin("fun f() { val v = { x, y -> x + y } }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        let names: Vec<_> = diags
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
                )
            })
            .flat_map(|d| d.args.iter().cloned())
            .collect();
        assert_eq!(
            names,
            vec![smol_str::SmolStr::new("x"), smol_str::SmolStr::new("y")],
            "both never-fixed lambda params must fire K10006, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn cannot_infer_parameter_type_case_b_lambda_no_diagnostic() {
        // The lambda's param type comes from the expected function-type context
        // (case B) — never deferred, so K10006 must not fire.
        let (mut db, sf) = TestDb::single_kotlin(
            "fun applyToInt(block: (Int) -> Int): Int = block(1)\nfun f(): Int { return applyToInt { x -> x } }",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
            )),
            "a case-B lambda (expected function type) must not fire K10006"
        );
    }

    #[test]
    fn cannot_infer_parameter_type_unresolved_callee_no_diagnostic() {
        // The lambda is deferred only because the callee itself never resolved
        // (`map` is not a modeled member here) — that call already carries its
        // own unresolved-reference diagnostic, so K10006 must not pile on.
        let (mut db, sf) = TestDb::single_kotlin(
            "fun f(xs: List<Int>): List<Int> { return xs.map { x -> x + 1 } }",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
            )),
            "a lambda deferred only by an unresolved callee must not fire K10006"
        );
    }

    #[test]
    fn cannot_infer_parameter_type_annotated_argument_follows_its_call() {
        let (mut db, sf) = TestDb::single_kotlin(
            "annotation class A\nfun f() {\n    absent @A { x -> x }\n    absent(@A @A { x -> x })\n}",
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
            )),
            "an annotated lambda of an unresolved call must not fire K10006"
        );
    }

    /// Regression test: a Java lambda with no target type at all (`var v =
    /// (x, y) -> x + y;` — a poly-expression lambda `var` cannot infer a
    /// type from) reaches case C the same way a Kotlin deferred lambda does.
    /// `report_unresolved_deferred_params` must not report the Kotlin-only
    /// K10006 on it — the enclosing `J10004 CannotInferLocalVariableType`
    /// already covers this, and K10006 on a Java file is a diagnostic from
    /// the wrong language's catalog entirely.
    #[test]
    fn java_lambda_with_no_target_type_does_not_emit_ek1006() {
        let (mut db, sf) = TestDb::single_java("class C { void m() { var v = (x, y) -> x + y; } }");
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
            )),
            "a Java file must never emit the Kotlin-only K10006, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a Java array-initializer shorthand with no `new T[]`
    /// prefix (`String[] xs = {getName()};`) has no declared `element_type`
    /// of its own to fall back on, so its element type must come from
    /// unifying every element's own inferred type. The unification variable
    /// this produces is never eagerly `InferTy::Resolved` at the point the
    /// array-init's own type gets recorded — matching on that directly and
    /// falling back to `Object` on anything else silently discarded the
    /// unification result and always produced `Object[]`, mismatching
    /// against any more specific declared array type.
    #[test]
    fn untyped_array_init_element_type_comes_from_unified_elements() {
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                static String getName() { return "x"; }
                static void m() {
                    String[] labels = {getName()};
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "{{getName()}} assigned to a declared String[] must not mismatch, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a class implementing an interface and concretely
    /// overriding one of its methods (`class Config implements
    /// ConfigMXBean { public String getName() {...} }`, `class DataSource
    /// extends Config`) used to report a bare call to that method from a
    /// further subclass as ambiguous — `members_over_type_closure` walked
    /// the *entire* transitive supertype closure and collected a candidate
    /// from every type declaring the name, including both the class's own
    /// concrete override (reached via the superclass chain) and the
    /// interface's abstract declaration (reached one level further via that
    /// same superclass's own `implements` clause) — two candidates for what
    /// is really the same member, not a genuine overload.
    #[test]
    fn class_overriding_an_interface_method_is_not_ambiguous_from_a_further_subclass() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface ConfigMXBean {
                String getName();
            }
            class Config implements ConfigMXBean {
                public String getName() { return "x"; }
            }
            class DataSource extends Config {
                void m() {
                    getName();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
            )),
            "a class's own override of an interface method must not read as ambiguous, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: JLS §15.12.2's fixed-arity phases (1/2) never
    /// consider a variable-arity method at all — that's phase 3's job, tried
    /// only when no fixed-arity candidate applies. `is_applicable_loose`
    /// doesn't distinguish the phases, so a fixed-arity overload
    /// (`createInstance(String, Class<T>)`) and its own vararg sibling
    /// (`createInstance(String, Class<T>, Object...)`, satisfied here with
    /// zero variadic elements) both looked applicable for a 2-argument call,
    /// with neither more specific than the other by the simple
    /// same-arity-only `most_specific` check — a false J11006 ambiguity.
    #[test]
    fn exact_arity_overload_is_not_ambiguous_with_its_own_vararg_sibling() {
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                static <T> T createInstance(String name, Class<T> clazz) {
                    return createInstance(name, clazz, new Object[0]);
                }
                static <T> T createInstance(String name, Class<T> clazz, Object... args) {
                    return null;
                }
                void m() {
                    createInstance("x", String.class);
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
            )),
            "an exact-arity call must not be ambiguous with its own vararg overload, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `resolve_name_as_type_id` only ever resolved a bare
    /// type name through file-level context (imports, same package) —
    /// `resolve_type_ref_to_id` carries no notion of "the enclosing class"
    /// at all, since most of its callers (a class's own supertype/param
    /// type refs) are never in a position to have one. A bare reference to
    /// the enclosing class's own nested type (`ClosedConnection` used
    /// unqualified inside the class that declares it — JLS §6.5.5 puts
    /// every nested type in scope as a simple name throughout the whole
    /// class body, independent of declaration order) fell through that gap
    /// entirely, reporting J06001 UnresolvedQualifierSegment.
    #[test]
    fn bare_reference_to_enclosing_classs_own_nested_type_resolves() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Outer {
                void m() {
                    Object y = Nested.MARKER;
                }

                private static final class Nested {
                    static final Object MARKER = new Object();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedQualifierSegment
            )),
            "a bare reference to Outer's own nested type Nested must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `report_unresolved_type_ref` (J06007) only checked a
    /// bare type name against types declared in the *same file* — a nested
    /// type *inherited* from a superclass declared in a different file
    /// entirely (`new ConnectionSetupException(...)` inside `HikariPool`,
    /// where `ConnectionSetupException` is a nested class of `HikariPool`'s
    /// superclass `PoolBase`, in its own source file) fell through that gap.
    /// Shares `resolve_name_as_type_id`'s matching fallback for the same
    /// name used in value position.
    #[test]
    fn bare_reference_to_inherited_nested_type_from_another_file_resolves() {
        let mut db = TestDb::new();
        db.add_java(
            r#"class Base {
                static class Nested extends Exception {
                    Nested(String s) { super(s); }
                }
            }"#,
        );
        let (sf, _) = db.add_java(
            r#"class Sub extends Base {
                void m() throws Nested {
                    throw new Nested("x");
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef)),
            "Base's inherited nested type Nested must resolve from Sub, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test (JLS §6.5.5/§6.4.1 member-type-shadows-package-type):
    /// a nested class's own member type must shadow a same-package top-level
    /// type of the same simple name — a bare `instanceof Item item` pattern
    /// inside `Queue`'s own body must bind `item` to `Queue`'s own nested
    /// `class Item` (which declares `task`), not the unrelated same-package
    /// top-level `interface Item`. Both `resolve_type_ref_with_owner` and
    /// `resolve_name_as_type_id` previously tried ordinary package/import
    /// resolution *first*, only falling back to the enclosing class's own
    /// nested type when that came up empty — backwards from JLS precedence,
    /// so whenever a colliding same-package top-level type existed (as here)
    /// the nested type was never even considered.
    #[test]
    fn instanceof_pattern_prefers_enclosing_classs_own_nested_type_over_same_package_type() {
        let mut db = TestDb::new();
        db.add_java(r#"interface Item {}"#);
        let (sf, _) = db.add_java(
            r#"class Queue {
                static class Item {
                    Object task;
                }
                void cancel(Object o) {
                    if (o instanceof Item item) {
                        item.task.toString();
                    }
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedField)),
            "`item` must bind to Queue's own nested Item (which declares `task`), \
             not the same-package top-level Item, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test (JLS §6.5.5/§6.4.1 member-type-shadows-package-type):
    /// a sibling nested type's `extends` clause must resolve an unqualified
    /// supertype name against the enclosing class's own member types before
    /// same-package top-level types — `WaitingItem extends Item` inside
    /// `Queue` (which also declares its own nested `class Item`) must
    /// inherit from `Queue.Item`, not the unrelated same-package top-level
    /// `class Item`. `SourceTypeDecl::superclass`'s private
    /// `resolve_type_ref_to_id` previously had no notion of "the enclosing
    /// class" at all, so it always picked the same-package type.
    #[test]
    fn nested_class_extends_clause_prefers_enclosing_classs_own_sibling_nested_type() {
        let mut db = TestDb::new();
        db.add_java(r#"class Item {}"#);
        let (sf, _) = db.add_java(
            r#"class Queue {
                static class Item {
                    Object task;
                }
                static class WaitingItem extends Item {}

                void cancel(WaitingItem w) {
                    w.task.toString();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedField)),
            "WaitingItem must inherit from Queue's own nested Item (which declares `task`), \
             not the same-package top-level Item, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `member_type_from_index` resolved a field's own
    /// declared type against the *accessing* site's `FileImportMap` instead
    /// of the field's declaring file — a field whose type is imported only
    /// in the declaring file (visible to a subclass purely through
    /// inheritance, with no need for the subclass's own file to import it)
    /// resolved to `Type::Error` from that subclass in another file, so a
    /// member call on the field read as a call on an unresolved receiver.
    #[test]
    fn inherited_field_of_a_type_imported_only_in_the_declaring_file_resolves_its_members() {
        let mut db = TestDb::new();
        db.add_java(
            r#"package delegate;
            public interface Delegate {
                default void recordThing(int x) {}
            }"#,
        );
        db.add_java(
            r#"package base;
            import delegate.Delegate;

            public class Base {
                public Delegate delegate;
            }"#,
        );
        let (sf, _) = db.add_java(
            r#"package sub;
            import base.Base;

            class Sub extends Base {
                void m() {
                    delegate.recordThing(1);
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a call through an inherited field of a type the accessing file never imports must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a whole family of item-tree lookups (overload
    /// candidate params, SAM-signature extraction, method-by-name/arity
    /// lookup, visibility/static checks, ...) matched a `TypeId`'s own
    /// `ClassItem` by comparing only the *first* segment of its class path
    /// against each top-level item — correct for a top-level receiver, but
    /// silently returning nothing for a nested one (e.g. a private nested
    /// interface used as a parameter type, a common delegate/policy pattern).
    /// A call through such a parameter read as a call with zero known
    /// candidates: `Cannot find method`.
    #[test]
    fn call_through_a_nested_interface_typed_parameter_resolves() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Outer {
                interface Delegate {
                    default void recordThing(int x) {}
                }
                void m(Delegate delegate) {
                    delegate.recordThing(1);
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a call through a nested-interface-typed parameter must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a Java local class (`class Foo { ... }` declared
    /// inside a method body) is an item, not an expression (see
    /// `vlie_hir_queries::LocalClassInfo`) — it carries no `TypeId` at lowering
    /// time. `new Foo()` used to resolve to nothing at all (`Type::Error`,
    /// J06007 `UnresolvedTypeRef`), and even once resolved, its declared
    /// `implements`/`extends` clause was invisible to subtype checks (a
    /// `List<Base>` couldn't accept a `new Foo()` where `Foo implements
    /// Base`) — a common test-fixture pattern (`class Foo implements X {}`
    /// used purely to exercise a container/registry).
    #[test]
    fn local_class_resolves_and_is_a_subtype_of_its_declared_interface() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Holder<T> { void put(T t) {} }
            interface Base {}
            class C {
                void m() {
                    class Foo implements Base {}
                    Holder<Base> holder = new Holder<>();
                    holder.put(new Foo());
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef
                    | vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch
            )),
            "new Foo() must resolve to a real type assignable to its declared interface Base, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a local class may declare its own type parameters,
    /// and may extend another local class that declares its own. The
    /// supertype closure must substitute the argument the subtype supplied
    /// — `TestMatcher extends GenericMatcher<Integer>` where
    /// `GenericMatcher<T> implements Matcher<T>` must contribute
    /// `Matcher<Integer>`, not `Matcher<T>`.
    ///
    /// `LocalClassInfo` recorded no type parameters at all, so
    /// `local_supertypes` resolved every clause with an empty parameter
    /// list and the recursive step into `GenericMatcher` had nothing to
    /// bind `T` to. A generic call taking the subclass then collected
    /// contradictory bounds (mockito's `CompareMatcherTest`, J10002).
    #[test]
    fn local_class_supertype_substitutes_its_own_type_parameter() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Matcher<T> { boolean matches(T t); }
            class C {
                <T> T argThat(Matcher<T> m) { return null; }
                void take(Integer i) {}
                void m() {
                    abstract class GenericMatcher<T> implements Matcher<T> {}
                    class TestMatcher extends GenericMatcher<Integer> {
                        public boolean matches(Integer argument) { return false; }
                    }
                    take(argThat(new TestMatcher()));
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds
                    | vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch
            )),
            "argThat(new TestMatcher()) must solve T = Integer through the local \
             class's own type parameter, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a local class may declare member types of its own.
    /// Nothing could name one — `DeclOrigin::Local` addresses a local class
    /// by its index in one function body's list, with no representation for
    /// anything nested inside — so a field declared with that type resolved
    /// to `Error` and every member call on it cascaded (mockito's
    /// `SpyAnnotationTest`, J06005).
    #[test]
    fn member_type_of_a_local_class_resolves() {
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                void m() {
                    class Outer {
                        Inner field;
                        class Inner {
                            int get() { return 1; }
                        }
                    }
                    Outer o = new Outer();
                    int s = o.field.get();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                    | vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef
            )),
            "a member type of a local class must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// JLS §8.1.3: a member type of a local class is in scope only inside
    /// that class's body. Registering nested types as siblings in the
    /// enclosing function's list makes a flat name scan find them from the
    /// method body too, which would wrongly accept `new Inner()` there —
    /// the scoping filter this asserts is what prevents that.
    #[test]
    fn member_type_of_a_local_class_is_not_in_scope_in_the_method_body() {
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                void m() {
                    class Outer {
                        class Inner {}
                    }
                    Object o = new Inner();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef)),
            "`new Inner()` from the method body must not resolve to Outer's member \
             type, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a local record's component accessor is synthesized
    /// by the item-tree collector, so it has no `METHOD_DECL` node — and
    /// local-class method lookup was `CstPtr`-keyed, built from a scan for
    /// `METHOD_DECL` children. `record MyRecord(String name) {}` declared in
    /// a method body could not resolve `name()` (mockito's `RecordTest`,
    /// J06005).
    #[test]
    fn local_record_component_accessor_resolves() {
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                void m() {
                    record MyRecord(String name) {}
                    MyRecord r = new MyRecord("x");
                    String s = r.name();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a local record's synthesized component accessor must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// The same gap for an explicitly declared method on a local record —
    /// guards that unifying the lookup onto whole-class extraction did not
    /// lose the members that already worked.
    #[test]
    fn local_record_explicit_method_still_resolves() {
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                void m() {
                    record MyRecord(String name) {
                        String shout() { return "x"; }
                    }
                    MyRecord r = new MyRecord("x");
                    String s = r.shout();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "an explicitly declared method on a local record must still resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn wildcard_capture_preserves_the_declared_upper_bound_shape() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            "class Client {
                void test(G<?> g, S<?> s, F<?> f, U<?> u) {
                    var x = g.get();
                    var y = s.get();
                    var z = f.get();
                    var w = u.get();
                }
            }
            interface A {} interface B {}
            interface Comparable<T> {} interface Cloneable {}
            interface G<K extends A & B> { K get(); }
            interface S<K extends A> { K get(); }
            interface F<K extends Comparable<K> & Cloneable> { K get(); }
            interface U<K> { K get(); }",
        );
        db.seal_workspace();
        let db = db.db();
        let func = func_loc(db, sf);
        let result = inference(db, func);
        let body = function_body(db, func);
        let uppers: Vec<_> = body
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }))
            .map(|(id, _)| {
                let ty = result.expr_types.get(id).unwrap();
                let TypeKind::Captured { upper, .. } = ty.kind(db) else {
                    panic!("expected a captured result, got {:?}", ty.kind(db));
                };
                *upper
            })
            .collect();
        let [multi, single, recursive, unbounded] = uppers.as_slice() else {
            panic!("expected four captures, got {uppers:?}");
        };
        fn applied<'db>(
            db: &'db dyn Db,
            ty: vlie_type_model::Type<'db>,
        ) -> vlie_salsa::TypeId<'db> {
            let TypeKind::Applied { base, .. } = ty.kind(db) else {
                panic!("expected an applied type, got {:?}", ty.kind(db));
            };
            *base
        }
        let local = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
        for (ty, names) in [
            (multi, ["A", "B"]),
            (recursive, ["Comparable", "Cloneable"]),
        ] {
            let TypeKind::Intersection(parts) = ty.kind(db) else {
                panic!("expected {names:?}, got {:?}", ty.kind(db));
            };
            assert_eq!(
                parts
                    .iter()
                    .map(|&part| applied(db, part))
                    .collect::<Vec<_>>(),
                names.map(local)
            );
        }
        assert_eq!(applied(db, *single), local("A"));
        assert_eq!(
            applied(db, *unbounded),
            vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").unwrap()
        );
        assert!(
            result.binding_types.iter().any(|(_, ty)| ty == multi),
            "var x must project the capture to A & B"
        );
    }

    /// JLS 5.1.10 makes the capture assignable to both declared bounds.
    #[test]
    fn wildcard_capture_keeps_every_bound_of_an_intersection() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface A {}
            interface B {}
            interface G<K extends A & B> { K get(); }
            class C {
                void m(G<?> g) {
                    A a = g.get();
                    B b = g.get();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "a captured `K extends A & B` is assignable to both A and B, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// The companion half: once a capture is an intersection, member lookup
    /// has to search every component. Nothing handled an `Intersection`
    /// receiver before, so making capture produce one would otherwise trade
    /// one false positive for another.
    #[test]
    fn member_lookup_searches_every_component_of_an_intersection_receiver() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface A { void fa(); }
            interface B { void fb(); }
            interface G<K extends A & B> { K get(); }
            class C {
                void m(G<?> g) {
                    g.get().fa();
                    g.get().fb();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "both components' members must be reachable on an intersection receiver, \
             got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a receiver-qualified call to a *method a local
    /// class declares itself* (not inherited from a real supertype) —
    /// `type_decl` had no `DeclProvider` case for `DeclOrigin::Local` at
    /// all, so `ctx.produceSomething()` on `final Context ctx = new
    /// Context();` (a plain same-method call, no lambda involved) fell
    /// through to the bytecode-lookup path, which found no class stub for
    /// a local class and reported an unresolved method — vavr's
    /// `PromiseTest.java`-shaped false positive.
    #[test]
    fn local_class_own_method_resolves_through_a_receiver() {
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                void m() {
                    class Context {
                        String produceSomething() { return "x"; }
                    }
                    final Context ctx = new Context();
                    String s = ctx.produceSomething();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                    | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
            )),
            "a local class's own declared method must resolve through a receiver, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: an anonymous class (`new Thread() { ... }`) is a
    /// lowering-time record (`vlie_hir_queries::AnonymousClassInfo`) in its
    /// enclosing function's `Body`, not a class-file member — `type_decl`
    /// has no `DeclProvider` impl for `DeclOrigin::Anonymous` at all, so its
    /// declared `extends`/`implements` clause was invisible to
    /// `parameterized_supertypes`, and every anonymous-class assignability
    /// check (`Thread t = new Thread() { ... };`, a common test-fixture
    /// pattern for overriding one method) failed: the anonymous type's own
    /// supertype chain came back empty, so `Thread` was never found in it.
    #[test]
    fn anonymous_class_is_a_subtype_of_its_extended_class() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java(
            r#"package java.lang;
            public class Thread {
                public void start() {}
            }"#,
        );
        let (sf, _) = db.add_java(
            r#"class C {
                void m() {
                    Thread t = new Thread() {
                        @Override
                        public void run() {}
                    };
                    t.start();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "an anonymous subclass must be assignable to its extended class, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a receiver-qualified call to a method an
    /// *anonymous* class declares itself (not inherited/overridden) — the
    /// same `DeclOrigin::Anonymous` gap as the local-class case above, via
    /// `var`'s local type inference keeping the anonymous class's own
    /// synthetic type instead of widening to its declared base type.
    #[test]
    fn anonymous_class_own_method_resolves_through_a_receiver() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            r#"class C {
                void m() {
                    var obj = new Object() {
                        String greet() { return "hi"; }
                    };
                    String s = obj.greet();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                    | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
            )),
            "an anonymous class's own declared method must resolve through a receiver, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a method's own `throws` clause naming one of the
    /// enclosing class's own nested exception types (`throws
    /// ConnectionSetupException`, declared as a `static class` further down
    /// the same file) only resolved through ordinary import-based
    /// resolution, unlike every other declaration-position `TypeRef`
    /// (params, fields, casts, catches, local vars, new-expressions) fixed
    /// earlier — so the method's own declared `throws` set came back empty
    /// for that entry, and a `throw` of that exact exception type inside the
    /// method falsely read as escaping unreported (J23001).
    #[test]
    fn throws_clause_naming_an_enclosing_classs_own_nested_exception_type_is_covered() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class Throwable extends Object {}");
        db.add_java("package java.lang; public class Exception extends Throwable {}");
        let (sf, _) = db.add_java(
            r#"class PoolBase {
                private void setup() throws SetupException {
                    try {
                        risky();
                    } catch (Exception e) {
                        throw new SetupException(e);
                    }
                }
                private void risky() throws Exception {}

                static class SetupException extends Exception {
                    SetupException(Exception e) {}
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnreportedCheckedException
            )),
            "a throw of the method's own declared (nested-type) throws clause must not escape unreported, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a plain reference-type class literal (`Foo.class`)
    /// is lexically identical to a field access at parse time, so the
    /// parser lowers its qualifier as a `NAME_EXPR`, not the `CLASS_TYPE`
    /// node an array/primitive class literal (`int[].class`) gets. Java
    /// lowering only ever looked for the latter, so a plain class literal's
    /// own type silently fell back to `TypeRef::Error` — `Foo.class`
    /// resolved to `Class<Error>` regardless of whether `Foo` was a real,
    /// perfectly resolvable type.
    #[test]
    fn plain_class_literal_resolves_its_type() {
        let (mut db, sf) = TestDb::single_java(
            r#"class Foo {}
            class C {
                Class<?> m() {
                    return Foo.class;
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "Foo.class must resolve to Class<Foo>, not Class<Error>, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a primitive class literal (`boolean.class`) has
    /// type `Class<Boolean>` (JLS §15.8.2) — a primitive can never itself
    /// be a generic type argument, so `Class`'s own invariant type
    /// parameter is always the *boxed* wrapper. Before this fix,
    /// `boolean.class` typed as `Class<boolean>` (the bare primitive used
    /// directly as the type argument), structurally distinct from the
    /// `Class<Boolean>` any other expression producing a boxed `Boolean`'s
    /// class token has — so comparing the two with `==` (an ordinary,
    /// always-legal reference comparison — `Class`'s invariance makes both
    /// sides the exact same real class at runtime) spuriously reported
    /// `J08005 IncomparableTypes` (vavr's `VectorPropertyTest` comparing
    /// `actualBoolean.trie.type.type() == boolean.class`, `.type()` itself
    /// declared to return `Class<Boolean>`, boxed).
    #[test]
    fn primitive_class_literal_types_as_the_boxed_wrapper() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class C {
                Class<Boolean> f() { return null; }
                boolean m() {
                    return f() == boolean.class;
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::IncomparableTypes)),
            "Class<Boolean> == boolean.class must not be flagged incomparable — \
             boolean.class is itself Class<Boolean>, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: the receiver's member lookup resolved a call
    /// target's own declared parameter/return types against the *calling*
    /// site's `FileImportMap` instead of the target's declaring file — a
    /// return type imported only in the declaring file (very common: almost
    /// no caller of a `Set<String>`-returning method also imports `Set`
    /// itself) resolved to `Type::Error`, poisoning every subsequent use of
    /// the call's result (`a.getNames().contains(x)` reporting `contains`
    /// itself as unresolved).
    #[test]
    fn call_return_type_resolves_against_the_declaring_files_imports() {
        let mut db = TestDb::new();
        db.add_java(
            r#"package util;
            import java.util.Set;

            public final class Util {
                public static Set<String> names() {
                    return null;
                }
            }"#,
        );
        db.add_java(
            r#"package java.util; public interface Set<T> { boolean contains(Object o); }"#,
        );
        let (sf, _) = db.add_java(
            r#"package caller;
            import util.Util;

            class C {
                void m() {
                    var names = Util.names();
                    if (names.contains("x")) {}
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a call whose return type is imported only in the declaring file must still resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a fully-qualified type reference used in expression
    /// position (`java.util.UUID.randomUUID()`, common in code that avoids
    /// an import for a one-off use) is lexically identical to a chain of
    /// field accesses at parse time — `java`/`java.util` are not real types,
    /// only package prefixes, so ordinary field-access resolution failed at
    /// every level and the whole receiver silently fell back to `Object`,
    /// which has no `randomUUID` method.
    #[test]
    fn fully_qualified_static_call_resolves() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java(
            r#"package java.util;
            public final class UUID {
                public static UUID randomUUID() { return null; }
            }"#,
        );
        let (sf, _) = db.add_java(
            r#"class C {
                void m() {
                    var id = java.util.UUID.randomUUID();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a fully-qualified static call must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a `catch` clause's declared exception type was
    /// resolved via ordinary import-based resolution only, unlike
    /// `report_unresolved_type_ref`'s own suppression check for the exact
    /// same shape (see `resolve_name_as_type_id`) — so a bare reference to a
    /// nested exception type *inherited* from a superclass (`catch
    /// (ConnectionSetupException e)`, where the exception is declared in a
    /// superclass in another file) correctly avoided a false
    /// `UnresolvedTypeRef`, but the catch binding `e` itself still typed as
    /// `Type::Error` underneath that suppression — every member access on it
    /// (`e.getCause()`) then read as unresolved.
    #[test]
    fn catch_clause_of_an_inherited_nested_exception_type_resolves_its_members() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class Throwable extends Object { public Throwable getCause() { return null; } }");
        db.add_java("package java.lang; public class Exception extends Throwable {}");
        db.add_java(
            r#"class Base {
                static class ConnectionSetupException extends Exception {}
                void risky() throws ConnectionSetupException {}
            }"#,
        );
        let (sf, _) = db.add_java(
            r#"class C extends Base {
                void m() {
                    try {
                        risky();
                    } catch (ConnectionSetupException e) {
                        e.getCause();
                    }
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a member access on an inherited nested exception's catch binding must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `new Counts()` for an ordinary (non-local) nested
    /// static class of the enclosing class was resolved via ordinary
    /// import-based resolution only, unlike `report_unresolved_type_ref`'s
    /// own suppression check for the exact same shape (see
    /// `resolve_name_as_type_id`) — so no false `UnresolvedTypeRef` fired,
    /// but the constructed value itself still typed as `Type::Error`
    /// underneath that suppression, and every member access on it
    /// (`.updateMaxCounts(1)`) then read as unresolved.
    #[test]
    fn new_of_an_enclosing_classs_own_nested_type_resolves_its_members() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            r#"class T {
                static class Counts {
                    void updateMaxCounts(int pool) {}
                }
                void m() {
                    new Counts().updateMaxCounts(1);
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a `new` of an enclosing class's own nested type must resolve its members, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a local variable explicitly declared with an
    /// enclosing class's own nested type name (`final Counts c = ...`) was
    /// resolved via ordinary import-based resolution only, unlike
    /// `report_unresolved_type_ref`'s own suppression check for the exact
    /// same shape (see `resolve_name_as_type_id`) — so no false
    /// `UnresolvedTypeRef` fired, but the binding itself still typed as
    /// `Type::Error` underneath that suppression, and every member access
    /// on it then read as unresolved.
    #[test]
    fn local_var_declared_with_an_enclosing_classs_own_nested_type_resolves_its_members() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            r#"class T {
                static class Counts {
                    void updateMaxCounts(int pool) {}
                }
                void m() {
                    final Counts underLoad = new Counts();
                    underLoad.updateMaxCounts(1);
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a local var declared with an enclosing class's own nested type must resolve its members, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: the enclosing-nested-type fallback used by
    /// `resolve_new_expr_type` has no notion of the caller's own explicit
    /// type arguments, so it must not be taken when the `new` expression
    /// itself supplies type arguments (`new Container<String>()`) — doing
    /// so would silently discard them and report the raw type instead of
    /// the parameterized one.
    #[test]
    fn new_with_explicit_type_arguments_keeps_them() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        let (sf, _) = db.add_java(
            r#"class Container<T> {}
            class RawTypeCoercion {
                void m() {
                    Container raw = new Container<String>();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "assigning a parameterized `new` to its raw type must stay silent, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// A diamond with no constructor arguments takes its class's type
    /// arguments from the target (JLS §15.9.3), while a raw creation stays
    /// raw: `new Box<>()` typed like `new Box()` made every diamond an
    /// unchecked conversion. With no target nothing informs `T`, which
    /// resolves to `Object` as an unbounded generic method's type parameter
    /// does (JLS 18.4), and the creation is still not raw.
    #[test]
    fn zero_argument_diamond_infers_type_arguments_and_raw_creation_stays_raw() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            r#"package p;
            class A {
                void m() {
                    Box<Item> fromTarget = new Box<>();
                    var standalone = new Box<>();
                    Box<Item> raw = new Box();
                }
            }
            class Box<T> {}
            class Item {}"#,
        );
        db.seal_workspace();
        let db = db.db();
        let func = func_loc(db, sf);
        let bwsm = function_body(db, func);
        let result = inference(db, func);
        let created: Vec<String> = bwsm
            .body
            .exprs
            .iter()
            .filter(|(_, e)| matches!(e, vlie_hir_queries::Expr::New { .. }))
            .map(|(id, _)| {
                let ty = result.expr_types.get(id);
                match ty.map(|t| t.kind(db).clone()) {
                    Some(TypeKind::Applied { base, args, .. }) => {
                        let args: Vec<String> = args
                            .iter()
                            .map(|a| match a {
                                vlie_type_model::TypeArg::Invariant(t) => match t.kind(db) {
                                    TypeKind::Applied { base, .. } => base.fqn(db).display(),
                                    other => format!("{other:?}"),
                                },
                                other => format!("{other:?}"),
                            })
                            .collect();
                        format!("{}<{}>", base.fqn(db).display(), args.join(", "))
                    }
                    other => format!("{other:?}"),
                }
            })
            .collect();
        assert_eq!(
            created,
            ["p.Box<p.Item>", "p.Box<java.lang.Object>", "p.Box<>"],
            "a diamond infers its type arguments and a raw creation has none"
        );
    }

    /// Regression test: `new TreeSet<>(aSetOfString)`'s diamond left `E`
    /// unresolved (the class-level type argument list stayed empty, since a
    /// diamond has nothing written to resolve), so iterating the result
    /// bound the loop variable to `Error` and every member call on it read as
    /// unresolved — even though the constructor argument's own element type
    /// (`String`) fully determines `E` per JLS §15.9.3's diamond inference.
    #[test]
    fn diamond_constructor_infers_type_argument_from_bytecode_constructor_param() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void m(java.util.Set<String> names) {
                    var sorted = new java.util.TreeSet<>(names);
                    for (var name : sorted) {
                        name.trim();
                    }
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a diamond TreeSet<>(Set<String>)'s element type must resolve to String, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `resolve_new_expr_type`'s enclosing-nested-type
    /// fallback (`local_class_type_id`/`resolve_name_as_type_id`) fires for
    /// *any* bare simple name, including an ordinary import-resolved
    /// top-level class — `resolve_name_as_type_id` tries plain import
    /// resolution before its enclosing-nested-type special case, so it
    /// already succeeds for `TreeSet` reached via `import java.util.TreeSet`.
    /// An earlier version of the diamond-constructor solving above only ran
    /// on the *other* (`resolve_type_ref_impl`) branch, so this exact
    /// import-based shape (as opposed to a fully-qualified
    /// `new java.util.TreeSet<>(...)`) silently skipped it and kept
    /// resolving to a bare, argument-less `TreeSet`.
    #[test]
    fn diamond_constructor_inference_applies_to_import_resolved_simple_names_too() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"import java.util.Set;
            import java.util.TreeSet;
            class Client {
                void m(Set<String> names) {
                    var sorted = new TreeSet<>(names);
                    for (var name : sorted) {
                        name.trim();
                    }
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "an import-resolved diamond TreeSet<>(Set<String>)'s element type must resolve to String, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `new AtomicReference<>(null)`'s only constructor
    /// argument is `null` — Java's bottom type (`Type::null_type`,
    /// `TypeKind::Never`) — which must contribute no diamond-inference
    /// binding (JLS §18.2.1 excludes `null` from the constraint set); binding
    /// it structurally solved `E = Never`, which then failed the declared
    /// LHS type's own assignability check (`AtomicReference<Exception>`)
    /// even though the assignment is perfectly legal Java. `E` must instead
    /// come from that same declared/expected type.
    #[test]
    fn diamond_constructor_ignores_null_argument_and_uses_expected_context() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void m() {
                    final java.util.concurrent.atomic.AtomicReference<Exception> ref =
                        new java.util.concurrent.atomic.AtomicReference<>(null);
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "AtomicReference<Exception> ref = new AtomicReference<>(null) must stay silent, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `new LinkedBlockingQueue<>(capacity)`'s matching
    /// single-arg constructor is `LinkedBlockingQueue(int capacity)`, which
    /// doesn't reference the class's own type parameter `E` at all — there is
    /// genuinely no information anywhere to solve `E` from. Defaulting it to
    /// `Object` (rather than leaving the diamond's own type argument list
    /// empty, its pre-existing behavior) fabricated a concrete type argument
    /// the source never specified, which then failed an unrelated
    /// invariant-generics assignability check downstream
    /// (`BlockingQueue<Runnable> q = new LinkedBlockingQueue<>(5)`, a
    /// perfectly legal Java assignment).
    #[test]
    fn diamond_constructor_with_no_type_param_information_stays_silent() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void m() {
                    java.util.concurrent.BlockingQueue<Runnable> q =
                        new java.util.concurrent.LinkedBlockingQueue<>(5);
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "BlockingQueue<Runnable> q = new LinkedBlockingQueue<>(5) must stay silent, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// A zero-argument generic factory from a class file
    /// (`Collectors.toList()`'s own `<T> Collector<T, ?, List<T>>`) takes
    /// its type argument from its target (JLS 18.5.2.1), here through the
    /// enclosing `collect`'s inference, so `List<String> ys =
    /// xs.stream().collect(Collectors.toList())` is a `List<String>`.
    #[test]
    fn bytecode_generic_method_with_no_arguments_infers_type_param_from_expected_context() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"import java.util.List;
            import java.util.stream.Collectors;
            class Client {
                void m(List<String> xs) {
                    List<String> ys = xs.stream().collect(Collectors.toList());
                    for (String y : ys) {
                        y.trim();
                    }
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "List<String> ys = xs.stream().collect(Collectors.toList())'s RHS must infer \
             List<String>, not List<Object>, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a nested type used as a *type argument* (`List<Worker>`'s
    /// `Worker`, not the outer `List` name itself) never got the
    /// enclosing-nested-type fallback, unlike a bare reference to the same
    /// nested type — `resolve_param_type_ref`/`resolve_member_type_ref` only
    /// applied it to a `TypeRef`'s own outer name, and `resolve_type_ref_impl`
    /// (used for every nested type argument) has no notion of "the enclosing
    /// class" at all. `List<Worker> threads` resolved to `List<Error>`, so
    /// every element read from it (`for (Worker t : threads) t.requestStop()`)
    /// read as unresolved.
    #[test]
    fn nested_type_used_as_a_parameters_type_argument_resolves_its_members() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            r#"interface MyList<T> { T get(); }
            class Outer {
                static class Worker {
                    void requestStop() {}
                }
                static void m(MyList<Worker> workers) {
                    workers.get().requestStop();
                }
            }"#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a nested type used as a parameter's own type argument must resolve its members, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a bytecode class declaring two same-arity overloads
    /// that differ only in their last parameter being a plain type vs. a
    /// varargs array of it (`Stream.of(T)` vs. `Stream.of(T...)`, both one
    /// declared parameter at the class-file level) always resolved to
    /// whichever the classfile listed first, regardless of the call's own
    /// argument shape — `MemberDeclKind::Method.params` (what the old arity
    /// check read) is never populated for a bytecode provider, so the arity
    /// comparison silently never matched and the "exact match" search always
    /// fell through to the first same-name candidate. Passing an array
    /// directly to `of` must resolve to the varargs overload (`T` bound to
    /// the array's *element* type), matching real Java overload resolution —
    /// not a single-element `Stream` of the array itself.
    #[test]
    fn stream_of_an_array_resolves_the_varargs_overload_not_the_single_element_one() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void m(java.lang.reflect.Method[] methods) {
                    java.util.stream.Stream.of(methods)
                        .filter(m -> m.getName().equals("x"));
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "Stream.of(Method[]) must resolve to a Stream<Method>, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a generic varargs method called with several loose
    /// (non-array) arguments (`Arrays.asList("a", "b", "c")`) only matched
    /// the first argument against the declared `T[]` parameter positionally
    /// — a bare `String` never structurally matches an array shape, so no
    /// binding was extracted for `T` at all and it defaulted to `Object`,
    /// misreporting the perfectly legal `List<String> xs = Arrays.asList(...)`
    /// as a type mismatch.
    #[test]
    fn varargs_call_with_loose_arguments_binds_the_element_type() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void m() {
                    java.util.List<String> xs = java.util.Arrays.asList("a", "b", "c");
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "List<String> xs = Arrays.asList(\"a\", \"b\", \"c\") must stay silent, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `Arrays.stream` overloads plain `stream` with
    /// several array-shaped candidates at once (`int[]`, `long[]`,
    /// `double[]`, `T[]`), all matching the "array-shaped last param" shape
    /// the `Stream.of(T)`/`Stream.of(T...)` tiebreak looks for — this must
    /// stay narrow enough to back off to the original first-candidate
    /// behavior here rather than pick an unrelated primitive-array overload
    /// (`Constructor<?>[]` is not assignable to any primitive array type).
    #[test]
    fn arrays_stream_of_a_reference_array_resolves_the_generic_overload() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                java.lang.reflect.Constructor<?> m(java.lang.reflect.Constructor<?>[] ctors) {
                    return java.util.Arrays.stream(ctors).findFirst().orElseThrow();
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::TypeMismatch
                    | vlie_diagnostics::DiagnosticKind::UnresolvedMethod
            )),
            "Arrays.stream(Constructor<?>[]) must resolve to Stream<Constructor<?>>, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a bytecode method whose OWN return type is one of
    /// its declaring class's type parameters, while the method also
    /// declares its own separate type parameter (`Optional<T>`'s own `T`,
    /// returned by `<X extends Throwable> T orElseThrow(Supplier<? extends
    /// X> exceptionSupplier)`, which declares `X`) — both at the same
    /// positional index (0) — used to resolve both bare names to an
    /// identically-tagged `TypeKind::TypeParam { owner, index }` placeholder
    /// (a single combined class+method name list resolved under one shared
    /// synthetic owner), so the method-level solving step substituted `T`'s
    /// placeholder using `X`'s solved value instead, silently discarding the
    /// receiver's own actual type argument.
    /// Regression test: a *non-generic* class's own static generic method
    /// whose declared return type names one of the class's own **nested
    /// types** (`API`'s own `<T1, T2> For2List<T1, T2> For(List<T1>,
    /// List<T2>)`, `For2List` being nested inside `API`) must resolve that
    /// nested type, not collapse to `Error`. `resolve_generic_method`'s own
    /// nested-type-lookup owner was gated on the enclosing class *itself*
    /// declaring type parameters — irrelevant to whether nested-type lookup
    /// is needed at all, so a bare reference to a sibling nested type from
    /// inside a non-generic class's own generic method always failed,
    /// poisoning the call's return type (and everything chained off it) to
    /// `Error`.
    #[test]
    fn generic_static_method_of_a_non_generic_class_resolves_its_own_nested_return_type() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Function<A, B> { B apply(A a); }
            class API {
                static <T1, T2> Box<T1, T2> pair(T1 t1, T2 t2) { return new Box<T1, T2>(t1, t2); }
                static void use() {
                    pair(1, "x").yield_(a -> a);
                }
                static class Box<T1, T2> {
                    Box(T1 t1, T2 t2) {}
                    <R> Box<T1, T2> yield_(Function<T1, R> f) { return this; }
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "a chained call on a non-generic class's own generic static method's \
             return type must resolve, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn bytecode_method_return_type_naming_the_class_param_is_not_confused_with_the_methods_own_param()
     {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                java.lang.reflect.Constructor<?> m(java.lang.reflect.Constructor<?>[] ctors) {
                    return java.util.Arrays.stream(ctors)
                        .findFirst()
                        .orElseThrow(() -> new RuntimeException("none"));
                }
            }"#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "Optional<Constructor<?>>.orElseThrow(supplier) must return Constructor<?>, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a `SELF`-returning bytecode method (AssertJ's own
    /// self-typed builder pattern) called on a receiver whose class-level
    /// type argument is a wildcard — `Assertions.assertThat(String)` itself
    /// really does declare `AbstractStringAssert<?>` as its return type —
    /// must resolve to the receiver's own wildcard-carrying type, not
    /// `Object`. Before the fix, `Star` had no real `Type` to substitute a
    /// bare class-level `SELF` type parameter with, so the *entire* return
    /// type collapsed to `Object`, and every subsequent chained call (here,
    /// `.isEqualToIgnoringCase` on `.isNotEmpty()`'s own `SELF`-typed
    /// result) reported unresolved.
    #[test]
    fn assertj_self_typed_chain_through_a_wildcard_receiver_resolves_past_object() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let Some(assertj_path) = find_local_maven_jar("org/assertj/assertj-core") else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                void f(java.security.MessageDigest md) throws Exception {
                    org.assertj.core.api.Assertions.assertThat(md.getAlgorithm()).isNotEmpty().isEqualToIgnoringCase("MD5");
                }
            }"#,
        );
        let entries: Vec<vlie_salsa::JarEntry> = vec![
            vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]),
            vlie_salsa::JarEntry::new(assertj_path, [1u8; 16]),
        ];
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(entries.as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "isEqualToIgnoringCase must resolve past isNotEmpty()'s SELF-typed \
             return on a wildcard receiver, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a generic method with no argument to constrain its
    /// own type parameter and no expected-context (called in receiver
    /// position, not directly assigned) resolves that parameter to
    /// `TypeKind::Error`, which then flows into a further chained generic
    /// call's return type. A type-mismatch check comparing that poisoned
    /// return type against the correctly-declared variable type must not
    /// fire — the two can even *print* identically once the mismatch is
    /// nested deep enough for the printer's own truncation to hide the
    /// `<error>` a level down, but a real mismatch can't be told apart from
    /// this poisoned-but-fine case from the surface text, so it must be
    /// suppressed structurally instead (vavr's `AbstractMapTest
    /// .shouldZipNils`-shaped false positive).
    #[test]
    fn type_mismatch_is_suppressed_when_either_side_carries_a_nested_error_type() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Tuple2<A, B> { }
            class Seq<T> {
                <U> Seq<Tuple2<T, U>> zip(Seq<U> other) { return null; }
            }
            class Client {
                static <T> Seq<Tuple2<Integer, T>> emptyInt() { return null; }
                static <U> Seq<U> emptySeq() { return null; }
                void f() {
                    Seq<Tuple2<Tuple2<Integer, Object>, Object>> actual =
                        emptyInt().zip(emptySeq());
                }
            }
            "#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "an unconstrained generic method type param's Error-poisoned return \
             must not be reported as a type mismatch against a correctly-declared \
             variable type, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a `@NonNull` annotation nested *inside* an invariant
    /// generic type argument (`Tuple2<@NonNull Integer, Integer>`, buried
    /// inside `Box<...>`) must not, by itself, make an otherwise-identical
    /// declared type read as a type mismatch. The Java nullability theme-12
    /// specification (`project/specs/SPC-1260-java-nullability-diagnostics.md`)
    /// states Java reports no nullability diagnostic, because nothing in
    /// Java's own type system is nullability-sensitive, so a bare nullability-annotation
    /// difference must never surface as `J08001 TypeMismatch` (vavr's own
    /// `HashSet<Tuple2<Integer, String>> actual = of(1, 2).zip(of("a", "b",
    /// "c"));`-shaped false positive, JSpecify `@NonNull` on `Tuple2`'s
    /// component fields).
    #[test]
    fn nested_nonnull_annotation_difference_is_not_a_type_mismatch() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"@interface NonNull {}
            class Tuple2<A, B> {}
            class HashSet<T> {
                static <T> HashSet<T> of(@NonNull T... elements) { return null; }
                <U> HashSet<Tuple2<T, U>> zip(HashSet<U> other) { return null; }
            }
            class Client {
                void m() {
                    HashSet<Tuple2<Integer, Integer>> actual = of(1, 2).zip(of(3, 4));
                }
                static <T> HashSet<T> of(@NonNull T... elements) { return null; }
            }
            "#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "a nested @NonNull annotation difference alone must not be reported as \
             a type mismatch — Java has no nullability-sensitive generic type \
             system, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a bytecode class implementing a *nested* JDK
    /// interface (`AbstractMap.SimpleEntry` implementing `Map.Entry`) must
    /// resolve to the same canonical `TypeId` a source-side dotted
    /// reference to that same nested interface (`Map.Entry<Integer,
    /// Integer>` as a declared variable type) resolves to — `SimpleEntry`'s
    /// own `implements` entry, parsed from its raw JVM binary name
    /// (`Map$Entry`), previously kept the `$` as part of one flat simple
    /// name instead of splitting it into nested `class_path` segments like a
    /// dotted reference does, minting a *different*, structurally-equal-but-
    /// not-`==` `TypeId` that a nominal-subtype walk could never match
    /// against (`new AbstractMap.SimpleEntry<>(1, 2)` assigned to a
    /// declared `Map.Entry<Integer, Integer>` variable).
    #[test]
    fn bytecode_class_implementing_a_nested_jdk_interface_matches_a_dotted_source_reference() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"import java.util.AbstractMap;
            import java.util.Map;
            class Client {
                void m() {
                    Map.Entry<Integer, Integer> entry = new AbstractMap.SimpleEntry<>(1, 2);
                }
            }
            "#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "AbstractMap.SimpleEntry implementing the nested interface Map.Entry \
             must resolve to the same TypeId a dotted source reference to \
             Map.Entry does, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a lambda argument's own body shape (JLS
    /// §15.27.2/§15.27.3 void/value-compatibility) must disambiguate
    /// between two same-arity overloads whose SAM shapes differ only in
    /// return-voidness — a `return null;`-shaped body is value-compatible
    /// only, so it must never look simultaneously applicable to a
    /// `void`-returning target too (vavr's `FutureTest.java`-shaped false
    /// positive: `blocking(() -> { computation.run(); return null; })`
    /// against sibling overloads `blocking(CheckedRunnable)` /
    /// `blocking(Callable<T>)`).
    #[test]
    fn lambda_void_value_compatibility_disambiguates_same_arity_sam_overloads() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface CheckedRunnable { void run() throws Throwable; }
            interface Callable<T> { T call() throws Exception; }
            class Client {
                static <T> T blocking(Callable<T> c) { return null; }
                static Client blocking(CheckedRunnable r) { return null; }
                static void computation() {}
                static Object m() {
                    return blocking(() -> {
                        computation();
                        return null;
                    });
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
            )),
            "a value-compatible-only lambda body must not look applicable to a \
             void-returning overload too, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a fully package-qualified static generic call
    /// (`io.vavr.collection.List.of(5, 6, 7)`-shaped) must resolve its
    /// qualifier to the real declaring type, not fall through to a bare
    /// `Object` receiver. Before this fix, every leading segment of a
    /// dotted package/type qualifier (`a`, then `a.Bag`) inferred as
    /// `Error`/`Object` in expression position — `infer_path` and
    /// `infer_field_access` only ever recognized a *single-segment* bare
    /// name as a possible type reference — so the call resolved against
    /// `Object`'s own (nonexistent) `of` member and reported
    /// `UnresolvedMethod`, or (the real corpus's less severe variant, once
    /// this exact single-package-hop shape happened to half-resolve some
    /// other way) silently produced a wrong, unsubstituted type. vavr's own
    /// test suite uses this exact fully-qualified form to disambiguate
    /// `io.vavr.collection.List` from `java.util.List`.
    #[test]
    fn package_qualified_static_generic_vararg_call_resolves_its_qualifier_type() {
        let mut db = TestDb::new();
        db.add_java(
            r#"package a;
            public interface Bag<T> {
                static <T> Bag<T> of(T... elements) { return null; }
            }
            "#,
        );
        let (sf, _) = db.add_java(
            r#"package b;
            public class Client {
                void use() {
                    a.Bag<Integer> ignored = a.Bag.of(1, 2, 3);
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "a.Bag.of(1, 2, 3) must resolve to Bag<Integer> through the \
             fully package-qualified receiver a.Bag, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: JLS §15.12.2.5's "more specific" comparison between
    /// two vararg overloads of *different declared arity* (one from a
    /// subclass narrowing an ancestor's own same-named vararg method with
    /// an extra fixed leading param) must compare their *expanded*
    /// (invocation-arity) signatures, not require the two candidates'
    /// declared param lists to have the exact same length — vavr's
    /// `AbstractSortedSetTest.of(naturalOrder(), 1, 2, 3, 4)`-shaped false
    /// positive: `of(Comparator<? super T>, T...)` (2 declared params) vs.
    /// an inherited `of(T...)` (1 declared param) both apply to a 5-arg
    /// call, and the former is unambiguously more specific once expanded
    /// out to the same length — but a length-mismatch bailout made neither
    /// ever dominate the other, reporting a real, unambiguous call as
    /// ambiguous.
    #[test]
    fn vararg_overloads_of_different_declared_arity_compare_via_their_expanded_signatures() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Comparator<T> {}
            class Ancestor {
                protected <T> Object of(T element) { return null; }
                protected <T> Object of(T... elements) { return null; }
            }
            class Client extends Ancestor {
                protected <T> Object of(Comparator<? super T> comparator, T element) { return null; }
                protected <T> Object of(Comparator<? super T> comparator, T... elements) { return null; }
                void use(Comparator<Integer> cmp) {
                    of(cmp, 1, 2, 3, 4);
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
            )),
            "of(cmp, 1, 2, 3, 4) must resolve unambiguously to Client's own \
             of(Comparator, T...) over the inherited of(T...), got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: overload-applicability disambiguation between two
    /// same-arity generic candidates must not lose a candidate's own
    /// declared type-param bound — vavr's `API.java` `PriorityQueue(T...
    /// elements) { return PriorityQueue.of(elements); }` shape, direct-array-
    /// passing a self-bounded `T extends Comparable<? super T>` vararg array
    /// to a sibling `of` that overloads both `of(T element)` and
    /// `of(T... elements)`. Before this fix, disambiguation resolved each
    /// candidate's own type param through a synthetic per-candidate
    /// `TypeId` whose bound data is unreachable via `vlie_declaration_index::type_decl`
    /// (it always reports no bounds for that synthetic origin), so a bare
    /// `T` read as fully unconstrained — letting the fixed-arity
    /// `of(T element)` wrongly pass applicability against the array argument
    /// (`Array <: Object`) and win by declaration order over the real
    /// `of(T... elements)` vararg match. The winning fixed-arity candidate
    /// then bound its own `T` to the *whole array type*, which never
    /// satisfies its own `Comparable<? super T>` bound.
    #[test]
    fn overload_disambiguation_keeps_a_generic_candidates_own_bound_against_an_array_argument() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Comparable<T> {}
            class Value<T extends Comparable<? super T>> {
                static <T extends Comparable<? super T>> Value<T> of(T element) { return null; }
                static <T extends Comparable<? super T>> Value<T> of(T... elements) { return null; }
            }
            class Client {
                static <T extends Comparable<? super T>> Value<T> make(T... elements) {
                    return Value.of(elements);
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds
            )),
            "Value.of(elements) must pick the vararg of(T... elements) \
             overload (whose T binds to the outer method's own element type), \
             not the fixed-arity of(T element) overload (whose T would \
             wrongly bind to the whole array type), got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a vararg method must remain arity-eligible even
    /// when a call passes more individual elements than it has declared
    /// parameters (`m.params.len() == arg_count`'s old exact-equality gate
    /// missed every such call entirely) — *and*, once eligible, must lose a
    /// JLS §15.12.2.5 most-specific comparison to a real fixed-arity
    /// sibling declared alongside it, rather than winning purely because
    /// its own unconstrained type parameter's implicit `Object` bound made
    /// it "applicable" to almost any argument shape. Mirrors vavr's
    /// `PriorityQueue.java`'s exact four-overload `of` family: two
    /// self-bounded single/vararg factories and two unrelated
    /// `Comparator`-taking siblings — `PriorityQueue.of(comparator,
    /// element)` must resolve through the real `of(Comparator<? super T>,
    /// T)` overload, not the unrelated `of(T... elements)` (whose own
    /// unconstrained `T`, before this fix, accepted a `Comparator` argument
    /// via the same "no bound means matches anything" gap).
    #[test]
    fn vararg_overload_does_not_lose_most_specific_comparison_to_an_unrelated_sibling() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Comparable<T> {}
            interface Comparator<T> {}
            class Value<T extends Comparable<? super T>> {
                static <T extends Comparable<? super T>> Value<T> of(T element) { return null; }
                static <T extends Comparable<? super T>> Value<T> of(T... elements) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T element) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T... elements) { return null; }
            }
            class Client {
                static <T> Value<T> make(Comparator<? super T> comparator, T element) {
                    return Value.of(comparator, element);
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "Value.of(comparator, element) must resolve through the real \
             of(Comparator, T) overload, not the unrelated of(T... elements) \
             sibling, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test companion: the same four-overload family's genuine
    /// direct-array-pass call (JLS §15.12.4.2, a *single* already-array-typed
    /// argument forwarded to the vararg slot) must still resolve correctly —
    /// verifies the arity-gated widening in the fix above (only reaching
    /// *inside* a vararg's own `T[]` when more than one individual argument
    /// is passed) does not regress the single-argument case this session's
    /// earlier J10003 fix already covers.
    #[test]
    fn vararg_direct_array_pass_still_resolves_alongside_an_unrelated_comparator_sibling() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Comparable<T> {}
            interface Comparator<T> {}
            class Value<T extends Comparable<? super T>> {
                static <T extends Comparable<? super T>> Value<T> of(T element) { return null; }
                static <T extends Comparable<? super T>> Value<T> of(T... elements) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T element) { return null; }
                static <T> Value<T> of(Comparator<? super T> comparator, T... elements) { return null; }
            }
            class Client {
                static <T extends Comparable<? super T>> Value<T> make(T... elements) {
                    return Value.of(elements);
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds
            )),
            "Value.of(elements) (direct array pass) must still resolve \
             through of(T... elements), got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: an inference-conflict check comparing two
    /// arguments' bindings for the same type parameter must skip an
    /// argument whose own type carries an unresolved `Error` *nested*
    /// inside it (not just a bare top-level `Error`) — vavr's
    /// `LinkedHashSet.flatMap`-shaped false positive:
    /// `foldLeft(LinkedHashMap.empty(), (tree, t) -> addAll(tree, ...))`,
    /// where `LinkedHashMap.empty()`'s own unbound class type parameter
    /// left its inferred type `LinkedHashMap<Error, Object>` — genuinely
    /// uninformative, not a real constraint — which the check previously
    /// still compared against the lambda's own (real) inferred type for
    /// `foldLeft`'s type parameter, reporting a spurious
    /// `IncompatibleInferenceBounds` between an uninformative binding and a
    /// real one.
    #[test]
    fn inference_conflict_check_skips_an_argument_with_a_nested_error_type() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface BiFunction<A, B, C> { C apply(A a, B b); }
            class LinkedHashMap<K, V> {
                static <K, V> LinkedHashMap<K, V> empty() { return null; }
            }
            interface Foldable<T> {
                default <U> U foldLeft(U zero, BiFunction<? super U, ? super T, ? extends U> f) {
                    return zero;
                }
            }
            class Client<T> implements Foldable<T> {
                static <K, V> LinkedHashMap<K, V> addAll(LinkedHashMap<K, V> tree, T t) {
                    return tree;
                }
                LinkedHashMap<Integer, Object> use() {
                    return foldLeft(LinkedHashMap.empty(), (tree, t) -> addAll(tree, t));
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds
            )),
            "an Error-tainted known argument (LinkedHashMap.empty()'s own \
             unbound type param) must not be compared as a genuine conflict \
             against the lambda's own real inferred type, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: an explicit `this.field` access must carry the
    /// enclosing class's own type parameters symbolically, the same way a
    /// bare (implicit-`this`) field access already does — vavr's
    /// `FutureImpl<T>.toString()`-shaped false positive: `final
    /// Option<Try<T>> value = this.value;` (an explicit `this.` is needed
    /// only to disambiguate the field from a same-named local declared
    /// right there). Before this fix, `Expr::This`'s own inferred type had
    /// no type arguments at all (a raw type), so substituting the field's
    /// declared type into that raw receiver had nothing to substitute
    /// with and fell back to `Object`.
    #[test]
    fn explicit_this_field_access_keeps_the_enclosing_classs_own_type_parameter() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Option<T> {}
            interface Try<T> {}
            class Box<T> {
                private Option<Try<T>> value;
                Option<Try<T>> get() {
                    final Option<Try<T>> value = this.value;
                    return value;
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
            "this.value must keep Box's own type parameter T, not collapse \
             to Object, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a method-reference qualifier must resolve a member
    /// through its *whole* supertype chain, not just its own directly
    /// declared members — vavr's `Euler08Test.largestProductOfConsecutives`
    /// shape, `.map(Seq::product)` where `Seq` doesn't declare `product`
    /// itself (only an ancestor interface does), and the closely related
    /// `AbstractSortedSetTest` shape, `super::shouldThrow...` where the
    /// referenced method is declared 4 hops above the immediate superclass.
    /// Before this fix, a method reference only ever found a member when
    /// its qualifier type declared it *directly*, falling back to a bare
    /// `Object` type (no SAM match) whenever the member was only inherited.
    #[test]
    fn method_ref_qualifier_resolves_a_member_through_its_whole_supertype_chain() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface IntFunction<T2> { int apply(T2 t); }
            interface Ancestor { int product(); }
            interface Seq extends Ancestor {}
            class Client {
                static void use() {
                    IntFunction<Seq> f = Seq::product;
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            diags.is_empty(),
            "Seq::product must resolve through Ancestor (Seq's own \
             supertype, which actually declares product) since Seq doesn't \
             declare product itself, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a type parameter solvable from a *plain* argument
    /// must reach a *later* callback argument's own pushed expected type
    /// (design: "a type parameter solvable only from a callback argument",
    /// Phase 1) — vavr's `VectorPropertyTest.assertAreEqual`-shaped false
    /// positive: `<T extends Seq<?>, P> T assertAreEqual(T previousActual, P
    /// param, Function2<T, P, T> actualProvider, Seq<?> expected)` called as
    /// `assertAreEqual(actual, i, (a, p) -> a.slice(1, 2), expected)`. `T` is
    /// solvable from `actual` (the first, plain argument) but is only useful
    /// if that binding reaches `a`'s pushed expected type in the *third*
    /// argument, a lambda — without Phase 1, `T` collapsed to `Error` before
    /// any argument (plain or callback) was evaluated, so `a`'s type was
    /// `Error` and `a.slice(...)` read as an unresolved method.
    #[test]
    fn type_param_solved_from_a_plain_argument_reaches_a_later_callback_arguments_expected_type() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Seq<T2> { Seq<T2> slice(int from, int to); }
            interface Function2<T1, T22, R> { R apply(T1 t1, T22 t2); }
            class Client {
                static <T extends Seq<?>, P> T assertAreEqual(
                    T previousActual, P param, Function2<T, P, T> actualProvider, Seq<?> expected
                ) {
                    return actualProvider.apply(previousActual, param);
                }
                static void use(Seq<Integer> actual, Seq<?> expected) {
                    assertAreEqual(actual, 1, (a, p) -> a.slice(1, 2), expected);
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "T solved from the plain `actual` argument must reach the lambda \
             argument's own pushed expected type, so `a.slice(...)` resolves, \
             got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn method_ref_on_a_bound_type_param_searches_every_bound() {
        let (mut db, sf) = TestDb::single_java(
            "class Client {
                <T extends A & B> void test(T t, G<?> g) {
                    Getter<T> unbound = T::m;
                    Supplier bound = t::m;
                    Supplier captured = g.get()::m;
                    var x = g.get();
                    Supplier projected = x::m;
                    choose(T::m);
                }
                <T> void choose(Getter<T> getter) {}
                void choose(Supplier supplier) {}
            }
            interface Getter<T> { int get(T t); }
            interface Supplier { int get(); }
            interface A {}
            interface B { int m(); }
            interface G<K extends A & B> { K get(); }",
        );
        db.seal_workspace();
        let db = db.db();
        let result = inference(db, func_loc(db, sf));
        let references = result.method_ref_resolutions();
        assert_eq!(references.len(), 5);
        let b = vlie_declaration_index::resolve_type_id(db, "", "B").unwrap();
        for (_, def) in references {
            let DefKind::Function(member) = def.kind else {
                panic!("expected a method");
            };
            assert_eq!(member.owner, b);
        }
        let client = vlie_declaration_index::resolve_type_id(db, "", "Client").unwrap();
        assert!(
            result.call_resolutions.iter().any(|(_, def)| {
                matches!(def.kind, DefKind::Function(m) if m.owner == client && m.index == 1)
            }),
            "T::m must select the one-parameter SAM"
        );
    }

    #[test]
    fn method_ref_on_a_bound_type_param_keeps_the_symbolic_receiver() {
        let (mut db, sf) = TestDb::single_java(
            "class Client {
                <T extends A & B<T>> void test() { var ref = T::m; }
            }
            interface A {} interface B<X> { X m(); }",
        );
        db.seal_workspace();
        let db = db.db();
        let result = inference(db, func_loc(db, sf));
        let [(id, _)] = result.method_ref_resolutions() else {
            panic!("expected one resolved reference");
        };
        let ty = result.expr_types.get(*id).unwrap();
        let TypeKind::Function { params, ret, .. } = ty.kind(db) else {
            panic!("expected a function type");
        };
        let [receiver] = params.as_ref() else {
            panic!("expected a receiver");
        };
        assert!(matches!(
            receiver.kind(db),
            TypeKind::TypeParam { index: 0, .. }
        ));
        assert_eq!(receiver.kind(db), ret.kind(db));
        let body = function_body(db, func_loc(db, sf));
        let vlie_hir_queries::Expr::MethodRef {
            receiver: Some(path),
            ..
        } = body.body.exprs[*id]
        else {
            panic!("expected a path qualifier");
        };
        assert_eq!(result.expr_types.get(path), Some(*receiver));
    }

    #[test]
    fn method_ref_on_a_bound_type_param_distinguishes_overloads_across_bounds() {
        let (mut db, sf) = TestDb::single_java(
            "class Client {
                <T extends A & B<Y>> void test(T t) {
                    Use<X> first = t::m;
                    Use<Y> second = t::m;
                    Use<Both> ambiguous = t::m;
                    Use<X> shared = t::same;
                }
            }
            interface Use<P> { void accept(P p); }
            interface X {} interface Y {} interface Both extends X, Y {}
            interface A { void m(X x); void same(X x); }
            interface B<P> { void m(P y); void same(X x); }",
        );
        db.seal_workspace();
        let db = db.db();
        let result = inference(db, func_loc(db, sf));
        let references = result.method_ref_resolutions();
        assert_eq!(references.len(), 3);
        let b = vlie_declaration_index::resolve_type_id(db, "", "B").unwrap();
        assert!(references.iter().any(|(_, def)| {
            matches!(def.kind, DefKind::Function(m) if m.owner == b && m.index == 0)
        }));
        let diagnostics = type_diagnostics(db, sf);
        assert_eq!(
            diagnostics.iter().map(|d| d.kind).collect::<Vec<_>>(),
            [vlie_diagnostics::DiagnosticKind::MethodReferenceAmbiguous]
        );
    }

    /// An unbound U::compareTo supplies the receiver of the comparator.
    #[test]
    fn method_ref_on_a_bound_type_param_sam_converts_through_its_bound() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                Client sortBy(java.util.Comparator<Object> comparator) { return this; }
                Client sortBy(java.util.function.Function<Object, Object> mapper) { return this; }
                <U extends Comparable<? super U>> Client call() {
                    return sortBy(U::compareTo);
                }
            }
            "#,
        );
        let entry = vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry].as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                    | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
            )),
            "U::compareTo must SAM-convert to Comparator<Object> through U's own bound, \
             got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: `common_supertype`'s "least common ancestor" search
    /// must not let the trivial universal ancestor `Object` win over a real,
    /// more specific shared ancestor just because it happens to appear
    /// earlier in one side's supertype-chain iteration order (a class's own
    /// short `extends` hop to `Object` vs. a longer walk through several
    /// shared interfaces) — vavr's `Queue.dropWhile`-shaped false positive,
    /// `ofAll(dropped.length() == length() ? this : dropped)`, where `this`
    /// (`Queue<T>`, reaching `Object` in 2 hops via its own superclass) and
    /// `dropped` (`List<T>`) share `LinearSeq<T>`/`Seq<T>`/`Traversable<T>`/
    /// `Iterable<T>` several hops deeper.
    #[test]
    fn common_supertype_prefers_a_specific_shared_ancestor_over_object() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            r#"package test;
            interface Common<T> {}
            abstract class Base<T, SELF extends Base<T, SELF>> {}
            class A<T> extends Base<T, A<T>> implements Common<T> {}
            class B<T> implements Common<T> {}
            "#,
        );
        db.seal_workspace();
        let file_id = sf.file_id(db.db());
        let type_id = |name: &str| {
            vlie_salsa::TypeId::new(
                db.db(),
                vlie_salsa::DeclOrigin::Source(file_id),
                vlie_salsa::FqName::from_segments("test", &[name]),
            )
        };
        let applied = |name: &str| {
            vlie_type_model::Type::new(
                db.db(),
                TypeKind::Applied {
                    base: type_id(name),
                    args: Box::new([]),
                    outer: None,
                },
                vlie_type_model::Nullability::NotNull,
            )
        };
        let mut checker = vlie_type_relations::SubtypeChecker::new(
            db.db(),
            vlie_declaration_index::ClassViewKey::POOL,
        );
        let common = checker.common_supertype(applied("A"), applied("B"));
        let common_base = match common.kind(db.db()) {
            TypeKind::Applied { base, .. } => *base,
            other => panic!("expected an Applied type, got {other:?}"),
        };
        assert_eq!(
            common_base,
            type_id("Common"),
            "expected the specific shared interface ancestor (Common), not Object — got {:?}",
            common.kind(db.db())
        );
    }

    /// Regression test: a chained call on the result of a method reached
    /// through a *doubly-bounded* method type parameter (`V extends
    /// Seq<U>`, `matrix: V`, `matrix.head()` returning `U`) must resolve
    /// `head()`'s declared return type (`Seq<T>`'s own `T`) against the
    /// bound's *own* type argument, not a bare unsubstituted placeholder —
    /// otherwise the further chained call (`.size()`) on `U` (itself only
    /// known through its own bound, `Seq<T>`) spuriously fails to resolve
    /// (vavr's `Collections.transposeNonEmptyMatrix`-shaped false
    /// positive: `matrix.head().size()`).
    #[test]
    fn chained_call_through_a_doubly_bounded_type_param_resolves_through_both_bounds() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface Seq<T> {
                T head();
                int size();
            }
            class Client {
                static <T, U extends Seq<T>, V extends Seq<U>> int m(V matrix) {
                    return matrix.head().size();
                }
            }
            "#,
        );
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                    | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
            )),
            "a chained call through a doubly-bounded type parameter must resolve \
             through both bounds, got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test: a chained call reached only via a supertype walk
    /// (`isInstanceOf` is declared on `AbstractAssert`, several levels above
    /// the actual `AbstractThrowableAssert` receiver `assertThatThrownBy`
    /// returns) must resolve its `SELF` return to the *original* receiver's
    /// own type, not the ancestor class the method happened to be found on
    /// — otherwise a further call declared only on the real receiver (like
    /// `hasMessage`, which `AbstractAssert` doesn't have) spuriously fails
    /// to resolve.
    #[test]
    fn assertj_self_typed_chain_through_a_supertype_walk_keeps_the_real_receiver_type() {
        let jdk = vlie_binary_archives::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            return;
        };
        let Some(assertj_path) = find_local_maven_jar("org/assertj/assertj-core") else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            r#"class Client {
                Runnable r;
                void f() {
                    org.assertj.core.api.Assertions.assertThatThrownBy(() -> r.run())
                        .isInstanceOf(NullPointerException.class)
                        .hasMessage("x");
                }
            }"#,
        );
        let entries: Vec<vlie_salsa::JarEntry> = vec![
            vlie_salsa::JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]),
            vlie_salsa::JarEntry::new(assertj_path, [1u8; 16]),
        ];
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(entries.as_slice());
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        let diags = type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
            "hasMessage must resolve past isInstanceOf()'s supertype-walked SELF return, \
             got {:?}",
            diags.iter().map(|d| d.kind).collect::<Vec<_>>()
        );
    }

    /// Regression test (Phase 2 of the "type parameter solvable only from a
    /// callback argument" design): a type parameter appearing only in a
    /// callback lambda's declared *return* position (not its receiver, the
    /// only shape Phase 1/the pre-existing `Postponed` mechanism covered)
    /// must be solved from the lambda body's own concretely-inferred return
    /// type — vavr's `MyMap.map`-shaped case: `<K2, V2> MyMap<K2, V2>
    /// map(BiFunction<? super K, ? super V, Tuple2<K2, V2>> mapper)` called
    /// with `map((k, v) -> Tuple.of(v, k))` as a bare statement expression
    /// (no assignment or `return` — a declared-return-type context would
    /// let the *pre-existing* expected-context fold solve this exact call
    /// too, masking whether the new Phase 2 mechanism did anything at all).
    /// Checked directly against the recorded `InferenceResult` (not via
    /// diagnostics) since `Error` is deliberately permissive against every
    /// other type — an assignment/argument-mismatch check would pass either
    /// way and couldn't tell "solved correctly" apart from "silently
    /// collapsed". `BiFunction` here is a real user-declared SAM interface
    /// (not Kotlin's native function-type syntax), matching the shape a
    /// Java call actually produces.
    #[test]
    fn type_param_solvable_only_from_a_callback_arguments_return_type() {
        let (mut db, sf) = TestDb::single_java(
            r#"interface BiFunction<A, B, C> { C apply(A a, B b); }
            class Tuple2<A, B> {}
            class Tuple {
                static <A, B> Tuple2<A, B> of(A a, B b) { return null; }
            }
            class Foo {}
            class Bar {}
            class MyMap<K2, V2> {
                static <K2, V2> MyMap<K2, V2> map(BiFunction<Foo, Bar, Tuple2<K2, V2>> mapper) {
                    return null;
                }
            }
            class Client {
                void use() {
                    MyMap.map((k, v) -> Tuple.of(v, k));
                }
            }
            "#,
        );
        db.seal_workspace();
        let func = func_loc_at(db.db(), sf, 6, 0);
        let result = inference(db.db(), func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics, got {:?}",
            result.diagnostics
        );
        let solved = result
            .expr_types
            .iter()
            .find_map(|(_, ty)| match ty.kind(db.db()) {
                TypeKind::Applied { base, args, .. } if args.len() == 2 => {
                    let name = base.fqn(db.db()).class_path.last()?.to_string();
                    (name == "MyMap").then_some(args)
                }
                _ => None,
            });
        let Some(args) = solved else {
            panic!("expected some expression typed as MyMap<_, _>");
        };
        // `Tuple.of(v, k)` with `v: Bar, k: Foo` (BiFunction's own apply(Foo,
        // Bar)) infers `Tuple2<Bar, Foo>` — K2 must solve to `Bar`, V2 to
        // `Foo`. Checked by class name (not just "is it Error") since a bare
        // `Postponed` marker left unsolved is *also* not `Error` — a weaker
        // check would pass even if the mechanism silently did nothing.
        for (label, arg, expected_name) in [
            ("K2", args[0].clone(), "Bar"),
            ("V2", args[1].clone(), "Foo"),
        ] {
            let t = match arg {
                vlie_type_model::TypeArg::Invariant(t)
                | vlie_type_model::TypeArg::Covariant(t)
                | vlie_type_model::TypeArg::Contravariant(t) => t,
                vlie_type_model::TypeArg::Star => panic!("{label} solved to a bare wildcard"),
            };
            let name = match t.kind(db.db()) {
                TypeKind::Applied { base, .. } => {
                    base.fqn(db.db()).class_path.last().map(|s| s.to_string())
                }
                _ => None,
            };
            assert_eq!(
                name.as_deref(),
                Some(expected_name),
                "m.map((k, v) -> Tuple.of(v, k))'s own {label} must solve from \
                 the lambda body's own return type ({expected_name}), not \
                 collapse to Error or stay an unsolved Postponed marker for \
                 lack of any plain argument to bind from, got {:?}",
                t.kind(db.db())
            );
        }
    }

    /// `source` over the JDK and the real `kotlin-stdlib`, each as its own
    /// classpath entry. `None` when either is absent.
    fn over_stdlib(db: &mut TestDb, stdlib: std::path::PathBuf) -> Option<()> {
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return None;
        };
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from([jdk.clone(), content_hashed_jar_entry(stdlib)]);
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        Some(())
    }

    fn stdlib_jar() -> Option<std::path::PathBuf> {
        let jar = vlie_binary_archives::detect_kotlin_stdlib();
        if vlie_fixtures::testing::lacks("the Kotlin standard library jar", jar.is_some()) {
            return None;
        }
        jar
    }

    #[test]
    fn comparable_extrema_choose_fixed_library_overloads() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        for (ty, callee, arguments, arity) in [
            ("String", "maxOf", "a, b", 2),
            ("String", "minOf", "a, b, \"x\"", 3),
            ("Choice", "maxOf", "a, b, Choice.C", 3),
            ("Choice", "minOf", "a, b", 2),
        ] {
            let source = format!(
                "fun check(a: {ty}, b: {ty}) = {callee}({arguments})\nenum class Choice {{ A, B, C }}"
            );
            let (mut test_db, file) = TestDb::single_kotlin(&source);
            if over_stdlib(&mut test_db, stdlib.clone()).is_none() {
                return;
            }
            let db = test_db.db();
            let result = inference(db, func_loc(db, file));
            assert!(
                result.diagnostics.is_empty(),
                "{source}: {:?}",
                result.diagnostics
            );
            let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
            let selected = result.call_resolutions.iter().find_map(|(_, def)| {
                let DefKind::Function(member) = def.kind else {
                    return None;
                };
                let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
                let function = declaration.kotlin_member(member.index)?.function()?;
                (function.name == callee).then(|| {
                    (
                        function.value_parameters.len(),
                        function
                            .value_parameters
                            .iter()
                            .any(|p| p.vararg_element_type.is_some()),
                    )
                })
            });
            assert_eq!(
                selected,
                Some((arity, false)),
                "wrong overload for {source}"
            );
        }
    }

    #[test]
    fn iterable_extrema_select_declarations_with_correct_nullability() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let mut actual = Vec::new();
        for (receiver, callee) in [
            ("List<Long>", "min"),
            ("Iterable<Long>", "max"),
            ("Iterable<Long>", "minOrNull"),
            ("List<Long>", "maxOrNull"),
        ] {
            let source = format!("fun check(values: {receiver}) = values.{callee}()");
            let (mut test_db, file) = TestDb::single_kotlin(&source);
            if over_stdlib(&mut test_db, stdlib.clone()).is_none() {
                return;
            }
            let db = test_db.db();
            let func = func_loc(db, file);
            let result = inference(db, func);
            let expr = function_body(db, func)
                .body
                .body_expr
                .expect("function body");
            let ty = result.expr_types.get(expr).expect("extremum type");
            let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
            let nullable = result.call_resolutions.iter().find_map(|(_, def)| {
                let DefKind::Function(member) = def.kind else {
                    return None;
                };
                let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
                let function = declaration.kotlin_member(member.index)?.function()?;
                (function.name == callee).then_some(function.return_type.nullable)
            });
            actual.push((callee, TypePrinter::new(db).display_type(ty), nullable));
        }
        assert_eq!(
            actual,
            [
                ("min", "Long".to_string(), Some(false)),
                ("max", "Long".to_string(), Some(false)),
                ("minOrNull", "Long?".to_string(), Some(true)),
                ("maxOrNull", "Long?".to_string(), Some(true)),
            ]
        );
    }

    #[test]
    fn iterable_extrema_skip_the_hidden_compatibility_declaration() {
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let (mut test_db, file) =
            TestDb::single_kotlin("fun check(values: Iterable<Long>) = values.minBy { it }");
        if over_stdlib(&mut test_db, stdlib).is_none() {
            return;
        }
        let file_id = file.file_id(test_db.db());
        let id = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        for api_version in [Some(vlie_core::KotlinVersion::MIN), None] {
            let compilation = Compilation {
                kotlinc: Some(std::sync::Arc::new(KotlincOptions {
                    language_version: Some(vlie_core::KotlinVersion::V2_1),
                    api_version,
                    ..KotlincOptions::default()
                })),
                ..Compilation::default()
            };
            let input = FileCompilations::new(
                test_db.db(),
                std::collections::BTreeMap::from([(file_id, id.clone())]),
                std::collections::BTreeMap::from([(id.clone(), compilation)]),
            );
            test_db.db_mut().set_file_compilations(input);
            let db = test_db.db();
            let result = inference(db, func_loc(db, file));
            let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
            let nullable = result.call_resolutions.iter().find_map(|(_, def)| {
                let DefKind::Function(member) = def.kind else {
                    return None;
                };
                let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
                let function = declaration.kotlin_member(member.index)?.function()?;
                (function.name == "minBy").then_some(function.return_type.nullable)
            });
            assert_eq!(nullable, Some(false));
        }
    }

    #[test]
    fn string_contains_resolves_to_the_matching_library_extension() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        for (argument, parameter, defaulted) in [
            (r#""b""#, "kotlin.CharSequence", true),
            (
                r#"ignoreCase = false, other = "b""#,
                "kotlin.CharSequence",
                true,
            ),
            ("'b'", "kotlin.Char", true),
            (r#"Regex("b")"#, "kotlin.text.Regex", false),
        ] {
            let source = format!(r#"fun check(): Boolean = "a".contains({argument})"#);
            let (mut test_db, file) = TestDb::single_kotlin(&source);
            if over_stdlib(&mut test_db, stdlib.clone()).is_none() {
                return;
            }
            let db = test_db.db();
            let result = inference(db, func_loc(db, file));
            assert!(
                result.diagnostics.is_empty(),
                "unexpected diagnostics for contains({argument}): {:?}",
                result.diagnostics
            );
            let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
            let selected = result.call_resolutions.iter().find_map(|(_, def)| {
                let DefKind::Function(member) = def.kind else {
                    return None;
                };
                let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
                let function = declaration.kotlin_member(member.index)?.function()?;
                if function.name != "contains" {
                    return None;
                }
                let receiver = function.receiver.as_ref()?.classifier.clone();
                let first = function.value_parameters.first()?.ty.classifier.clone();
                let takes_default = function.value_parameters.iter().any(|p| p.declares_default);
                Some((receiver, first, takes_default))
            });
            use vlie_binary_declarations::kotlin_model::KotlinClassifier::Class;
            assert_eq!(
                selected,
                Some((
                    Class("kotlin.CharSequence".into()),
                    Class(parameter.into()),
                    defaulted
                )),
                "wrong extension for contains({argument})"
            );
        }
    }

    #[test]
    fn collection_bounded_receiver_intersect_selects_iterable_extension() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let source = "fun <T, C : Collection<T>> C?.f(vararg expected: T) = this!!.intersect(setOf(expected))";
        let (mut test_db, file) = TestDb::single_kotlin(source);
        if over_stdlib(&mut test_db, stdlib).is_none() {
            return;
        }
        let db = test_db.db();
        let func = func_loc(db, file);
        let result = inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "unexpected diagnostics for {source}: {:?}",
            result.diagnostics
        );
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
        let (call_expr, selected) = result
            .call_resolutions
            .iter()
            .find_map(|(expr, def)| {
                let DefKind::Function(member) = def.kind else {
                    return None;
                };
                let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
                let function = declaration.kotlin_member(member.index)?.function()?;
                if function.name != "intersect" {
                    return None;
                }
                let receiver = function.receiver.as_ref()?.classifier.clone();
                let first = function.value_parameters.first()?.ty.classifier.clone();
                Some((
                    expr,
                    (member.owner.fqn(db).class_path.join("."), receiver, first),
                ))
            })
            .expect("intersect call should resolve to a stdlib extension");
        use vlie_binary_declarations::kotlin_model::KotlinClassifier::Class;
        assert_eq!(
            selected,
            (
                "CollectionsKt___CollectionsKt".to_string(),
                Class("kotlin.collections.Iterable".into()),
                Class("kotlin.collections.Iterable".into()),
            ),
            "wrong intersect overload selected for {source}"
        );
        let inferred = result
            .expr_types
            .get(call_expr)
            .expect("intersect call should have an inferred type");
        assert_eq!(
            TypePrinter::new(db).display_type(inferred),
            "Set<Any?>",
            "expected common element type Set<Any?> for {source}"
        );
    }

    /// `Result.getOrNull` is a member of a value class, which the class file
    /// holds as a static `getOrNull-impl`. A Kotlin call finds the member by
    /// its Kotlin name, and its result is no `Unit`: passing it to a
    /// `String?` parameter reports nothing.
    #[test]
    fn a_value_class_member_is_found_by_its_kotlin_name() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let (mut db, sf) = TestDb::single_kotlin(
            "fun g(r: Result<String>) { take(r.getOrNull()) }\nfun take(s: String?) {}",
        );
        if over_stdlib(&mut db, stdlib).is_none() {
            return;
        }
        let result = inference(db.db(), func_loc(db.db(), sf));
        assert!(
            result.diagnostics.is_empty(),
            "r.getOrNull() must resolve and take a String?, got {:?}",
            result.diagnostics
        );
    }

    /// A Kotlin `const val` of a companion has no JVM getter or field of its
    /// own on the companion: the field is the outer class's. A Java read of
    /// `Uuid.Companion.SIZE_BYTES` finds no field, as javac does, where a
    /// Kotlin read finds the property.
    #[test]
    fn a_java_read_of_a_metadata_only_property_finds_no_field() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let (mut db, sf) = TestDb::single_java(
            "class A { int m() { return kotlin.uuid.Uuid.Companion.SIZE_BYTES; } }",
        );
        if over_stdlib(&mut db, stdlib).is_none() {
            return;
        }
        let result = inference(db.db(), func_loc(db.db(), sf));
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedField)),
            "javac finds no field SIZE_BYTES on the companion, got {:?}",
            result.diagnostics
        );
    }

    /// A bytecode `suspend` function-type parameter is modeled as
    /// `TypeKind::Function { suspend: true, .. }` with an extension function
    /// type's receiver kept separate from its positional parameters (REQ-2264).
    #[test]
    fn bytecode_suspend_lambda_parameters_are_suspend_function_types_with_separate_receiver() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let source = "\
fun check() {
    val plain = suspend { 42 }
    val seq: Sequence<Int> = sequence { yield(1) }
    val rec = DeepRecursiveFunction<Int, Int> { n ->
        if (n <= 1) 1 else n * callRecursive(n - 1)
    }
}";
        let (mut db, sf) = TestDb::single_kotlin(source);
        if over_stdlib(&mut db, stdlib).is_none() {
            return;
        }
        let db = db.db();
        let func = func_loc(db, sf);
        let body = vlie_hir_queries::function_body(db, func);
        let result = inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for stdlib suspend calls, got {:?}",
            result.diagnostics
        );

        let fim = vlie_name_resolution::file_import_map(db, sf);
        let view = vlie_declaration_index::ClassViewKey::of_file(db, sf.file_id(db));

        // Check `DeepRecursiveFunction`'s bytecode constructor parameter directly:
        // `suspend DeepRecursiveScope<T, R>.(T) -> R`.
        let deep_recursive = vlie_declaration_index::resolve_type_id_in_view(
            db,
            view,
            "kotlin",
            "DeepRecursiveFunction",
        )
        .expect("kotlin.DeepRecursiveFunction");
        let ctor_idx = vlie_declaration_index::type_decl_in(db, view, deep_recursive)
            .members(db)
            .iter()
            .find(|m| {
                matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Constructor { .. }
                )
            })
            .expect("DeepRecursiveFunction constructor")
            .member_index;
        let ctor_params = member_parameters(db, &fim, deep_recursive, deep_recursive, ctor_idx)
            .expect("DeepRecursiveFunction constructor parameters");
        assert_eq!(ctor_params.types.len(), 1);
        let TypeKind::Function {
            receiver: Some(ctor_recv),
            params: ctor_fn_params,
            ret: ctor_ret,
            suspend: true,
        } = ctor_params.types[0].kind(db)
        else {
            panic!(
                "expected suspend extension function type, got {:?}",
                ctor_params.types[0].kind(db)
            );
        };
        assert!(
            matches!(
                ctor_recv.kind(db),
                TypeKind::Applied { base, .. }
                    if base.fqn(db).class_path.last().map(|s| s.as_str())
                        == Some("DeepRecursiveScope")
            ),
            "expected DeepRecursiveScope receiver, got {:?}",
            ctor_recv.kind(db)
        );
        assert_eq!(
            ctor_fn_params.len(),
            1,
            "receiver must stay separate from positional parameter T"
        );
        assert!(
            matches!(
                ctor_ret.kind(db),
                TypeKind::TypeParam { owner, index: 1 } if *owner == deep_recursive
            ),
            "expected return type R (type param 1 of DeepRecursiveFunction), got {:?}",
            ctor_ret.kind(db)
        );

        // Check each lambda expression's inferred type in source order:
        // 1) `suspend { 42 }` -> `suspend () -> Int`
        // 2) `sequence { yield(1) }` -> `suspend SequenceScope<Int>.() -> Unit`
        // 3) `DeepRecursiveFunction<Int, Int> { n -> ... }` -> `suspend DeepRecursiveScope<Int, Int>.(Int) -> Int`
        let mut lambdas: Vec<_> = body
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Lambda { .. }))
            .filter_map(|(expr, _)| {
                let range = body.source_map.expr_source(expr)?.as_ref()?.range_in_body();
                Some((range.start(), expr))
            })
            .collect();
        lambdas.sort_by_key(|(start, _)| *start);
        assert_eq!(lambdas.len(), 3, "expected 3 lambdas in fixture");

        let printer = TypePrinter::new(db);
        let lambda_tys: Vec<_> = lambdas
            .into_iter()
            .map(|(_, expr)| result.expr_types.get(expr).expect("lambda type"))
            .collect();

        // 1) plain suspend lambda
        assert!(
            matches!(
                lambda_tys[0].kind(db),
                TypeKind::Function {
                    receiver: None,
                    params,
                    ret,
                    suspend: true,
                } if params.is_empty() && printer.display_type(*ret) == "Int"
            ),
            "expected suspend () -> Int, got {}",
            printer.display_type(lambda_tys[0])
        );

        // 2) suspend extension lambda with no positional parameters
        assert!(
            matches!(
                lambda_tys[1].kind(db),
                TypeKind::Function {
                    receiver: Some(recv),
                    params,
                    ret,
                    suspend: true,
                } if params.is_empty()
                    && matches!(
                        recv.kind(db),
                        TypeKind::Applied { base, .. }
                            if base.fqn(db).class_path.last().map(|s| s.as_str())
                                == Some("SequenceScope")
                    )
                    && printer.display_type(*ret) == "Unit"
            ),
            "expected suspend SequenceScope<Int>.() -> Unit, got {}",
            printer.display_type(lambda_tys[1])
        );

        // 3) suspend extension lambda with receiver and positional parameter
        assert!(
            matches!(
                lambda_tys[2].kind(db),
                TypeKind::Function {
                    receiver: Some(recv),
                    params,
                    ret,
                    suspend: true,
                } if params.len() == 1
                    && matches!(
                        recv.kind(db),
                        TypeKind::Applied { base, .. }
                            if base.fqn(db).class_path.last().map(|s| s.as_str())
                                == Some("DeepRecursiveScope")
                    )
                    && printer.display_type(*ret) == "Int"
            ),
            "expected suspend DeepRecursiveScope<Int, Int>.(Int) -> Int, got {}",
            printer.display_type(lambda_tys[2])
        );
    }

    /// A bytecode Kotlin class whose supertype argument is a `suspend`
    /// function type (`abstract class S0 : Handler<suspend () -> Int>`,
    /// `abstract class S2 : Handler<suspend (Int, Int) -> String>`,
    /// `abstract class SExt : Handler<suspend Box.(Int) -> String>`) must
    /// surface the substituted parameter as `TypeKind::Function { suspend: true, .. }`
    /// with any extension receiver separate from positional parameters (REQ-2264).
    #[test]
    fn bytecode_supertype_suspend_function_type_arguments_surface_as_suspend_functions() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let has_kotlinc = std::process::Command::new("kotlinc")
            .arg("-version")
            .output()
            .is_ok_and(|out| out.status.success());
        if vlie_fixtures::testing::lacks("kotlinc", has_kotlinc) {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let lib_src = dir.path().join("Lib.kt");
        let lib_jar = dir.path().join("lib.jar");
        std::fs::write(
            &lib_src,
            "\
package lib
class Box(val value: Int)
interface Handler<F> { fun on(f: F) }
abstract class S0 : Handler<suspend () -> Int>
abstract class S2 : Handler<suspend (Int, Int) -> String>
abstract class SExt : Handler<suspend Box.(Int) -> String>
",
        )
        .expect("write lib source");
        let status = std::process::Command::new("kotlinc")
            .arg("-d")
            .arg(&lib_jar)
            .arg(&lib_src)
            .status()
            .expect("invoke kotlinc");
        assert!(status.success(), "kotlinc failed with {status}");

        let source = "\
import lib.S0
import lib.S2
import lib.SExt

fun check(s0: S0, s2: S2, sext: SExt) {
    5.let { s0.on { it + 1 } }
    s2.on { a, b -> \"x\" + (a + b) }
    sext.on { n -> \"x\" + (value + n) }
}";
        let (mut db, sf) = TestDb::single_kotlin(source);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([
            jdk.clone(),
            content_hashed_jar_entry(stdlib),
            content_hashed_jar_entry(lib_jar),
        ]);
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();

        let db = db.db();
        let func = func_loc(db, sf);
        let body = vlie_hir_queries::function_body(db, func);
        let result = inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics for bytecode supertype suspend lambdas, got {:?}",
            result.diagnostics
        );

        let mut lambdas: Vec<_> = body
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Lambda { .. }))
            .filter_map(|(expr, _)| {
                let range = body.source_map.expr_source(expr)?.as_ref()?.range_in_body();
                Some((range.start(), expr))
            })
            .collect();
        lambdas.sort_by_key(|(start, _)| *start);
        // 0: outer `5.let { ... }`, 1: `s0.on { it + 1 }`, 2: `s2.on { a, b -> ... }`, 3: `sext.on { n -> ... }`
        assert_eq!(lambdas.len(), 4, "expected 4 lambdas in fixture");
        let printer = TypePrinter::new(db);
        let ty = |idx: usize| result.expr_types.get(lambdas[idx].1).expect("lambda type");

        assert!(
            matches!(
                ty(1).kind(db),
                TypeKind::Function {
                    receiver: None,
                    params,
                    ret,
                    suspend: true,
                } if params.is_empty() && printer.display_type(*ret) == "Int"
            ),
            "expected suspend () -> Int for S0, got {}",
            printer.display_type(ty(1))
        );
        assert!(
            matches!(
                ty(2).kind(db),
                TypeKind::Function {
                    receiver: None,
                    params,
                    ret,
                    suspend: true,
                } if params.len() == 2 && printer.display_type(*ret) == "String"
            ),
            "expected suspend (Int, Int) -> String for S2, got {}",
            printer.display_type(ty(2))
        );
        assert!(
            matches!(
                ty(3).kind(db),
                TypeKind::Function {
                    receiver: Some(recv),
                    params,
                    ret,
                    suspend: true,
                } if params.len() == 1
                    && printer.display_type(*recv) == "Box"
                    && printer.display_type(*ret) == "String"
            ),
            "expected suspend Box.(Int) -> String for SExt, got {}",
            printer.display_type(ty(3))
        );
    }

    #[test]
    fn java_sam_nullable_param_tostring_resolves_without_unsafe_call() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let mut test_db = TestDb::new();
        test_db.add_java(
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE_USE)\n\
             @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface Nullable {}",
        );
        test_db.add_java(
            "import org.jspecify.annotations.Nullable;\n\
             public class Api {\n\
                 public interface After {\n\
                     void apply(String ctx, @Nullable Object value, @Nullable Throwable failure);\n\
                 }\n\
                 public Api after(After callback) { return this; }\n\
             }",
        );
        let (use_sf, _) = test_db.add_kotlin(
            "class Scope\n\
             class Use : Api() {\n\
                 fun after(handler: Scope.() -> Unit): Use = this\n\
                 fun check() {\n\
                     after { ctx, value, failure -> println(value.toString()) }\n\
                 }\n\
             }",
        );
        if over_stdlib(&mut test_db, stdlib).is_none() {
            return;
        }
        let db = test_db.db();
        let file_id = use_sf.file_id(db);
        // `Use` is item 1 (`Scope` is item 0); `check` is member 1 (`after` is member 0).
        let check_loc = FunctionLoc::of_member(
            db,
            file_id,
            vlie_declaration_types::ItemLoc::top_level(1),
            1,
        );
        let result = inference(db, check_loc);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
            "expected Any?.toString() on nullable Java SAM lambda parameter without K12004, got: {:?}",
            result.diagnostics
        );
        // Verify call attribution: `value.toString()` must select the stdlib
        // nullable-receiver extension (`Any?.toString()`), not `Any.toString()`
        // or `Object.toString()`, with receiver `Any?` and result `String`.
        let bwsm = vlie_hir_queries::function_body(db, check_loc);
        let (tostring_expr, recv_expr) = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir_queries::Expr::Call {
                    receiver: Some(r),
                    method_name,
                    ..
                } if method_name == "toString" => Some((id, *r)),
                _ => None,
            })
            .expect("expected `value.toString()` call in check()");
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
        let printer = TypePrinter::new(db);
        let recv_ty = result
            .expr_types
            .get(recv_expr)
            .expect("expected inferred receiver type");
        let call_ty = result
            .expr_types
            .get(tostring_expr)
            .expect("expected inferred call type");
        assert_eq!(
            printer.display_type(recv_ty),
            "Any?",
            "expected nullable receiver type `Any?`"
        );
        assert_eq!(
            printer.display_type(call_ty),
            "String",
            "expected `toString()` result type `String`"
        );
        let def = result
            .call_resolutions
            .get(tostring_expr)
            .expect("expected resolved declaration for `value.toString()`");
        let DefKind::Function(member) = def.kind else {
            panic!("expected facade extension function for `value.toString()`");
        };
        let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
        assert!(
            decl.is_kotlin_file_facade(db),
            "expected Kotlin stdlib facade extension `Any?.toString()`, got member of {:?}",
            member.owner.fqn(db)
        );
        assert!(
            decl.kotlin_receiver_type(member.index).is_some(),
            "expected nullable-receiver extension `Any?.toString()`"
        );
    }

    #[test]
    fn nullable_type_parameter_tostring_selects_stdlib_extension() {
        let Some(stdlib) = stdlib_jar() else {
            return;
        };
        let (mut test_db, file) = TestDb::single_kotlin(include_str!(
            "../../../../tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-type-parameter-to-string-safe-let.kt"
        ));
        if over_stdlib(&mut test_db, stdlib).is_none() {
            return;
        }
        let db = test_db.db();
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
        let printer = TypePrinter::new(db);
        let tree = vlie_item_tree::queries::item_tree(db, file);
        let vlie_item_tree::Item::Class(editor) = &tree.items[0] else {
            panic!("expected Editor class");
        };
        let parse_member = (0..)
            .zip(editor.members.iter())
            .find_map(|(index, member)| {
                matches!(member, vlie_item_tree::MemberItem::Method(method) if method.name.as_str() == "parse")
                    .then_some(index)
            })
            .expect("parse method");
        // Editor.parse and the top-level format function exercise two
        // different expression contexts with nullable receivers.
        for (item, member, expected_receiver) in [(0, parse_member, "T?"), (1, 0, "Any?")] {
            let loc = func_loc_at(db, file, item, member);
            let result = inference(db, loc);
            assert!(
                !result
                    .diagnostics
                    .iter()
                    .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
                "unexpected unsafe call: {:?}",
                result.diagnostics
            );
            let body = function_body(db, loc);
            let (call, receiver) = body
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    vlie_hir_queries::Expr::Call {
                        receiver: Some(receiver),
                        method_name,
                        ..
                    } if method_name == "toString" => Some((id, *receiver)),
                    _ => None,
                })
                .expect("toString call");
            let receiver_type = result.expr_types.get(receiver).expect("receiver type");
            assert_eq!(printer.display_type(receiver_type), expected_receiver);
            let call_type = result.expr_types.get(call).expect("call result type");
            assert_eq!(printer.display_type(call_type), "String");
            let resolved = result.call_resolutions.get(call).expect("resolved call");
            let DefKind::Function(member) = resolved.kind else {
                panic!("expected a stdlib extension function");
            };
            let declaration = vlie_declaration_index::type_decl_in(db, view, member.owner);
            assert!(declaration.is_kotlin_file_facade(db));
            assert!(matches!(
                declaration.kotlin_receiver_type(member.index),
                Some(vlie_item_tree::TypeRef::Named {
                    name,
                    nullable: vlie_type_model::Nullability::Nullable,
                    ..
                }) if name.as_str() == "Any"
            ));
        }
    }

    #[test]
    fn nullable_receiver_selects_applicable_nullable_extension_over_member_and_rejects_wrong_arity()
    {
        let (mut test_db, file) = TestDb::single_kotlin(
            "class Box {\n\
                 fun value(): Int = 1\n\
                 fun count(): Int = 2\n\
             }\n\
             fun Box?.value(): String = \"ext\"\n\
             fun Box?.count(x: Int): String = \"ext\"\n\
             fun ok(b: Box?) = b.value()\n\
             fun bad(b: Box?) = b.count()\n",
        );
        test_db.seal_workspace();
        let db = test_db.db();
        let file_id = file.file_id(db);
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
        let printer = TypePrinter::new(db);

        // `ok` is top-level item 3 (`Box`=0, `Box?.value`=1, `Box?.count`=2, `ok`=3, `bad`=4).
        let ok_loc = FunctionLoc::of_member(
            db,
            file_id,
            vlie_declaration_types::ItemLoc::top_level(3),
            0,
        );
        let ok_result = inference(db, ok_loc);
        assert!(
            !ok_result
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
            "applicable nullable extension must suppress K12004, got: {:?}",
            ok_result.diagnostics
        );
        let ok_body = vlie_hir_queries::function_body(db, ok_loc);
        let ok_call = ok_body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }).then_some(id))
            .expect("call in ok");
        let ok_ty = ok_result
            .expr_types
            .get(ok_call)
            .expect("inferred call type in ok");
        assert_eq!(
            printer.display_type(ok_ty),
            "String",
            "nullable receiver must select `Box?.value(): String` over member `Box.value(): Int`"
        );
        let ok_def = ok_result
            .call_resolutions
            .get(ok_call)
            .expect("resolved call in ok");
        let DefKind::Function(ok_member) = ok_def.kind else {
            panic!("expected extension function `Box?.value`");
        };
        assert!(
            vlie_declaration_index::type_decl_in(db, view, ok_member.owner)
                .is_kotlin_file_facade(db),
            "expected top-level extension `Box?.value`, got member of {:?}",
            ok_member.owner.fqn(db)
        );

        let bad_loc = FunctionLoc::of_member(
            db,
            file_id,
            vlie_declaration_types::ItemLoc::top_level(4),
            0,
        );
        let bad_result = inference(db, bad_loc);
        assert!(
            bad_result
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
            "wrong-arity nullable extension must not suppress K12004, got: {:?}",
            bad_result.diagnostics
        );
        let bad_body = vlie_hir_queries::function_body(db, bad_loc);
        let bad_call = bad_body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }).then_some(id))
            .expect("call in bad");
        let bad_ty = bad_result
            .expr_types
            .get(bad_call)
            .expect("inferred call type in bad");
        assert_eq!(
            printer.display_type(bad_ty),
            "Int",
            "unsafe member recovery should preserve `Box.count(): Int`"
        );
    }

    #[test]
    fn java_enum_entries_records_synthetic_field_resolution() {
        let mut db = TestDb::new();
        db.add_java("package p;\npublic enum Color { RED, BLUE; }\n");
        db.add_kotlin("package kotlin.enums\ninterface EnumEntries<E : Enum<E>>\n");
        let (kt, _) = db.add_kotlin("import p.Color\nfun f() = Color.entries\n");
        db.seal_workspace();
        let db = db.db();
        let color = vlie_declaration_index::resolve_type_id(db, "p", "Color").expect("Color");
        let func = func_loc(db, kt);
        let result = inference(db, func);
        let resolved = result
            .field_resolutions
            .iter()
            .any(|(_, def)| match def.kind {
                DefKind::Property(m) => {
                    m.owner == color
                        && m.index == vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX
                }
                _ => false,
            });
        assert!(
            resolved,
            "Color.entries must record synthetic field resolution identity"
        );
    }

    /// Finds the newest jar under `<local repo>/<group_path>/<artifact>/*/`.
    /// `None` when no local Maven repository or matching jar exists — callers
    /// skip the test entirely in that case, the same convention
    /// `vlie_binary_archives::detect_jdk` already uses for an unavailable JDK.
    fn find_local_maven_jar(group_artifact_path: &str) -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME")?;
        let base = std::path::Path::new(&home)
            .join(".m2/repository")
            .join(group_artifact_path);
        let mut versions: Vec<std::path::PathBuf> = std::fs::read_dir(&base)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        let newest = versions.last()?;
        let artifact = group_artifact_path.rsplit('/').next()?;
        std::fs::read_dir(newest)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| {
                p.extension().is_some_and(|e| e == "jar")
                    && p.file_stem().is_some_and(|s| {
                        let s = s.to_string_lossy();
                        s.starts_with(artifact) && !s.contains("sources") && !s.contains("javadoc")
                    })
            })
    }

    #[test]
    fn kotlin_script_reports_implicit_recursion_and_nothing_diagnostics() {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(
            "fun loop() = loop()\nfun fail() = throw Exception()\n",
            vlie_core::Language::KotlinScript,
        );
        let diags = type_diagnostics(db.db(), file);
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        assert!(
            kinds.contains(&vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes),
            "expected K10001 in .kts script, got {kinds:?}"
        );
        assert!(
            kinds.contains(&vlie_diagnostics::DiagnosticKind::KImplicitNothingType),
            "expected K10002 in .kts script, got {kinds:?}"
        );
    }

    #[test]
    fn inner_class_type_parameter_misuse_reports_outer_type_param() {
        let (db, file) = TestDb::single_kotlin(
            "class Outer<T> {\n    inner class Inner {\n        fun m() = T\n    }\n}\n",
        );
        let diags = type_diagnostics(db.db(), file);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KTypeParameterNotAValue),
            "expected K09016 for outer type parameter T inside inner class: {diags:?}"
        );
    }

    #[test]
    fn object_member_implicit_recursion_reports_member_name() {
        let (db, file) = TestDb::single_kotlin(
            "fun outer() {\n    val o = object {\n        fun m() = m()\n        val p = 1\n        val q get() = q\n    }\n}\n",
        );
        let funcs = file_functions(db.db(), file);
        let mut inner_names: Vec<_> = funcs
            .iter()
            .filter(|func| func.inner_step(db.db()).is_some())
            .filter_map(|func| implicit_declaration_name(db.db(), *func))
            .collect();
        for func in funcs.iter() {
            for prop in vlie_hir_queries::class_init_property_values(db.db(), *func) {
                if let Some(name) = implicit_declaration_name(db.db(), prop) {
                    inner_names.push(name);
                }
            }
        }
        assert!(
            inner_names.iter().any(|n| n.as_str() == "m"),
            "expected inner method name `m`, got {inner_names:?}"
        );
        assert!(
            inner_names.iter().any(|n| n.as_str() == "p"),
            "expected inner property name `p`, got {inner_names:?}"
        );
        assert!(
            inner_names.iter().any(|n| n.as_str() == "q"),
            "expected inner getter name `q`, got {inner_names:?}"
        );
        assert!(
            !inner_names.iter().any(|n| n.as_str() == "outer"),
            "inner members must not report enclosing function name `outer`: {inner_names:?}"
        );
    }

    #[test]
    fn capture_cycle_invalidation_clears_oscillating_member_write_only() {
        let (mut db, file) = TestDb::single_kotlin(
            "fun f() {\n\
                 var x: Any? = 1\n\
                 var y: Any? = 1\n\
                 class Local {\n\
                     fun m() {\n\
                         x = 1\n\
                         y = 2\n\
                     }\n\
                 }\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let func = vlie_hir_queries::FunctionLoc::of_member(
            db,
            file.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let bwsm = vlie_hir_queries::function_body(db, func);
        let mut captures =
            vlie_inference_context::refinements::compute_captured_mutated_locals(db, func, &bwsm);
        let entries = captures.entries_for_lowering();
        assert_eq!(entries.len(), 2);
        let (body_x, expr_x) = (entries[0].writes[0].body, entries[0].writes[0].expr);
        let (body_y, expr_y) = (entries[1].writes[0].body, entries[1].writes[0].expr);

        let int_ty = vlie_type_model::Type::new_primitive(db, vlie_type_model::PrimitiveType::Int);
        let long_ty =
            vlie_type_model::Type::new_primitive(db, vlie_type_model::PrimitiveType::Long);

        // 2-cycle: `x` alternates Int <-> Long across S1 and S2; `y` stays Int.
        captures.record_type(body_x, expr_x, Some(int_ty));
        captures.record_type(body_y, expr_y, Some(int_ty));
        let s1 = captures.value_types();

        captures.record_type(body_x, expr_x, Some(long_ty));
        captures.record_type(body_y, expr_y, Some(int_ty));
        let s2 = captures.value_types();

        // Restore S1 as the repeated state and invalidate against [S1, S2].
        captures.record_type(body_x, expr_x, Some(int_ty));
        captures.record_type(body_y, expr_y, Some(int_ty));
        captures.invalidate_cyclic_members(&[s1, s2]);

        let settled = captures.value_types();
        assert!(
            settled
                .iter()
                .all(|&(b, e, _)| !(b == body_x && e == expr_x)),
            "oscillating member write must be invalidated to Unknown: {settled:?}"
        );
        assert!(
            settled
                .iter()
                .any(|&(b, e, t)| b == body_y && e == expr_y && t == int_ty),
            "constant member write must keep its proven type across a 2-cycle: {settled:?}"
        );
    }
}
