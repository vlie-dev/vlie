---
artifact: requirements
topic: java-diagnostics-generics
revised: 2026-12-22
---

# Java Diagnostics Generics requirements

## REQ-4550

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics_bounds.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/CannotSelectFromTypeVariable.java,
  tests/diagnostics/java/09-generics-and-type-arguments/CannotSelectFromTypeVariable_002.java,
  tests/diagnostics/java/09-generics-and-type-arguments/CannotSelectFromTypeVariable_003.java,
  tests/diagnostics/java/09-generics-and-type-arguments/CannotSelectFromTypeVariable_staticCallThroughRawEnumBound_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/CannotSelectFromTypeVariable_staticMemberThroughBound_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/CannotSelectFromTypeVariable_rejectedSelectionThroughBound.java]

When a member is selected from a target that resolves to a type
variable, such as `T.class`, semantic analysis MUST report
`J09001 CannotSelectFromTypeVariable`, except for a non-private method
(in `T.name(..)`), field or member type (otherwise) that a bound of the
type variable declares or inherits, such as `T.valueOf(..)` with
`T extends Enum` or `T.Member.d`, which resolves through the bound and
is checked as the same selection from the bound's class is. A type
selected from a type variable in the `extends` or `implements` clause of
the class that declares it (`class Holder<T> extends Base<T.foo>`) MUST
also be reported as `J09001` at the type variable's name, whereas
elsewhere a type selected from a type variable names a member type of
its bounds and an absent member reports `J06007`.

## REQ-4551

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics_bounds.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/LocalGenericMemberArgumentErrors.java,
  tests/diagnostics/java/09-generics-and-type-arguments/StaticClassFromParameterizedType.java,
  tests/diagnostics/java/09-generics-and-type-arguments/StaticClassFromParameterizedType_002.java,
  tests/diagnostics/java/09-generics-and-type-arguments/StaticClassFromParameterizedType_qualified_member.java,
  tests/diagnostics/java/09-generics-and-type-arguments/StaticClassFromParameterizedType_intermediate_member.java,
  tests/diagnostics/java/09-generics-and-type-arguments/StaticClassFromParameterizedType_003.java]

When a `static` member type is selected through an outer type that
carries type arguments, the semantic analysis MUST report J09002
StaticClassFromParameterizedType.

## REQ-4552

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeArgumentNotWithinBounds.java,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeArgumentNotWithinBounds_binary_and_local.java,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeArgumentNotWithinBounds_002.java]

When an explicit type argument does not satisfy the declared bound of
its type variable, the semantic analysis MUST report J09003
TypeArgumentNotWithinBounds.

## REQ-4553

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/LocalGenericMemberArgumentErrors.java,
  tests/diagnostics/java/09-generics-and-type-arguments/WrongNumberOfTypeArguments.java,
  tests/diagnostics/java/09-generics-and-type-arguments/WrongNumberOfTypeArguments_002.java]

When a type reference that is not a legal raw or diamond form supplies a
number of type arguments different from the declaration's type-parameter
count, the semantic analysis MUST report J09004
WrongNumberOfTypeArguments.

## REQ-4554

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/LocalGenericMemberArgumentErrors.java,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeDoesNotTakeParameters.java,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeDoesNotTakeParameters_002.java,
  tests/diagnostics/java/09-generics-and-type-arguments/TypeDoesNotTakeParameters_003.java]

When type arguments are applied to a type whose declaration has no type
parameters, the semantic analysis MUST report J09005
TypeDoesNotTakeParameters.

## REQ-4555

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics_bounds.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/GenericArrayCreation.java,
  tests/diagnostics/java/09-generics-and-type-arguments/GenericArrayCreation_enclosing_type.java,
  tests/diagnostics/java/09-generics-and-type-arguments/GenericArrayCreation_003.java]

When an array creation's element type is non-reifiable, including a type
variable or a class with arguments other than unbounded wildcards at any
enclosing instance level, the semantic analysis MUST report J09006
GenericArrayCreation. The wildcard `? extends Object` is unbounded.

