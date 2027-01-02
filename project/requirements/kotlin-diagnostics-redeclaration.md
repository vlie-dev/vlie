---
artifact: requirements
topic: kotlin-diagnostics-redeclaration
revised: 2027-01-02
---

# Kotlin Diagnostics Redeclaration requirements

## REQ-5801

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/kotlin_package_collisions.rs,
  tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/scope_redeclarations.rs,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_bounds_alone_differ.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_jdk_parameter_signature.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_constructor_property_and_enum_entry.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_cross_file_private_collides_with_public.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_cross_file_private_properties.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_cross_file_property.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_cross_file_property_and_classifier.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_cross_file_property_reversed.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_distinct_modules.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_distinct_packages.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_duplicate_local_property.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_duplicate_member_property.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_duplicate_top_level_mutable_property.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_duplicate_top_level_property.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_expect_actual_pair.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_hidden_by_deprecation.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_hidden_level_forms.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_hidden_open_member.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_hidden_use_site.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_member_renamed_imported_typealias.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_member_renamed_imported_typealias_distinct.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_member_scoped_typealias_receiver.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_property_and_classifier.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_public_ignores_other_file_private.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_recovery_after_redeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_script_property_and_classifier.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_script_top_level_property.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_shadowed_typealias_in_class.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_typealias_expanded_context.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_typealias_expanded_receiver.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_underscore_member_property.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_unnamed_local_properties.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_unnamed_script_properties.kt]

When two Kotlin callable or property declarations in one scope share a
name, the semantic analysis MUST report K05001 Redeclaration at every
colliding site. A property without an extension receiver and a
classifier that share a name in one scope MUST also be reported, each
where the other is visible, except at the top level of a script. A
classifier that K05002 reports MUST NOT be reported for the property
too. A declaration deprecated with `DeprecationLevel.HIDDEN` MUST NOT
collide with another callable or property when neither is local and both
are effectively final; otherwise it MUST collide as any other does. A
declaration is effectively final when it is a final member or a member
of a class that can't be extended, or when it isn't a member. A local or
script property spelled `_` declares no name and MUST NOT collide.

## REQ-5802

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/kotlin_package_collisions.rs,
  tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/scope_redeclarations.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_resolution.rs,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_cross_file_class.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_cross_file_class_and_typealias.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_cross_file_typealias_and_class.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_duplicate_class_and_typealias.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_duplicate_nested_classifier.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_duplicate_object_and_class.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_duplicate_top_level_class.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_quoted_nested_classifier.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_distinct_modules.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_distinct_packages.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_expect_actual_pair.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_recovery_after_redeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_script_top_level_property.kt]

When two Kotlin classifiers among classes, objects, and typealiases
share a name in one scope, the semantic analysis MUST report K05002
ClassifierRedeclaration at every colliding site.

## REQ-5803

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/overload_signatures.rs,
  tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/scope_redeclarations.rs,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_bounds_alone_differ.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_deeply_nested_generic_params.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_function_type_nullability.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_generic_and_nullable.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_hidden_level_forms.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_hidden_open_member.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_in_class.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_jdk_parameter_signature.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_quoted_member_overload.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_same_params.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/DistinctFunctionAliasExtensionOverloads.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/FunctionAliasParameterOverloads.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/FunctionAliasShadowedByTypeParameter.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/FunctionAliasTargetShadowedInClass.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ImportedGenericFunctionAliasOverloads.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionReceiverExtensionOverloads.kt]

When two Kotlin functions in one scope share a name, the number of their
type parameters, and a fully resolved parameter-type and receiver
signature after typealias expansion, the semantic analysis MUST report
K05003 ConflictingOverloads at every colliding site. Distinct expanded
function types MUST remain distinct, including their parameter and
result types. Alias bodies MUST retain their declaration-scope type
identities, and arguments MUST resolve in the scope of the use. Type
parameters MUST shadow aliases of the same name. JVM names MUST NOT
change source-signature equality. A function deprecated with
`DeprecationLevel.HIDDEN` MUST NOT conflict when neither function is
local and both are effectively final, in the sense of REQ-5801;
otherwise it MUST conflict as any other does.
