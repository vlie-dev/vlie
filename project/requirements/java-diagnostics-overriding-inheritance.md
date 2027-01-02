---
artifact: requirements
topic: java-diagnostics-overriding-inheritance
revised: 2027-01-02
---

# Java Diagnostics Overriding Inheritance requirements

## REQ-4750

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_bound_graph.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/CyclicInheritance.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CyclicInheritance_002.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CyclicInheritance_003.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CyclicInheritance_disjoint_type_parameter_cycles.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CyclicInheritance_enclosing_member_and_local.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CyclicInheritance_type_variables_bounded_by_each_other.java]

When a class, interface, enum, or record reaches itself through its
resolved `extends` and `implements` closure and the enclosing-class
dependencies of member supertypes, the semantic analysis MUST report
J13001 CyclicInheritance on the same declaration(s) as `javac` under
declaration-order type completion (by file path and then by source
position): completing a supertype completes its enclosing classes
outer-first before checking non-cyclicity, so a cycle closed through an
enclosing class of a selected member supertype reports at that
qualifying enclosing owner while a direct supertype cycle reports at its
earliest completed member, and overlapping cycles report once per newly
encountered cyclic owner. A type variable that is its own bound through
the variables of its declaration MUST be reported once at the first
parameter whose bound walk encounters the cycle, naming the repeated
variable. Independent cycles MUST be reported separately. A cyclic
variable MUST have the type `Error` for its bound where it is captured.

## REQ-4751

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/conflicts.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritanceAndOverrides_enclosing_cycle_and_subsignature.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritsGenericWithDifferentArgs.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritsGenericWithDifferentArgs_enclosing_and_raw.java]

When two direct `extends` or `implements` entries of one type reference
the same generic base with different type arguments, the semantic
analysis MUST report J13002 InheritsGenericWithDifferentArgs.

## REQ-4752

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritanceAndOverrides_enclosing_cycle_and_subsignature.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritsGenericWithDifferentArgs.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritsGenericWithDifferentArgs_enclosing_and_raw.java,
  tests/diagnostics/java/13-overriding-and-inheritance/RepeatedInterface_local.java]

When one `implements` or interface `extends` list names the same
interface twice, the semantic analysis MUST report J13003
RepeatedInterface on the duplicate occurrence.

## REQ-4753

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideIncompatibleReturn_library.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideIncompatibleReturn_renamed.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideRules_body_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideIncompatibleReturn_kotlin_inferred.java]

The semantic analysis MUST report J13004 OverrideIncompatibleReturn when
a Java method's return is not substitutable for the source or class-file
method it overrides or hides. Primitive and void returns must agree
exactly. Reference returns use the inherited signature after class
argument substitution and method type parameter renaming (JLS 8.4.5,
8.4.8.3).

## REQ-4754

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideRules_body_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideWeakerAccess.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideWeakerAccess_002.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideWeakerAccess_003.java]

When a method of a class or an interface has a lower visibility rank
than the method it overrides, whether a source supertype or a class-file
supertype, `java.lang.Object` included, declares it, the semantic
analysis MUST report J13005 OverrideWeakerAccess at the method's name,
an interface method without an access modifier ranking as `public`,
because javac 25 reports `compiler.err.override.weaker.access` there
(JLS 8.4.8.3, 9.4).

## REQ-4755

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/checked.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_002.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_003.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_004.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_body_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_class_type_variable_substituted.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_indirect.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_indirect_and_class_file_supertype.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_multiple.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_overload.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_overload_in_supertype_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_same_exception_by_another_name_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_type_variable_throws_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsChecked_ok.java,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideThrows_separate_targets.java]

When an override's `throws` clause declares a checked exception that no
exception declared by the overridden method covers, the semantic
analysis MUST report J13006 OverrideThrowsBroaderChecked. The check MUST
use the overriding declaration identity and evaluate each overridden
method separately. A failure even after erasure takes priority over an
unchecked warning for the same target.

