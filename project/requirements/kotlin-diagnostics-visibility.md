---
artifact: requirements
topic: kotlin-diagnostics-visibility
revised: 2026-12-19
---

# Kotlin Diagnostics Visibility requirements

## REQ-5751

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/04-visibility-and-access/ExposedInTypeArgument.kt, tests/diagnostics/kotlin/04-visibility-and-access/ExposedPropertyAndParam.kt, tests/diagnostics/kotlin/04-visibility-and-access/ExposedReturnType.kt]

When a type named in a Kotlin declaration's header is internal or private and strictly less visible than the declaration's effective visibility, the semantic analysis MUST report K04001 ExposedVisibility.

## REQ-5752

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/diagnostics/kotlin/04-visibility-and-access/InvisiblePrivateFromOtherClass.kt, tests/diagnostics/kotlin/04-visibility-and-access/InvisiblePrivateTopLevelFromSamePackage.kt, tests/diagnostics/kotlin/04-visibility-and-access/InvisiblePrivateTopLevelViaImport.kt, tests/diagnostics/kotlin/04-visibility-and-access/InvisibleInternalAcrossCompilations.kt, tests/diagnostics/kotlin/04-visibility-and-access/InternalThroughRefinedFriendIsClean.kt, tests/diagnostics/kotlin/04-visibility-and-access/ExtensionBesideInaccessibleMemberIsClean.kt, tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleFunctionTypedPropertyCallIsFlagged.kt, crates/vlie-service/src/invisible_reference_tests.rs]

When a Kotlin member access on a directly typed receiver resolves to a private member outside its declaring class, to a protected member outside its owner and subtypes, or to an internal source member outside the compilation’s refinement and friend access, the semantic analysis MUST report K04002 InvisibleReference.

A call that an extension in scope answers in the inaccessible member's place MUST NOT report K04002, as kotlinc selects the extension.

Hover and go to definition on a reference that K04002 flags MUST answer with the declaration the reference names.

## REQ-5753

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterFromOtherClass.kt, tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterViaParam.kt, tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterViaThisSubclass.kt]

When Kotlin code outside a property's declaring class assigns to a readable property on a directly typed receiver whose setter is private, the semantic analysis MUST report K04003 InvisibleSetter.

## REQ-5754

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleTypeBareReference.kt, tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleTypeRecoveryContinues.kt, tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleTypeViaQualifiedChain.kt]

When a bare or qualified Kotlin type reference resolves to a type whose own access modifier forbids use at the reference site, the type inference MUST report K04004 InaccessibleType.