## REQ-4556

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics_bounds.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/GenericThrowable.java,
  tests/diagnostics/java/09-generics-and-type-arguments/GenericThrowable_002.java]

When a class that declares type parameters has `java.lang.Throwable` in
its resolved supertype chain, the semantic analysis MUST report J09007
GenericThrowable.

## REQ-4557

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics_bounds.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_parameterized_owner_raw_inner.java,
  tests/diagnostics/java/09-generics-and-type-arguments/LocalGenericMemberArgumentErrors.java,
  tests/diagnostics/java/09-generics-and-type-arguments/ImproperlyFormedType_inherited_raw_outer.java,
  tests/diagnostics/java/09-generics-and-type-arguments/ImproperlyFormedType.java]

When a nested generic type omits its inner type parameters, or type
arguments are given on a member of a raw outer type, the semantic
analysis MUST report J09008 ImproperlyFormedType.

An inner generic member class named raw after a parameterized outer
type, `Outer<?>.Inner`, omits its inner type parameters, as javac 25
reports `compiler.err.improperly.formed.type.param.missing` there.

## REQ-4558

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics_bounds.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/MalformedTypeParameterBounds.java,
  tests/diagnostics/java/09-generics-and-type-arguments/MalformedTypeParameterBounds_003.java]

When a type-parameter declaration's first bound resolves to a type
variable and further bounds follow it, the semantic analysis MUST report
J09009 MalformedTypeParameterBounds.

## REQ-4561

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/08-type-compatibility/TypeMismatch_signature_polymorphic_return.java]

When an allowed Java cast whose operand is neither a lambda expression
nor a method reference converts to a parameterized type with a type
argument other than `?`, and the operand is not a subtype of the target
type, type inference MUST report the warning J09012 UncheckedCast at the
operand, in javac's lint category `unchecked`, off by default, whenever
either (a) the operand's type has no type arguments and is raw or not a
subclass of the target's class, or (b) the operand is parameterized and
the type arguments implied by the operand's type for the target's
class—binding every type parameter of the target class and of every
enclosing parameterized class for an inner class (`allparams`) wherever
it appears in that class's supertype at the operand's class, with any
unreached parameter read as `?`—are not contained in the target's type
arguments (for example, `(List<U>) l` for a `List<T>`, or
`(UnicastProcessor<Integer>.UnicastQueueSubscription) up.wip` when the
operand is `Base<?>` rather than `BasicIntQueueSubscription<Integer>`).

When an allowed Java cast whose operand is neither a lambda expression
nor a method reference converts to a type variable—including a type
variable whose upper bound is an intersection such as
`N extends Node & GenericNode<N>`, checked component by component with
all type parameters in scope including the variable itself—and the
operand is not a subtype of that type variable, type inference MUST
report the warning J09012 UncheckedCast at the operand in javac's lint
category `unchecked`, off by default, because the run time cannot verify
unchecked type arguments or type variables (JLS 5.5, 5.1.6.2) and javac
25 reports `compiler.warn.prob.found.req` with
`compiler.misc.unchecked.cast.to.type` there (`Types.isCastable`,
`Types.asSub`, `Types.adapt`, `visitCompoundType`). A lambda expression
or method reference operand is typed against the cast's target type and
MUST NOT report J09012.

## REQ-4565

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]

