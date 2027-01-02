---
artifact: requirements
topic: java-diagnostics-call-application
revised: 2026-12-20
---

# Java Diagnostics Call Application requirements

## REQ-4650

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/InvalidArgumentCount_missing_argument.java,
  tests/diagnostics/java/11-call-application/InaccessibleMember_hidden_constructor_applicability.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_all_default_primary_constructor.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_002.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_record_and_object_receivers.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_record_and_object_receivers_negative.java,
  tests/diagnostics/java/03-imports-and-packages/StaticNamedImportExcludesInstance.java]

When overload selection rejects the lone candidate of a Java call purely
on argument count, accounting for varargs, and the candidate infers
nothing (because it declares no type parameters, a raw type erases it,
or the call writes explicit type arguments for it), type inference MUST
report `J11001 InvalidArgumentCount`. A call with an argument missing
from the source MUST NOT report it.

## REQ-4651

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_first_error_at_the_creation.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_exact_method_ref_parameters_verbose.java,
  tests/diagnostics/java/11-call-application/NestedVarargPolicy.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_collect_after_unavailable_lambda_method.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_collect_after_unavailable_lambda_method_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_completing_switch_lambda.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_generic_fluent_numeric_result_class_file_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_generic_fluent_numeric_result_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_generic_receiver_recovery.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_record_and_object_receivers.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_throwing_switch_lambda_negative.java]

When no overload applies, inference MUST report J11002
NoApplicableOverload if several candidates remain after setting aside
plain argument-count mismatches or if every candidate in a set of
multiple overloads fails only that count check.

## REQ-4652

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_enum_fixed_class_identity_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_enum_implicit_value_of_shadowed_string_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_record_constructors.java,
  tests/diagnostics/java/11-call-application/CollectorEntryKey.java,
  tests/diagnostics/java/11-call-application/InheritedOverlayType.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_record_and_object_receivers.java,
  tests/diagnostics/java/11-call-application/StageLambdaParameter.java]

When a single non-vararg candidate matches a call on arity but an
argument is not assignable to its parameter, the inference MUST report
J11003 ArgumentTypeMismatch at the first offending argument.

## REQ-4653

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_first_error_at_the_creation.java,
  tests/diagnostics/java/11-call-application/VarargsArgumentMismatch.java,
  tests/diagnostics/java/11-call-application/VarargsArgumentMismatch_002.java,
  tests/diagnostics/java/11-call-application/PolymorphicSignatureInvocation.java,
  tests/diagnostics/java/11-call-application/VarargsArgumentMismatch_record_constructors.java]

When the only candidate is a varargs method whose fixed parameters all
match, the call is not a direct-array invocation, and an element bound
to the `T...` tail is not assignable to the element type, the inference
MUST report J11004 VarargsArgumentMismatch at the first such element. A
signature-polymorphic invocation MUST report J11004 at the invocation
for its first bare lambda or method reference argument, because javac 25
finds its `Object` element no functional interface and reports
`compiler.misc.varargs.argument.mismatch`.

## REQ-4654

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/InferenceArgLengthMismatch.java,
  tests/diagnostics/java/11-call-application/InferenceArgLengthMismatch_too_few.java,
  tests/diagnostics/java/11-call-application/InferenceArgLengthMismatch_generic_constructor.java]

When the lone candidate of a Java method or constructor invocation, or
the lone candidate remaining once candidates failing the plain
argument-count check are set aside, is a generic method or constructor
whose type arguments the invocation leaves to inference and whose arity
the argument count does not fit, type inference MUST report
`J11005 InferenceArgLengthMismatch`.

## REQ-4655

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/AmbiguousCall_poly_array_boxing_mref_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_002.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_enclosing_binary_bound_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_raw_vs_generic_supertype.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_binary_bound_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_enum_bound_negative.java,
  tests/diagnostics/java/11-call-application/CapturedVoidReference.java,
  tests/diagnostics/java/11-call-application/RecursiveIterableOverload.java]

