---
artifact: requirements
topic: java-diagnostics-class-kind
revised: 2026-12-31
---

# Java Diagnostics Class Kind requirements

## REQ-4800

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an enum declaration carries an explicit `extends` clause, the
syntax analysis MUST report J14001 EnumWithExtendsClause.

## REQ-4801

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]

When a record declaration carries an explicit `extends` clause, the
syntax analysis MUST report J14002 RecordWithExtendsClause.

## REQ-4802

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]

When a constructor is declared directly in an interface body, and not in
a class nested inside it, the syntax analysis MUST report J14003
InterfaceWithConstructor.

## REQ-4803

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]

When an annotation-type element declaration has a method body, the
syntax analysis MUST report J14004 AnnotationTypeWithBody over the body.

## REQ-4804

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]

When a record body contains a non-static initializer block, the syntax
analysis MUST report J14005 RecordWithInstanceInitializer.

## REQ-4805

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/diagnostics/java/14-class-kind-semantics/RecordInstanceField.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordInstanceField_beside_later_stage_errors.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordInstanceField_beside_static_field.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordInstanceField_ok.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordInstanceField_syntax_error_in_initializer.java]

When a record body declares a field without the `static` modifier, the
syntax analysis MUST report J14006 RecordInstanceField.

## REQ-4806

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/14-class-kind-semantics/AbstractTypeInstantiation.java,
  tests/diagnostics/java/14-class-kind-semantics/AbstractTypeInstantiation_002.java,
  tests/diagnostics/java/14-class-kind-semantics/AbstractTypeInstantiation_003.java]

When a `new X()` expression without an anonymous class body resolves `X`
to an interface, annotation type, enum, or `abstract` class, the
inference MUST report J14008 AbstractTypeInstantiation.

## REQ-4808

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/14-class-kind-semantics/SealedHierarchy_local_and_permits_subtypes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CannotInheritFromFinalOrAnonymous.java]

When a class's `extends` clause resolves to an enum type, the semantic
analysis MUST report J14010 EnumSemantics naming the subclass and the
enum at the keyword that introduces the subclass, where javac 25 reports
`compiler.err.enum.types.not.extensible`, so that javac's
one-Error-per-position rule keeps it alongside J13011 at the superclass
reference.

## REQ-4809

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent_accessor_once_per_name.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent_annotated_first_component.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidRecordComponent_equals_negative.java]

When a record component is named `hashCode`, `toString`, `clone`,
`finalize`, `getClass`, `wait`, `notify`, or `notifyAll` (the
zero-argument methods of `java.lang.Object`), the semantic analysis MUST
report J14011 InvalidRecordComponent at the component's name, where
javac 25's `Attr.visitVarDef` reports `illegal.record.component.name`.
The implicit accessor must not cause another override error. When the
component name is also duplicated, the repeated component's J05014 at
the same name takes that position under javac's one-Error-per-position
rule, which keeps only `already.defined` there.

## REQ-4810

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_002.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_003.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_enclosing_type.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordMember_valid_type_equivalence_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_variable_arity.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_generic_bound_erasure.java]

When a record's canonical constructor, compact or with parameter types
that erase to the components' types in order, writes a parameter type
other than its component's exactly, differs in variable arity from the
component, gives less access than the record, declares type parameters,
declares `throws`, invokes another constructor, names a parameter
otherwise than its component, or, compact, holds a `return` of its own,
the semantic analysis MUST report J14012
CanonicalConstructorParameterTypes, J14031
CanonicalConstructorLessAccess, J14032
CanonicalConstructorTypeParameters, J14033 CanonicalConstructorThrows,
J14034 CanonicalConstructorInvokesConstructor, J14035
CanonicalConstructorParameterNames or J14036 CompactConstructorReturns
once at the constructor's name, because javac 25 reports
`compiler.err.invalid.canonical.constructor.in.record` there (JLS
8.10.4).

## REQ-4811

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/InvalidRecordAccessor.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidRecordAccessor_002.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordMember_valid_type_equivalence_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidRecordAccessor_enclosing_and_receiver.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidRecordAccessor_003.java]

When a method with no value parameters named like a record component
returns a type other than the component type, is not `public`, is
`static`, declares type parameters, or declares `throws`, the semantic
analysis MUST report J14013 InvalidRecordAccessor at its name, because
javac 25 reports `compiler.err.invalid.accessor.method.in.record` there
(JLS 8.10.3).

## REQ-4813

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype.java,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtypeImplicitPermits_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_002.java,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_enum_and_record.java,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_inherited_member_namesake.java]

