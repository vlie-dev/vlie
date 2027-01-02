---
artifact: requirements
topic: kotlin-diagnostics-exhaustiveness
revised: 2026-12-30
---

# Kotlin Diagnostics Exhaustiveness requirements

## REQ-6652

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/22-exhaustiveness/MultipleElseBranches_guarded_else.kt.gold,
  tests/diagnostics/kotlin/22-exhaustiveness/MultipleElseBranches_second_else.kt]

When a Kotlin when contains more than one else branch without a guard,
the syntax analysis MUST report K22002 MultipleElseBranches at each else
after the first.

## REQ-6653

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_arm_after_else_completes.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/ElseBranchNotLast_else_before_entry.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/MultipleElseBranches_guarded_else.kt.gold]

When an entry follows an else branch without a guard in a Kotlin when,
the syntax analysis MUST report K22003 ElseBranchNotLast.

## REQ-6654

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/value_required.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/22-exhaustiveness/EmptyWhenExpression_empty_body_loop_headers.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/EmptyWhenExpression_empty_body_loop_recovery.kt,
  tests/layers/items/kotlin/EmptyBodyLoopHeaderWhen.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/EmptyWhenExpression_recovered_loop_bodies.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/EmptyWhenExpression_loop_bodies.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/EmptyWhenExpression_expression_body.kt]

When a Kotlin when with no entries appears in a value-required position,
the syntax analysis MUST report K22004 EmptyWhenExpression.

## REQ-6655

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs,
  tests/diagnostics/kotlin/22-exhaustiveness/DestructuringInWhenSubject_destructuring.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/IllegalDeclarationInWhenSubject.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/IllegalDeclarationInWhenSubject_negative.kt,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin `when` subject declares anything but one named `val` with
an `=` initializer, that is a `var`, a destructuring declaration, a
delegated property, or a variable with no initializer, the syntax
analysis MUST report K22005 IllegalDeclarationInWhenSubject, because
kotlinc rejects each with `ILLEGAL_DECLARATION_IN_WHEN_SUBJECT`.

## REQ-6656

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_expression_body.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_initializer.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_return_value.kt]

When a Kotlin when without a subject is used in a value-required
position, has at least one branch, and has no else, the syntax analysis
MUST report K22006 NoElseInWhen.

## REQ-6657

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_alternative_write.kt]

When a Kotlin when without a subject has a guarded or comma-separated
entry, or any entry combines a comma-separated condition with a guard,
the syntax analysis MUST report K22007 WhenStructureError at that entry.
