---
artifact: requirements
topic: type-inference
revised: 2027-01-02
---

# Type Inference requirements

## REQ-2200

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindings.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverInferredAnonymousReturn.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverAnonymousExposureInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverAnonymousExposure.kt,
  tests/diagnostics/kotlin/17-smart-casts/IntersectionPropertyWrite.kt,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs]

Type inference MUST assign a `Type` to every expression in a function
body and resolve every call, field access, and method reference to its
declaration target.

## REQ-2201

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Type inference MUST run per function as a Salsa-tracked query that
produces an `InferenceResult` side table.

## REQ-2202

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests:
  [tests/crates/vlie-name-resolution-tests/tests/it/java_constant_on_demand.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/java_constant_evaluation.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs]

The body walk MUST NOT track expression-nesting depth on the native
stack.

## REQ-2203

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/context_env/expectations.rs,
  tests/crates/vlie-inference-context-tests/tests/it/expression_walk.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/layers/types/java/StandaloneSwitchResults.java,
  tests/layers/types/kotlin/DeclaredReturnTypeGuidesGenericCalls.kt]

The body walk MUST carry an expected type down to an expression wherever
one is known, such as an assignment right-hand side, an argument
position, or a return expression, and pass inferred types up.

## REQ-2204

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/context_fixup/types.rs,
  tests/crates/vlie-inference-context-tests/tests/it/table.rs,
  tests/crates/vlie-inference-context-tests/tests/it/utils/inference_variables.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs]

An inference variable still unsolved at fixup, with no lower bounds,
MUST become `Error`.

## REQ-2205

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When an earlier unresolved name or `Error` type already explains an
expression, inference MUST report only the most local cause.

## REQ-2206

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a name does not resolve, inference MUST type the expression as
`Error` and emit a diagnostic.

## REQ-2207

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When overload resolution is ambiguous, inference MUST type the call as
`Error` and emit a diagnostic.

## REQ-2208

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a let binding's initializer is incompatible with its declared type,
inference MUST emit `TypeMismatch` and keep the declared type for the
binding, so downstream inference is not polluted by the error.

## REQ-2209

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an unsolved inference variable has accumulated lower bounds,
inference MUST resolve it to the least upper bound of those bounds
rather than to `Error`.

## REQ-2210

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Inference of mutually recursive function bodies MUST converge from an
empty initial result instead of panicking.

## REQ-2211

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/context_fixup/definitions.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_extensions.rs]

`InferenceResult` MUST record, for navigation, the resolved target of
every call, field access, and method reference as a `DefId`.

## REQ-2212

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/utils/enclosing_classes.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Inside a method declared in an anonymous class body, `this` MUST type as
the anonymous class, not the top-level enclosing class.

## REQ-2250

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_else_stays_nullable.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_implicit_receiver_outside_type_check.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_check_on_inner_label_only.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_cast_on_one_path_only.kt,
  tests/diagnostics/kotlin/17-smart-casts/DslReceiverConformanceSmartCast.kt,
  tests/diagnostics/kotlin/17-smart-casts/ContractIntersectionProperty.kt,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsKeepTypeArguments.kt]

When a condition is an `is` check against type `T`, inference MUST
narrow the binding to `T` in the `then` branch and record that it is not
`T` in the `else` branch. A Kotlin check on `this` MUST narrow that
implicit receiver, both where `this` is written and where a name without
a receiver reaches its members and extensions.

For a bare generic class or type alias in a Kotlin type test or cast,
including an `is` entry of `when`, inference MUST complete the target's
type arguments from the operand's type, using star projections for
arguments that the operand cannot determine. A shared generic ancestor
MUST supply type arguments for sibling subtypes when it determines them.

## REQ-2251

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/expression_walk.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/equality.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/facts/null_types.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/facts/nullability.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/narrowed_types.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/safe_calls.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/soundness.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/join.rs,
  tests/diagnostics/kotlin/17-smart-casts/ClassifierQualifierSmartCasts.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_classifier_qualifier_distinct_receivers.kt,
  tests/crates/vlie-inference-tests/tests/restored/kotlin_view.rs,
  tests/crates/vlie-inference-tests/tests/it/refinements.rs,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsKeepTypeArguments.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityOfTypeParameter_before_compiler_2_4.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityOfTypeParameter_left_operand.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityWithMayBeNullValueBeforeLanguageVersion25IsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityWithMayBeNullValueFromLanguageVersion25.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityWithNothingAfterAssignment.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityWithNothingIsNullComparison.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityWithTemplateBeforeLanguageVersion25.kt,
  tests/diagnostics/kotlin/17-smart-casts/ExplicitTypeArgumentsAfterIdentityComparison.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_capture_without_smart_cast.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_object_initializer_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_stable_capture_in_object_member.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_stable_path.kt,
  tests/diagnostics/kotlin/17-smart-casts/NullOnlyEqualitySmartcasts.kt,
  tests/diagnostics/kotlin/17-smart-casts/NullableStringEqualityNarrowsNonNullAny.kt,
  tests/diagnostics/kotlin/17-smart-casts/ObjectInitializerAssertionIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastByEquality.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastByEquality_java_overload.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastByEquality_replaced_equals.kt,
  tests/diagnostics/kotlin/17-smart-casts/StoredConditionAndSafeCallValNarrowsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/StoredConditionValNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_cast_of_stable_member.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_cast_statement.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_nested_safe_cast_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_elvis_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_non_null_proofs.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard_escaped.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_origins.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_selector_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_after_chain.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_after_safe_call.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_do_while_skipped_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_inline_loop_exit_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_conditional_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_do_while_reachable_exits.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_elvis_boolean_and_safe_call_boundaries.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_elvis_exit_operand.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_elvis_fallback_completes.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_empty_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_empty_loop_not_null_assertion_continuation.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_finally_sees_early_exit.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_inline_loop_exit_after_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_back_edge_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_compound_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_result.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_result_safe_call_result_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_run_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_call_chain_link.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_call_equality_non_literal.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_call_result.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_call_selector.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_short_circuit_and_elvis_in_dead_code.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_smart_cast_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_alternative_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_boolean_subject.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_branch.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_branches_in_order.kt,
  tests/diagnostics/kotlin/17-smart-casts/WhenNonNullSubjectNarrowsConditionValue.kt,
  tests/diagnostics/kotlin/17-smart-casts/WhenSubjectAssignedInCondition.kt,
  tests/diagnostics/kotlin/17-smart-casts/WhenSubjectAssignedInCondition_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_mutable_source.kt,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application/receiver_stability.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application.rs]

When a binding is tested with `!= null` or `== null`, or asserted with
`!!`, inference MUST narrow it to non-null in the branch or continuation
where the test guarantees a value. The equal outcome of a comparison
with a value known to be null MUST refine the stable operand to a null-
only value while preserving its member scope. A matching `when`
condition MUST establish the same fact. Non-null narrowing MUST refine
every component of an intersection. The non-null refinement of a
null-only value MUST retain the bottom type and its member scope. The
same non-null guarantee holds after a live Elvis whose fallback
diverges, inside the selector of a safe call and every later link of its
chain, and for a property read through a chain of stable values. When a
null comparison, equality with a non-null operand, assertion, null-check
contract, `when` outcome, diverging Elvis fallback, or safe-call
selector proves a safe-call or safe-cast result non-null, inference MUST
propagate the facts to the stable source place. A non-null value of a
safe call MUST narrow what the call's receiver names, as a non-null
value of the receiver itself does. Only a safe cast applied directly to
a place, including the place a safe-call selector reads, MUST refine
that place's type, retaining the non-null original type and the non-null
cast target type. An outer cast of a cast result proves only that the
inner result is non-null. Kotlin equality that accepts no value of
another class MUST narrow each stable operand to the type of the other.
A smart cast established inside a lambda MUST stay local to its body,
even when a contract guarantees that the lambda runs. An Elvis reached
only on dead edges MUST join its alternative paths even when its
fallback diverges. A completing Elvis fallback MUST join with the
non-null left path, so a fact that holds on both paths survives. A
Boolean literal fallback MUST prove the left operand non-null on the
opposite Boolean outcome. A successful non-null assertion in a qualified
receiver MUST preserve the identity of the receiver's place.

