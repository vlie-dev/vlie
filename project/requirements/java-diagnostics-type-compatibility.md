---
artifact: requirements
topic: java-diagnostics-type-compatibility
revised: 2027-01-02
---

# Java Diagnostics Type Compatibility requirements

## REQ-4500

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/checked.rs,
  tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_anonymous_inner_array.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_anonymous_inner_cursor.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_anonymous_inner_member_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_anonymous_inner_nested_cursor.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_body_class_construction_scope.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_rigid_array_arguments.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_signature_polymorphic_return.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_unboxing_type_variable_incompatible.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_generic_inner_method_reference.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_local_catch_type.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_local_inner_signatures.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_raw_bounded_method_reference.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_bytecode_sam_substituted_signatures.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_cross_view_sam_substituted_signatures.java]

When a value in an initializer, assignment, argument, or return position
neither unifies with nor is assignable to the target type, the inference
MUST report J08001 TypeMismatch once.

## REQ-4501

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/08-type-compatibility/InconvertibleCast_conditional_same_boxed_operands_keep_box_class_negative.java,
  tests/diagnostics/java/08-type-compatibility/InconvertibleCast_switch_same_boxed_results_keep_box_class_negative.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_numeric_conditional_lambda_result.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_numeric_conditional_lambda_result_negative.java]

The inference MUST type a conditional expression by JLS 15.25 from its
operand types alone: that wrapper type, without unboxing, when both
operands are of one wrapper class (whatever their nullability),
`boolean` when both operands convert to `boolean`, the binary numeric
promotion after unboxing when both convert to numeric types, and the
least upper bound only otherwise. A lambda body that is a numeric
conditional, a literal operand included, MUST constrain the invocation
as one result of that promoted type.

## REQ-4502

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a non-compound assignment context performs a narrowing primitive
conversion without a cast, including a constant integer that does not
fit a `byte`, `short`, or `char` target, the inference MUST report
J08002 LossyConversion.

## REQ-4503

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/CannotDereference_primitive_receiver.java]

When a `.member` selection's receiver infers to a primitive type, the
inference MUST report J08003 CannotDereference.

## REQ-4504

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/ArrayRequired_array_switch_index_negative.java,
  tests/diagnostics/java/08-type-compatibility/ArrayRequired_primitive_indexed.java]

When an index `[]` operation's indexed value infers to a non-array type,
the inference MUST report J08004 ArrayRequired.

## REQ-4505

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/IncomparableTypes_class_of_an_unrelated_array.java,
  tests/diagnostics/java/08-type-compatibility/IncomparableTypes_unrelated_classes.java,
  tests/diagnostics/java/08-type-compatibility/IncomparableTypes_class_of_a_generic_array_negative.java]

When Java `==` or `!=` compares two reference operands, neither `Error`
nor `null`, the inference MUST report J08005 IncomparableTypes if and
only if neither operand's type has a casting conversion to the other's,
reading a capture in a type-argument position as the wildcard it
captured, so a `Class<? super T>` read through a
`Holder<? super Integer>` compared with `String.class` reports J08005
and a `Deser<Object>` compared with a `Deser<?>` value does not, because
javac 25's `Attr.visitBinary` reports `incomparable.types` where
`Types.isCastable` fails after `Types.rewriteQuantifiers` (JLS 15.21.3,
5.5).

## REQ-4506

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/DotClassExpected_primitive_array_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type_as_a_value.java]

When a path that resolves to a type appears in a value position other
than the receiver of a static access, in a file without syntax errors,
the inference MUST report J08006 UnexpectedType.

## REQ-4507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/TypeMismatch_signature_polymorphic_return.java,
  tests/diagnostics/java/08-type-compatibility/InconvertibleCast_unrelated_classes.java,
  tests/diagnostics/java/08-type-compatibility/InconvertibleCast_switch_same_boxed_results_keep_box_class_negative.java,
  tests/diagnostics/java/08-type-compatibility/InconvertibleCast_conditional_same_boxed_operands_keep_box_class_negative.java,
  tests/diagnostics/java/08-type-compatibility/InconvertibleCast_boolean_and_numeric_primitive.java]