## REQ-4756

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideRules_body_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverridesFinalStaticOrPrivate.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverridesFinalStaticOrPrivate_003.java]

When a method overrides a supertype method, matched by name and erased
signature, that carries the `final` modifier, the semantic analysis MUST
report J13007 OverridesFinalStaticOrPrivate.

## REQ-4758

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/conflicts.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NameClashSameErasure.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NameClashSameErasure_body_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NameClashSameErasure_enum_implicit_method.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_receiver_annotations_bounds.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_resolved_equivalent_types.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_enum_fixed_class_identity_negative.java]

When two methods in one class have the same erased signature but
different source signatures, the semantic analysis MUST report J13009
NameClashSameErasure.

## REQ-4759

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/conflicts.rs,
  tests/diagnostics/java/08-type-compatibility/IncompatibleFunctionDescriptors_return_types_not_substitutable.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritanceAndOverrides_enclosing_cycle_and_subsignature.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritsUnrelatedDefaults_one_parameterized_interface.java,
  tests/diagnostics/java/13-overriding-and-inheritance/ConcreteInheritanceConflict_intersection_types.java,
  tests/diagnostics/java/13-overriding-and-inheritance/ConcreteInheritanceConflict.java]

When a class or interface whose whole supertype closure resolves
inherits one instance method signature only from interfaces, through two
or more none of which overrides another's, does not override it, and
inherits it as defaults from two of them, or, being an interface or an
abstract class, as a default and an abstract method, or as abstract
methods whose return types neither of which can stand for the other, the
semantic analysis MUST report J13010 InheritsUnrelatedDefaults, J13026
InheritsDefaultAndAbstract or J13027 InheritsIncompatibleReturns at its
name, because javac 25 reports `compiler.err.types.incompatible` there
(JLS 8.4.8.4, 9.4.1.3). A superclass's method of the signature is
inherited instead and settles it. The intersection type of a cast and
the bounds of a type parameter inherit from their components as an
abstract class does, and the first conflict MUST be reported at the
intersection or at the type parameter's name, because javac 25
attributes both as such a class (`Attr.checkIntersection`).

## REQ-4760

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/CannotInheritFromFinalOrAnonymous.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CannotInheritFromFinal_record_and_local.java]

When a class's `extends` clause resolves to a class declared `final` or
to an implicitly final enum (an enum none of whose constants has a class
body), the semantic analysis MUST report J13011 CannotInheritFromFinal
at the superclass reference, because such types cannot be subclassed
(JLS 8.1.1.2, 8.9) and javac 25 reports
`compiler.err.cant.inherit.from.final` there; an enum with a constant
class body is not implicitly final, and javac reports
`compiler.err.non.sealed.sealed.or.final.expected` for the subclass
instead.

## REQ-4761

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/conflicts.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritanceAndOverrides_enclosing_cycle_and_subsignature.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_002.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_003.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_incompatible_return.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_top_level_dollar_kotlin_fun_interface_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_top_level_dollar_kotlin_interface_overload.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_body_classes.java]

When a method carrying `@Override`, whose name is not an `Object` method
name, overrides no method of its class's supertype closure, the closure
and every signature of the method's name in it read, with each supertype
resolved where its own declaration names it, the semantic analysis MUST
report J13012 NotAnOverride, because javac 25 reports
`compiler.err.method.does.not.override.superclass` there (JLS 8.4.8.1,
9.6.4.4). The rule includes local and anonymous classes and enum
constant bodies.

## REQ-4763

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideThrows.java,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideThrows_multiple.java,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideThrows_off_by_default_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideThrows_overload.java,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideThrows_separate_targets.java]