When a method invocation, class instance creation, explicit constructor
invocation, enum constant's argument list or method reference is
applicable only by variable-arity invocation (JLS 15.12.2.4, so phases 1
and 2 found no applicable method), the member it invokes isn't validly
annotated with an annotation whose name resolves to
`java.lang.SafeVarargs` (a static or final method, a constructor, or a
private method from release 9 on, in source or in a class file), and the
element type of the varargs array, with the receiver's, the class's and
the inferred method type arguments substituted, or erased for a member
reached through a raw type (JLS 4.8), isn't reifiable (JLS 4.7, reading
`? extends Object` as an unbounded wildcard as JLS 4.5.1 does, so a type
variable, a captured variable and an intersection never are), the type
inference post-pass MUST report the warning J09016
UncheckedGenericArrayCreation, naming that array type, at the `(` that
opens the argument list, at the `new` keyword for a class instance
creation or at the first token of a method reference, in javac's lint
category `unchecked`, off by default, because javac 25 reports
`compiler.warn.unchecked.generic.array.creation` there under
`-Xlint:unchecked` (JLS 9.6.4.7, 15.12.4.2).

## REQ-4566

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_anonymous_diamond.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_anonymous_diamond_lambda_result.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_raw_in_constraint_reduction.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_nested_callback_and_target_ownership.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_b2_unchecked_suppresses_target.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_nested_propagation_and_erasure.java]

When the method or constructor that a Java method invocation, class
instance creation, explicit constructor invocation, enum constant or
method reference selects (JLS 15.12.2.5) is applicable only because an
argument needed an unchecked conversion (JLS 5.1.9), in its
compatibility check or in the reduction of its applicability inference
(JLS 18.5.1), from a type that is raw or reaches the formal's class
through a raw supertype or bound to a formal parameter type, or the
element type of one, with a top-level type argument other than `?` or
`? extends Object`, and the member isn't an instance member or
constructor reached through a raw type (JLS 4.8), that is, from a
receiver, or for an unqualified call or `super(...)` the enclosing
class, that is raw or names a supertype raw on the way to the member's
class, type inference MUST report the warning J09017
UncheckedMethodInvocation once per invocation, at the `(` that opens the
argument list, at the `new` keyword for a class instance creation or at
the first token of a method reference's qualifier, in javac's lint
category `unchecked`, off by default, because javac 25 reports
`compiler.warn.unchecked.meth.invocation.applied` there under
`-Xlint:unchecked` (JLS 15.12.2.6).

## REQ-4568

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/raw_types.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_local_and_inherited_members.java,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_parameterized_owner_raw_inner.java]

When a Java class type names a raw type (JLS 4.8)—a generic class or
interface without type arguments on its own name segment, or a
non-static member class whose enclosing type is raw—outside the type a
class literal names, an `instanceof` with no pattern tests, a cast
converts to, an `import` names, a `permits` clause lists (JLS 8.1.6), an
array of one of those, or the qualifier of another class type, or when
an unbound method reference searches a raw type for the instance method
it denotes (JLS 15.13.1), Vlie MUST report the warning J09010 RawTypeUse
at the last `.` of a qualified name and at the name of a simple one, in
javac's lint category `rawtypes`, off by default, because javac 25
reports `compiler.warn.raw.class.use` there under `-Xlint:rawtypes`.

Vlie MUST NOT report J09010 for a generic class named in a `permits`
clause (for example,
`sealed interface Configuration<T extends Configuration<T>> permits AbstractConfiguration`),
whereas a raw supertype in an `extends` or `implements` clause (such as
`implements Comparable`) still reports J09010. A member class's
enclosing type is the one the name writes, so `Out.Mid` names `Out` raw,
or the one its scope supplies when the name does not write it (JLS
6.5.5.1): `Mid` in the body of `Out<T>` is `Out<T>.Mid`, and in a class
that extends `Out` raw or that imports `Mid` it is raw. A type argument
inside a cast's or an `instanceof`'s type is a use of its own, and so is
a type pattern's type. A record pattern's type is a raw use for J09010
only where its type arguments infer to no type (J10008), because
otherwise inference supplies them from the type it matches (JLS 18.5.5).

## REQ-4569

- class: functional
- status: approved
- revised: 2026-11-15
- verification: behavioural
- elaborates: [REQ-9720]