When a Java cast's operand type and target type have no casting
conversion—including unrelated types with no boxing or unboxing path, a
`final` class cast to an interface it does not implement, a type
variable whose bound has no casting conversion to the target, or types
whose supertypes at a common generic class (including enclosing types'
type arguments) are provably distinct or disjoint parameterizations when
reading wildcard and type variable bounds for what they admit—the
inference MUST report J08007 InconvertibleCast at the cast. This
includes casting a `void` invocation to a value type or casting between
`boolean` and a numeric primitive.

For example, `(List<String>) integers` for a `List<Integer>` has no
casting conversion because no value has both types (JLS 4.5, 5.5,
5.5.1), matching javac 25's `compiler.err.prob.found.req` with
`compiler.misc.inconvertible.types` (`Types.isCastable` rejecting
disjoint type arguments via `disjointTypes` and `notSoftSubtype`, and
rejecting a `final` class with no supertype at the interface via
`sideCastFinal`).

## REQ-4508

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/ReferenceTypeRequired_array_constructor_reference_negative.java,
  tests/diagnostics/java/08-type-compatibility/ReferenceTypeRequired_primitive_lock.java,
  tests/diagnostics/java/08-type-compatibility/ReferenceTypeRequired_boxed_value_negative.java]

A `synchronized` statement whose lock expression has a primitive type
MUST report J08011 ReferenceTypeRequired at the lock, because JLS 14.19
requires a reference type there, and javac 25 rejects it with
`compiler.err.type.found.req`.

## REQ-4510

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]

When a compound assignment's right operand has a primitive type that
converts to the left operand's primitive type by neither identity,
widening nor the narrowing of a constant that fits, type inference MUST
report the warning J08012 CompoundAssignmentNarrowing at the right
operand, in javac's lint category `lossy-conversions`, off by default,
because javac 25 reports `compiler.warn.possible.loss.of.precision`
there under `-Xlint:lossy-conversions` (JLS 15.26.2, 5.2).

## REQ-5402

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When a Java array initializer written without `new`, `{...}`,
initializes a variable or an enclosing initializer's component whose
type is not an array type, the inference MUST report J08013
IllegalInitializerForType at the initializer, and not J08001, because
JLS 10.6 lets an array initializer initialize only an array and javac 25
reports `compiler.err.illegal.initializer.for.type` for it.

## REQ-5403

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When the expression of a Java enhanced `for` has a known type that is
neither an array type nor a type with an `iterator()` method, the
inference MUST report J08014 ForeachNotApplicable at the expression, and
not J06005, because JLS 14.14.2 requires an `Iterable` or an array and
javac 25 reports `compiler.err.foreach.not.applicable.to.type` for it.

## REQ-5404

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/ResourceNotAutoCloseable_own_close_method.java,
  tests/diagnostics/java/08-type-compatibility/ResourceNotAutoCloseable_resource_not_autocloseable.java,
  tests/diagnostics/java/08-type-compatibility/ResourceNotAutoCloseable_type_variables_and_primitives.java]

