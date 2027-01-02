---
artifact: requirements
topic: kotlin-diagnostics-type-compatibility
revised: 2026-12-29
---

# Kotlin Diagnostics Type Compatibility requirements

## REQ-5951

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/CompanionLateinitGetterIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInvalidArray.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceJavaMappedMembers.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_classpath_mapped_function_is_no_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_classpath_method_with_parameters_is_no_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_init_block_constructor_parameters_amid_errors.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_property_comes_before_an_extension.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_bound-singleton-reference-arity.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_anonymous-fun-to-suspend-function-type.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_bare-this-of-object.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_callable-reference-reflection.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_catch-parameter-is-its-caught-type.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_compatible-vararg-array.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_default-argument-from-inherited-generic-invoke.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_error-subterms.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_generic_local_class_nullable_supertype_arg.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_incompatible-initializer.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_incompatible-initializer_shifted-body.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_lambda-literal-integer-result.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_nested-class-member.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_nested-member-compatible.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_nullability-only.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_object-expression-init-block.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_object-expression-member-type.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_object-member-compatible.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_own-parameter-shadows-enclosing.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_package-qualified-property.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_primitive-array-type.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_primitive-vararg-parameter-is-a-primitive-array.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_recovery-declared-type.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_script-initializer.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_shadowing-method-type-parameter.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_suspend_sam_mismatch.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_implicit-it-lambda-in-typed-local.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_invoke-operator-types-its-lambda-arguments.kt,
  tests/diagnostics/kotlin/10-type-inference/ExtensionLambdaReceiverParameter.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompleteLambdaResultKeepsItsTypeArgumentsIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_built-in-arithmetic-follows-kotlin-promotion.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_callable-references-adapt-to-the-expected-type.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_callable-references-have-their-functions-type.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_calls-of-function-values-take-their-return-type.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_explicit-call-type-arguments-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_extension-wins-over-an-enclosing-member-on-a-receiver.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_fully-qualified-static-members-are-typed.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_invoked-value-takes-its-function-type-result-invoked-value-takes-its-function-type-result.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_invoked-value-takes-its-function-type-result.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_local-function-overloads-are-told-apart.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_null-argument-informs-type-parameter-null-argument-informs-type-parameter.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_operator-results-are-typed-from-their-functions.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/TypeMismatch_initializer_type.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/TypeMismatch_increment_result_smart_cast.kt,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsKeepTypeArguments.kt,
  tests/diagnostics/kotlin/17-smart-casts/TypeMismatch_cast_exception_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_elvis_boolean_and_safe_call_boundaries.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaClasspathEmptyBuilderFires.kt]

When a Kotlin initializer's resolved type is not assignable to the
property's resolved declared type for a reason other than nullability,
the type inference MUST report K08001 TypeMismatch. A Java platform type
is no exception: `String!` for `Int` is a mismatch, and K46001 isn't
reported for it.
