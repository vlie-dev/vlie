---
artifact: requirements
topic: kotlin-diagnostics-class-kind
revised: 2026-12-31
---

# Kotlin Diagnostics Class Kind requirements

## REQ-6251

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_recovery.rs]

When a Kotlin class body declares more than one companion object, the
syntax analysis MUST report K14001 MultipleCompanionObjects at each
companion after the first.

## REQ-6252

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/14-class-kind-semantics,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin companion object is not directly inside the body of a
class, enum class, interface, or annotation class, the syntax analysis
MUST report K14002 CompanionObjectInInvalidContext. The analyzer MUST
NOT report K14002 CompanionObjectInInvalidContext for a companion object
declared directly inside an interface body, at any Kotlin target.

## REQ-6253

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/enum_class.rs]

When a Kotlin enum class carries an abstract or open modifier, the
syntax analysis MUST report K14003 AbstractOrOpenModifierOnEnum.

## REQ-6254

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/data_class.rs]

When a Kotlin data class has no primary constructor with at least one
parameter, the syntax analysis MUST report K14004
DataClassWithoutPrimaryConstructor.

## REQ-6255

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs]

When a Kotlin object or interface declares a primary or secondary
constructor, the syntax analysis MUST report K14005
ConstructorInObjectOrInterface.

## REQ-6256

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_recovery.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/data_class.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When a Kotlin data class primary-constructor parameter is vararg or is
not a val or var property, the syntax analysis MUST report K14006
DataClassInvalidParameter at that parameter.

## REQ-6257

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_concrete_overload.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_concrete_override.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_distinct_inherited_primitive_and_wrapper.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_inherited_abstract_overload.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_inherited_none.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_inherited_single.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_inherited_two.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/FunInterfaceInvalidMembers_reabstracts_default.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_legal-sam-conversion.kt,
  tests/crates/vlie-syntax-check-kotlin-tests/src/fun_interface.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs]

When a Kotlin fun interface does not have exactly one effective abstract
method — either directly in syntax analysis (more than one own abstract
method, or zero with no supertypes) or across its resolved
source/function-type supertype closure in semantic analysis — Vlie MUST
report K14007 FunInterfaceInvalidMembers. The count MUST distinguish
overloads by resolved signature and honor the most specific override,
including a redeclaration as abstract.

## REQ-6258

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/enum_class.rs]

When a Kotlin enum class declares type parameters, the syntax analysis
MUST report K14008 TypeParametersInEnum.

## REQ-6259

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/annotation_class.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs]

When a Kotlin annotation class body declares a function or property, the
syntax analysis MUST report K14009 AnnotationClassMember at each such
member.

## REQ-6260

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/value_class.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassNonPropertyAndVarParamsAreFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassValidDeclarationsAreClean.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassWrongParameterCountIsFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueAndInlineClassOpenValParamIsFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueAndInlineClassVarargValParamIsFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassInvalidParameters_single_val.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassInvalidParameters_two_parameters.kt]

When a Kotlin value or inline class's primary constructor does not hold
exactly one final, non-vararg val parameter, the syntax analysis MUST
report K14010 ValueClassInvalidParameters.

## REQ-6261

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/enum_class.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When a Kotlin enum class constructor carries a public, protected, or
internal modifier, the syntax analysis MUST report K14011
NonPrivateConstructorInEnum.

## REQ-6262

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/annotation_class.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs]

When a Kotlin annotation class lists any explicit supertype, the syntax
analysis MUST report K14012 AnnotationClassSupertype.

## REQ-6263

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When a Kotlin sealed class constructor carries an explicit public or
internal modifier, the syntax analysis MUST report K14013
NonPrivateOrProtectedConstructorInSealed.

## REQ-6264

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_recovery.rs]

When a named or companion Kotlin object declaration declares type
parameters, the syntax analysis MUST report K14014
TypeParametersInObject.

## REQ-6265

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/fun_interface.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When a Kotlin fun interface declares an abstract property, the syntax
analysis MUST report K14015 FunInterfaceAbstractProperty at that
property.

