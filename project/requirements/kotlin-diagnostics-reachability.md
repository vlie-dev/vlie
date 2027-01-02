---
artifact: requirements
topic: kotlin-diagnostics-reachability
revised: 2026-12-30
---

# Kotlin Diagnostics Reachability requirements

## REQ-6551

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/20-reachability-and-returns/NestedInPlaceLambdaNeverCompletes.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_alias_imports_negative.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_if_without_else.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_java_result_of_nothing.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_labeled_loop_jump.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_break_in_when.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_elvis_null_only.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_exhaustive_when_return.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_nothing_call.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_one_branch_diverges.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_open_type_when.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_nothing_value.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_required_lambda.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_object_expression_function.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_java_sealed_not_covered.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_break_leaves_the_loop.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_arm_after_else_completes.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_postponed_lambda.kt]

When a reachable path of a Kotlin block-body function declared to return
a type other than Unit or Nothing reaches the closing brace without
returning, the flow analysis MUST report K20001
NoReturnInFunctionWithBlockBody.

## REQ-6552

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_explicit_type_gate.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_explicit_type_gate_accepted.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_implicit_type.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_local_property_initializer.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_implicit_local_property_before_forbid.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_implicit_local_property.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_object_property_getter.kt,
  tests/crates/vlie-syntax-check-kotlin-tests/src/control_flow.rs]

When an unlabeled explicit return targets an expression-body Kotlin
function outside a nested return frame or local property initializer,
syntax analysis MUST report K20002 ReturnInFunctionWithExpressionBody if
the function has no written return type or
`AllowReturnInExpressionBodyWithExplicitType` (default from Kotlin 2.3)
is disabled. For a return inside a local property initializer, including
a when-subject variable, syntax analysis MUST report K20002 exactly when
the function has no written return type and both that feature and
`ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases` (default from
Kotlin 2.5) are enabled. The earlier compatibility phases admit these
local-property returns without an error-level K20002 (REQ-9716).

## REQ-6593

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_return.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_exhaustive_when_return.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_code_after_for_loop.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_nothing_call.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_nothing_value.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_required_lambda.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_unresolved_receiver.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_nothing_call_with_non_local_loop_jump.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_inline_loop_exit_after_assertion.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NestedInPlaceLambdaNeverCompletes.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_dead_join.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_after_postponed_lambda.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_default_off.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_wextra.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_in_place_lambda_paths.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_short_circuit_and_elvis_in_dead_code.kt]

When a Kotlin function's control-flow graph has expressions with no path
from entry and the warning K20003 UnreachableCode is on, the flow
analysis MUST report it once, at the earliest such expression. Every
kotlinc from 2.0 on reports `UNREACHABLE_CODE` only under `-Wextra`, so
the warning is off by default (REQ-9721).