When two or more applicable candidates remain after phase-2
applicability and not exactly one dominates under the JLS 15.12.2.5
most-specific relation, the inference MUST report J11006
AmbiguousMethodInvocation.

## REQ-4656

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/InvalidArgumentCount.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_002.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_unresolved_receiver.java]

When a call's receiver type is `Error`, the inference MUST NOT report
any call-application diagnostic (`J11001` through `J11006`) for that
call.

## REQ-4657

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/AmbiguousCall_poly_array_boxing_mref_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_unresolved_argument_leaves_the_call_unknown_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_partly_unresolved_argument_leaves_the_call_unknown_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_002.java]

When any argument type or applicable candidate's parameter type that the
most-specific comparison would compare is `Error`, the inference MUST
NOT report J11006 AmbiguousMethodInvocation. When an argument whose type
is or contains `Error` leaves open which of several candidates with
different result types the call invokes, in whatever applicability phase
each applies, the call's type MUST be `Error`, so that a member the
result of an unrelated overload lacks isn't reported, because javac's
`Attr.checkIdInternal` gives a method selected for an erroneous argument
an erroneous type.

## REQ-4658

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/WrongNumberOfMethodTypeArguments.java,
  tests/diagnostics/java/11-call-application/WrongNumberOfMethodTypeArguments_class_file_method.java,
  tests/diagnostics/java/11-call-application/WrongNumberOfMethodTypeArguments_matching_count_negative.java]

A call giving explicit type arguments to a generic method that declares
a different number of type parameters MUST report J11007
WrongNumberOfMethodTypeArguments, because JLS 15.12.2.1 leaves a generic
method given the wrong number of type arguments not applicable, and
javac 25 rejects the call with `compiler.err.cant.apply.symbol` and
`compiler.misc.wrong.number.type.args`. A method that declares no type
parameters is not generic, so type arguments given to it, which JLS
15.12.2.1 ignores, fall outside the rule.

A classfile method counts as a source one does, its arity, varargs flag
and type parameters read from its descriptor and `Signature` attribute,
so `Arrays.<String, Integer>asList("")` is reported, as javac 25 reports
`compiler.err.cant.apply.symbol.noargs` there.

## REQ-4660

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/11-call-application/PolymorphicSignatureInvocation.java]

When a Java call applies a variable-arity method by fixed arity and its
last argument is `null`—including when the varargs element type is a
parameterized class type such as `Class<?>` in
`getDeclaredMethod(String, Class<?>...)`—or an array that is a subtype
of the varargs parameter's element type and whose erasure differs from
the parameter's array type, type inference MUST report the warning
J11008 InexactVarargsArgument at that argument, always on with no lint
category, because javac 25's `Check.checkMethod` finds `null` or that
array a subtype of the element type (`isSubtypeUnchecked`) and reports
`compiler.warn.inexact.non-varargs.call` there (JLS 15.12.4.2). A
signature-polymorphic invocation MUST NOT report J11008 because each
argument supplies a distinct parameter.

## REQ-4661

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/overloads.rs,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload.java,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload_anonymous_class.java,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload_both_inherited.java,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload_local_class.java,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload_one_abstract_by_signature.java,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload_substituted_supertype.java,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload_unreadable_abstract_parameter_negative.java,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_unreadable-sam-signature.kt,
  tests/diagnostics/java/11-call-application/PotentiallyAmbiguousOverload_unresolved_supertype_argument_negative.java]

