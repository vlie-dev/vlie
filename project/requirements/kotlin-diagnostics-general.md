---
artifact: requirements
topic: kotlin-diagnostics-general
revised: 2026-12-27
---

# Kotlin Diagnostics General requirements

## REQ-6220

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-parameter-edits-tests/tests/it/parameter_edits/defaults.rs,
  tests/crates/vlie-ide-parameter-edits-tests/tests/it/parameter_edits/defaults.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs]

Vlie MUST provide Kotlin `quickfix` code actions for core compiler
errors, Kotlin-specific semantic refactorings, and Kotlin advisory
inspections with deterministic, validated workspace edits.

## REQ-7300

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_function_over_sam.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_generic_override.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_review.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_dispatch_tower.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_implicit_dispatch_extension_property_call.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_local_class_constructors.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_sum-of-callback-inputs.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_infer-check-not-null-stdlib.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_infer-check-not-null.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_qualified_leaf_safe_cast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_nested_safe_cast_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_elvis_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_non_null_proofs.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard_escaped.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_origins.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_selector_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_do_while_skipped_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_inline_loop_exit_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_dead_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_do_while_reachable_exits.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_empty_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_inline_loop_exit_after_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_compound_condition.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/TypeMismatch_increment_result_smart_cast.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/TypeMismatch_initializer_type.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/WhenRuledOutByDataFlowIsClean.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/WhenRuledOutThroughAliasIsClean.kt]

When Vlie reports a Kotlin compiler-level error or warning, the report
MUST agree with the Kotlin specification on whether the code is in
error.