## REQ-6266

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/fun_interface.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When the abstract method of a Kotlin fun interface declares type
parameters, the syntax analysis MUST report K14016
FunInterfaceAbstractMethodWithTypeParameters.

## REQ-6267

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/fun_interface.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When a parameter of the abstract method of a Kotlin fun interface has a
default value, the syntax analysis MUST report K14017
FunInterfaceAbstractMethodWithDefaultValue at that parameter.

## REQ-6268

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/ClassInSupertypeForEnum_abstract_class.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ClassInSupertypeForEnum_open_class.kt]

When a Kotlin enum class lists a supertype that resolves to an open,
abstract, or sealed class, the semantic analysis MUST report K14018
ClassInSupertypeForEnum.

## REQ-6269

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/annotation_class.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs]

When a Kotlin annotation class is declared inside a block or lambda, the
syntax analysis MUST report K14019 LocalAnnotationClass.

## REQ-6270

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/value_class.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassInnerAndLocalAreFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassValidDeclarationsAreClean.kt]

When a Kotlin value or inline class is declared inside a block or
lambda, the syntax analysis MUST report K14020 LocalValueClass.

## REQ-6271

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_recovery.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/data_class.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassOwnMemberConflict_component.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassOwnMemberConflict_copy.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassOwnMemberConflict_leading_zero.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassOwnMemberConflict_other_parameters.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassOwnMemberConflict_vararg_copy.kt]

When a Kotlin data class declares in its own body a non-extension
componentI() with zero parameters (exact positive decimal index 1 <= I
<= N without leading zeros) or a non-extension copy(...) whose parameter
count and written parameter types match its primary constructor, the
syntax analysis MUST report K14021 DataClassOwnMemberConflict. Overloads
with a different arity or different parameter types, and non-generated
names such as component01, and generic functions, MUST be accepted. A
vararg parameter MUST remain distinct from an ordinary parameter of its
element type.

## REQ-6272

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_recovery.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/value_class.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassOpenAndAbstractAreFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassNotFinal_abstract.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassNotFinal_open.kt]

When a Kotlin value or inline class carries an abstract or open
modifier, the syntax analysis MUST report K14022 ValueClassNotFinal.

## REQ-6273

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/value_class.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassInnerAndLocalAreFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassValidDeclarationsAreClean.kt]

When a Kotlin value or inline class carries the inner modifier, the
syntax analysis MUST report K14023 InnerValueClass.

## REQ-6274

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/value_class.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassPropertyWithInitializerAndDelegateAreFlagged.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassBackingField_init_block.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassBackingField_initializer.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassDelegatedProperty_delegate.kt]

When a Kotlin value or inline class body declares a property with a
backing-field initializer, the syntax analysis MUST report K14024
KValueClassBackingField, and when it declares a delegated property,
K14037 KValueClassDelegatedProperty. Initializer blocks and getter-only
properties MUST be accepted.

## REQ-6275

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassRecursiveContainment_two_class_cycle.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassRecursiveContainment_self_cycle.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassRecursiveContainmentCycleIsFlagged.kt]

When a Kotlin value or inline class's constructor-parameter type leads
through a chain of source value or inline classes back to that class or
into a cycle, the semantic analysis MUST report K14025
ValueClassRecursiveContainment.

## REQ-6276

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassIllegalSupertype_open_class.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassIllegalSupertype_abstract_class.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/InlineClassExtendsOpenClassIsFlagged.kt]

When a Kotlin value or inline class lists a supertype that resolves to
an open, abstract, or sealed class, the semantic analysis MUST report
K14026 ValueClassIllegalSupertype.

## REQ-6277

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/enum_class.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/EnumEntryConstructorArityMismatch_secondary_constructor.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/EnumEntryConstructorArityMismatch_secondary_constructors_only.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/EnumEntryConstructorArityMismatch_too_few_arguments.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/EnumEntryConstructorArityMismatch_too_many_arguments.kt]

When a Kotlin enum entry's argument count falls outside the arity range
of every non-vararg constructor (primary, secondary, or implicit
zero-argument constructor when none is declared) on the enum, the syntax
analysis MUST report K14027 EnumEntryConstructorArityMismatch.