When a named class, interface, record, or enum extends or implements a
`sealed` supertype whose permitted list does not include it, the
semantic analysis MUST report J14016 IllegalSealedSubtype at the first
unpermitted supertype. Local classes, interfaces, and records follow
REQ-4819, and local enums follow this rule.

## REQ-4814

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/diagnostics/java/14-class-kind-semantics/InitializerInInterface.java,
  tests/diagnostics/java/14-class-kind-semantics/InitializerInInterface_class_initializers_negative.java]

An instance or static initializer block declared as a member of an
interface MUST report J14019 InitializerInInterface, because JLS 9.1.4
admits no initializer among an interface's members, and javac 25 rejects
one with `compiler.err.initializer.not.allowed`.

## REQ-4815

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/diagnostics/java/14-class-kind-semantics/RecordComponentModifier.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordComponentModifier_annotated_component_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordComponentModifier_non_sealed.java]

A record component carrying a modifier other than an annotation MUST
report J14020 RecordComponentModifier at the modifier, because JLS
8.10.1 admits only annotations on a component, and javac 25 rejects one
with `compiler.err.record.cant.declare.field.modifiers`.

## REQ-4816

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideReturn_inherited_from_class_file.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidSupertype.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidSupertype_local.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidSupertype_annotated_class.java]

A class declaration whose `extends` clause names `java.lang.Record` or
`java.lang.Enum` MUST report J14021 InvalidSupertype, because JLS 8.1.4
lets only a record or an enum declaration have those superclasses, and
javac 25 rejects it with `compiler.err.invalid.supertype.record` or
`compiler.err.enum.no.subclassing`.

## REQ-4817

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/diagnostics/java/14-class-kind-semantics/EnumDeclaresFinalize.java,
  tests/diagnostics/java/14-class-kind-semantics/EnumDeclaresFinalize_receiver.java,
  tests/diagnostics/java/14-class-kind-semantics/EnumDeclaresFinalize_overload_negative.java]

An enum declaring a `finalize` method with no value parameters,
including one that writes an explicit receiver, MUST report J14022
EnumDeclaresFinalize, because JLS 8.9.2 forbids an enum to declare one,
and javac 25 rejects it with `compiler.err.enum.no.finalize`.

## REQ-4818

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/NonSealedWithoutSealedSupertype.java,
  tests/diagnostics/java/14-class-kind-semantics/NonSealedWithoutSealedSupertype_inherited_member_namesake.java,
  tests/diagnostics/java/14-class-kind-semantics/NonSealedWithoutSealedSupertype_sealed_parent_negative.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_non_sealed_modifier.java]

A class or interface declared `non-sealed` with no `sealed` direct
supertype MUST report J14023 NonSealedWithoutSealedSupertype, because
JLS 8.1.1.2 and 9.1.1.4 require one, and javac 25 rejects it with
`compiler.err.non.sealed.with.no.sealed.supertype`.

## REQ-4819

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/LocalClassExtendsSealed.java,
  tests/diagnostics/java/14-class-kind-semantics/LocalClassExtendsSealed_local_interface_and_record.java,
  tests/diagnostics/java/14-class-kind-semantics/LocalClassExtendsSealed_sealed_class.java,
  tests/diagnostics/java/14-class-kind-semantics/SealedHierarchy_local_and_permits_subtypes.java,
  tests/diagnostics/java/14-class-kind-semantics/LocalClassExtendsSealed_unsealed_supertype_negative.java]

A local class, interface, record, or anonymous class that extends or
implements a `sealed` class or interface MUST report J14024
LocalClassExtendsSealed at the first sealed supertype, because JLS 14.3
and 15.9.5 exclude these declarations from permitted subtypes, and javac
25 rejects them with `compiler.err.local.classes.cant.extend.sealed`.

## REQ-5451

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/version_context.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/ImplicitClassWithoutMain_shadowed_string.java,
  tests/diagnostics/java/14-class-kind-semantics/ImplicitClassWithoutMain_trailing_dimensions_negative.java]

When a Java compact source file's implicitly declared class has no
method named `main` that isn't private, returns `void` and takes nothing
or one array of the resolved platform type `java.lang.String`, including
trailing dimensions and varargs, the semantic analysis MUST report
J14025 ImplicitClassWithoutMain at the class's first member, because a
launcher can't start it (JLS 7.3, 12.1.4) and javac 25 reports
`compiler.err.implicit.class.does.not.have.main.method` for it. A
parameter type that fails to resolve leaves the signature undecided.