When a resource of a Java `try`-with-resources statement has a known
type that is no subtype of `AutoCloseable`, even one that declares a
`close()` method of its own, the inference MUST report J08015
ResourceNotAutoCloseable at the resource, and not J06005, because JLS
14.20.3 requires an `AutoCloseable` resource and javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.try.not.applicable.to.type` for it.

## REQ-5405

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When a Java record pattern names a class, interface, enum or annotation
type whose declaration is known and is not a record, the inference MUST
report J08016 DeconstructionPatternOnlyRecords at the pattern, because
JLS 14.30.1 requires a record class and javac 25 reports
`compiler.err.deconstruction.pattern.only.records` for it.

## REQ-5406

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When a Java record pattern writes `var` as its type,
`var(var x, var y)`, the inference MUST report J08017
DeconstructionPatternVarNotAllowed at the pattern, because JLS 14.30.1
requires a record pattern to name its type and javac 25 reports
`compiler.err.deconstruction.pattern.var.not.allowed` for it.

## REQ-5407

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When a Java record pattern of a record with known components has a
number of nested patterns other than the number of components, the
inference MUST report J08018 IncorrectNumberOfNestedPatterns at the
pattern, because JLS 14.30.1 pairs each nested pattern with one
component and javac 25 reports
`compiler.err.incorrect.number.of.nested.patterns` for it.

## REQ-5408

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When a Java lambda with an expression body targets a function type whose
result is `void` and the body is not a statement expression, a
parenthesized call or assignment included, but neither a conditional nor
a `switch` expression, which are `J08009`, the inference MUST report
J08019 LambdaBodyNotStatementExpression at the body, because JLS 15.27.3
requires a statement expression there and javac 25 reports
`compiler.err.prob.found.req` with `compiler.misc.stat.expr.expected`
for it.

## REQ-5464

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java lambda or method reference outside an invocation converts to
a class, an enum, a record, an annotation interface or an interface
declared `sealed`, the inference MUST report J08020
NotAFunctionalInterface at the lambda or reference, because only an
interface that is not declared `sealed` is a functional interface (Java
Language Specification 9.8) and the reference javac reports
`compiler.err.prob.found.req` with `compiler.misc.not.a.functional.intf`
there.

## REQ-5465

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java lambda or method reference outside an invocation converts to
an interface that declares and inherits no abstract method, less those
of `Object` and those a default overrides, the inference MUST report
J08021 FunctionalInterfaceWithoutAbstractMethod at the lambda or
reference, because such an interface is no functional interface (Java
Language Specification 9.8) and javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.not.a.functional.intf.1` and `compiler.misc.no.abstracts`
there.

## REQ-5466

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java lambda or method reference outside an invocation converts to
an interface, or an intersection of interfaces, whose abstract methods,
declared and inherited, have more than one signature, the inference MUST
report J08022 FunctionalInterfaceWithSeveralAbstractMethods at the
lambda or reference, because such a type is no functional interface
(Java Language Specification 9.8, 9.9) and javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.not.a.functional.intf.1` and
`compiler.misc.incompatible.abstracts` there.

## REQ-5467

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java lambda or method reference outside an invocation converts to
an interface that inherits abstract methods of one signature none of
whose return types is substitutable for every other's, the inference
MUST report J08023 IncompatibleFunctionDescriptors at the lambda or
reference, because the interface then has no function type (Java
Language Specification 9.9) and javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.incompatible.descs.in.functional.intf` there.

## REQ-5468

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java lambda outside an invocation converts to a functional
interface whose function type is generic, its method declaring type
parameters of its own, the inference MUST report J08024
GenericLambdaTarget at the lambda, because a lambda can't implement a
generic method (Java Language Specification 15.27.3) and javac 25
reports `compiler.err.prob.found.req` with
`compiler.misc.invalid.generic.lambda.target` there. A method reference
to such an interface is no lambda and falls outside the rule.

## REQ-5469

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java lambda or method reference is cast to an intersection one of
whose components, other than `Object`, is a class, the inference MUST
report J08025 IntersectionTargetComponentNotInterface at the lambda or
reference, naming the component, because an intersection is a functional
interface only when every component is an interface (Java Language
Specification 9.9, 15.16) and javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.bad.intersection.target.for.functional.expr` there.

## REQ-5470

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java lambda outside an invocation declares another number of
parameters than its target's function type, or declares a parameter
type, other than `var`, that isn't the function type's parameter type
there, the inference MUST report J08026 LambdaParameterTypesMismatch at
the lambda, because Java Language Specification 15.27.3 requires the
lambda's parameters to be the function type's and javac 27 reports
`compiler.err.prob.found.req` with
`compiler.misc.incompatible.arg.types.in.lambda` there for a declared
type and `compiler.misc.wrong.number.args.in.lambda` for the parameter
count. A target with a wildcard argument whose function type an
explicitly typed lambda infers is weighed by J08028 instead.

## REQ-5471

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an exact Java method reference outside an invocation targets a
function type whose result isn't `void` and its method returns `void`,
or a type with no type variable that doesn't convert to that result in
an assignment context, the inference MUST report J08027
MethodReferenceReturnIncompatible at the reference, because Java
Language Specification 15.13.2 requires the compile-time declaration's
result to fit the function type's and javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.incompatible.ret.type.in.mref` there.

