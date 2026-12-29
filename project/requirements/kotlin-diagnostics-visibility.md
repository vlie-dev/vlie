---
artifact: requirements
topic: kotlin-diagnostics-visibility
revised: 2026-12-19
---

# Kotlin Diagnostics Visibility requirements

## REQ-5751

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/AnnotatedTypeRef_exposed_parameter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/AnnotatedTypeRef_inaccessible_parameter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedInTypeArgument.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedPropertyAndParam.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedReturnType.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedByConstructor.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedSupertypeKind.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedProtectedType.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ProtectedExposureIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ProtectedOverloadExposureIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposureInNamesakeNestIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/LocalDeclarationsExposeNothingIsClean.kt]

When a type named in a Kotlin declaration's header is private, internal
or `protected`, itself or through a class around it, and some code that
can use the declaration can't use the type, the semantic analysis MUST
report K04001 ExposedVisibility. A constructor parameter MUST be
compared with the constructor's visibility and a `val` or `var`
parameter with its property's too. A supertype MUST be compared only
when a class extends a class or an interface extends an interface.

## REQ-5752

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/ExtensionBesideHiddenMemberIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisiblePrivateFromOtherClass.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisiblePrivateTopLevelFromSamePackage.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisiblePrivateTopLevelViaImport.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleInternalAcrossCompilations.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InternalThroughRefinedFriendIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExtensionBesideInaccessibleMemberIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleFunctionTypedPropertyCallIsFlagged.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/PrivateExtensionOfAnotherFileThroughReceiver.kt,
  tests/diagnostics/kotlin/11-call-application/HiddenReceiverPropertyGetterNearMiss.kt,
  tests/diagnostics/kotlin/11-call-application/HiddenReceiverPropertyGetterSiblingNearMiss.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InternalExtensionOfAnotherModuleThroughReceiver.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/PrivateExtensionIsNoCandidateForAnUnknownReceiver.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleJavaFieldWithoutGetter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/JavaProtectedMemberFromSamePackageIsClean.kt,
  crates/vlie-service/tests/invisible_reference.rs]

When a Kotlin member access on a directly typed receiver resolves to a
private member outside its declaring class, to a protected member
outside its owner and subtypes, or to an internal source member outside
the compilation’s refinement and friend access, the semantic analysis
MUST report K04002 InvisibleReference. A call through a receiver with no
member of the name that resolves only to an extension its visibility
hides, private to another file or internal to a module that is no
friend, MUST report it as well.

A call or a property access that an extension in scope answers in the
inaccessible member's place MUST NOT report K04002, as kotlinc selects
the extension. The property of an accessible Java getter answers for an
inaccessible Java field in the same way (REQ-9917), and a protected Java
member is accessible in its own package.

Hover and go to definition on a member access that K04002 flags MUST
answer with the declaration the access names.

## REQ-5753

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterFromOtherClass.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterViaParam.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterViaThisSubclass.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterOfAnyWrite.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterOfPackageQualifiedProperty.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetterOfJavaProperty.kt,
  tests/it/multiplatform.rs]

When Kotlin code writes a readable property through `=`, a compound
assignment that writes back, `++` or `--`, and the property's private,
protected, internal or, in Java, package-private setter is not visible
there, the type inference MUST report K04003 InvisibleSetter.

## REQ-5754

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/AnnotatedTypeRef_inaccessible_parameter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleTypeBareReference.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleTypeRecoveryContinues.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleTypeViaQualifiedChain.kt,
  tests/it/multiplatform.rs]

When a bare or qualified Kotlin type reference resolves to a type whose
own access modifier forbids use at the reference site, the type
inference MUST report K04004 InaccessibleType.