When a class, interface, enum, or record C—including local types and
anonymous classes (such as enum constant class bodies)—has as members
two methods of one name, neither declared in C under
`@SuppressWarnings("overloads")`, whose parameter types all resolve
(keeping unresolved supertype arguments as errors rather than reading
them raw), that take as many parameters, a variable-arity one taking
fewer padded to the other's count with its component type, and whose
types at each position, read as members of C, by erasure where C reaches
the declaring type raw, and a variable-arity one by its component, are
related by subtyping (JLS 4.10, boxing and unchecked conversion
excluded) or are functional interfaces (JLS 9.8, override-equivalent
abstract methods counted once, treating any interface with unreadable
abstract-method or same-name/arity concrete-override parameter erasures
as unknown) whose function types take the same nonzero number of
parameters, the latter at least once, unless a proper supertype of C has
as members the methods these are, override or hide, and they meet this
test there, and when neither was taken by an earlier pair in C's member
order, the semantic analysis MUST report the warning J11009
PotentiallyAmbiguousOverload at the first method's name when C declares
it, or else at C's declaration keyword, an anonymous class body's `{`,
or an enum constant's name, in javac's lint category `overloads`, off by
default, because javac 25 reports
`compiler.warn.potentially.ambiguous.overload` there under
`-Xlint:overloads`.

## REQ-5415

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs]

When a Java class instance creation with a class body names an interface
and passes one or more arguments, the semantic analysis MUST report
J11010 AnonymousInterfaceWithArguments at the first argument, because
JLS 15.9.5.1 gives such an anonymous class a constructor with no
parameters and javac 25 reports
`compiler.err.anon.class.impl.intf.no.args` for it.

## REQ-5416

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/ExplicitTypeArgumentsOutsideBounds.java,
  tests/diagnostics/java/11-call-application/ExplicitTypeArgumentsOutsideBounds_raw_bound_unchecked_negative.java,
  tests/diagnostics/java/11-call-application/RawWildcardWitness.java,
  tests/diagnostics/java/11-call-application/UnrelatedVariableBound.java]

When a Java method invocation, class instance creation, or explicit
constructor invocation (`this(...)` or `super(...)`) writes explicit
type arguments and a type argument falls outside the declared bound of
its type parameter, type inference MUST report
`J11011 ExplicitTypeArgumentsOutsideBounds` at the invocation or
creation rather than `J10003`.

## REQ-5478

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/11-call-application/MethodReferenceNotResolved_value_class_constructor.java]

When a Java method reference outside an invocation targets a functional
interface and its qualifier, every supertype of which resolves, has no
method of its name, a supertype's private one counting as none, and a
constructor of a Kotlin value class, which is synthetic, too, or it
names a static method through a parameterized type, or it gives a raw
generic class's constructor reference explicit type arguments, the
inference MUST report J11012 MethodReferenceNoSuchMethod, J11016
RawConstructorReferenceWithTypeArguments or J11017
StaticMethodReferenceThroughParameterizedType at the reference, because
each of those finds no compile-time declaration (Java Language
Specification 15.13.1) and javac 25 reports `compiler.err.invalid.mref`
there, with `compiler.misc.cant.resolve.location.args`,
`compiler.misc.static.mref.with.targs` or
`compiler.misc.mref.infer.and.explicit.params`.

## REQ-5479

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/compatibility.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/compatibility_limits.rs,
  tests/diagnostics/java/11-call-application/TooManyParameters_compact_canonical.java,
  tests/diagnostics/java/11-call-application/TooManyParameters_implicit_canonical.java,
  tests/diagnostics/java/11-call-application/TooManyParameters_local_canonical.java,
  tests/diagnostics/java/11-call-application/TooManyParameters_local_canonical_negative.java]

When the parameters of a Java method, a constructor or a record's
implicit or compact canonical constructor take more than 255 slots, a
`long` or `double` taking two, the instance of an instance method or a
constructor one and the enclosing instance of an inner member class's
constructor one, and a receiver parameter none, the semantic analysis
MUST report J11013 TooManyParameters at the declaration's name, as a
finding of javac's code generation that an attribution error in the same
body suppresses, because a method descriptor takes at most 255 slots
(Java Virtual Machine Specification 4.3.3) and javac 25 reports
`compiler.err.limit.parameters` there. A local record is implicitly
static and its canonical constructor follows the same slot limit as any
other record. An enum's constructor and an ordinary local or anonymous
class's take synthetic parameters of their own and fall outside the rule
(issue #464).

## REQ-5541

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/11-call-application/InaccessibleVarargsType.java,
  tests/diagnostics/java/11-call-application/InaccessibleVarargsType_accessible_or_fixed_arity_negative.java]

