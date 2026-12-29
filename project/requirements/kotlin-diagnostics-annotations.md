---
artifact: requirements
topic: kotlin-diagnostics-annotations
revised: 2026-12-29
---

# Kotlin Diagnostics Annotations requirements

## REQ-6301

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/15-annotations/ConstructorCallIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/MemberFunctionCallIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/PropertyReadIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/ExplicitReceiverRequiresOptIn.kt,
  tests/diagnostics/kotlin/15-annotations/ClasspathMarkerRequiresOptIn.kt,
  tests/diagnostics/kotlin/15-annotations/WarningLevelIsNotFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/ConstantLevelOnProperty.kt,
  tests/diagnostics/kotlin/15-annotations/UnresolvedOptInUseIsSilent.kt,
  tests/diagnostics/kotlin/15-annotations/DefaultLevelWithConstantMessage.kt,
  tests/diagnostics/kotlin/15-annotations/OptInAnnotationSuppressesUsage.kt,
  tests/diagnostics/kotlin/15-annotations/OptInOnEnclosingDeclarationIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/OptInOnOneStatementLeavesTheNextFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/OptInOnUseSiteIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/FileOptInSuppressesUsage.kt,
  tests/diagnostics/kotlin/15-annotations/InheritedMemberOfOptedInSubclassIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/MarkedClassNamedByAliasIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/MarkedClassOfReceiverIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/PropagatedMarkerSuppressesUsage.kt,
  tests/diagnostics/kotlin/15-annotations/TopLevelFunctionCallIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/NestedClasspathMarkerRequiresOptIn.kt,
  tests/diagnostics/kotlin/15-annotations/ExplicitReceiverOptInIsClean.kt,
  crates/vlie-analysis/src/hir/kotlin/optin.rs]

When a resolved Kotlin call or property read reaches a source or
classpath API marked with an error-level opt-in requirement and neither
an enclosing opt-in, a propagated marker nor the compiler's `-opt-in`
option covers it, HIR analysis MUST report K15001 OptInUsageError. An
omitted marker level defaults to ERROR.