When a Java value in an assignment context (JLS 5.2), a local or field
initializer, an assignment, a `return`, a lambda's result or an array
initializer's element, or an argument of an invocation against its
formal parameter type (JLS 5.3), converts to its target only by an
unchecked conversion (JLS 5.1.9), type inference MUST report the warning
J09011 UncheckedAssignment at the value, in javac's lint category
`unchecked`, off by default, because javac 25 reports
`compiler.warn.prob.found.req` with `unchecked.assign` there under
`-Xlint:unchecked`.

A conversion is unchecked when the target, or an enclosing type of it,
has a type argument other than `?` or `? extends Object`, and the
value's type reaches the target's class only through a raw type: its own
class named raw, a supertype a clause on the way names raw, an anonymous
class's raw base type, the bound of a type variable or captured
variable, or the element type of an array whose target is an array. An
argument is checked against its formal with the method's inferred type
arguments substituted, and an invocation applicable only by an unchecked
conversion infers them from its arguments alone and has the erasure of
its inferred type (JLS 18.5.2.1, 15.12.2.6), as does an instance method
reached through a raw type (JLS 4.8), so assigning either result to a
parameterized type is unchecked too.

## REQ-4571

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]

When a Java instance method of a source or class-file class is called
through a receiver (`super` included) whose view of the method's
declaring class is raw—because the receiver's type is raw or reaches the
declaring class through a raw supertype in an `extends` or `implements`
clause—and at least one of the method's declared parameter types differs
from its erasure (by naming a type variable of the class or of the
method, carrying type arguments including `<?>`, or being an array of
such a type), type inference MUST report the warning J09013
UncheckedCallOnRawType at the `(` that opens the call's argument list,
in javac's lint category `unchecked`, off by default, because javac 25's
`Attr.checkMethod` checks `Types.asOuterSuper(site, sym.owner).isRaw()`
and reports `compiler.warn.unchecked.call.mbr.of.raw.type` whenever the
method's parameter types differ from their erasure (JLS 4.8).

Type inference MUST NOT report J09013 when the class declaring the
method is neither generic nor nested in a generic class, whatever the
method's parameter types (for example, `isAnnotationPresent` called
through a raw `Constructor`), or when every declared parameter equals
its erasure (for example, `box.plain("x")` taking a `String`), whereas
`box.strings(names)` taking a `List<String>` on a raw `Box` and
`super.visit(node, data)` in a class whose superclass implements
`Visitor` raw report J09013.

## REQ-5409

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs]

When a Java class instance creation with a class body names an interface
and writes explicit constructor type arguments after `new`, the semantic
analysis MUST report J09018 AnonymousInterfaceWithTypeArguments at the
type arguments, because JLS 15.9.5.1 gives such an anonymous class a
constructor with no type parameters and javac 25 reports
`compiler.err.anon.class.impl.intf.no.typeargs` for it.

## REQ-5410

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs]

When a Java array creation writes type arguments after `new`,
`new <A> T[n]`, the semantic analysis MUST report J09019
CannotCreateArrayWithTypeArguments at the type arguments, because JLS
15.10.1 gives an array creation no type arguments and javac 25 reports
`compiler.err.cannot.create.array.with.type.arguments` for it.

## REQ-5411

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Java `instanceof` with a type pattern or no pattern tests a
parameterized type whose type arguments are not all unbounded wildcards,
and narrowing the operand's type (whether a class type without type
arguments or a parameterized type) to the tested type is unchecked —
meaning the operand is not a subtype of the tested type and the type
arguments that the operand's type implies for the tested class (binding
each type parameter wherever it stands in the arguments of the tested
class's supertype at the operand's class, with unreachable parameters
read as `?`) are not contained in the tested type's arguments — type
inference MUST report J09020 InstanceofReifiableNotSafe at the
`instanceof` expression, because JLS 15.20.2 allows a non-reifiable type
only where the test is safe and javac 25 reports
`compiler.err.instanceof.reifiable.not.safe` when the `Types.isCastable`
check of `Attr.checkCastablePattern` notes an `unchecked` warning.