When the member a Java call selects applies only by variable arity and
the class of its varargs element type, erased, isn't accessible where
the call is, as a public method `foo(A...)` of a public class called
from another package where `A` is package-private, the inference MUST
report J11014 InaccessibleVarargsType at the invocation, because the
call can't create the array it passes (JLS 15.12.4.2) and javac 25
reports `compiler.err.cant.apply.symbol` with
`compiler.misc.inaccessible.varargs.type` there, from the check
`Resolve.varargsAccessible` makes once the member is chosen.

## REQ-5543

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When the only candidate of a Java call is a generic method or
constructor, or the one constructor of a diamond creation, and an
argument isn't assignable to a parameter whose declared type mentions
none of the type parameters inference solves, the inference MUST report
J11003 ArgumentTypeMismatch at that argument, or J11004
VarargsArgumentMismatch at the invocation for a variable-arity element,
because the argument's constraint holds no inference variable and
reduces to plain compatibility (JLS 18.2.1), and javac 25 reports
`compiler.misc.infer.no.conforming.assignment.exists` or
`compiler.misc.infer.varargs.argument.mismatch`, which its compact form
rewrites to `compiler.err.prob.found.req` at the argument when the
mismatch names no inference variable
(`Resolve.MethodResolutionDiagHelper`, `inferArgMismatchTemplate`).

## REQ-5545

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

A Java class instance creation with a class body that names a class MUST
select a constructor of that class for its arguments, a protected one
accessible from any package, and report the failed selection as a
creation without a body reports it (J11001, J11002, J11003, J11004, or
J10001 for a diamond), because the anonymous class's constructor invokes
that superclass constructor (JLS 15.9.3, 15.9.5.1) and javac 25 resolves
it with `Resolve.resolveConstructor` on the named class in
`Attr.visitNewClass`, with `selectSuper` set so a protected constructor
is accessible, reporting `compiler.err.cant.apply.symbol` at the
creation.

## REQ-5629

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When the compilation gives method diagnostics in javac's compact form,
and an anonymous class creation that names its class without a diamond
has its argument reported as J11003 ArgumentTypeMismatch because the
lone constructor of the arity rejects it, the inference MUST also report
J11015 AnonymousClassConstructorNotFound at the creation's `new`,
because javac 25 then reports `compiler.err.cant.resolve.args` there:
`Resolve.MethodResolutionDiagHelper` rewrites the `cant.apply.symbol` of
an `ARG_MISMATCH` to `prob.found.req` at the argument,
`TypeEnter.getDefaultConstructorHelper` gives the anonymous class no
constructor, so `Attr.visitAnonymousClassDefinition` finds none for the
arguments, and `Log.shouldReport` keeps that second error because its
position is free; a varargs element mismatch, a mismatch whose detail
names an inference variable, several surviving candidates, an
inaccessible constructor and a diamond creation keep the first error at
the creation, so they get no J11015.

## REQ-5636

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_first_error_at_the_creation.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_exact_method_ref_parameters_verbose.java]

When a Java invocation has several candidates of its argument count and
its lambda or method reference arguments leave none of them potentially
applicable, by a method reference's arity or a lambda's arity or body
shape (JLS 15.12.2.1), the inference MUST report J11002
NoApplicableOverload at the call, because javac 25 finds every candidate
inapplicable and `Resolve` reports `compiler.err.cant.apply.symbols`.

## REQ-5638

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_explicit_or_void_target.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java]

When a Java invocation's one candidate of its argument count is generic
and an implicitly typed lambda argument whose block body is neither
void- nor value-compatible meets a function type that returns a value,
the inference MUST report J11003 ArgumentTypeMismatch at the call beside
J10007, because javac 25 reports the candidate's inapplicability as
`compiler.err.cant.apply.symbol` with
`compiler.misc.infer.no.conforming.assignment.exists`, which
`Resolve.MethodResolutionDiagHelper` leaves at the call since the
mismatch names an inference variable.

