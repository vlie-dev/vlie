---
artifact: requirements
topic: kotlin-diagnostics-control-flow-jumps
revised: 2026-12-29
---

# Kotlin Diagnostics Control Flow Jumps requirements

## REQ-6501

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/BreakOutsideLoop_no_loop.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakInNonInlineLambda_local_class.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakInNonInlineLambda_local_function.kt]

When an unlabeled Kotlin break has no enclosing loop, the syntax
analysis MUST report K19001 BreakOutsideLoop.

## REQ-6502

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/ContinueOutsideLoop_no_loop.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueInNonInlineLambda_local_function.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueInNonInlineLambda_object_literal.kt]

When an unlabeled Kotlin continue has no enclosing loop, the syntax
analysis MUST report K19002 ContinueOutsideLoop.

## REQ-6503

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnOutsideFunction_class_init.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnOutsideFunction_object_declaration.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnOutsideFunction_object_literal.kt]

When an unlabeled Kotlin return is not inside a function, anonymous
function, property accessor, or secondary constructor, or is in a
parameter default, the syntax analysis MUST report K19003
ReturnOutsideFunction.

## REQ-6504

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedLabel_break.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedLabel_continue.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedLabel_label_in_other_function.kt]

When a labeled Kotlin break or continue inside a loop names a label that
no enclosing construct defines, the syntax analysis MUST report K19004
UndefinedLabel.

## REQ-6505

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a labeled Kotlin break or continue binds to a labeled construct
that is not a loop, the syntax analysis MUST report K19005
NotALoopLabel.

## REQ-6506

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/label.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/NotAFunctionLabel_label_on_a_call.kt]

When a labeled Kotlin return binds to an explicit label on a loop, a
call or any other expression that isn't a function literal or an
anonymous function, the syntax analysis MUST report K19006
NotAFunctionLabel.

## REQ-6507

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/MultipleLabelsForbidden_two_labels.kt,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin statement carries more than one label, the syntax analysis
MUST report K19007 MultipleLabelsForbidden at each label that another
label follows.

## REQ-6509

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/flow_jumps.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_invoke_inline_setter_param.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_invoke_in_inline_context.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_invoke_in_standalone_lambda.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_android_consumer.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_get_or_else.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_jvm_consumer.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_map_values.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_platform_views.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_crossinline_parameter.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_expression_body.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_local_function.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_noinline_parameter.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_non_inline_inside_inline.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_refining_platform_view.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_refining_platform_view_android.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_vararg_lambda_and_trailing_inline.kt,
  tests/crates/vlie-tests/tests/it/multiplatform.rs,
  tests/crates/vlie-tests/tests/it/multiplatform/inline_callables.rs]

When an unlabeled Kotlin return, or one labeled with the name of the
function around it, must cross a lambda frame that is not
inline-transparent to reach its function, or when an enclosing inline
function's inlinable non-`crossinline` functional parameter is invoked
in a non-inline context or forwarded to a `crossinline` parameter or
from a non-inline context, the flow analysis MUST report K19009
ReturnNotAllowed. When the function a label names is outside another
function or class, the semantic analysis MUST report it.

## REQ-6510

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/label.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakInNonInlineLambda_crossinline_parameter.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakInNonInlineLambda_noinline_parameter.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakInNonInlineLambda_non_inline_function.kt]

When a Kotlin `break` reaches its target loop only by crossing a local
function, class, object, or a lambda or anonymous function that is not
inline-transparent (the callee is not `inline`, or the parameter is
`noinline` or `crossinline`), the analysis MUST report K19010
NonLocalBreakInNonInlineLambda.

## REQ-6511

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueInNonInlineLambda_after_nested_loop.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueInNonInlineLambda_crossinline_parameter.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueInNonInlineLambda_noinline_parameter.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueInNonInlineLambda_non_inline_function.kt]

When a Kotlin `continue` reaches its target loop only by crossing a
local function, class, object, or a lambda or anonymous function that is
not inline-transparent (the callee is not `inline`, or the parameter is
`noinline` or `crossinline`), the analysis MUST report K19011
NonLocalContinueInNonInlineLambda.

## REQ-6548

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/label.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/DuplicateLabel_beside_errors.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/DuplicateLabel_nested_loops.kt]

When a Kotlin label reuses a name already bound by an enclosing labeled
construct, the syntax analysis MUST report the warning K19008
DuplicateLabel at the inner label.