## REQ-6278

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/SealedInheritorInDifferentPackage_other_package.kt]

When a direct subtype of a source-declared Kotlin sealed class or
interface, or of a Kotlin one from a class file, is in a different
package from it, the semantic analysis MUST report K14028
SealedInheritorInDifferentPackage.

## REQ-6279

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/SealedSupertypeInLocalClass_local_class.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/SealedSupertypeInLocalClass_local_object.kt]

When a Kotlin class or object declared inside a block or lambda extends
a sealed class or interface, the semantic analysis MUST report K14029
SealedSupertypeInLocalClass.

## REQ-6280

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/IncompatibleEnumComparison_common_interface.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/IncompatibleEnumComparison_enum_entries.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/IncompatibleEnumComparison_not_equals.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/IncompatibleEnumComparison_script_enum_comparison.kt]

When a Kotlin equality or inequality compares two enum types neither of
which is a subtype of the other, and not both operands are nullable, the
type inference MUST report K14030 IncompatibleEnumComparison.

## REQ-6281

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_qualified_nested_class_calls_are_flagged.kt,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_qualified_nested_class_constructor_calls.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_package-qualified-binary-factory.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/AbstractClassInstantiated_call_with_arguments.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/NonInstantiableCallableConstructor.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/AbstractClassInstantiated_bare_call.kt]

When a Kotlin call constructs an abstract class that is not sealed,
through a receiverless callee, a package-qualified callee, or a nested
class's name qualified by its outer class with no `invoke` that takes
the call, the type inference MUST report K14031
AbstractClassInstantiated. A callable reference to a visible abstract
class constructor that no other callable answers MUST report it too.

## REQ-6282

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/NonInstantiableCallableConstructor.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/SealedClassInstantiated_bare_call.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/SealedClassInstantiated_call_with_arguments.kt]

When a Kotlin call constructs a sealed class, through a receiverless
callee, a package-qualified callee, or a nested class's name qualified
by its outer class with no `invoke` that takes the call, the type
inference MUST report K14032 SealedClassInstantiated. A callable
reference to a visible sealed class constructor that no other callable
answers MUST report it too.

## REQ-6283

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/inheritance/class_kind.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/OwnOverloadsKeepInheritedDataClassConflicts.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassInheritedMemberConflict_component_with_parameter.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassInheritedMemberConflict_copy_other_count.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassInheritedMemberConflict_package_private.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassInheritedMemberConflict_final_copy.kt]

When a Kotlin data class inherits a copy or componentN member it does
not redeclare, and that member is final and has the signature of the
generated one, the semantic analysis MUST report K14033
DataClassInheritedMemberConflict. A written overload with a different
signature MUST NOT suppress the inherited conflict.

## REQ-6284

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/OwnOverloadsKeepInheritedDataClassConflicts.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassCopyOverrideDefaultValues_interface_copy.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/DataClassCopyOverrideDefaultValues_open_class_copy.kt]

When a Kotlin data class inherits an overridable copy function whose
signature is that of the generated one, the semantic analysis MUST
report K14034 DataClassCopyOverrideDefaultValues. A written overload
with a different signature MUST NOT suppress the inherited conflict.

## REQ-6285

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/ObjectOrInterfaceInstantiated_interface.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ObjectOrInterfaceInstantiated_object.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ObjectOrInterfaceInstantiated_object_with_other_members.kt]

When a Kotlin call's receiverless, package-qualified, or
outer-class-qualified callee resolves to a source object, source
non-functional interface or Java non-functional interface that declares
neither an operator invoke nor a companion object, the type inference
MUST report K14035 ObjectOrInterfaceInstantiated.

## REQ-6286

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/14-class-kind-semantics/SealedInheritorInDifferentModule_other_module.kt]

When a direct subtype of a Kotlin sealed class or interface and the
sealed type both have known module identities that differ, or a source
type directly extends a sealed Kotlin type from a class file, the
semantic analysis MUST report K14036 SealedInheritorInDifferentModule.