## REQ-2252

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-attribution-tests/src/loop_control_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/histories.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/joins.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/writes.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/copies.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/place_facts.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_reassigned_local.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_short_circuit_and_elvis_in_dead_code.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_result.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_conditional_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_selector_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_and_implication.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_mutable_source.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_elvis_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_qualified_leaf_safe_cast.kt,
  tests/diagnostics/kotlin/17-smart-casts/StoredConditionAndSafeCallValNarrowsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/StoredConditionValNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_intermediate_chain.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_enclosing_receiver_only.kt,
  tests/diagnostics/kotlin/17-smart-casts/AliasIdentityWritesAreClean.kt,
  tests/crates/vlie-inference-tests/tests/it/refinements.rs]

When a binding is reassigned, inference MUST clear every narrowing
recorded for that binding and for every property read through it.

## REQ-2253

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-attribution-tests/src/loop_control_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/local_jumps.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/nonlocal_jumps.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_smart_cast_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_reassigned_local.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_compound_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_inline_loop_exit_after_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_back_edge_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_empty_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_do_while_reachable_exits.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_inline_loop_exit_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_do_while_skipped_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_enclosing_receiver_only.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_mutable_lambda_receiver_property.kt]

On loop entry, inference MUST clear narrowings only for bindings
reassigned in the loop body, so a binding the loop never writes keeps
its narrowing across iterations. Kotlin's repeatable-scope scan tracks
effectively local declarations and excludes increment, decrement and
augmented assignments, as does FIR. Property and operator writes still
transfer facts at their execution points.

Kotlin inference MUST join facts common to the reachable exits of a
loop. A pre-test loop can execute zero times, whereas a `do`-`while`
executes its body before testing the condition. Continues that target a
`do`-`while` MUST join with normal body completion before its condition.
Non-local loop jumps MUST participate when every crossed lambda argument
is inline-transparent and the language feature is enabled.

## REQ-2254

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/joins.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_branch.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_guarded_assignment_in_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_finally_sees_early_exit.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_empty_loop_not_null_assertion_continuation.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_dead_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_elvis_boolean_and_safe_call_boundaries.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_common_non_null_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_non_null_proofs.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_nested_safe_cast_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alternative_type_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/TypeMismatch_cast_exception_flow.kt]

After an `if` with or without an `else`, inference MUST keep facts
common to the continuing paths. If one branch diverges with non-null
`Never`, the other branch supplies the continuation.

## REQ-2255

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/join.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_smart_cast_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_disjunction.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_short_circuit_and_elvis_in_dead_code.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_alternative.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_compound_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard_escaped.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_non_null_proofs.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_nested_safe_cast_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnreachableCode_unreachable_after_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_unrelated_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alternative_type_join.kt,
  tests/crates/vlie-inference-tests/tests/it/refinements.rs]

When `if (a == null || b == null)` guards a diverging branch, inference
MUST narrow both `a` and `b` to non-null in the fall-through
continuation. A true disjunction or false conjunction MUST retain the
least upper bound of the type facts, including generic arguments, shared
interfaces and type-parameter bounds, and non-nullness established for
the same place on both alternative paths. When the left operand has a
live exit, a non-completing right operand, including a nested logical
expression or negation, MUST leave the short-circuit outcome's facts. In
an already dead expression, inference MUST preserve the condition's
outcomes and join both alternatives for its normal continuation,
including possible writes. A literal that leaves the other operand's
boolean value unchanged MUST retain its outcomes.

## REQ-2256

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/try_regions.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/graph.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/jumps_through_try.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_conditional_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_finally_sees_early_exit.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nested_null.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_run_assertion.kt]

A branch-specific narrowing MUST reach the continuation only if every
other path diverges with non-null `Never`. A null literal completes
normally.

## REQ-2257

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-tests/tests/it/contract_scope_shadowing.rs,
  tests/crates/vlie-hir-tests/tests/it/query_api/contracts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns/getters.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns/receiver_substitution.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_infer-check-not-null.kt,
  tests/diagnostics/kotlin/17-smart-casts/ContractIntersectionProperty.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_classpath_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_extension_getter_contract_else.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_member_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberExtensionContractDispatchType.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_classpath_function_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_generic_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_multiplatform_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_nested_safe_cast_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_non_null_proofs.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_selector_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_source_function_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_wrong_branch_returns_true.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_contract_on_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_run_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_shadowed_contract_name.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_stdlib_contract.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_postponed_lambda.kt,
  tests/layers/flow/kotlin/StagedJumps.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_infer-check-not-null-stdlib.kt,
  tests/crates/vlie-inference-tests/tests/it/refinements.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/aliases/writes.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs]

Inference MUST read Kotlin `returns(...) implies (...)` and
`callsInPlace` contracts from decoded `@kotlin.Metadata` and source
`contract { ... }` blocks and apply their implied narrowings at call
sites and property getter reads on normal return or when the result is
`true`, `false`, `null`, or non-null (covering stdlib functions such as
`require`, `check`, `requireNotNull`, `checkNotNull`, `isNullOrEmpty`,
and `isNullOrBlank` as well as user and library contracts, transferring
non-null facts to source places without letting shadowing functions
establish stdlib contracts). Type tests in contract conclusions MUST
complete bare generic target arguments from the argument type.

## REQ-2258

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/crates/vlie-inference-tests/tests/it/refinements.rs,
  tests/diagnostics/kotlin/17-smart-casts/AliasIdentityWritesAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/AliasStableAtItsGuardIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedInferredAliasNearMissIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_alias_guarded_elsewhere.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_earlier_closure_member_read_order.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_receiver_of_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_breaking_write_completed_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_preserving_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_value_stored_in_member_body.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_written_after_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alias_carries_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alias_in_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_object_initializer_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/ObjectInitializerAssertionIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_and_implication.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_as_receiver.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_at_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_identity_boundaries.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_mutable_source.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_captured_inferred_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_common_non_null_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_guarded_assignment_in_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_value.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_read_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_join_without_else.kt,
  tests/diagnostics/kotlin/17-smart-casts/WriteOffTheClosurePathIsClean.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/TypeMismatch_increment_result_smart_cast.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/TypeMismatch_initializer_type.kt,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/stored_types.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk_class_facts.rs,
  tests/layers/types/kotlin/CapturedVariableCompletedTypes.kt,
  tests/layers/types/kotlin/OperatorSelection.kt]

When Kotlin code writes a value of a known type to a local variable that
no closure reassigns, by an assignment, a compound assignment that
writes back, or an increment, inference MUST smart cast the variable to
the type of that value until the next write. A closure reassignment that
preserves the narrowed type MUST also permit that smart cast. A read
before an escaping closure that can break the narrowing keeps the
assignment fact. The completed type MUST reach the callers of a body
supplying an omitted Kotlin type. The result of a prefix increment or
decrement MUST have the local's stable post-write read type, or its
declared type when the post-write narrowing is unstable.

Inference MUST represent stable local copies by a shared value identity,
end that identity on a write, and retain only identities that hold on
every incoming path at a join. It MUST judge alias identity separately
from whether the types written by closures preserve a smart cast.

## REQ-2259

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs,
  tests/diagnostics/kotlin/06-resolution/FunctionBoundExtensionReceiverResultIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionTypeExtensionReceiverResultIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasBodyTypesKeepArgumentsIsClean.kt,
  tests/layers/types/kotlin/OperatorSelection.kt]

A member that the body of a Kotlin extension function names without a
receiver MUST have its type with the type arguments of the extension's
receiver type substituted. This includes the parameters and return type
of a function-typed receiver, whether written directly, through a type
alias or as a type parameter's bound.

## REQ-2260

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/21-definite-assignment-and-finality/DslReceiverConformanceBinarySam.kt,
  tests/diagnostics/kotlin/06-resolution/NiaReceiverPlatformOverload.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinarySamProperty.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinaryProperties.kt,
  tests/diagnostics/kotlin/10-type-inference/ExtensionLambdaReceiverParameter.kt,
  tests/diagnostics/kotlin/10-type-inference/OperatorAssignmentValueTargets.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