## REQ-5641

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When a Java anonymous class is created with a diamond,
`new Box<>() {... }`, and the creation's inference succeeds, Java type
inference MUST give the anonymous class the supertype that inference
infers, its arguments taken from the creation's arguments and its
target, so that the anonymous class's own members, and every later read
of the instance in the creating body, see the inferred type arguments:
`plain(1)` inside `new Box<>() {... }` of a
`Box<T extends CharSequence>` is J11003, and `put("x")` against
`<U extends T> void put(U u)` is accepted, because javac 25's
`Attr.visitNewClass` infers the diamond before it attributes the
anonymous class body against the inferred supertype (JLS 15.9.3,
15.9.5).

## REQ-5643

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When a Java invocation's argument has a wildcard-parameterized type,
overload selection and the argument check MUST read the argument's type
capture-converted at its own position, a capture distinct from the
receiver's and from every other argument's, so `any.addAll(any)` on a
`List<?>` and `any.put(any)` on a `Box<?>` whose `put` takes
`Box<? extends T>` report J11003, while an argument whose capture's
bounds meet the parameter is accepted, because javac 25's `Attr` types
each argument expression through `Types.capture`, which mints a fresh
captured type each time, and `Resolve` finds the method inapplicable
(JLS 6.5.6.1, 5.1.10, 15.12.2.2).

## REQ-5645

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Java invocation passes a lambda expression or a method reference,
overload selection MUST treat a candidate whose parameter at that
position is a primitive type, an array type or a class type as not
potentially applicable, so `coldest(stream ->...)` selects
`coldest(Function<...>)` over `coldest(int)` and reports nothing,
because javac 25's `Resolve` finds a lambda or a method reference
potentially compatible only with a functional interface type or a type
parameter of the method (JLS 15.12.2.1).

## REQ-5646

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_first_error_at_the_creation.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_exact_method_ref_parameters_verbose.java]

When a Java invocation passes an expression lambda whose body is a
statement expression, an assignment, a compound assignment, an increment
or decrement, a method invocation or a class instance creation, overload
selection MUST read the lambda as void-compatible as well as
value-compatible, so `(event, sequence) -> event.value = sequence` keeps
a candidate whose function type returns `void` potentially applicable
and reports no J11002, because javac 25's `Attr` and `DeferredAttr` find
a statement expression body compatible with a `void` function type (JLS
15.27.2, 15.12.2.1).

## REQ-5649

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

The analysis MUST read the form of javac's method diagnostics from the
compilation's javac arguments as `Resolve` sets `compactMethodDiags`:
compact under a last `-Xdiags:compact`, verbose under a last
`-Xdiags:verbose`, and with neither, compact unless `-XDrawDiagnostics`
is given, so a build passing `-Xdiags:verbose` or `-XDrawDiagnostics`
gets no J11015 AnonymousClassConstructorNotFound and gets J11003
ArgumentTypeMismatch at the invocation rather than at the argument, the
`new` of a class instance creation, the `.` before the method name of a
qualified call or the name of an unqualified one, because javac 25 then
keeps `cant.apply.symbol` at the invocation
(`Resolve.InapplicableSymbolError.getDiagnostic` gives it no rewriter)
and `Log.shouldReport` drops the second error at the creation.

## REQ-5683

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaParameterTypesMismatch_kotlin_function_with_continuation_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaParameterTypesMismatch_parameter_count.java,
  tests/diagnostics/java/08-type-compatibility/LambdaParameterTypesMismatch_lone_candidate_argument.java]

When a Java method invocation, class instance creation or enum constant
has one candidate that takes as many arguments as it passes, and a
lambda argument declares another number of parameters than the function
type of that candidate's parameter, the inference MUST report, where
javac's method diagnostics are compact, J08026
LambdaParameterTypesMismatch at the lambda and, for an anonymous class
creation that is no diamond, J11015 AnonymousClassConstructorNotFound at
the creation; and where they are verbose or raw, J11003
ArgumentTypeMismatch at the invocation when that candidate is the only
one, and J11002 NoApplicableOverload when others fail by their number of
parameters, because javac 25's `Resolve` reports `cant.apply.symbol`
with `no.conforming.assignment.exists: incompatible.arg.types.in.lambda`
there, `MethodResolutionDiagHelper.rewrite` turns it into
`prob.found.req` at the lambda in the compact form, and several
candidates are `cant.apply.symbols` in the verbose form. `run(x -> x)`
against `run(Runnable)` reported nothing.