When a non-generic method overrides a generic method and its `throws`
clause declares a checked exception that the overridden method's clause
covers only after the erasure of the overridden method's type variable,
the semantic analysis MUST report the warning J13015
UncheckedOverrideThrows at the overriding method's name, in javac's lint
category `unchecked`, off by default, because javac 25 reports
`compiler.warn.override.unchecked.thrown` there under `-Xlint:unchecked`
and compiles the code (JLS 8.4.8.3). The check MUST use the overriding
declaration identity and evaluate each overridden method separately. A
failure even after erasure takes priority over an unchecked warning for
the same target.

## REQ-4766

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideRules_body_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideVarargsMismatch_library.java]
- elaborates: [REQ-9720]

When a method declared in source overrides a method of a source or
class-file supertype and exactly one of the two declares its last
parameter as varargs, the semantic analysis MUST report the warning
J13017 OverrideDropsVarargs or J13025 OverrideAddsVarargs at the
overriding method's name, in javac's lint category `overrides`, off by
default, because javac 25 reports
`compiler.warn.override.varargs.missing` or
`compiler.warn.override.varargs.extra` there under `-Xlint:overrides`
(JLS 8.4.8.3).

## REQ-4767

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs]

When a method declared in source overrides a method of a supertype and
its return type is return-type-substitutable for the overridden method's
only through an unchecked conversion—because it is raw, reaches the
overridden return type's class only through a raw supertype, or is a
non-generic method overriding a generic one whose return type names the
method's type variable—the semantic analysis MUST report the warning
J13018 UncheckedOverrideReturn at the overriding method's name, in
javac's lint category `unchecked` (off by default). In addition, when a
source class inherits from a superclass (declared in source or read from
a class file) an implementation of an abstract or interface method in
its supertype closure whose return type, read as a member of the class
and erased when the class reaches the superclass raw, is
return-type-substitutable for the abstract method's only through an
unchecked conversion (such as `class RawEnum extends Enum {}` for
`Enum.describeConstable()` against `Constable.describeConstable()`), the
semantic analysis MUST report J13018 UncheckedOverrideReturn at the
class's `class` keyword in the same `unchecked` lint category, because
javac 25's `Check.checkOverride` and `Check.checkImplementations` report
`compiler.warn.override.unchecked.ret` at both sites under
`-Xlint:unchecked` while still compiling the code (JLS 8.4.8.3, 4.8).

## REQ-5446

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/conflicts.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritanceAndOverrides_enclosing_cycle_and_subsignature.java]

When a Java interface declares a default method `toString()`,
`hashCode()` or `equals(Object)`, the semantic analysis MUST report
J13019 DefaultOverridesObjectMember at the method's name, because a
class's own `Object` method always wins over the default (JLS 9.4.1.2)
and javac 25 reports `compiler.err.default.overrides.object.member` for
it.

## REQ-5447

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/conflicts.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/AnonymousDiamondMethodNotOverride_parameters.java,
  tests/diagnostics/java/13-overriding-and-inheritance/AnonymousDiamondMethodNotOverride_inaccessible_member_type_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/AnonymousDiamondMethodNotOverride_accessible_member_type_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/AnonymousDiamondMethodNotOverride_local_superclass_member_type_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/AnonymousDiamondMethodNotOverride_explicit_type_arguments_member_type_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_body_classes.java]

When an anonymous Java class created with a diamond, `new C<>() {}`,
declares a method that is neither private nor static and that overrides
no method by name and instantiated parameter erasures, including public
methods of `Object` (a parameter type's simple name resolving to a
member type the class inherits only when its package can access it, JLS
8.5), the semantic analysis MUST report J13020
AnonymousDiamondMethodNotOverride at the method's name, because such a
class may only override (JLS 15.9.5) and javac 25 reports
`compiler.err.anonymous.diamond.method.does.not.override.superclass` for
it. If the method carries the platform `@Override` annotation, the
explicit annotation check reports J13012 instead (REQ-4761).