When a lambda's expected type is a function type with receiver `T`,
inference MUST type the lambda body with `T` as the implicit `this`, so
scope functions such as `let`, `run`, `apply`, `also`, and `with` work.

## REQ-2261

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a lambda has neither explicit parameter types nor an expected type
that supplies them, inference MUST defer its body to the deferred-lambda
phase and re-analyze it if its variable is resolved by then.

## REQ-2262

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/it/kotlin_operators.rs,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_scalar-operands-take-extension-operators.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_operator-results-are-typed-from-their-functions.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_lambda-operands-take-the-operators-parameter-types.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_index-operator-gives-the-value-type.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_binary-index-result-compatible.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

An index read `a[i]` MUST type as the return of the receiver's `get`
operator, found through the receiver's supertypes, with the receiver's
actual type arguments substituted.

## REQ-2263

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a classpath parameter's type is `kotlin.jvm.functions.FunctionN`
whose last-but-one type argument is
`kotlin.coroutines.Continuation<? super R>`, inference MUST generate the
lambda-body constraint against the Kotlin-level return `R` rather than
the erased `Object` return, so `runBlocking { 42 }` types as `Int`.

## REQ-2264

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_classpath-suspend-lambda-receivers-are.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingSamReceiver_Binary.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

A suspend function type recognized from its JVM encoding MUST surface as
a function type marked `suspend`, the same representation a source
`suspend fun` produces.

## REQ-2265

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_trailing-lambda-after-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingLaterReceivers.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

A Kotlin trailing lambda MUST bind to the callee's last parameter with
the defaulted parameters before it omitted, for classpath callees as for
source callees.

## REQ-2266

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/BinaryMultifileOptionConvertDelegatesAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_equally_specific_extensions.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_receiver_type_argument.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_extension-wins-over-an-enclosing-member-on-a-receiver.kt,
  tests/diagnostics/kotlin/16-delegation/GenericGetValueOnOtherTypeArgumentIsMissing.kt,
  tests/pipeline/kotlin/01-expressions/MultiIndex.kt,
  tests/pipeline/kotlin/03-declarations/Lambda.kt]

An extension function candidate, collected from the file import map and
the enclosing scopes, MUST apply only when the call's receiver type is
compatible with its declared receiver.

## REQ-2300

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When a call's receiver type is an applied type `T`, call inference MUST
search `T`'s class for methods of that name before falling back to
scope-based resolution.

## REQ-2301

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinaryProperties.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinarySamProperty.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceInvokePriority.kt,
  tests/diagnostics/kotlin/06-resolution/NiaReceiverPlatformOverload.kt,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

Call inference MUST push each argument's parameter type from the call
signature as that argument's expected type, so a lambda argument
receives its context type.

## REQ-2302

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A diamond `new Foo<>(args)` MUST have `Foo`'s type arguments inferred,
so reading the constructed value's element type, as in
`for (var e: new TreeSet<>(strings))`, does not fall back to `Error`.

## REQ-2304

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

The analyzer MUST NOT report the legacy pre-Java-8
`TypeVariableOccursMoreThanOnce` inference error, because modern javac
defaults a type variable that occurs more than once rather than
erroring.

## REQ-2310

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When a method reference's expected type is a single-abstract-method
interface whose return is resolved, inference MUST match arity,
accounting for the bound, unbound, or static receiver shift, and type
the reference as that interface.

## REQ-2311

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_generic_inner_method_reference.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_raw_bounded_method_reference.java]

When a method reference's target interface still carries an unresolved
return, inference MUST describe the reference by the method it names,
its declared parameter and return types with the owner's and the
method's own type parameters solved from the target, so the enclosing
call's type parameter is inferred from it. An instance method reached
through a raw receiver MUST contribute the erasure of its signature.

## REQ-2312

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When a method reference has no single-abstract-method expected type,
inference MUST type it as a function type built from the resolved
method's own signature.

## REQ-2313

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/01-syntax/UnexpectedInExpression_type_arguments_in_method_references_and_calls.java,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A method-reference qualifier written with explicit type arguments, such
as `ArrayList<Double>::new`, MUST keep those type arguments in the
qualifier type.

## REQ-2322

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When standalone typing leaves every same-arity candidate inapplicable,
call inference MUST type each generic-invocation argument once per
candidate against that candidate's parameter type (JLS 18.5.1).

## REQ-2323

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

Diagnostics produced while re-typing an argument against a candidate
that may lose MUST be discarded.

## REQ-2330

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A variable-arity candidate MUST be arity-eligible for any call passing
at least its fixed parameter count of arguments.

## REQ-2331

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs,
  tests/crates/vlie-inference-call-completion-tests/src/targets.rs]

When a call passes more arguments than a variable-arity callee declares
parameters, each argument in the vararg position MUST receive the
vararg's element type as its expected type, for source and classpath
callees alike.

## REQ-2332

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A single array-typed argument in a vararg position MUST be accepted as
the vararg array itself (JLS 15.12.4.2 direct array pass), binding the
vararg's element type from the array's element type.

## REQ-2333

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A call's target type MUST propagate into the expected types of its
not-yet-evaluated poly-expression arguments, so a nested generic call
such as `Stream.of(Tuple.of(Tuple.of(1, 1), "a"))` assigned to a widened
target infers against that target (JLS 18.5.2).

## REQ-2334

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_binary_bound_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_enum_bound_negative.java]

Receiver-directed method lookup MUST choose among every applicable
candidate by the JLS 15.12.2.5 most-specific comparison, never by
declaration order.

## REQ-2340

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When a lambda argument's body is only value-compatible or only
void-compatible (JLS 15.27.2), overload resolution MUST exclude a
candidate whose functional-interface method's void-ness contradicts it.

## REQ-2341

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

The lambda body-shape filter MUST NOT reduce an applicable candidate set
to empty; when it would, the unfiltered set stands.

## REQ-2342

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

Candidate selection and the independent ambiguity diagnostic MUST apply
the same lambda body-shape predicates, so the two stay consistent.

## REQ-2344

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When a classpath method is declared on an ancestor of the receiver's
class, the expected types pushed into its arguments MUST carry the
class-level type arguments as seen at that ancestor.

## REQ-2345

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A wildcard type argument on a call's receiver MUST be capture-converted
(JLS 5.1.10) before it substitutes a class type parameter, never
replaced by `Object`.

## REQ-2346

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A classpath method's variable arity MUST come from the classfile's
`ACC_VARARGS` flag, so source and classpath candidates answer the vararg
question the same way.

## REQ-2347

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_raw_receiver_shadowing_method_type_param.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_raw_supertypes_erased.java]

When Java code accesses a non-static field or method through a raw type,
the type inference MUST give the field, the method's parameters and the
method's return type the erasure of their declared types, because JLS
4.8 makes a raw type's members erased, so
`((NodeWithOptionalScope) this).getScope().get()` has type `Object` and
javac needs the cast to `Expression` that Vlie reports as redundant
today.

## REQ-2348

- class: functional
- status: approved
- revised: 2026-11-15
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When Java code creates an instance of a raw type, the type inference
MUST check the arguments against the erasure of the constructor's
declared parameter types, a generic constructor's own type parameters
erased too, because JLS 4.8 makes a raw type's constructors erased, so
`new Box(1)` for `<U extends T> Box(U u)` in
`Box<T extends CharSequence>` is the error javac reports, an `int` being
no `CharSequence`.

## REQ-2350

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_mapped-overloaded-trailing-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_postponed-atom-receiver-missing-member.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_trailing-lambda-after-arguments-infers-return-type.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_postponed-atom-covariant-and-receiver-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-no-information.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-unresolved-member.kt,
  tests/crates/vlie-testsuite/tests/it/projects.rs,
  tests/layers/types/kotlin/PostponedCallAtoms.kt,
  tests/layers/types/kotlin/PostponedAtomReview.kt,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs,
  tests/crates/vlie-inference-call-completion-tests/src/targets.rs,
  tests/crates/vlie-inference-call-completion-tests/src/suspension.rs]