## REQ-5687

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When a Java invocation's argument is a generic method invocation whose
type a candidate's parameter decides, and that parameter holds a capture
the enclosing invocation made, the argument's inference MUST be able to
solve a type variable to that capture while the candidate's
applicability is checked, so `future.complete(nullRef())` on a
`CompletableFuture<?>` and `numbers.add(nullRef())` on a
`List<? super Integer>` report no J11003, while the argument's recorded
type holds no capture, because javac 25's `Infer` solves a nested
generic invocation's inference variables jointly with the enclosing
one's, against the captured parameter types `Attr.checkMethod` gives it
(JLS 18.5.2.2, 15.12.2.2).

## REQ-5692

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/InaccessibleMember.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_002.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_003.java]

When a Java constructor's body holds no explicit constructor invocation,
or a Java class other than an enum, a record or an interface declares no
constructor, type inference MUST resolve the implicit `super()` call
(JLS 8.8.7, 8.8.9) against the superclass's constructors as it resolves
a written `super()`, and report what that resolution finds, such as
J11001 InvalidArgumentCount, J04001 InaccessibleMember, J30002
DeprecatedApiUse or J23001 UnreportedCheckedException, at the body's `{`
for a constructor and at the class's `class` keyword for a default
constructor, because javac 25's `Attr.visitMethodDef` prepends `super()`
at the body's position when `TreeInfo.hasAnyConstructorCall` finds none,
and `TypeEnter`'s default constructor calls it at the class's position.
A `super()` into `java.lang.Enum` resolves `Enum`'s constructor, because
`Attr.visitApply` prefixes the implicit `String` and `int` arguments.

## REQ-5697

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Type inference MUST read a Java local or anonymous class from its own
declaration as it reads a class the file declares at the top: a
simple-name call to a method the class declares has that method's
declared return type, a local class's constructor's `super(...)` call,
explicit or implicit, resolves against the superclass its `extends`
clause names, and a local class other than an interface, an enum or a
record that declares no constructor has a default constructor whose
`super()` call reports at the class's `class` keyword, so J08001
TypeMismatch, J30002 DeprecatedApiUse, J23002
UnreportedExceptionDefaultConstructor and the other findings about those
calls report as they do in a class the file declares at the top, because
javac 25's `Attr.attribClass` attributes a local class as any other,
`TypeEnter` gives it a default constructor at its position, and
`Check.checkDeprecated` warns at the default constructor's `super()`
there.

## REQ-5721

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: REQ-5697
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Type inference MUST read a field a Java anonymous class declares, named
by its simple name in a method of that class or of a class declared
inside it, as having the type its declaration gives that variable, a
`[]` after the variable's name included, so J08001 TypeMismatch reports
a read whose type the context can't take, and a call taking the field as
an argument selects its overload by that type rather than by an unknown
one, because javac 25's `Attr.attribClass` enters an anonymous class's
fields as members of its class symbol (`MemberEnter.visitVarDef`), and
`Resolve.findField` finds them there.

## REQ-5723

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: REQ-5697
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

The anonymous class of a qualified Java creation,
`outer.new Inner() {...}`, MUST extend the member class `Inner` of the
outer instance's compile-time type, so a simple name in its body finds
the fields and methods that class declares or inherits before a local of
the creating method, and its `this` is a value of that class's type, so
J21007 NonEffectivelyFinalCapture, J06005 UnresolvedMethod, J08001
TypeMismatch and J13008 AbstractMethodNotImplemented report on it as
they report on an unqualified creation of the same class, because javac
25's `Attr.visitNewClass` attributes the class as a selection `T.Inner`
of the outer expression's type `T` and makes it the anonymous class's
superclass before it attributes the class body.

