---
artifact: requirements
topic: control-flow
revised: 2026-12-30
---

# Control Flow requirements

## REQ-2700

- class: non-functional
- status: approved
- revised: 2026-12-30
- verification: static
- tests: [tests/crates/vlie-cfg-tests/tests/it/flow_body_queries.rs,
  tests/crates/vlie-cfg-tests/tests/it/flow_queries_and_memo.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/reachability_agreement/mod.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

CFG construction MUST materialize the shared structural HIR graph and
its typed flow decisions. The diagnostic builder MUST consume the typed
successors and their dead edges as explicit inputs to materialization,
without depending on the whole type-inference result.

## REQ-2701

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/builder_branch.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

When a `while`, `do`/`while` or basic `for` loop has a constant
condition, the CFG MUST keep only the edge that condition takes.

## REQ-2702

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/builder_branch.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The CFG MUST keep both branches of a source `if` statement reachable
whenever the `if` itself is reachable, even when its condition is a
constant.

## REQ-2703

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/builder_branch.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

When a label names a block, as in `outer: { for (...)... }`, the CFG
MUST NOT attach that label to a loop nested in the block.

## REQ-2704

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/builder_branch.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

A `break label` MUST transfer control to the point after the labeled
statement it names, whether that statement is a loop or a labeled block.

## REQ-2721

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The non-local jump check MUST NOT run on a Java file.

## REQ-2722

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/CannotInferLocalVariableType_self_reference.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/UninitializedVariable_declared_in_fallthrough_group_negative.java,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_syntax_error_in_other_body.kt,
  tests/diagnostics/java/21-definite-assignment-and-finality/UninitializedVariable_field_named_before_switch_block_local_negative.java]

The per-binding flow diagnostics (`J21001`, `K21001`, `J21002`,
`J21005`, `J21006`, `K21002`, `J21003` and `J21007`) MUST be reported
even when the body contains an `Expr::Missing` node elsewhere.

## REQ-2723

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/java/19-control-flow-jumps/CaseFallThrough_unreachable_switch.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement.java,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_syntax_error_in_other_body.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_syntax_error_in_other_body.kt,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings/UnusedVariable_recovery_in_body.kt]

When a function body contains an `Expr::Missing` node, the flow analysis
MUST NOT report the reachability or completion diagnostics `J20001`,
`K20003`, `J20003`, `K20001`, `J20006`, `J20007` or `J22001`, the
liveness diagnostics `J50002`, `J50003` or `K29001` to `K29004`, or
`K19009` for a `return` in a lambda, for that body.

## REQ-2724

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/dataflow_solver.rs,
  tests/crates/vlie-cfg-model-tests/tests/it/dominance_algorithms.rs]

The dataflow solver and the dominator computation MUST stop after at
most 10,000 fixpoint rounds and return their last state.

## REQ-2725

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: static
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/ssa.rs]

The SSA renaming walk over the dominator tree MUST NOT use native call
recursion.

## REQ-2726

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: static
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/bitset.rs,
  tests/crates/vlie-cfg-model-tests/tests/it/callback_assignment.rs,
  tests/crates/vlie-cfg-model-tests/tests/it/dominance_algorithms.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Every dataflow operation over a CFG MUST be total, with no case that
panics.

## REQ-2727

- class: non-functional
- status: approved
- revised: 2026-12-22
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

CFG construction for one function body SHOULD take less than 1 ms.

## REQ-2728

- class: non-functional
- status: approved
- revised: 2026-12-22
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

Definite-assignment analysis of one function body SHOULD take less than
0.5 ms.

## REQ-2729

- class: non-functional
- status: approved
- revised: 2026-12-22
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

Liveness analysis of one function body SHOULD take less than 0.5 ms.

## REQ-2730

- class: non-functional
- status: approved
- revised: 2026-12-22
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

Reachability analysis of one function body SHOULD take less than 0.1 ms.

## REQ-2733

- class: non-functional
- status: approved
- revised: 2026-12-30
- verification: static
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application/receiver_stability.rs,
  tests/crates/vlie-inference-tests/tests/restored/refinements.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Smart casts and local nullability narrowing MUST be computed during type
inference, not by the CFG analyses.

## REQ-2734

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Flow diagnostics MUST be computed for each function body independently
of every other body in the file.

## REQ-2735

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-cfg-model-tests/tests/it/definite_assignment.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs]

Definite-assignment analysis MUST treat every function parameter as
definitely assigned at the function's entry.

## REQ-2736

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Kotlin flow analysis MUST analyze every catch block and finally block of
a try expression from the state before the try met with every state
inside the try block, whatever the try block contains.

kotlinc reports
`var x: Int; try { x = 1 } catch (e: RuntimeException) { println(x) }`
as reading an uninitialized variable and gives no unreachable-code
warning for the catch block of an empty try, so a catch reached only
from calls inside the try misses the first and reports the second.

