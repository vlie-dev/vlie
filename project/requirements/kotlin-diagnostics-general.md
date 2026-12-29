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
  [crates/vlie-service/src/refactor/change_signature/tests/defaults.rs,
  crates/vlie-service/src/fixes/harness.rs]

Vlie MUST provide Kotlin quick fixes for core compiler errors,
Kotlin-specific semantic refactorings, and Kotlin advisory inspections
with deterministic, validated workspace edits.

## REQ-7300

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_local_class_constructors.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_function_over_sam.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_review.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_generic_override.kt,
  tests/diagnostics/kotlin/11-call-application/SumOfCallbackInputsClean.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_implicit_dispatch_extension_property_call.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_dispatch_tower.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/IncrementResultSmartCast.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/IncrementResultSmartCastIsFlagged.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileBreakExit.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileConditionExit.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileReachableExits.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileExitNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastInlineLoopExitsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastInlineLoopExitsIsFlagged.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastLoopCompoundConditionsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDeadLoopJoin.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastNullGuardClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastNullGuardNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastNullOriginsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastNullOriginsWrites.kt,
  tests/diagnostics/kotlin/17-smart-casts/NestedSafeCastNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastNonNullProofsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastElvisWriteIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastSelectorWriteNearMiss.kt,
  tests/diagnostics/kotlin/12-nullability/InferCheckNotNull.kt,
  tests/diagnostics/kotlin/12-nullability/InferCheckNotNullStdlibIsClean.kt]

When Vlie reports a Kotlin compiler-level error or warning, the report
MUST agree with the Kotlin specification on whether the code is in
error.