A type parameter solvable from a plain argument MUST inform the expected
type of a later lambda or method-reference argument of the same call,
whatever their lexical order.

## REQ-2351

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_mapped-overloaded-trailing-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_trailing-lambda-after-arguments-infers-return-type.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback-java-generic-rigid-and-target-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_postponed-atom-covariant-and-receiver-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-atom-partial-instantiation.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-no-information.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-unresolved-member.kt,
  tests/crates/vlie-testsuite/tests/it/projects.rs,
  tests/layers/types/kotlin/PostponedCallAtoms.kt,
  tests/layers/types/kotlin/PostponedAtomReview.kt,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs]

A type parameter that appears only in a callback argument's return
position MUST be solved from that callback body's inferred return type,
as in `map((k, v) -> Tuple.of(...))` against
`<K2, V2> HashMap<K2, V2> map(BiFunction<? super K, ? super V, Tuple2<K2, V2>>)`.

## REQ-2352

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A call with no lambda or method-reference arguments MUST evaluate its
arguments in their original lexical order.

## REQ-2401

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/context_fixup/facts.rs,
  tests/crates/vlie-inference-context-tests/tests/it/context_fixup/generated.rs,
  tests/crates/vlie-inference-context-tests/tests/it/context_fixup/smart_casts.rs,
  tests/crates/vlie-inference-context-tests/tests/it/context_fixup/types.rs,
  tests/crates/vlie-inference-context-tests/tests/it/pcla/exchange.rs,
  tests/crates/vlie-inference-context-tests/tests/it/utils/inference_variables.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinaryProperties.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinarySamProperty.kt,
  tests/crates/vlie-inference-lowering-facts-tests/src/coercions.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/coercions_kotlin.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/lowering_references.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/crates/vlie-inference-tests/tests/it/java_callback_captures.rs,
  tests/layers/types/java/CallbackProjection_generic_method_reference.java,
  tests/layers/types/java/CallbackProjection_collector_method_reference.java,
  tests/layers/types/java/CallbackProjection_stream_map_lambda.java,
  tests/layers/types/java/CallbackProjection_supplier_lambda.java,
  tests/layers/types/java/CallbackProjection_flat_map.java,
  tests/layers/types/java/CallbackProjection_structured_target.java,
  tests/layers/types/java/CallbackProjection_wrapped_lambda.java,
  tests/layers/types/java/CallbackProjection_collector_bound.java,
  tests/layers/types/java/CallbackProjection_dependent_bound.java]

An inference variable MUST NOT escape a call's own resolution into
`InferenceResult`, a Salsa-stored value, or a diagnostic message. An
invocation-local capture MUST NOT escape into `InferenceResult`.

## REQ-2402

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Inference diagnostics MUST be emitted from resolution outcomes, never
from intermediate solver states, so a bound refined later cannot leave a
stale report.

## REQ-2403

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-call-completion-tests/src/branches.rs,
  tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/glb.rs,
  tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/incorporation.rs,
  tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/scheduling.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/incorporation.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/upper_bounds.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/readiness.rs,
  tests/crates/vlie-inference-context-tests/tests/it/pcla/exchange.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/lowering_facts.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Bound sets and fixation order MUST NOT depend on hash iteration order.

## REQ-2404

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

`InferenceResult` MUST stay `PartialEq`-stable, because Salsa 0.28
decides backdating by it.

## REQ-2405

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Every bound MUST carry its provenance, the constraint and earlier bounds
it derives from, so an inference failure such as J10002 or K10003 is
attributed to a source position rather than to the solver.

## REQ-2406

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Incorporation MUST drain to a fixpoint under an explicit iteration cap.

## REQ-2407

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Resolving an inference variable MUST be able to report failure, as
javac's no-unique-minimal and no-unique-maximal instance states do,
instead of defaulting to some type.

## REQ-2408

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Each language policy's variable-scheduling order MUST reproduce the
observable fixing order of its compiler, learned by reading javac's
`Infer.java` or Kotlin K2's `VariableFixationFinder` and never
re-derived from the language specification, and Vlie copies neither
compiler's code nor its structure.

## REQ-2409

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/completion/calculation.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/fixation.rs,
  tests/diagnostics/kotlin/10-type-inference/KandyOrdinaryReceiversScales.kt,
  tests/diagnostics/kotlin/10-type-inference/NestedGenericVarargCommonSupertype.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

A nested generic invocation's inference variables MUST be solved
together with the enclosing call's, as required by JLS 18.5.2 and K2's
joint constraint system.

## REQ-2410

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

An inference session MUST NOT outlive one function-body inference or
leak variables across a Salsa query boundary.

## REQ-2411

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When inference derives a contradiction, the analyzer MUST attribute it
to a declared bound (J10003 or K10005) or to the call (J10002 or
K10004), by where the contradiction arose.

## REQ-2412

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/nullable_variable.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/reduction.rs,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_java-generic-nullable-result.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nullable-postponed-receiver-sam-bounds.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nested-result-sequence-map-not-null.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-call-on-nullable-map-element.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback-java-generic-rigid-and-target-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_java-generic-target-fallback-mismatch.kt,
  tests/diagnostics/kotlin/06-resolution/MapNotNullInferredElementIsNonNull.kt,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Under the Kotlin policy, reduction MUST keep nullability and apply no
boxing conversion. A subtype constraint against a nullable inference
variable occurrence MUST bound the variable from below by the non-null
part of the actual type, including in postponed callback constraints.

## REQ-2413

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A typed lambda against a functional-interface parameter MUST reduce
through the interface's function type (JLS 18.2.1), in Java and in
Kotlin.

## REQ-2414

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a call has no target type and nothing constrains one of its type
parameters, the engine MUST resolve that parameter to its declared bound
(JLS 18.4).

## REQ-2415

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/reduction.rs]

When an unresolved argument or target could have informed a type
parameter, the engine MUST leave that parameter unresolved rather than
resolve it from its declared bound.

## REQ-2416

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Explicit type arguments on a generic call, such as
`Either.<String,Integer>right(1)`, MUST instantiate the method's type
parameters directly, for source and classpath methods, resolved in the
scope where the witness is written (JLS 15.12.2.1, 6.5.5.1).

## REQ-2417

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

An argument typed `Error` or carrying a postponed marker MUST contribute
no bounds to inference.

## REQ-2418

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A difference in nullability alone MUST NOT drive an inference type
mismatch.

## REQ-2419

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Calling `clone()` on an array MUST return the array's own type (JLS
10.7).

## REQ-2420

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A Java enum's implicit supertype `Enum<E>` MUST be parameterized by the
enum itself (JLS 8.9).

## REQ-2421

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Type-argument compatibility MUST recurse into invariant positions,
applying the same per-position rules at every nesting level.

## REQ-2422

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A bare self-call inside a generic class MUST substitute the class's type
parameter `E` with itself, not with `Error`.

## REQ-2423

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A callee's parameter and return type references MUST resolve in the
import scope of the file that declares the callee, not the caller's.

## REQ-2424

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A nested-type name in a callee's return type MUST be looked up against
the callee's real enclosing owner.

## REQ-2425

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/diagnostics/java/10-type-inference/MethodTypeParamOwnerAndBounds.java]

A method's own type parameters MUST keep their declared bounds inside
the method's body, so `getAnnotation(acls)` inside
`<A extends Annotation>` satisfies `A <: Annotation`.

## REQ-2430

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Overload applicability MUST run the JLS 15.12.2 phases, strict, loose,
then variable arity, and stop at the first phase with a non-empty
candidate set.

## REQ-2431

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Overload selection MUST be able to answer that no candidate is
applicable, leaving any error-recovery choice to its caller.

## REQ-2432

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

In the strict phase, a primitive argument for a reference parameter, or
a reference argument for a primitive parameter, MUST make the candidate
inapplicable.

## REQ-2433

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/11-call-application/PolymorphicSignatureInvocation.java]

An ordinary Java variable-arity method MUST compete in the strict and
loose phases with its `T...` parameter taken as `T[]`, and only the
variable-arity phase expands its tail to the element type.

A signature-polymorphic Java invocation MUST accept any number of
standalone arguments in the strict phase without boxing or creating a
varargs array. A `void` expression, bare lambda, or bare method
reference cannot supply an argument (JLS 15.12.3).