## REQ-2850

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The analyzer MUST classify a type as a checked exception exactly when it
is a subtype of `java.lang.Throwable` and of neither
`java.lang.RuntimeException` nor `java.lang.Error`.

## REQ-2851

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When `java.lang.Throwable` does not resolve, the analyzer MUST NOT
report any checked-exception diagnostic.

## REQ-7170

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The inspection-level dataflow analysis SHOULD enforce a deterministic
hard step budget per analyzed method rather than a wall-clock timeout,
because bounding steps keeps the IDE responsive on pathological
control-flow graphs while preserving Salsa query determinism and
memoization.

## REQ-7171

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The dataflow worklist MUST terminate on every function body, merging
states at join points so the number of tracked states stays bounded.

## REQ-7551

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/reachability.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_later_findings.java,
  tests/diagnostics/java/21-definite-assignment-and-finality,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_dead_code_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_do_while_condition_after_jump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_every_arm_jumps.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_jump_in_condition_or_operand.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_dead_code_after_jump.kt,
  tests/layers/flow/kotlin/DeadCodeAfterJump.kt]

The flow stage MUST keep unreachable and erroneous nodes in the CFG and
analyze their successors, so later diagnostics still surface.

## REQ-7555

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs]

The flow analyzer MUST report every flow finding in a function body, not
stop at the first.

## REQ-7556

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The analyzer MUST NOT report Kotlin unreachable code as an error, since
kotlinc treats `UNREACHABLE_CODE` as a warning while javac treats an
unreachable statement as an error.

## REQ-7557

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhenBinaryEnumSubject.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhenStatementOverFiniteSubject.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_declared_subject.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/WhenRuledOutByDataFlowIsClean.kt,
  tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs]

When a Kotlin `when` statement over an enum, sealed, or Boolean subject
has no `else` and does not cover every case, the analyzer MUST report an
error.

## REQ-7560

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Checked-exception diagnostics MUST match each thrown type against the
declared type of each catch clause.

## REQ-7900

- class: non-functional
- status: approved
- revised: 2026-12-30
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/crate_layering.rs]

Type inference MUST NOT depend on the diagnostic graph of
`vlie-cfg-queries`. Inference MAY construct and read its own
control-flow graph.

## REQ-8580

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/builder_control.rs,
  tests/crates/vlie-cfg-model-tests/tests/it/cfg.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-hir-tests/tests/it/flow_skeleton_internals.rs,
  tests/crates/vlie-hir-tests/tests/it/query_api/flow.rs,
  tests/crates/vlie-testsuite/tests/reachability_agreement/mod.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Every Java or Kotlin body MUST materialize as a basic-block control-flow
graph with a single entry and a single exit.

## REQ-8581

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-cfg-model-tests/tests/it/builder_exception.rs,
  tests/crates/vlie-cfg-model-tests/tests/it/builder_expr.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-hir-tests/tests/it/flow_skeleton_internals.rs,
  tests/crates/vlie-hir-tests/tests/it/query_api/flow.rs,
  tests/layers/flow/java/StagedJumps.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/YieldRunsFinallyIsClean.java,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_elvis_null_only.kt,
  tests/crates/vlie-testsuite/tests/reachability_agreement/mod.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The control-flow graph MUST give `if`, loops, `break`, `continue`,
`return`, `throw`, and `try`, `catch`, and `finally` their correct
edges, with each throwing statement edged to its enclosing handler. The
structural graph MUST retain the correct pending continuations through
shared `finally` regions. Diagnostic materialization MUST preserve those
routes by duplicating cleanup for normal and abrupt exits.

## REQ-8583

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-cfg-model-tests/tests/it/liveness.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-cfg-tests/tests/it/liveness.rs,
  tests/diagnostics/java/50-unused-code,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings]

Liveness analysis MUST report unused locals and dead stores in Java and
Kotlin.

## REQ-8585

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Editing one function body MUST recompute only that function's
control-flow graph.

## REQ-8587

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/liveness.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

The project configuration MUST be able to disable the unused-variable
and unreachable-code warnings and override their severity per code.

## REQ-8589

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-cfg-model-tests/tests/it/builder_exception.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

A `catch` clause missing its exception type MUST be wired into the
control-flow graph the same way as a well-typed one.

## REQ-8591

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

A failure in one function's, variable's, or analysis's flow computation
MUST NOT stop flow diagnostics for the others.

## REQ-9306

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-cfg-model-tests/tests/it/builder_exception.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/layers/flow/java/StagedJumps.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/YieldRunsFinallyIsClean.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/AssignedAcrossFinallyJumpTargets.java]

When a `break`, `continue`, `return`, or `yield` leaves a
`try... finally`, the CFG MUST route it through each crossed `finally`
block before its target.