## REQ-5452

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_delegates_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_generic.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_generic_bounds.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_generic_delegates_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_nested_record_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_qualified_canonical_negative.java]

When a Java record declares a constructor whose parameter types don't
erase to the components' types and whose body doesn't invoke another
constructor with `this(...)`, the semantic analysis MUST report J14026
NonCanonicalConstructorWithoutDelegation at the constructor's name,
because a non-canonical record constructor must delegate (JLS 8.10.4)
and javac 25 reports
`compiler.err.non.canonical.constructor.invoke.another.constructor` for
it.

## REQ-5453

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java sealed class or interface permits a source subtype in
another named module, or, both being in the unnamed module, in another
package, the semantic analysis MUST report J14027
PermittedSubtypeInOtherPackage or J14041 PermittedSubtypeInOtherModule
at the `permits` entry, because a permitted subtype lives in the sealed
type's module, or package for the unnamed module (JLS 8.1.6), and javac
25 reports
`compiler.err.class.in.module.cant.extend.sealed.in.diff.module` or
`compiler.err.class.in.unnamed.module.cant.extend.sealed.in.diff.package`
for it.

## REQ-5454

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]

When a Java enum declaration writes type parameters after its name, the
parser MUST read them as a type parameter list and the syntax analysis
MUST report J14028 GenericEnum at the list, because an enum is never
generic (JLS 8.9) and javac 25 reports
`compiler.err.enum.cant.be.generic` for it.

## REQ-5455

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/diagnostics/java/14-class-kind-semantics/SealedLocalClass_enum_and_interface.java]

When a Java local class or interface is declared `sealed` or
`non-sealed`, the parser MUST read the declaration as a local type
declaration and the syntax analysis MUST report J14029 SealedLocalClass
at the modifier, because a local type is neither (JLS 14.3) and javac 25
reports `compiler.err.sealed.or.non.sealed.local.classes.not.allowed`
for it.

## REQ-5536

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/EnumSemantics.java]

When a class extends an enum one of whose constants has a class body, at
release 17 or later, the semantic analysis MUST report J14018
PermittedSubtypeNotClosed for a subclass in the enum's compilation unit
that is neither `final`, `sealed` nor `non-sealed`, J14016
IllegalSealedSubtype for a subclass in another compilation unit, and
J14010 EnumSemantics only for a subclass of the enum's compilation unit
that is `final`, `sealed` or `non-sealed`, because
`Check.implicitEnumFinalFlag` gives an enum with a constant body
`SEALED` in place of `FINAL`, its omitted `permits` clause lists the
compilation unit's subclasses, and `Attr.attribClass` reports
`cant.inherit.from.sealed` and `non.sealed.sealed.or.final.expected` at
the subclass's keyword before `enum.types.not.extensible`, which javac's
one-Error-per-position rule then drops there.

## REQ-6021

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeArgumentNotWithinBounds_class_after_the_first_bound_negative.java,
  tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds_class_after_the_first_bound_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/InterfaceExpectedOrNotExpected_local_roles.java,
  tests/diagnostics/java/14-class-kind-semantics/InterfaceExpectedOrNotExpected.java]

Semantic analysis MUST report J14009 InterfaceExpected when a class
declaration's `implements` list or an interface's `extends` list names a
non-interface type, and J14030 NoInterfaceExpected when a class's
`extends` clause resolves to an interface. The checks apply to local
declarations as well as member and top-level declarations.

## REQ-6022

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeArgumentNotWithinBounds_class_after_the_first_bound_negative.java,
  tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds_class_after_the_first_bound_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/InterfaceExpectedOrNotExpected.java]

Semantic analysis MUST report J14009 InterfaceExpected at each bound
after the first in a type variable's bound list that resolves to a class
rather than an interface or a type variable in scope, because javac 25
reports `compiler.err.intf.expected.here` there (JLS 4.4).

## REQ-6023

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_ok.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidPermitsClause.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_unread_permits_entries_interface.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_unread_permits_entries.java,
  tests/diagnostics/java/14-class-kind-semantics/SealedHierarchy_local_and_permits_subtypes.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidPermitsClause_002.java]

Semantic analysis MUST report J14039 PermitsSelf at a `permits` entry
that names the sealed type itself, J14037 PermitsTypeVariable at one
that names a type variable in scope, J14038 PermitsEntryDuplicated at
one listed twice, and J14040 PermitsNonSubtype at one naming a resolved
type that does not directly extend or implement the sealed type, because
javac 25 reports `compiler.err.invalid.permits.clause` there (JLS 8.1.6,
9.1.4). A release that reads no `permits` clause (REQ-5252) reports none
of these.