## REQ-5472

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an explicitly typed Java lambda outside an invocation targets a
functional interface parameterized with a wildcard, and a type parameter
whose argument is that wildcard is the type of one of the function
type's parameters, the lambda declaring there a type outside that type
parameter's bounds, the inference MUST report J08028
NoFunctionalInterfaceInstance at the lambda, because the
parameterization the lambda infers (Java Language Specification 18.5.3)
is then no well-formed type and javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.no.suitable.functional.intf.inst` there.

## REQ-5473

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the header of a Java enhanced `for` gives a bare name with no type
before its `:`, as in `for (a: list)`, the parser MUST report J08029
BadForEachVariable at the name as a parser error that fails the parse,
because an enhanced `for` declares its variable with a type (Java
Language Specification 14.14.2) and javac 25's parser reports
`compiler.err.bad.initializer` there.

## REQ-5474

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics_bounds.rs]

When a Java type argument, or a wildcard's bound, is a primitive type,
as in `List<int>`, the semantic analysis MUST report J08030
PrimitiveTypeArgument at the primitive type, because a type argument is
a reference type (Java Language Specification 4.5.1) and javac 25
reports `compiler.err.type.found.req` with `compiler.misc.type.req.ref`
there. A primitive array, `List<int[]>`, is a reference type and falls
outside the rule.

## REQ-5475

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/generics.rs,
  tests/diagnostics/java/08-type-compatibility/TypeVariableWithTypeArguments_cyclic_bound_recovery.java,
  tests/diagnostics/java/08-type-compatibility/TypeVariableWithTypeArguments_type_variable_with_arguments.java]

When a Java type names a type variable in scope by its simple name and
gives it type arguments, as in `List<T<Integer>>`, the semantic analysis
MUST report J08031 TypeVariableWithTypeArguments at the type, because
only a class or interface takes type arguments (Java Language
Specification 4.5) and javac 25 reports `compiler.err.type.found.req`
with `compiler.misc.type.parameter` and `compiler.misc.type.req.class`
there.

## REQ-5476

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/compatibility.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/compatibility_limits.rs]

When the left operand of a Java assignment or compound assignment, or
the operand of an increment or decrement, is, inside any parentheses, a
literal, an invocation, an operator's result, a creation, a cast, an
`instanceof`, a class literal or a `switch` expression, the semantic
analysis MUST report J08032 VariableRequired at the operand, because
each of those operators requires a variable (Java Language Specification
15.26, 15.14.2, 15.15.1) and javac 25 reports
`compiler.err.unexpected.type` with `kindname.variable` and
`kindname.value` there.

## REQ-5477

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/compatibility.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/compatibility_limits.rs,
  tests/diagnostics/java/08-type-compatibility/TooManyArrayDimensions_method_descriptor.java,
  tests/diagnostics/java/08-type-compatibility/TooManyArrayDimensions_record_descriptor.java,
  tests/diagnostics/java/08-type-compatibility/TooManyArrayDimensions_compact_record_descriptor.java]

When a Java field, local variable, record component, method descriptor,
or array creation declares a type of more than 255 array dimensions,
counting brackets after a declared name or parameter list and a varargs
`...`, the semantic analysis MUST report J08033 TooManyArrayDimensions.
Report at the variable name or creation, at the method or constructor
name for a descriptor, at each over-dimensioned parameter of a generated
body, and at the record keyword for its implicit descriptors. A compact
canonical constructor's generated parameters report at the component
types. These are findings of javac's code generation that an attribution
error in the same body suppresses, because a class file describes at
most 255 dimensions (Java Virtual Machine Specification 4.3.2) and javac
reports `compiler.err.limit.dimensions` there.

## REQ-5634

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/MethodReferenceArityMismatch_ctor_ref_shadowed_by_value_negative.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceArityMismatch_inexact_reference_arity.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceArityMismatch_parameterized_array_constructor_negative.java]

When a Java invocation has one candidate of its argument count and an
inexact method reference argument, none of whose methods takes the
number of parameters of the function type the candidate's parameter
gives it, counting the receiver an unbound reference adds, the inference
MUST report J08034 MethodReferenceArityMismatch at the reference,
because javac 25's `DeferredAttr` checks an inexact reference against
the function type by arity alone, reports
`compiler.misc.incompatible.arg.types.in.mref`, and
`Resolve.MethodResolutionDiagHelper` rewrites the candidate's
inapplicability to `compiler.err.prob.found.req` at the reference.

## REQ-5635

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/MethodReferenceAmbiguous_ambiguous_static_and_instance_search.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceNotApplicable_method_reference_arity_selects_the_overload_negative.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceNotApplicable_wrong_arity_method_reference.java]

When an exact method reference is an argument of a Java invocation and
its single method does not accept the number or types of parameters of
the function type given by a candidate's parameter (in a loose
invocation context, treating an unbound reference's first parameter as
an instance of its class), overload resolution MUST treat that candidate
as inapplicable, reporting in javac's compact form J08010
MethodReferenceNotApplicable, J08045 MethodReferenceAmbiguous, J08046
BoundMethodReferenceToStatic or J08047 MethodReferenceInaccessible at
the reference (for a lone candidate of the call's arity) and in its
verbose form J11003 at the invocation for a lone candidate or J11002 for
an overload set, because an exact method reference is pertinent to
applicability (JLS 15.12.2.2, 18.2.1) and javac 25's `Resolve` reports
the candidate's `cant.apply.symbol` with `compiler.misc.invalid.mref`,
which `Resolve.MethodResolutionDiagHelper` rewrites to
`compiler.err.prob.found.req` at the reference in the compact form.

## REQ-5647

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/MethodReferenceArityMismatch_ctor_ref_shadowed_by_value_negative.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceArityMismatch_inexact_reference_arity.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceArityMismatch_parameterized_array_constructor_negative.java]

When a Java method reference's qualifier is an array type whose element
type is parameterized, `Class<?>[]::new` or `Map.Entry<?, ?>[][]::new`,
the body model MUST read it as an array constructor reference to that
array type, which takes one `int` and creates the array, so
`stream.toArray(Class<?>[]::new)` reports no J08034 and has the type
`Class<?>[]`, because javac 25's `JavacParser` reads the qualifier as an
array type and `Attr.visitReference` gives an array constructor
reference the function type `int -> T[]` (JLS 15.13, 15.13.1).

## REQ-6757

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java method reference targets a function type and its qualifier
has methods of its name but no compile-time declaration for it (Java
Language Specification 15.13.1), the inference MUST report J08010
MethodReferenceNotApplicable, J08045 MethodReferenceAmbiguous, J08046
BoundMethodReferenceToStatic or J08047 MethodReferenceInaccessible at
the reference, because javac 25 reports `compiler.err.prob.found.req`
with `compiler.misc.invalid.mref` there. That is the case when every
method of the name takes another number of parameters, counting the
receiver an unbound reference adds; when none of them, none generic,
applies to the function type's parameter types; when a bound reference
finds a static method; when the method it finds isn't accessible, a
protected instance method reached through a qualifier that is no
subclass of the referencing top-level class in another package included
(Java Language Specification 6.6.2.1); and when an array constructor
reference meets a function type of other than one parameter that
promotes to `int`.

## REQ-6758

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaMissingReturnValue_body_reaches_its_end.java,
  tests/diagnostics/java/08-type-compatibility/LambdaMissingReturnValue_kotlin_unit_callback.java]

When a Java lambda's body doesn't give the result its target's function
type expects, the inference MUST report J08009
LambdaReturnNotConvertible, J08042 LambdaReturnLossyConversion, J08043
LambdaReturnsValueForVoid, J08044 LambdaMissingReturnValue or J08048
LambdaConditionalBodyForVoid, because javac 25 reports
`compiler.err.prob.found.req` with
`compiler.misc.incompatible.ret.type.in.lambda` there: at a `return`
value for a `void` result, at a `return` with no value for a value
result, at the lambda for a block body whose end control reaches, as an
argument only of an invocation with one candidate, and at the value, or
the expression body, whose type doesn't convert to the result in an
assignment context (Java Language Specification 15.27.3), which J08001
and J08002 report outside a lambda.

## REQ-6760

- class: functional
- status: approved
- revised: 2026-11-30
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/DotClassExpected_primitive_array_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type_as_a_value.java]

When a primitive type, with or without array brackets, stands where a
value is required, the analysis MUST report J08006 UnexpectedType beside
J01089 DotClassExpected, at the first `[` of an array type and else at
the primitive, because javac 25 attributes the type its parser wrapped
in an erroneous tree and reports `compiler.err.unexpected.type` there.

## REQ-6762

- class: functional
- status: approved
- revised: 2026-11-30
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/DotClassExpected_primitive_array_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type_as_a_value.java]

When a method reference `P::new` names a primitive type `P` and no array
brackets, the analysis MUST report J08011 ReferenceTypeRequired at `P`
and no J01089, because javac 25 accepts the syntax and rejects the type
with `compiler.err.type.found.req`; `int[]::new` is an array constructor
reference and is accepted.

## REQ-6764

- class: functional
- status: approved
- revised: 2026-11-30
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

When an array creation has neither a size nor an initializer, as
`new int[]`, the analysis MUST type it as its element type, one array
layer short of its brackets, so that `int[] a = new int[];` also reports
J08001 TypeMismatch beside J01079, because javac 25 attributes the
creation as its element type and reports `compiler.err.prob.found.req`
at the `new`.

## REQ-6768

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_block_lambda_results_checked_each_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_blocks_that_complete_abruptly_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_value_returned_to_void_target.java]

When a Java lambda with a block body is an argument of an invocation
that has one candidate member, and the body gives no value where the
candidate's function type returns one, a block that completes normally
with no `return`, a `return;`, or a `return;` beside a `return` of a
value, or gives a value where it returns `void`, the inference MUST
report J08009 LambdaReturnNotConvertible, J08042
LambdaReturnLossyConversion, J08043 LambdaReturnsValueForVoid, J08044
LambdaMissingReturnValue or J08048 LambdaConditionalBodyForVoid at the
lambda, because the lambda makes that candidate inapplicable (JLS
15.12.2.1, 15.27.3) and javac 25 reports
`compiler.err.cant.apply.symbol`, which
`Resolve.MethodResolutionDiagHelper` rewrites to
`compiler.err.prob.found.req` with
`compiler.misc.incompatible.ret.type.in.lambda` or
`compiler.misc.unexpected.ret.val` at the lambda.

## REQ-6806

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/constant_pool_string_limits.rs,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_at_the_limit_negative.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_beyond_a_megabyte.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_constant_field_value.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_switch_label.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_never_loaded_negative.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_long_operand_release_8.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_in_parentheses.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_generated_all_the_same.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_escaped_characters_negative.java]

When a class, an anonymous class or an enum constant's body writes a
constant string of 65,535 or more UTF-16 units, as the outermost
constant expression of one of its bodies or a constant field's value,
the analysis MUST report J08040 ConstantStringTooLong at the first such
expression in the order javac generates the class, and at no other in
that class, because javac 25's `Gen.checkStringConstant` reports
`compiler.err.limit.string` once per class.

## REQ-6807

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/constant_pool_string_limits.rs,
  tests/diagnostics/java/08-type-compatibility/ConstantStringEncodingTooLong_concatenation_recipe.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringEncodingTooLong_long_operand.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringEncodingTooLong_pattern_switch_label.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringEncodingTooLong_recovery_continues_analysis.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_at_the_limit_negative.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_constant_field_value.java,
  tests/diagnostics/java/08-type-compatibility/ConstantStringTooLong_escaped_characters_negative.java]

When a class reports no J08040 and one of the constant strings it writes
takes more than 65,535 bytes in a class file's modified UTF-8, the
analysis MUST report J08041 ConstantStringEncodingTooLong at the class's
header with the string's first 20 characters, because javac 25's
`PoolWriter.writePool` throws `ClassWriter.StringOverflow` and
`JavaCompiler.genCode` reports `compiler.err.limit.string.overflow` at
the class. A file MUST get at most one J08041, at the first class in
source order of their closing braces that needs one, and none after a
J08040 on an earlier class, because `JavaCompiler.genCode` writes no
class file once an error is reported and generates a class after the
classes inside it.

## REQ-6845

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/29-unused-and-redundant-code-warnings/RedundantCast.java,
  tests/diagnostics/java/29-unused-and-redundant-code-warnings/RedundantCast_captured_operand_negative.java,
  tests/diagnostics/java/29-unused-and-redundant-code-warnings/RedundantCast_erased_unchecked_invocation_negative.java]

When Java expression typing types a variable read, a method invocation,
a cast or an assignment, or reads the members of a member access's
receiver, it MUST give the value the capture conversion of its type,
identified by the expression, and a member read through a captured
receiver the receiver's captures, so `(Number) bn.get()` on a
`Box<? extends Number>` and `(List<?>) l` on a `List<?>` report no
J29002 and `(String) text` on a `String` still does, because javac 25
captures each value (`Attr.checkIdInternal`, `visitApply`,
`visitTypeCast`, `visitAssign`, `visitSelect`) and
`Check.checkRedundantCast` compares the cast's type with the captured
type (JLS 5.1.10, 15.16).

## REQ-6860

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_annotation_element.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_anonymous_class_field_argument_negative.java]

A Java binary numeric operation whose operands are both numeric
literals, or results of such operations, MUST have the wider of their
types (JLS 5.6), so `withRowGroupSize(64L * 1024 * 1024)` selects
`withRowGroupSize(long)` beside a deprecated `withRowGroupSize(int)` and
reports no J30002, and `withScale(1.5 + 2f)` selects `withScale(double)`
beside a deprecated `withScale(float)`, because javac 25 types the
operation by binary numeric promotion whatever the operands' kind
(`Attr.visitBinary`, `Operators.resolveBinary`) and the argument's
`long` or `double` type then makes only the wider overload applicable.

## REQ-6868

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

A Java constant expression of type `byte`, `short`, `char` or `int` MUST
be assignable to `Byte`, `Short` or `Character` when its value fits the
corresponding primitive type, so `Byte LINE_FEED_BYTE = '\n'` and
`Character c = SMALL` with a `short` constant `65` report no J08001,
while a `char` constant that doesn't fit, or a `char` that isn't
constant, still does, because javac 25 allows a narrowing primitive
conversion followed by boxing in an assignment context for a constant
whose value fits (`Check.checkType` through `Types.isAssignable`, whose
constant case narrows to the unboxed type before boxing; JLS 5.2).

## REQ-6872

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

A Java method reference to a variable-arity method MUST take the method
as invoked with variable arity when its fixed arity doesn't take the
function type's parameters, its result then bounding the function type's
result, so `provideArguments().map(Arguments::of).limit(10)` with
`Arguments.of(Object...)` is a `Stream<Arguments>` and reports no J08001
against a `Stream<Arguments>` return, while `rows.map(Arguments::of)`
over `Object[]` rows keeps the fixed arity, because javac 25 resolves a
method reference's compile-time declaration through the same phases as a
method invocation, the variable-arity one last
(`Resolve.resolveMemberReference`, JLS 15.13.1, 15.12.2.4).

## REQ-6874

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

The capture of a Java wildcard type argument whose type parameter is
declared with a raw bound MUST be bounded by that raw type, so
`Collection<String> result = converter.read()` with `converter` a
`Converter<?>` of `<T extends Collection>` reports no J08001, while
`List<String> list = converter.read()` still does, because javac 25's
capture conversion takes the declared bound as written (`Types.capture`,
JLS 5.1.10), and a raw type converts to a parameterization of its class
by an unchecked conversion in an assignment context
(`Types.isAssignable`, JLS 5.2).

## REQ-6878

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java call's receiver type inherits several abstract interface
methods of the name with the same erased parameters, the call MUST take
the type of the one whose return type is the most specific, so the AWS
SDK's `GetObjectResponse.builder().build()`, whose builder inherits
`S3Response build()` and `SdkBuilder<Builder, GetObjectResponse>`'s
`GetObjectResponse build()`, is a `GetObjectResponse` and reports no
J08001 against a `GetObjectResponse` variable, because of maximally
specific abstract methods with override-equivalent signatures JLS
15.12.2.5 chooses one with the most specific return type, as javac 25
does when its ambiguity error merges abstract methods of the same erased
parameters (`Resolve.AmbiguityError.mergeAbstracts`,
`Types.mergeAbstracts` with `MostSpecificReturnCheck`).

## REQ-6882

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

A Java method reference whose compile-time declaration is
`Object.getClass()` MUST return `Class<? extends |Q|>`, `|Q|` being the
erasure of the reference's qualifier type, wherever inference, overload
selection or J08027 reads the reference's result, so javaparser's
`nodes.stream().map(Node::getClass).collect(Collectors.toList())` is a
`List<Class<? extends Node>>` and reports no J08001, because javac 25's
`Attr.visitReference` gives the reference's result through
`adjustMethodReturnType`, the rule that types a `getClass()` call (JLS
4.3.2, 15.13.2).

## REQ-6886

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/FunctionalInterfaceWithSeveralAbstractMethods_intersection_of_one_method_negative.java,
  tests/diagnostics/java/08-type-compatibility/FunctionalInterfaceWithSeveralAbstractMethods_two_signatures.java,
  tests/diagnostics/java/08-type-compatibility/FunctionalInterfaceWithSeveralAbstractMethods_intersection_of_two_names.java]

Java inference MUST take an intersection target whose components'
abstract methods have one name and override-equivalent signatures as a
functional interface, merging those methods into one function type as an
interface's inherited methods merge, so spoon's `(E & D) () ->...` with
a `void test()` in each reports nothing while `R & D` with `run()`
beside `test()` still reports J08022, because JLS 9.9 takes an
intersection's function type from the notional interface that extends
every component, and javac 25 accepts the first.

## REQ-6888

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

Java inference MUST type a read of a field an anonymous class declares
by that field's declared type, whether the read's receiver is the
creation itself, a `var` local or a `var` resource of the anonymous
type, so error-prone's `assertThat(oos.wroteLong).isTrue()` on an
anonymous `ObjectOutputStream` reports no J06005 while an `int` taking
such a `boolean` field reports J08001, because JLS 15.9.5 makes the
anonymous class's own members members of its type.

## REQ-6890

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_exact_capture_reaches_later_parameters.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

The Java capture of a wildcard argument whose upper bound and lower
bound are the same type MUST be that type, so `List<? super Object>`
captures to `List<Object>`, which a `List<Object>` takes, and rxjava's
`Subscriber<Object> subscriber = ref.get()` for an
`AtomicReference<Subscriber<? super Object>>` reports no J08001, because
javac 25's `Types.capture` replaces a capture whose bounds are the same
type by its upper bound. The bound of a parameter declared later MUST
read that type for the captured one.

## REQ-6896

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaParameterTypesMismatch_kotlin_function_with_continuation_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaParameterTypesMismatch_parameter_count.java,
  tests/diagnostics/java/08-type-compatibility/LambdaParameterTypesMismatch_lone_candidate_argument.java]

Java inference MUST take a class file's `kotlin.jvm.functions.FunctionN`
as the functional interface it is, its `Continuation` argument an
ordinary last parameter, and only Kotlin inference reads it as the
`suspend` function type it encodes, so junit's
`runBlocking(EmptyCoroutineContext.INSTANCE, (__, continuation) ->..)`
in `KotlinFunctionUtils` reports no J08026, because javac 25 sees the
`FunctionN` the class file declares.
