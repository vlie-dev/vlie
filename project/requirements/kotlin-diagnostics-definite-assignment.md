---
artifact: requirements
topic: kotlin-diagnostics-definite-assignment
revised: 2026-12-30
---

# Kotlin Diagnostics Definite Assignment requirements

## REQ-6601

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedPropertyBesideCapturedFunction.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_assigned_on_one_path.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_assigned_read_in_dead_code.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_after_finally.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_after_infinite_loop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_in_each_body_kind.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_loop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_do_while_condition_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_every_arm_jumps.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_exhaustive_when_assignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_java_exhaustive_when.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_java_sealed_below_java_17.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_java_sealed_not_covered.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_jump_in_condition_or_operand.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_jump_inside_expression.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_lambda_not_run_in_place.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_lambda_not_run_in_place_suspend.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_lateinit_local.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_lateinit_local_val.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_local_of_nested_body.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_local_without_value.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_non_exhaustive_when.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_nothing_branch.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_read_before_assignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_read_in_dead_code.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_read_in_when_condition.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_safe_invocation_operand.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_stdlib_in_place_lambda.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_dead_code_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_diverging_initializer.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ExplicitLambdaLabelHidesImplicitOne.kt,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_inline_loop_exit_after_assertion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_extension-receiver.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NestedInPlaceLambdaNeverCompletes.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_elvis_null_only.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/InPlaceLambdaEarlyReturnAssignsValIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/NestedLambdaReturnAssignsValIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/NestedLambdaReturnSkipsAssignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariableSelectedCallee.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_in_place_lambda_paths.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_arm_after_else_completes.kt]

When a read of a Kotlin local is not preceded by an assignment on every
path, the flow analysis MUST report K21001 UninitializedVariable unless
the local carries the `lateinit` modifier, including invalid `lateinit`
declarations that report their own modifier error. A read after a jump
retains the facts at the jump. A property read that reports K10001 under
the cycle rule in REQ-6051 MUST be excluded from K21001.

## REQ-6602

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-inference-candidate-mapping-tests/tests/it/setter_access/java_and_scripts.rs,
  tests/diagnostics/kotlin/06-resolution/ImplicitReadLocalFunctionsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_init-block-property-parameter-means-the-property.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_after_finally.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_after_infinite_loop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_loop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_do_while_condition_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_jump_in_condition_or_operand.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_local_of_nested_body.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_assignment_plugin_not_configured.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_compound_with_value_operator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_compound_without_assign_operator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_dead_code_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_dead_code_after_jump_dead_code_after_return_of_value.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_diverging_initializer.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_inapplicable_assign.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_java_property_undecided_compound.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_in_place_lambda_paths.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_java_property_without_setter.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_local_under_assignment_plugin.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_overloaded_assignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_overloaded_binary_class.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_parameter_reassigned.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_val_local_reassigned.kt,
  tests/diagnostics/kotlin/17-smart-casts/IntersectionPropertyWrite.kt,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings/AssignedValueIsNeverRead_assignment_operator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DslReceiverConformanceAssignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DslReceiverConformanceBinarySam.kt]

When Kotlin code writes to a val that may already be assigned, or writes
to any parameter, the flow analysis MUST report K21002 ValReassignment.
A write after a jump retains the facts at the jump. The possible
assignments of a called-in-place lambda follow its normal, exceptional,
and non-local exits. The type inference MUST report K21002 for a write
to the property of a Java getter that has no setter (REQ-9971). Where a
compilation configures the assignment compiler plugin, an `=` that the
plugin turns into a call of `assign` is no write.

## REQ-6603

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignOnSmartCastReceiver.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_call_result_target.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_compound_without_assign_operator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_extension_assign_operator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_incompatible_argument.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_literal_target.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_member_assign_operator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_missing_operator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_unrelated_receiver.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/VariableExpected_wrong_arity.kt]

When the left side of a Kotlin simple assignment (`=`) is a literal,
call result, operator expression, `this`, `if`, or `when`, the syntax
analysis MUST report K21003 VariableExpected. When the left side of a
Kotlin augmented assignment (`+=`, `-=`, `*=`, `/=`, `%=`) is a
definitely non-lvalue expression whose resolved type provably lacks a
matching `*Assign` member or in-scope extension operator, type inference
MUST report K21003 VariableExpected; augmented assignments with an
applicable `*Assign` operator MUST be accepted. A same-named source
declaration MUST qualify as an operator and accept the receiver and
right operand to satisfy the assignment.
