---
artifact: requirements
topic: kotlin-diagnostics-annotations
revised: 2026-12-31
---

# Kotlin Diagnostics Annotations requirements

## REQ-6301

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_binary.rs,
  tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_markers.rs,
  tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_options.rs,
  tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_receivers.rs,
  tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_scopes.rs,
  tests/diagnostics/kotlin/15-annotations/CapturedAliasReceiverIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_class_opt_in.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_marked_class_member.kt,
  tests/diagnostics/kotlin/15-annotations/CompilerOptionOptInOtherMarkerStillFires.kt,
  tests/diagnostics/kotlin/15-annotations/CompilerOptionOptInSuppressesUsage.kt,
  tests/diagnostics/kotlin/15-annotations/DataCopyInGenericCallbacksIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/InheritedMemberOfOptedInSubclassIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/InheritedPublicMemberFromExperimentalSuperclassIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/LocalOptInScope.kt,
  tests/diagnostics/kotlin/15-annotations/MarkedClassNamedByAliasIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/MarkedClassOfReceiverIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/ModuleOptInSuppressesUsage.kt,
  tests/diagnostics/kotlin/15-annotations/ObjectOfMarkedSuperclassIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/OptInOnEnclosingDeclarationIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/OptInOnOneStatementLeavesTheNextFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/OptInOnUseSiteIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_bare_property.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_classpath_marker.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_contract_suppression.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_constant_level_property.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_constructor_call.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_default_level_constant_message.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_explicit_receiver_call.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_file_opt_in.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_function_opt_in.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_implicit_member_call.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_level_of_another_enum.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_nested_classpath_marker.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_propagated_marker.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_top_level_call.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_unresolved_call.kt,
  tests/diagnostics/kotlin/15-annotations/PropertyUseSiteTargetOptInBoundary.kt,
  tests/diagnostics/kotlin/15-annotations/StatementOptInSuppressesUsage.kt,
  tests/diagnostics/kotlin/15-annotations/PropertyDelegateAndInitializerOptInIsClean.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_warning_level.kt]

When a resolved Kotlin call or property read reaches a source or
classpath API marked with an error-level opt-in requirement and no
enclosing opt-in, propagated marker or module compilation option
(`-opt-in`) that names the marker covers it, HIR analysis MUST report
K15001 OptInUsageError. An omitted marker level defaults to ERROR.
