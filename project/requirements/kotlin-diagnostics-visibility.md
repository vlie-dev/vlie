---
artifact: requirements
topic: kotlin-diagnostics-visibility
revised: 2026-12-30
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
  tests/diagnostics/kotlin/04-visibility-and-access/AnnotatedTypeVisibilityInLocalClass.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_class_in_a_private_class.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_companion_container.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_exposed_by_constructor.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_exposure_in_namesake_nest.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_local_declarations_expose_nothing.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_nested_type_argument.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_property_and_parameter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_protected_exposure.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_protected_overload_exposure.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_public_binary_type.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/OverrideVisibilityIndexIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_return_and_parameter.kt]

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
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_nearest-invoked-value.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-near-miss.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-sibling-near-miss.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_unknown_receiver.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_top_level_function_call_invisible_private_top_level_via_import.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_top_level_function_call.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_extension_of_another_file.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_callable_constructor.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_java_protected_member_from_same_package.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_invisible_private_from_other_class.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_invisible_java_field_without_getter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_invisible_internal_across_compilations.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_internal_through_refined_friend.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_internal_extension_of_another_module.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_inaccessible_function_typed_property_call.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_extension_beside_inaccessible_member.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_extension_beside_hidden_member.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/IntersectionMemberVisibilityIsClean.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_intersection_without_visible_bound.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_accessible_callable_constructor.kt,
  tests/crates/vlie-ide-tests/tests/it/invisible_reference.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs]

When a Kotlin member access on a directly typed receiver resolves to a
private member outside its declaring class, to a protected member
outside its owner and subtypes, or to an internal source member outside
the compilation’s refinement and friend access, the semantic analysis
MUST report K04002 InvisibleReference. A call through a receiver with no
member of the name that resolves only to an extension its visibility
hides, private to another file or internal to a module that is no
friend, MUST report it as well.

A constructor reference or direct creation call whose constructors are
inaccessible and whose name has no available callable candidate MUST
report K04002. A visible constructor overload or competing callable
candidate prevents that access diagnostic. A protected Kotlin
constructor is visible to a reference, creation call, or supertype
constructor call in its class or a subclass (including an object
expression subclassing it).

A call or a property access that an extension in scope answers in the
inaccessible member's place MUST NOT report K04002, as kotlinc selects
the extension. The property of an accessible Java getter answers for an
inaccessible Java field in the same way (REQ-9917), and a protected Java
member is accessible in its own package.

A visible member of an intersection bound MUST also answer in place of
an inaccessible declaration of the same signature in an unrelated bound.

Hover and go to definition on a member access that K04002 flags MUST
answer with the declaration the access names.

## REQ-5753

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_bare_name_in_a_subclass.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_from_other_class.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_of_java_property.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_of_package_qualified_property.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_via_param.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_via_this_subclass.kt,
  tests/crates/vlie-tests/tests/it/multiplatform.rs]

When Kotlin code writes a readable property through `=`, a compound
assignment that writes back, `++` or `--`, and the property's private,
protected, internal or, in Java, package-private setter is not visible
there, the type inference MUST report K04003 InvisibleSetter.

## REQ-5754

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/AnnotatedTypeRef_inaccessible_parameter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/AnnotatedTypeVisibilityInLocalClass.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleType_private_binary_type.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleType_private_binary_value.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleType_public_binary_type.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleType_via_qualified_chain.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_accessible_typealias.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_inaccessible_type_bare_reference.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_inaccessible_type_recovery_continues.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_library_typealias.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_typealias.kt,
  tests/crates/vlie-tests/tests/it/multiplatform.rs]

When a bare or qualified Kotlin type reference resolves to a source or
class-file type whose own access modifier forbids use at the reference
site, the analyzer MUST report K04004 InaccessibleType. Inference checks
expression references, and semantic analysis checks written declaration
types and annotation classifiers. A typealias is checked using its own
visibility, including when its expansion is a function type.