## REQ-2434

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Overload resolution MUST NOT prefer a fixed-arity declaration over a
variable-arity one merely for being fixed-arity, because that is not a
JLS rule.

## REQ-2435

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A Kotlin `vararg` parameter MUST make its function a candidate in the
variable-arity phase only, since without a spread it cannot take an
array.

## REQ-2436

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A lambda argument MUST be potentially applicable only to a
functional-interface parameter whose method arity matches the lambda's,
never to a parameter that is not a functional interface (JLS 15.12.2.1).

## REQ-2437

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/layers/types/kotlin/SamConversion.kt]

When deciding whether an interface is functional, an abstract method
that overrides a public method of `Object` MUST NOT count, so
`Comparator` is functional (JLS 9.8).

## REQ-2438

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When comparing `m1` against a generic `m2` for most-specific selection,
the engine MUST treat `m2`'s type parameters as inference variables and
`m1`'s as type variables (JLS 18.5.4), so `of(T[])` and `of(T)` are not
each more specific than the other.

## REQ-2439

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-tests/tests/it/constraints/type_variables.rs,
  tests/diagnostics/kotlin/06-resolution/BinaryRecursiveBoundOverloadsAreClean.kt,
  tests/diagnostics/java/11-call-application/BinaryRecursiveBoundOverloadsAreClean.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

A type variable on the left of `S <: T`, where `T` is neither an
inference variable nor proper, MUST reduce through its declared upper
bounds, with `Object` as the only supertype of an unbounded type
variable (JLS 18.2.3).

## REQ-2440

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-tests/tests/it/constraints/type_variables.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Reduction MUST answer "no information" only where a fact is genuinely
missing; where no supertype of `S` and no bound of a type variable is a
parameterization of `T`'s class, the subtype checker's nominal answer
decides.

## REQ-2441

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  tests/crates/vlie-declaration-tests/tests/it/view_queries.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/diagnostics/java/10-type-inference/KotlinJvmNameAndGenericPropertyBounds.java,
  tests/diagnostics/java/10-type-inference/MethodTypeParamOwnerAndBounds.java,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableCandidate_generic_overloaded_index_get.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_object-expression-generic-method-bound.kt]

Every method's type parameters MUST have an owner that identifies that
method's declaration and answers their declared bounds.

## REQ-2442

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/diagnostics/java/10-type-inference/MethodTypeParamOwnerAndBounds.java]

The engine MUST substitute a callee's placeholders only in the callee's
parameter, return, and bound types, never in argument types, so a
recursive call's placeholders never collide with the caller's own type
variables.

## REQ-2443

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-inference-tests/tests/restored/context.rs,
  tests/diagnostics/java/11-call-application/AmbiguousCall_poly_array_boxing_mref_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation.java,
  tests/diagnostics/kotlin/06-resolution/ContravariantCallableReferenceConjunctionIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionReceiverExtensionOverloads.kt,
  tests/diagnostics/kotlin/06-resolution/JavaEnumSetFixedArityOfIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/CallableReferencesInStringParsingAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryRecursiveBoundOverloadsAreClean.kt,
  tests/diagnostics/java/11-call-application/BinaryRecursiveBoundOverloadsAreClean.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_002.java,
  tests/diagnostics/kotlin/06-resolution/CallableReferenceExtensionReceiverSpecificity.kt,
  tests/diagnostics/kotlin/06-resolution/LocalCallableReferenceReceiverSpecificity.kt,
  tests/diagnostics/kotlin/06-resolution/TrimReferencesOnInferredCollectionReceivers.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_generic-companion-call-overloaded-reference.kt,
  tests/layers/types/kotlin/FunctionReceiverExtensionOverloads.kt,
  tests/layers/types/kotlin/GenericCompanionCallOverloadedReference.kt,
  tests/layers/types/kotlin/LocalGenericExtensionReferenceResult.kt]

Candidate selection, the ambiguity diagnostics J11006 and K06008, the
classpath member scan, and method-reference resolution MUST run the same
phases, applicability test, and specificity comparison.

## REQ-2444

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

An unqualified call to an inherited member MUST substitute the declaring
type's parameters with their arguments as seen from the enclosing type,
so `HashMap<K, V>` calling `Value<T>.toJavaMap(...)` sees `T` as
`Tuple2<K, V>` (JLS 15.12.1).

## REQ-2450

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a call in argument position has a target that is not yet proper, a
type parameter its own arguments bound only from below MUST be left for
the enclosing call to widen, so
`two(ofLower(new A()), ofLower(new B()))` infers `X = Object` as javac
does.

## REQ-2452

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When nested calls pin the same enclosing variable to incompatible types
through equality constraints, as `two(ofExact(...), ofExact(...))` or
`two(aBoxOfA, aBoxOfB)` do, the analyzer MUST report the incompatible
equality constraints.

## REQ-2454

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_throwing_switch_lambda_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_completing_switch_lambda.java]

A lambda block body with no `return Expression;` that cannot complete
normally MUST contribute the bottom type `Never` as its return, not
`Unit`, so it satisfies any bound (JLS 15.27.2, 18.2.1).

## REQ-2455

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_discarded-unconstrained-builder-call.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_discarded-builder-call-informed.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

A block MUST give its statements no target type, while its
value-producing tail expression keeps the enclosing target. The last
statement of a written Kotlin function body MUST also have no target
type.

## REQ-2456

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_signature_polymorphic_return.java,
  tests/layers/types/java/PolymorphicSignatureTypes.java,
  tests/layers/types/java/PolymorphicSignatureStatementContexts.java,
  tests/layers/types/java/PolymorphicSignatureReleaseEight.java]

A call MUST receive a target type only in an assignment or invocation
context, so a cast operand, a condition, a switch scrutinee, an operator
operand, an index, and an `instanceof` operand get none (JLS 15.12,
18.5.2.1).

For a signature-polymorphic method declared to return `Object`, the
invocation descriptor MUST use `void` for an expression statement, the
erased cast type for a direct cast operand, and `Object` otherwise. A
method with any other declared result MUST keep it. The descriptor does
not supply an inference target (JLS 15.12.3).

## REQ-2457

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A lambda or method-reference operand of a cast MUST take the cast type
as its target (JLS 15.27.3).

## REQ-2458

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/types/java/StandaloneSwitchResults.java,
  tests/layers/types/java/JavaSwitchYieldExits.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_switch_condition.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

A Java `return` value MUST take the method's declared return type as its
target (JLS 14.17), as a `yield` value takes its switch expression's
target.

## REQ-2459

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A call's target type MUST constrain a bare type parameter in its return
type as an upper bound, not as an equality, while nested invariant
arguments stay equalities (JLS 18.5.2.1).

## REQ-2460

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The null literal MUST be applicable only to a reference parameter, never
to a primitive parameter (JLS 4.1), so `assertEquals(null, anInteger)`
does not tie `assertEquals(int, Integer)` with
`assertEquals(Integer, Integer)`.

## REQ-2461

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A declared Java array type, source or classpath, MUST carry platform
nullability like every other unannotated reference, while an array
creation expression stays non-null.

## REQ-2463

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

An argument whose declared type directly extends a type parameter's
declared bound MUST satisfy that bound.

## REQ-2464

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_declared_bound_of_a_capture_misses_the_target.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_return_capture_declared_bound_fixed_to_object.java,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs]

When a call's target contradicts its arguments and the arguments alone
are consistent, the analyzer MUST report the mismatch once. A return
type that no instantiation fits to the target is the assignment's own
J08001, javac's `infer.no.conforming.instance.exists`; a Java invocation
whose target's bounds contradict the arguments' is the invocation's
J10002, javac's `incompatible.bounds`, and its type is then unknown so
the assignment reports nothing more.

## REQ-2465

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A call in argument position whose target is not yet a proper type MUST
NOT resolve its variables from their upper bounds, leaving them to the
enclosing call (JLS 18.5.2).

## REQ-2470

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every row of the constraint-inference re-derivation inventory MUST land
with a test that fails before the change and passes after it, at the
level where the behavior lives, plus a full-corpus check.