## REQ-5485

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java assignment's target is an instance field reached through a
receiver of raw type whose declared type names a type variable of the
field's class, Vlie MUST report the warning J09021
UncheckedAssignToField at the field's name, in javac's lint category
`unchecked`, off by default, because the erasure leaves the assigned
value unchecked (Java Language Specification 4.8) and javac 25 reports
`compiler.warn.unchecked.assign.to.var` there under `-Xlint:unchecked`.

## REQ-5696

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/construction_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/PossibleHeapPollutionVarargs.java,
  tests/diagnostics/java/09-generics-and-type-arguments/PossibleHeapPollutionVarargs_annotation_after_type_parameters_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/PossibleHeapPollutionVarargs_anonymous_constructor.java]

When the superclass constructor an anonymous class's creation selects is
variable-arity and its varargs element type, read as a member of the
anonymous class, isn't reifiable, the semantic analysis MUST report the
warning J09015 PossibleHeapPollutionVarargs at the class body's `{`, or
at an enum constant's name for a constant's class body, whatever
annotates the superclass constructor, in javac's lint category
`unchecked`, off by default, because the constructor the class declares
implicitly takes those parameters and no annotation (JLS 15.9.5.1), and
javac 25's `Check.checkVarargsMethodDecl` reports
`compiler.warn.unchecked.varargs.non.reifiable.type` there under
`-Xlint:unchecked`.

## REQ-5727

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/raw_types.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse.java,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_annotated_constructor_reference_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_argument_of_class.java]

When the type javac infers for a lambda parameter written bare or as
`var`, or for an enhanced `for` variable written as `var`, has a raw
class among its type arguments or a wildcard's bound, at any depth, type
inference MUST report the warning J09010 RawTypeUse at the parameter's
name or the `var`, in javac's lint category `rawtypes`, because javac 25
attributes a type tree made from the inferred type there and
`Check.Validator.visitTypeApply` reports `compiler.warn.raw.class.use`
for each raw argument; the inferred type itself, the arguments of an
outermost `Class` and an array's element type are not checked.

## REQ-5733

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast_array_of_type_variable.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast_functional_operand_negative.java]

When a Java cast converts a value of type `Object`, `Cloneable` or
`java.io.Serializable` to an array type whose element type isn't
reifiable, the unchecked lint MUST report J09012 at the cast, so
micronaut's `(E[]) Array.newInstance(enumType, 0)` warns and
`(String[]) array` doesn't, because javac 25's `Types.isCastable`
(`visitClassType`) warns `unchecked` on a downcast to an array type that
`isReifiable` rejects.

## REQ-5734

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast_array_of_type_variable.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast_functional_operand_negative.java]

When a Java cast converts between an interface type and an unrelated
non-final class or interface type whose operand's arguments, at every
superinterface of the interface side that the other side's class
implements, imply the target's arguments there, the unchecked lint MUST
NOT report J09012, so micronaut's
`(UnsafeExecutionHandle<T, R>) methodExecutionHandle` of a
`MethodExecutionHandle<T, R>` takes no warning while
`(UnsafeExec<String, R>) handle` does, because javac 25's
`Types.sideCast` warns only when `giveWarning` holds at one of the
shared superinterfaces `superClosure` finds, or none is shared, and the
target isn't reifiable.

## REQ-5790

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-9720]