## REQ-6024

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_ok.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidPermitsClause.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidPermitsClause_002.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidPermitsClause_not_sealed.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidPermitsClause_local_member_negative.java]

Semantic analysis MUST report J14015 PermitsClauseOnUnsealedType once at
the first entry when a class or interface that is not declared `sealed`
declares a `permits` clause, because javac 25 reports
`compiler.err.invalid.permits.clause` there (JLS 8.1.6, 9.1.4). A
release that reads no `permits` clause reports REQ-5252's code instead.

## REQ-6830

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind_sealed.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/resolution.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/version_context.rs,
  tests/diagnostics/java/14-class-kind-semantics/PermittedSubtypeNotClosed_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/SealedTypeWithoutSubtypes.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_unread_permits_entries.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_unread_permits_entries_interface.java]

A `sealed` class or interface whose permitted subclasses, written in
`permits` or implied by the compilation unit, are none MUST fire J14017
SealedTypeWithoutSubtypes over its header, because javac 25's
`Attr.attribClass` reports
`compiler.err.sealed.class.must.have.subclasses` for a sealed class with
an empty permitted list (JLS 8.1.6, 9.1.4). At a release that reads no
`permits` clause, only the compilation unit implies permitted
subclasses, because `javac` keeps the `sealed` modifier there and skips
the clause.

## REQ-6847

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/14-class-kind-semantics/AbstractTypeInstantiation.java,
  tests/diagnostics/java/14-class-kind-semantics/AbstractTypeInstantiation_002.java,
  tests/diagnostics/java/14-class-kind-semantics/AbstractTypeInstantiation_003.java]

When an enum has a constant with a class body and leaves an abstract
method unimplemented, the type inference MUST report J14008
AbstractTypeInstantiation at each of its constants without a class body,
at the constant's argument list or, with none, its name, because javac
25's `ClassSymbol.markAbstractIfNeeded` marks an enum with a constant
class body that leaves a method unimplemented abstract, and
`Attr.visitNewClass` then reports
`compiler.err.abstract.cant.be.instantiated` for the creation that
initializes the constant (JLS 8.9, 8.9.1).

## REQ-6867

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-5452]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/class_kind.rs,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_002.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_003.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_enclosing_type.java,
  tests/diagnostics/java/14-class-kind-semantics/RecordMember_valid_type_equivalence_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidRecordAccessor_enclosing_and_receiver.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_variable_arity.java,
  tests/diagnostics/java/14-class-kind-semantics/InvalidCanonicalConstructor_generic_bound_erasure.java]

The semantic stage MUST tell a record's canonical constructor from its
other constructors, and an explicit accessor's return type from its
component's, by the erasure each written type resolves to where it is
written, so a type written qualified, imported or through a nested name
names the component's type, with the written text compared only where a
name doesn't resolve, because javac 25's `TypeEnter` and
`Check.checkCanonical` compare the attributed types (`Types.isSameTypes`
of the erasures for canonicity, then exact types), and javac 25.0.5
accepts `record Point(java.lang.String name)` with the constructor
`Point(String name)` and the accessor `public java.lang.String name()`
with no `J14026`, `J14012` or `J14013`.

## REQ-6869

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_inherited_member_namesake.java,
  tests/diagnostics/java/14-class-kind-semantics/NonSealedWithoutSealedSupertype_inherited_member_namesake.java]

The semantic stage MUST take a top-level class or a member class of
named classes as the type its package and the names of its enclosing
classes give, when it checks the class's own declaration, because inside
a class that inherits a member type of its own simple name the name
denotes that member type (JLS 6.4.1, 8.5), so resolving it found
byte-buddy's interface `ResettableClassFileTransformer.Substitutable`
for the class `WithDelegation.Substitutable` that implements it, and
J13008 reported the interface's abstract method, which javac 25.0.5
accepts.

## REQ-6875

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_delegates_negative.java,
  tests/diagnostics/java/14-class-kind-semantics/NonCanonicalConstructorWithoutDelegation_nested_record_negative.java]

Every check of a Java record's components MUST read the components its
own header declares and none of a record declared in its body, so
junit's
`DefaultDeletionResult(Path rootDir, List<DeletionFailure> failures)`,
beside a nested
`record DefaultDeletionFailure(Path path, Exception cause)`, is the
canonical constructor and reports no J14026, because JLS 8.10.1 gives a
record the components of its own header.