## REQ-2471

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A test that passes with its fix disabled MUST be deleted, because it is
not evidence.

## REQ-2472

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Every inference change MUST report per-code, per-project corpus deltas
with determinism confirmed by three runs, because a single count on a
nondeterministic corpus is not a measurement.

## REQ-2473

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Every inference-engine change MUST be timed with `VLIE_TIMINGS=1` before
and after on at least hikaricp and elasticsearch, rather than assumed
performance-neutral.

## REQ-2474

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

When inventory rows 15, 16, or 17 (declared-bound resolution,
nullability-only differences, invariant-position recursion) still need a
hand-written guard under the constraint engine, the need MUST be
reported as a model defect rather than patched.

## REQ-2475

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A change to the identity of method type parameters that reach a
Salsa-stored result MUST be checked against Salsa backdating before it
lands.

## REQ-5829

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Java invocation has an argument that isn't pertinent to
applicability (JLS 15.12.2.2), such as an implicitly typed lambda, an
inexact method reference, or a generic method invocation holding one,
the method Vlie selects and the diagnostics it reports MUST NOT depend
on the order the candidates are declared in or on the type that argument
would get against any one candidate, so vavr's
`of('1','2','3').maxBy(Comparator.comparingInt(i -> i))` against
`maxBy(Comparator<? super T>)` and
`maxBy(Function<? super T, ? extends U>)` reports nothing, as javac 25
does.

## REQ-5830

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Java generic method invocation is an argument of an invocation
with several candidates, Vlie MUST find a candidate applicable exactly
when the nested invocation's type parameters, inferred together with
that candidate's, meet its parameter in that phase, as javac 25 decides,
so guava's `ImmutableSet.of(...)` flooding tests and junit's
`SuiteTestDescriptor` line 169 report nothing.

A nested invocation inferred on its own first resolves a variable such
as a callback's input to `Object`, and that guess then rejects or
misdirects a candidate javac accepts.

## REQ-5831

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The type Vlie records for a Java generic method invocation or diamond
creation that is an argument of another invocation MUST be its type
under the enclosing invocation's completed inference, a type with no
inference variable in it, so
`new Holder<>(List.of(new B1<>(), new B2<>()))` with
`Holder(List<Binder<Object>>)` records `List<Binder<Object>>` for the
`List.of` call.

Hover, the checks after inference and every later query read the
recorded type, so a type taken from a solve done only to test
applicability leaks a guess into all of them.

## REQ-5832

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When an implicitly typed lambda or an inexact method reference is an
argument of a Java generic method invocation, the type arguments Vlie
infers for the invocation MUST be those javac 25 infers from the
lambda's result expressions or the reference's compile-time declaration,
whatever type the argument would have against a target the other
arguments gave it alone, so spring's `ChannelSendOperatorTests` line 156
infers `Flux.create`'s `T` from the sink's use and reports no J08001,
and `s.collect(Collectors.toMap(i -> i, i -> i))` infers
`Map<Integer, Integer>`.

## REQ-5833

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The parameters of an explicitly typed Java lambda MUST have their
declared types in the lambda's body whatever function type the lambda is
checked against, so error-prone's
`Fl.from(units).concat((Unit input) -> input.decls())` over a
`List<JUnit>` calls `Unit.decls()` and reports nothing (JLS 15.27.1).

## REQ-5834

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Java block lambda has several result expressions, Vlie MUST
accept the lambda against a function type exactly when each result
expression on its own is compatible with the function type's result, and
infer from each one, whatever their types have in common, so spring's
`ClientCodecConfigurerTests` line 289, whose results include a capture,
reports nothing (JLS 15.27.3, 18.2.1).

## REQ-5835

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a wildcard-parameterized argument of a Java generic method
invocation decides a type parameter that a lambda argument takes as a
parameter, the lambda's parameter MUST have the capture of that wildcard
as its type, never the wildcard's bound, so a `Pub<?>` argument gives
the lambda a parameter of the capture's type, not `Object`, and
micronaut's `PythonProxyCreator` line 796 and spring's `AnnotationUtils`
line 626 report nothing (JLS 5.1.10, 18.5.2.2).

## REQ-5836

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_raw_generic_constructor_reference_joins_the_invocation_negative.java]

When an inexact constructor reference to a generic class, such as
`LinkedHashMap::new`, is an argument of a Java generic method
invocation, Vlie MUST infer the class's type arguments with the rest of
the invocation, so a later lambda argument whose parameter has that
class type, such as `(cookies, cookie) -> cookies.add(cookie)` in
spring's `ExchangeResult` line 164, resolves its members and reports
nothing (JLS 15.13.1, 18.2.1).

## REQ-5837

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Whether a Java method reference is exact, and which method it names,
MUST be decided from the methods accessible where the reference is
written, so a reference to a package-private method from the same
package, as in spoon's `InlinedStatementConfigurator` line 92, is exact
and reports nothing (JLS 15.13.1).

## REQ-5838

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Java method reference's receiver is an expression of a
parameterized type, the referenced method's parameter and result types
MUST be instantiated with the receiver's type arguments, both to decide
whether the reference is exact and to infer the enclosing invocation, so
`using(() -> null, v -> range(v != null ? v: 0, 5), r::set)` with
`AtomicReference<Integer> r` infers `Integer` and reports nothing, as
rxjava's `StreamableUsingTest` lines 42 and 53 need (JLS 15.13.1,
18.2.1).

## REQ-5839

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Java method reference's qualifier is a raw type and the function
type's first parameter is a parameterization of that type or of a
subtype of it, Vlie MUST search the referenced method in that
parameterization, so `G::add` written inside `G<T>`, as in pmd's
`OverloadSet` line 100, reports nothing (JLS 15.13.1).

## REQ-5887

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/MethodReferenceNotApplicable_second_search_needs_a_bound_reaching_the_qualifier.java,
  tests/diagnostics/java/11-call-application/TypeMismatch_reference_search_reads_a_type_variable_input_negative.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_exact_reference_outside_a_variables_bound.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_object_member_reference_on_a_captured_element_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_reference_through_an_unread_local_class_bound_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_reference_through_an_unresolved_bound.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_object_member_reference_on_an_unbounded_variable_negative.java]

When the compile-time declaration search of a type-qualified Java method
reference reads a function type whose first parameter is a type variable
of the enclosing body, a capture or an intersection, Vlie MUST run the
second, unbound-receiver search only when that parameter's bounds reach
the qualifier's class, so palatable-lambda's
`maybeS.zip(((PrismResult<?>) other).maybeS.fmap(fn2(Objects::equals))).orElse(true)`
returned as a `boolean` reports no J08001, because javac 25 runs the
second search only for a first parameter that is a subtype of the
qualifier's type (JLS 15.13.1), and a type variable or capture is one
only through its bounds (JLS 4.10.2). A type variable that declares no
bound has the bound `Object` (JLS 4.4), so `Object::toString` over a
`Stream<T>` finds its declaration. `Objects::equals` there finds the
static `equals(Object, Object)` alone, not also the `equals(Object)`
that `Objects` inherits. A declared bound Vlie can't resolve MUST NOT
rule the search out, because the bound may reach the qualifier's class,
and javac reports a bound naming no type only where the name is written.

## REQ-5888

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException_diamond_of_a_class_file_thrown_parameter_negative.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_diamond_of_a_source_thrown_parameter.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_diamond_of_a_source_path_thrown_parameter.java,
  tests/crates/vlie-inference-tests/tests/it/java_diamonds.rs]

When a Java diamond creates a class that reaches the compilation as a
class file, from an archive, the JDK or another compilation of the
workspace, Vlie MUST give the `throws` bound (JLS 18.1.3) to each class
type parameter that a member of the class names in its `throws` clause,
so `call(new ScopedValue.CallableOp<>() { .. })` infers
`RuntimeException` for the thrown variable and reports no J23001. A
diamond of a class the compilation reads from source, one it compiles or
one on its own source path, MUST NOT give it, because javac 25's
`ClassReader` marks every type variable a member throws where
`MemberEnter` marks only those the method itself declares.