## REQ-5795

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

In the strict and loose phases of Java overload selection, a
variable-arity candidate MUST be potentially applicable only when each
lambda and method reference argument meets its parameter as declared, so
a lambda or a method reference at the trailing array parameter leaves
the candidate to the variable-arity phase, and AssertJ's
`extracting(CtFieldWrite::getVariable)` selects
`<T> extracting(Function<? super ACTUAL, T>)` over
`extracting(Function<? super ACTUAL, ?>...)` and reports neither J11006
nor a J06005 on the chained `actual()`, because javac 25 checks each
argument against the formal as declared in the phases that don't require
varargs (`Resolve`'s `argumentsAcceptable`, which expands the formals
only when `phase.isVarargsRequired()`), and a lambda or a method
reference against an array finds no function descriptor
(`Types.findDescriptorInternal`, `not.a.functional.intf`; JLS 15.12.2.1,
15.12.2.2).

## REQ-5799

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When Java overload selection compares two candidates whose parameters at
an exact method reference argument are unrelated functional interfaces,
one function type returning a primitive and the other a reference, the
candidate whose function type returns a primitive MUST be more specific
exactly when the referenced method's declared result is a primitive, and
the other exactly when it is a reference, so spring's
`selectMethods(type, this::isExchangeMethod)` with a `boolean` method
selects `selectMethods(Class<?>, MethodFilter)` over
`<T> selectMethods(Class<?>, MetadataLookup<T>)` and its `.stream()`
resolves, because javac 25's
`Resolve.MostSpecificFunctionReturnChecker.visitReference` decides mixed
results by the reference's standalone declared return type (JLS
15.12.2.5, 18.5.4).

## REQ-5805

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

A Java field access whose receiver's type is a type variable MUST read
the field from the variable's bounds, declared or inherited there, so
`createdBefore.compareTo(entity.createdDate)` with `entity` an
`E extends Entity` passes an `Instant` and reports no J11003, because a
type variable's members are those of the intersection of its bounds (JLS
4.4, 4.9), which javac 25's `Attr.visitSelect` selects in through the
variable's upper bound.

## REQ-5807

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_annotation_element.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_anonymous_class_field_argument_negative.java]

Overload selection for a Java call with an explicit receiver MUST choose
among every method of the name the receiver's type has, those it
declares and those it inherits from supertypes at any depth, together,
so `put(key, value)` with `long` arguments on a subinterface of
fastutil's `Long2ObjectMap` selects `put(long, V)` in the strict phase
and reports no J30002 for the deprecated `put(Long, V)`, because JLS
15.12.2.1 makes every member method of the type a potentially applicable
candidate, and javac 25's `Resolve.findMethod` walks the whole supertype
closure before it picks the most specific.

## REQ-5809

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

A Java conditional expression passed as a method argument, one of whose
operands is a lambda or a method reference, MUST be checked against each
candidate's parameter by checking each operand against it, so caffeine's
`setExecutorFactory(flag ? ForkJoinPool::commonPool: () -> Runnable::run)`
for a `Factory<Executor>` parameter reports no J11003, because JLS
15.25.3 makes a reference conditional with a lambda or method reference
operand a poly expression, whose type is its target when each operand is
compatible with it.

## REQ-5811

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/11-call-application/AmbiguousCall_poly_array_boxing_mref_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_002.java]

Java inference MUST take each local or anonymous class that encloses an
unqualified call's class, out to the class declaring the outermost one,
as a type the call may be invoked on, so guava's
`successors((N) endpointPair.nodeU())` in an anonymous `AbstractSet`
inside an anonymous `AbstractGraph<N>` reads `Graph<N>.successors(N)`
through that `AbstractGraph<N>` and reports no J11006 against the
override the anonymous class declares, because JLS 15.12.1 invokes an
unqualified method on the innermost enclosing class that has a member
method of the name.
