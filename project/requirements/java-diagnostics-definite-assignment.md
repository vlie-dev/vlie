---
artifact: requirements
topic: java-diagnostics-definite-assignment
revised: 2026-12-30
---

# Java Diagnostics Definite Assignment requirements

## REQ-5000

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_after_a_switch_that_completes.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_read_in_unreachable_code.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_pattern_after_exhaustive_switch_negative.java,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/diagnostics/java/21-definite-assignment-and-finality/YieldRunsFinallyIsClean.java]

When a local variable in a file without syntax errors is read at a point
where it is not definitely assigned on every path, the flow analysis
MUST report J21001 VariableMightNotBeInitialized.

## REQ-5001

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/FinalVariableMightAlreadyBeAssigned.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_after_a_switch_that_completes.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/FinalVariableMightAlreadyBeAssigned_assigned_twice_in_unreachable_code.java]

When a write outside any loop targets a `final` local that is possibly
but not definitely assigned on the incoming paths, the flow analysis
MUST report J21002 FinalVariableMightAlreadyBeAssigned.

## REQ-5002

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/FinalVariableAssignedInLoop.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_after_a_switch_that_completes.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/FinalVariableAssignedInLoop_declarationResets_negative.java]

When an assignment or increment inside a loop targets a `final` local
declared before that loop, the flow analysis MUST report J21003
FinalVariableAssignedInLoop.

## REQ-5003

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/FinalFieldNotInitializedInDefaultConstructor.java]

When a class declaring no constructor and no instance initializer has a
blank `final` instance field with no initializer, the semantic analysis
MUST report J21004 FinalFieldNotInitializedInDefaultConstructor at the
field's declarator.

## REQ-5004

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/FinalParameterAssignment.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/FinalParameterAssignment_lambda_param.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/FinalParameterAssignment_lambda_param_negative.java]

When a method writes to a parameter declared `final`, the flow analysis
MUST report J21005 FinalParameterAssignment.

## REQ-5006

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/NonEffectivelyFinalCapture.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/NonEffectivelyFinalCapture_negative.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/NonEffectivelyFinalCapture_pattern_after_exhaustive_switch.java]

When a lambda body reads an enclosing local that is written more than
once, or an enclosing parameter that is reassigned, the flow analysis
MUST report J21007 NonEffectivelyFinalCapture once per captured binding.

## REQ-5007

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/AssignmentToFinal_catch_parameter_negative.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/AssignmentToFinal_pattern_variable_negative.java]

The flow analysis MUST NOT report J21006 AssignmentToFinal for a write
to a pattern variable without an explicit `final` or to a single-type
catch parameter.

## REQ-5394

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs]

When a `case` guard assigns with `=` a local variable it does not
declare, or a field, type inference MUST report J21008
GuardAssignsOuterVariable at the assignment's target, a flow-stage Error
a body with an attribution Error drops, because javac 25 reports
`compiler.err.cannot.assign.not.declared.guard` there (Java Language
Specification 14.11.1).

## REQ-5395

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural

When an assignment, compound assignment, increment or decrement targets
a resource variable a try-with-resources statement declares in its
header, type inference MUST report J21009 TryResourceAssignment at the
target in place of J21006, because javac 25 reports
`compiler.err.try.resource.may.not.be.assigned` there (Java Language
Specification 14.20.3).

## REQ-5396

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal_binary_field.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal_binary_final_field_negative.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal_field.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal_field_negative.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal_negative.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal_recovery.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/TryResourceNotEffectivelyFinal_unresolved.java]

When a try-with-resources resource names a local variable that is
neither final nor effectively final, or a field that is not final, the
flow analysis MUST report J21010 TryResourceNotEffectivelyFinal at the
resource, because javac 25 reports
`compiler.err.try.with.resources.expr.effectively.final.var` there (Java
Language Specification 14.20.3).

## REQ-6027

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/AssignmentToFinal.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/AssignmentToFinal_multicatch_parameter.java]

Flow analysis MUST report J21006 AssignmentToFinal when a write targets
a `final` local variable or a multi-catch parameter that is already
definitely assigned at the write, because javac 25 reports
`compiler.err.cant.assign.val.to.var` there (Java Language Specification
4.12.4).

## REQ-6028

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/AssignmentToFinal_field_in_method.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/AssignmentToFinal_field_negative.java]

Type inference MUST report J21006 AssignmentToFinal at the target when a
write targets a `final` field from code that may not initialize it (such
as a method, another class, or a target other than the simple name or
`this.name`), or targets a constant field anywhere, because javac 25
reports `compiler.err.cant.assign.val.to.var` there (Java Language
Specification 4.12.4, 8.3.1.2).