## REQ-5448

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java class's direct superclass, as the class parameterizes it,
declares two concrete instance methods whose different declared
signatures become one, and the class declares no method of that
signature, the semantic analysis MUST report J13021
ConcreteMethodsCollide at the class's name, because the class inherits
both (JLS 8.4.8.4) and javac 25 reports
`compiler.err.concrete.inheritance.conflict` for it.

## REQ-5449

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java class's or interface's direct supertype, as the type
parameterizes it, declares two instance methods whose different declared
signatures become one and whose return types neither of which can stand
for the other, and the type declares no method of that signature, the
semantic analysis MUST report J13022 InheritedReturnTypesCollide at the
type's name, because the type inherits both (JLS 9.4.1.3) and javac 25
reports `compiler.err.incompatible.diff.ret.same.type` for it.

## REQ-5450

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/name_clash.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_body_and_record_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_generic.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_kotlin_declaration_site_wildcards_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_kotlin_final_arg_no_wildcard.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_partial.java]

When a Java method and an inherited method of the same name and kind
(instance or static) have equal declared parameter erasures, the
semantic analysis MUST report J13023 InheritedNameClash for instance
methods, and J13030 InheritedStaticNameClash for static methods, if the
declared signature is not a subsignature of the inherited member after
type substitution (JLS 8.4.2, 8.4.8.3). Generic methods compare bounds
and parameters after renaming method variables. A non-generic method may
match the inherited signature's erasure. An unresolved argument alone
cannot establish a clash.

## REQ-5462

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/name_clash.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedMethodsNameClash_generic.java]
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/InheritedMethodsNameClash.java]

When an instance method a Java class declares overrides an inherited
method, read as a member of the class, and another inherited instance
method of its name, which it doesn't override, has declared parameters
with the erasures of the overridden method's, as `put(Integer)` in a
class that extends a class with `put(Object)` and implements
`Sink<Integer>` with `put(X)`, the semantic analysis MUST report J13024
InheritedMethodsNameClash at the method's name, because the two
inherited methods have one erasure and neither overrides the other (JLS
8.4.8.3) and javac 25 reports
`compiler.err.name.clash.same.erasure.no.override.1` there
(`Check.checkOverrideClashes`).

## REQ-5623

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/CannotInheritFromAnonymous_class_file.java,
  tests/diagnostics/java/13-overriding-and-inheritance/CannotInheritFromFinalOrAnonymous.java]

When a Java class's or interface's `extends` or `implements` clause
names an anonymous class a class file declares, which the stub reader
marks from that class's own `InnerClasses` entry with no simple name,
the semantic analysis MUST report the error J13028
CannotInheritFromAnonymous at the named type, so
`class X extends Outer$1 {}` in `Outer`'s package is rejected, because
javac 25's `Attr.checkBase` tests `Symbol.isAnonymous` on each base
before any other check and reports `compiler.err.cant.inherit.from.anon`
there (JLS 15.9.5).

## REQ-5689

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritanceAndOverrides_enclosing_cycle_and_subsignature.java]

When a class that is not abstract, an enum, a record or an interface,
named, local or anonymous, declares `equals(Object)`, `native` or not,
while neither it nor a superclass below `Object` declares `hashCode()`,
the semantic analysis MUST report the warning J13016
EqualsWithoutHashCode at its `class` keyword, or at an anonymous class
body's `{`, in javac's lint category `overrides`, off by default,
because javac 25's `Check.checkClassOverrideEqualsAndHashIfNeeded`
compares the `equals` and `hashCode` implementations
`Types.implementation` finds along the superclass chain and reports
`compiler.warn.override.equals.but.not.hashcode` under
`-Xlint:overrides`; an anonymous class whose interface is
`java.util.Comparator` and a class whose superclass doesn't resolve
report nothing.

## REQ-6828

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/name_clash.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideRules_body_classes.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideStaticMismatch.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideStaticMismatch_interface_static.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideStaticMismatch_package_private_in_another_package.java]