## REQ-5889

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_body_class_construction_scope.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_local_inner_signatures.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_inner_class_file_override_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_inner_class_file_member.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_inner_class_with_type_parameters.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_inner_class_file_thrown_outer_variable.java,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-inner-class-member-type-arguments.kt,
  tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds_enclosing_class_variable.java]

A Java call of a member of an inner class MUST read each type variable
of an enclosing class that the member's parameter types, its type
parameters' bounds or its thrown types name as the argument the
receiver's enclosing type gives it (JLS 4.5.2), whether the inner class
is source or a class file and whether or not it declares type parameters
of its own. So `table.keys().each(action)` on a `Table<String>` checks
`<T extends Action<? super K>> T each(T)` against
`Action<? super String>`, and that method overrides the one an
`Items<String>` declares (JLS 8.4.2). A call of a member that throws the
enclosing class's `X`, on a `Task<IOException>.Step`, reports J23001 for
`IOException`.

## REQ-5890

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/java/06-resolution/UnresolvedMethod_var_of_a_recursive_capture.java]

The upward projection of a captured type variable that its own upper
bound names MUST replace that inner occurrence with `?`, as javac 25's
`Types.TypeProjection` projects a cycle to `Object` (JLS 4.10.5), so
`var builder = builder().self()` on a `Builder<?>` with
`Builder<T extends Builder<T>>` declares a `Builder<?>` whose
`builder.self()` has the members of `Builder`.

## REQ-5840

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_block_lambda_results_checked_each_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_blocks_that_complete_abruptly_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_value_returned_to_void_target.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_raw_in_constraint_reduction.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_nested_callback_and_target_ownership.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_b2_unchecked_suppresses_target.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_nested_propagation_and_erasure.java]

When a Java lambda argument of a generic method invocation is compatible
with its function type only because a result expression is converted by
unchecked conversion, Vlie MUST treat the invocation as unchecked,
erasing its return type and reporting the unchecked warnings javac 25
reports, so `switchIfEmpty(Fx.defer(() -> (Fx) ev()))`, as in spring's
`CacheAspectSupport` lines 1233 to 1250, gets javac's warnings and no
J08009 (JLS 15.12.2.6, 18.5.2.1).

## REQ-5841

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/AmbiguousCall_poly_array_boxing_mref_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_002.java]

When an implicitly typed lambda or an inexact method reference argument
leaves more than one applicable Java method of which none is more
specific by JLS 15.12.2.5, Vlie MUST report J11006, so `m(x -> x.foo())`
against `m(Function<T, String>)` and `m(Predicate<T>)` is ambiguous as
javac 25 reports it.

The functional-interface clause of 15.12.2.5 compares only explicitly
typed lambdas and exact references, so for these arguments neither
candidate is more specific.

## REQ-5842

- class: functional
- status: approved
- revised: 2026-12-07
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/AmbiguousCall_poly_array_boxing_mref_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_002.java]

When more than one Java method is maximally specific, Vlie MUST choose
one exactly when JLS 15.12.2.5 chooses one among methods whose
signatures are override-equivalent by JLS 8.4.2, type-parameter bounds
and subsignature by erasure included, namely a method that overrides the
others, else the one method that isn't abstract, else, when all are
abstract, the one whose signature and return type are most specific, and
otherwise report J11006, so `new C<String>().m("x")` with `m(T)` and
`m(String)` is ambiguous and `k.m(new ArrayList<String>())`, where `K`
inherits `m(List)` and `<T> m(List<T>)`, is not (JLS 15.12.2.5).

## REQ-5843

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/BinaryRecursiveBoundOverloadsAreClean.kt,
  tests/diagnostics/java/11-call-application/BinaryRecursiveBoundOverloadsAreClean.java,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_enclosing_binary_bound_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_binary_bound_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_enum_bound_negative.java]

Except where REQ-5888 follows javac in reading a class file's thrown
type variables otherwise than source, a Java invocation of a method Vlie
reads from a class file or from a Kotlin declaration MUST get the same
diagnostics, on the same lines with the same codes, and the same type as
the same invocation of the method declared in Java source, so
`Collections.max(List.of(new Object()))` reports the error that the
source declaration's call reports, and `ex.submit(() -> "x")` assigned
to `Future<Integer>` is checked against its target.

## REQ-5844

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When an explicitly typed Java lambda's target is a
wildcard-parameterized functional interface, Vlie MUST report the lambda
incompatible exactly when the parameterization JLS 18.5.3 infers from
the lambda's parameter types isn't a subtype of the target, or no such
parameterization exists, so
`Predicate<? super Number> p = (Integer i) -> true;` is an error and
`Predicate<? extends Number> p = (Integer i) -> true;` is not, as javac
25 decides.

## REQ-5845

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/eager.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_supplier_navigation_of_a_raw_result.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_wildcard_method_reference_result_resolved_first.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_captured_method_reference_result_release_26.java]

When a Java generic method invocation is an argument whose return type's
inference variable meets one of JLS 18.5.2.1's conditions for resolving
it before the enclosing inference, such as two lower bounds that are
different parameterizations of one generic class, Vlie MUST infer the
enclosing invocation with that variable resolved, so
`take(pick(arrayListOfString, arrayListOfInteger))` for
`<T> T pick(T, T)` and `<U> int take(List<U>)` reports nothing, as javac
25 does.

## REQ-5846

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lub_of_a_raw_operand_is_raw.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lub_of_a_raw_operand_is_raw_negative.java,
  tests/crates/vlie-inference-tests/tests/restored/supertypes.rs]

The least upper bound Vlie computes for a set of Java types MUST NOT
depend on the order of the types, so `pick3(li, ll, ln)` and
`pick3(ln, li, ll)` with `List<Integer> li`, `List<Long> ll` and
`List<Number> ln` give the same type (JLS 4.10.4). Intersection parts
MUST be ordered using declaration kinds in the active compilation's
class view.

## REQ-5847

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lub_reads_object_bounded_wildcards_as_unbounded_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_supplier_navigation_to_a_wildcard_target.java]

When the least upper bound of Java types names a generic class, each
type argument Vlie gives it MUST be the one javac 25 gives: an argument
that contains the others, or otherwise a wildcard bounded by their least
upper bound, so `pick(List.of("a"), List.of(1)).get(0)` can be assigned
to `Serializable` and to `Comparable<?>` (JLS 4.10.4).

## REQ-5848

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/fresh.rs,
  tests/diagnostics/java/08-type-compatibility/GenericBuilderResultCast.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

When resolving a set of Java inference variables from their proper
bounds gives an instantiation that contradicts the bound set, Vlie MUST
resolve them as fresh type variables, as JLS 18.4's second method does,
before it reports the inference as failed, so every invocation javac 25
infers through that method produces no error.

This fallback applies even where no known program outside
self-referential bounds reaches it, because JLS 18.4 mandates it as part
of inference variable resolution.

## REQ-5849

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-tests/tests/it/session/fixation.rs,
  tests/crates/vlie-inference-constraints-tests/tests/it/session/incorporation.rs,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When two bounds of Java inference variables conflict only through a
bound between the variables, Vlie MUST report J10002 where javac 25
reports `incompatible.bounds`, so `m("s", List.of(1))` for
`<T, U extends T> m(U, List<T>)` reports J10002, not J10003 (JLS
18.3.1).

## REQ-5850

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/ground.rs]

Nullness at any depth of a Java type, in a type argument or an array
element as at the top level, MUST NOT decide whether Java code converts,
subtypes or infers one type against another, so `eb(D::fp)` with
`FB<T> { T create(Supplier<@Nullable String> m); }`, junit's
`AssertTimeoutPreemptively` lines 66 to 85 and spring's
`BeanDefinitionPropertiesCodeGenerator` line 124, a `this::inst`
reference to a method with a `String[]` parameter, report nothing.

javac ignores type-use annotations in subtyping, and Java has one
nullness diagnostic, which nullness decides alone.

## REQ-5871

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_throwing_switch_lambda_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_completing_switch_lambda.java]