When a method or constructor that `@SafeVarargs` may mark (a
constructor, or a static, final or, from release 9, private method)
carries it, its varargs element type isn't reifiable, and a simple name
of its varargs parameter is converted to a class type or to an array
type that is no varargs parameter's own, the type inference post-pass
MUST report the warning J09014 UnsafeVarargsParameterUse at that name,
in javac's lint category `varargs`, off by default, because javac 25's
`Types.checkUnsafeVarargsConversion` reports
`compiler.warn.varargs.unsafe.use.varargs.param` there under
`-Xlint:varargs` through `Check.ConversionWarner` (JLS 9.6.4.7). The
conversions are a declared local's initializer, an assigned value, the
method's returned value, a cast's or an `instanceof`'s operand, an array
initializer's element, an invocation's argument, and each operand of a
conditional or result of a switch expression in one of these. An
argument converts to its formal parameter type as the selected member
declares it, so one whose formal is a bare type variable, which
inference takes from the argument, and one passed whole to the own
varargs parameter, naming none of the member's type parameters, of a
member javac compiles from source in the same compilation keep the
varargs type and report nothing; a member javac reads from a class file,
the JDK's or another compilation's, has no varargs type on the
parameter, so the array passed whole to it reports. An element read,
`length`, a for-each, a comparison, a string concatenation, a `var`
local's initializer and a use in a nested class's body report nothing.

## REQ-5792

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCallOnRawType.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCallOnRawType_constructor.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCallOnRawType_constructor_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedMethodInvocation_anonymous_diamond.java]

When an explicit `super(...)` in a class that extends its superclass
raw, a creation of a raw type, or an anonymous class creation of one,
invokes a constructor whose parameters differ from their erasure, naming
a type variable of its class or of the constructor or having type
arguments, type inference MUST report the warning J09013
UncheckedCallOnRawType at the `(` of the `super(...)`, at the creation's
`new`, or at the anonymous class body's `{`, in javac's lint category
`unchecked`, because javac 25's `Attr.checkMethod` checks a constructor
like a method and reports `compiler.warn.unchecked.call.mbr.of.raw.type`
there; `this(...)` and a diamond report nothing, except the diamond of
an anonymous class that applies only by an unchecked conversion, whose
class extends the raw type (JLS 18.5.2.1).

## REQ-5794

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
- elaborates: [REQ-9720]

When a method or constructor without `@SafeVarargs` declares a varargs
parameter whose element type is a type variable in scope or a class type
with a type argument other than an unbounded wildcard, the CST validator
MUST report the warning J09015 PossibleHeapPollutionVarargs at the name
of the first formal parameter, the receiver parameter left out, in
javac's lint category `unchecked`, off by default, because javac 25's
`Check.checkVarargsMethodDecl` reports
`compiler.warn.unchecked.varargs.non.reifiable.type` at
`tree.params.head` under `-Xlint:unchecked` (JLS 4.7, 9.6.4.7).

## REQ-5796

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast_array_of_type_variable.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast_functional_operand_negative.java]

A Java invocation of a generic method MUST be unchecked when
applicability inference chooses a type argument that meets its type
parameter's declared bound only by an unchecked conversion, a class-file
method's bound read with its type arguments, so `Enum.valueOf(c, s)`
with `c` a `Class<U>` and `U extends Enum` raw reports J09017 under
`-Xlint:unchecked` and has the erased type `Enum`, and
`(U) Enum.valueOf(c, s)` reports J09012 and no J29002, because javac
25's incorporation checks each instantiation against its bound with
`Types.isSubtypeUnchecked` and the invocation's `Warner`
(`Infer.IncorporationBinaryOpKind.IS_SUBTYPE`), which makes the method
check unchecked and its result erased (`Attr.checkMethod`, JLS
15.12.2.6), and javac reports `unchecked.meth.invocation.applied` and
`unchecked.cast.to.type` there.

## REQ-5818

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]

A Java invocation of a generic method MUST be unchecked when an explicit
type argument meets its type parameter's declared bound only by an
unchecked conversion, the bound read with the receiver's type arguments
and the explicit type arguments in place of the variables it names, so
`op.<CtBinaryOperator>setKind(k)` for
`<C extends CtBinaryOperator<T>> C setKind(BinaryOperatorKind k)`
reports J09017 under `-Xlint:unchecked`, because javac 25 checks each
explicit type argument against its bound with `Types.isSubtypeUnchecked`
and the invocation's `Warner`, which makes the method check unchecked
(`Resolve.rawInstantiate`, JLS 15.12.2.6), and reports
`compiler.warn.unchecked.meth.invocation.applied` there.