An instance method that overrides a static method of a supertype, or a
static method that hides an instance method of one, MUST fire J13013
InstanceMethodOverridesStatic or J13029 StaticMethodHidesInstance at the
subclass's method, after which nothing checks the pair further, because
javac 25's `Check.checkOverride` reports `compiler.err.override.static`
or `compiler.err.override.meth` for the pair and returns (JLS 8.4.8.1,
8.4.8.2).

## REQ-6829

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/StaticMethodAnnotatedOverride.java,
  tests/diagnostics/java/13-overriding-and-inheritance/StaticMethodAnnotatedOverride_annotation_on_its_own_line.java]

A static method annotated `@Override` MUST fire J13014
StaticMethodAnnotatedOverride at the annotation, because javac 25's
`Check.checkOverride` for a method declaration reports
`compiler.err.static.methods.cannot.be.annotated.with.override` for an
explicit `@Override` on a static method, which overrides nothing (JLS
9.6.4.4).

## REQ-6846

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs,
  tests/crates/vlie-analysis-inheritance-java-tests/tests/it/overrides.rs,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_internal_overloads_positive.java,
  tests/diagnostics/java/07-context-and-receivers/AbstractMemberAccessedDirectly_kotlin-delegation.java,
  tests/diagnostics/java/07-context-and-receivers/AbstractMemberAccessedDirectly_lombok-delegation.java,
  tests/diagnostics/java/13-overriding-and-inheritance/AbstractMethodNotImplemented_distinct_substituted_signatures.java]

When a class that isn't abstract, whether named, local, anonymous or an
enum constant's class body, leaves an abstract method of itself or of
its supertype closure without an implementation, the semantic analysis
MUST report J13008 AbstractMethodNotImplemented once, naming the first
such method in javac's order, at the class's header, at an anonymous
class body's `{`, or at an enum constant's name, unless a supertype
doesn't resolve, because javac 25's `Check.checkAllDefined` reports
`compiler.err.does.not.override.abstract` there for the one method
`Types.firstUnimplementedAbstract` finds (JLS 8.1.1.1). An enum with a
constant class body is checked through its constants' bodies only
(`ClassSymbol.markAbstractIfNeeded`).

## REQ-6884

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_erased_type_variable_override_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_inner_class_of_a_generic_superclass_negative.java]

A method a Java class inherits from an inner superclass MUST be read
with the enclosing classes' type variables replaced by the arguments the
class's enclosing type gives them, so guava's
`TreeBasedTable.TreeRow.put(C, V)`, whose superclass is
`StandardTable<R, C, V>.Row`, overrides `Row.put(C, V)` and reports no
J13023, because JLS 8.1.3 and 8.4.8.1 compare the two signatures as
members of the subclass, where `Row`'s enclosing `StandardTable` is
parameterized by `TreeBasedTable`'s own `R`, `C` and `V`.

## REQ-6892

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_erased_type_variable_override_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_inner_class_of_a_generic_superclass_negative.java]

J13023 MUST take two parameterizations of one class as the same
parameter type when each is a subtype of the other, a wildcard read with
its parameter's declared bound, so jenkins's `apply(Job<?, ?>)`
overrides `apply(Job<? extends Job, ? extends Run>)` and reports nothing
while `wide(List<?>)` beside `wide(List<? extends Number>)` still
reports J13023, because javac 25 compares signatures' type arguments
with `Types.containsTypeEquivalent`.

## REQ-6894

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/OverrideStaticMismatch.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideStaticMismatch_interface_static.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideStaticMismatch_package_private_in_another_package.java]

The Java override checks MUST take a package-private method of a
superclass as overridden only by a method of a class in the same
package, so junit's
`SubclassWithNonStaticPackagePrivateBeforeMethod.before()`, in a
subpackage of its superclass's package, reports no J13013 against the
superclass's `static void before()`, while a subclass in the
superclass's own package still does, because JLS 8.4.8.1 lets a method
override a package-private one only from that package.