When a Java block lambda's body has no result expression and can't
complete normally, Vlie MUST accept it against a function type with any
result and infer nothing from that result, so
`select((Ty element) -> { throw new X(); })` against
`<R extends El> select(Filter<R>)` whose method returns `boolean`, as in
spoon's `FilterTest` line 1087, reports nothing (JLS 15.27.2, 18.2.1).

## REQ-5872

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When an argument of a Java invocation is a switch or conditional
expression whose results are explicitly typed lambdas or exact method
references, Vlie MUST find a candidate applicable exactly when each
result is compatible with that candidate's parameter, so
`m(switch (k) { default -> (String s) -> 1; })` against
`m(Function<String, Integer>)` and `m(ToIntFunction<Integer>)` selects
the `Function` method, as javac 25 does.

## REQ-7902

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs]

The common-supertype (LUB) computation MUST treat a postponed
builder-receiver variable (`TypeKind::InferVar` with
`InferVarFlavour::BuilderReceiver`, formerly `TypeKind::Postponed`) as
absorbing in both argument orders, so an unsolved postponed variable
never leaks into a call's result type. (representation from
crates/frontend/vlie-type-model/src/kind.rs, medium)

## REQ-7911

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

Java overload resolution MUST treat a `T...` parameter as variadic and a
`T[]` parameter as non-variadic.

## REQ-7922

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/MuJingSamReceiver_Java.java,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_implicit-it-sam.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_sam-constructor-lambdas-take-the-interfaces-parameters.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingSamReceiver_Binary.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingSamReceiver_Source.kt,
  tests/diagnostics/kotlin/11-call-application/SparkReceiverSamWrappers.kt,
  tests/layers/types/kotlin/SamConversion.kt,
  tests/layers/types/java/LambdaToKotlinInterfaceWithoutFun.java,
  tests/layers/types/kotlin/ImplicitIt.kt]

SAM conversion MUST type the converted lambda as the SAM interface type,
for any interface with exactly one abstract method.

## REQ-8550

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When a generic varargs method is called with loose arguments, as in
`Arrays.asList("a", "b", "c")`, type inference MUST bind the type
parameter from each argument's type against the varargs element type,
giving `List<String>`.

## REQ-8552

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

The source and bytecode generic-method-call paths SHOULD bind varargs
type parameters the same way.

## REQ-8553

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableCandidate_generic_overloaded_index_get.kt,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs]

A class-level and a method-level type parameter at the same positional
index, such as `Optional<T>`'s `T` and `orElseThrow`'s `X`, MUST be
solved independently, so method-level solving never overwrites the
class-level return type.

## REQ-8554

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: evaluation
- tests: [tests/crates/vlie-hir-tests/tests/it/scope_index_algorithm.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/declaration_erasure_and_scope.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/scope_resolution.rs,
  tests/crates/vlie-name-resolution-tests/tests/scope_lookup.rs,
  tests/crates/vlie-analysis-tests/tests/incremental_property.rs]

Repeated uses of a name in one scope SHOULD retrieve the reusable answer
in constant time from a per-scope name map. Building that answer SHOULD
read only the declarations of the requested name around the scope from
the body's scope index. Use-site conditions and caller-supplied types
are evaluated at the use. Per-scope visible-name and lookup memo entries
SHOULD be bounded by the number of scopes and the distinct names used in
them.

## REQ-8555

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every allocation-reduction change MUST report a before and after
allocation count, with any wall-time claim stated against each project's
own run-to-run spread.

## REQ-8556

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The `InferenceResult` returned by the tracked inference query MUST NOT
be allocated in a per-body scratch arena, because it outlives the body
walk.

## REQ-9302

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/joins.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/blocks.rs,
  tests/layers/types/java/JavaSwitchYieldExits.java,
  tests/layers/types/java/JavaJumpExits.java,
  tests/layers/types/java/JavaEnhancedSwitchExits.java,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_smart_cast_flow.kt]

When a guard's failing branch always diverges, as in
`if (x == null) return`, inference MUST keep the guard's narrowing for
the code after the guard.

## REQ-9311

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/10-type-inference/PclaAssignmentConstrainsBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaBodyConstructsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaConstructorArgumentsConstrainBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCrossBodyDelegation.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaImplicitFunctionReceiverConstrainBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaDelegateConventionConstraints.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaReceiverSemiFixationIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRejectedCandidateIsIsolated.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRelatedBuilderVariablesAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCommittedCallsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNullableOpenArgumentsAreClean.kt]

Builder-inference diagnostics MUST NOT flag an ordinary valid builder
call.

## REQ-9312

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs,
  tests/diagnostics/kotlin/06-resolution/ExtensionPropertyUnrelatedBuilderReceiverIsSkipped.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionUnrelatedBoundedBuilderReceiverIsSkipped.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadOnUnrelatedBuilderReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/PackageOfTypeAliasesAloneIsStarImported.kt,
  tests/diagnostics/kotlin/06-resolution/PackageOfTypeAliasesAloneQualifiesACall.kt,
  tests/diagnostics/kotlin/06-resolution/PackageOfTypeAliasesAloneQualifiesAName.kt,
  tests/diagnostics/kotlin/06-resolution/PackageQualifiedFunctionTypeAliasIsNoAbsentMember.kt,
  tests/diagnostics/kotlin/06-resolution/PackageQualifiedPropertyOnFunctionTypeBuilderReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/PackageQualifiedSuspendContextInBuilder.kt,
  tests/diagnostics/kotlin/06-resolution/PackageShadowedByValueInBuilderLambda.kt]

`vlie check` MUST NOT report an error diagnostic on code that compiles
cleanly with javac and kotlinc.

## REQ-6887

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_local-function-result.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_function-value-types-its-callbacks.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_nearest-invoked-value.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_receiver-invoked-value.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_zero-argument-invoked-value.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_star_function_supertype.kt,
  tests/layers/types/kotlin/ImplicitIt.kt,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/crates/vlie-inference-call-completion-tests/src/receiver_applicability.rs,
  tests/crates/vlie-inference-call-completion-tests/src/targets.rs]

A call to a Kotlin local function, from its own body too, and a call
through a value of a function type MUST have the declared or inferred
result as its type.

## REQ-6889

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_class-reference-result.kt]

Kotlin's `X::class` MUST have the type `KClass<X>` and `X::class.java`
the type `Class<X>`, for a simple, nested or qualified name `X`, with a
non-null `X`.

## REQ-6939

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_expected-type-of-constructor-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_safe-call-receiver-is-non-null.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_safe_receiver.kt]

The receiver of a Kotlin safe method call `x?.f()` or property access
`x?.field` MUST have the type of `x` without its null, so `it` in
`x?.let { }` holds no null. The parameters of a Kotlin constructor MUST
give its arguments their expected types in a call, in a supertype list
and in an object expression.

Without the first, every use of `it` in `x?.let { }` is reported as
nullable, and without the second a lambda passed to a constructor has no
parameter types and no receiver.

## REQ-6955

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_explicit-type-arguments-type-a-lambda.kt,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs]

When a Kotlin call writes as many type arguments as the callee declares
type parameters, the type inference MUST use them as the type
parameters' types to select the callee and to type the call's lambda
arguments.

## REQ-6961

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_branch-open-type-argument.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_branch-pair-empty-list.kt,
  tests/diagnostics/kotlin/10-type-inference/StandaloneBranchCompletion.kt,
  tests/diagnostics/kotlin/10-type-inference/BranchSelfTypeIntersectionTarget.kt,
  tests/diagnostics/kotlin/10-type-inference/TypeMismatch_complementary-branches.kt,
  tests/layers/types/kotlin/BranchOfUnknownType.kt,
  tests/layers/types/kotlin/BranchOpenTypeArguments.kt,
  tests/crates/vlie-inference-call-completion-tests/src/branches.rs]

When one branch of a Kotlin `if`, `when`, `try` or `?:` leaves a type
argument of its value unknown, the type of the whole expression MUST
take that argument from the branches that know it, also where each
branch knows an argument that another one leaves unknown. A branch whose
own type is an error MUST leave the type of an `if`, a `when` or a `?:`
to the other branches, in any order. A constructor call with a class
type argument that nothing decides MUST keep the ones that are known,
because Kotlin has no raw types.
