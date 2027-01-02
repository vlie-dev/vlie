---
artifact: requirements
topic: java-diagnostics-type-inference
revised: 2026-12-29
---

# Java Diagnostics Type Inference requirements

## REQ-4601

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/10-type-inference/LocalOverloadedReference.java,
  tests/diagnostics/java/10-type-inference/NestedMappedList.java,
  tests/diagnostics/java/10-type-inference/NestedEntryCallbacks.java,
  tests/diagnostics/java/10-type-inference/NestedUnfoldResult.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_distinct_caller_variables_in_an_equality.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_raw_in_nested_type_argument.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_collect_after_unavailable_lambda_method.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_generic_receiver_recovery.java]

When every argument of a generic method call has a concrete type and the
call's inference-variable bound set is inconsistent or fails the occurs
check, the inference MUST report J10002 IncompatibleInferenceBounds
unless overload diagnosis already reports that no candidate applies. A
contradictory recovery solve MUST leave the invocation's result
erroneous and MUST NOT report an additional inference failure.

## REQ-4602

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds.java,
  tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds_003.java,
  tests/diagnostics/java/10-type-inference/RecursiveStreamCapture.java]

When a solved generic method call infers a non-`Error` type argument
that is not a subtype of its type parameter's concrete resolved upper
bound, the inference MUST report J10003 InferredTypeViolatesBounds at
most once per type parameter.

## REQ-4603

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/CannotInferLocalVariableType.java,
  tests/diagnostics/java/10-type-inference/CannotInferLocalVariableType_002.java,
  tests/diagnostics/java/10-type-inference/CannotInferLocalVariableType_003.java]

When a Java `var` declaration's initializer is the `null` literal, a
lambda, a method reference, an array initializer, or a `void`-returning
call, or reads the variable it declares outside any lambda or class body
(`var x = m(x);`, javac 25's `compiler.misc.local.self.ref`), the
inference MUST report J10004 CannotInferLocalVariableType.

## REQ-5412

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]

When a Java lambda expression, with any parentheses around it, is an
operand of a unary, postfix, binary or `instanceof` operator, or the
qualifier of a field access, a method invocation or an array access, the
syntax analysis MUST report J10005 UnexpectedLambda at it, because JLS
15.27 allows a lambda only in an assignment, invocation or casting
context and javac 25 reports `compiler.err.unexpected.lambda` for it.

## REQ-5413

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]

When a Java method reference, with any parentheses around it, is an
operand of a unary, postfix, binary or `instanceof` operator, or the
qualifier of a field access, a method invocation or an array access, the
syntax analysis MUST report J10006 UnexpectedMethodReference at it,
because JLS 15.13 allows a method reference only in an assignment,
invocation or casting context and javac 25 reports
`compiler.err.unexpected.mref` for it.

## REQ-5482

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-type-attribution-tests/src/tests/operand_branches.rs,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_sealed_generic.java,
  tests/diagnostics/java/10-type-inference/PatternTypeCannotInfer.java,
  tests/diagnostics/java/10-type-inference/PatternTypeCannotInfer_inferable_patterns_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_record_pattern_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_record_pattern_that_infers_nothing.java]

When a Java record pattern names a generic record raw and matches a
parameterized type of another class, and the record's supertype of that
class equates one of the record's type parameters with an argument
outside the parameter's bounds, or equates one parameter with two
different arguments, the inference MUST report J10008
PatternTypeCannotInfer at the pattern, because the record's type
arguments then infer to no type (Java Language Specification 18.5.5) and
javac 25 reports `compiler.err.pattern.type.cannot.infer` there. Such a
raw record pattern type is a raw use for J09010 only then, because
otherwise inference supplies its type arguments.

## REQ-5498

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/11-call-application/InaccessibleMember_hidden_constructor_applicability.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

When no constructor of a Java diamond creation of a generic class
(`new Box<>(…)`) or of an anonymous class (`new Box<>(…) {}`) is
applicable, type inference MUST report J10001 DiamondInferenceFailure at
the creation, unless the class has a single accessible constructor and
an argument is not assignable to a parameter whose declared type
mentions none of the type parameters being inferred—in which case type
inference MUST report J11003 ArgumentTypeMismatch at that argument (or
J11004 VarargsArgumentMismatch at the invocation for a variable-arity
element) instead. A diamond's constructors are generic methods over the
class's type parameters (JLS 15.9.3), and javac 25 reports their failed
selection at the diamond (`Resolve.resolveDiamond` wraps `WRONG_MTHS` as
`compiler.err.cant.apply.diamond` and `WRONG_MTH` as
`compiler.err.cant.apply.diamond.1` via `DiamondError.getDiagnostic`),
without setting aside constructors by arity.

## REQ-5500

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When every constructor of a Java diamond creation of a generic class
that takes the creation's number of arguments gives a contradictory
bound set for the class's type parameters from the arguments alone, the
creation's target left out, as a type parameter bounded by `Number` and
from below by `String`, or one made equal to two different types, the
inference MUST report J10001 DiamondInferenceFailure at the creation,
because applicability inference reads the arguments and not the target
(JLS 18.5.1) and javac 25 reports `compiler.err.cant.apply.diamond.1`
with `compiler.misc.incompatible.bounds` or
`compiler.misc.incompatible.eq.bounds` there (`Infer.instantiateMethod`
fails the constructor, which `Resolve.resolveDiamond` reports as the
diamond's). A creation with an argument that is a poly expression or
whose type is unknown falls outside the rule, and so does one whose
bound set is contradictory only with its target, which javac reports as
`compiler.err.prob.found.req` and Vlie as J08001.

## REQ-5520

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-inference-functional-tests/src/functional_applicability.rs,
  tests/crates/vlie-inference-functional-tests/src/java_poly_arguments.rs,
  tests/crates/vlie-inference-functional-tests/src/reference_targets.rs,
  tests/crates/vlie-inference-receiver-lookup-tests/src/callback_signatures.rs,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_block_lambda_results_checked_each_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_blocks_that_complete_abruptly_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_poly_congruence.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_poly_recovery.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_mixed_standalone_result.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_recovery_siblings.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_value_returned_to_void_target.java]

When an implicitly typed Java lambda (one or more parameters written
without types or with `var`) is an invocation argument or a lambda is a
result of a non-pertinent conditional or switch argument whose block
body has a `return` with a value (outside nested lambdas or class
bodies) and either has a bare `return` or can complete normally, and
either its function type returns a value or an uninferred type, or the
invocation has several arity-matching candidates at least one of which
gives it a value-returning function type, type inference MUST report
J10007 LambdaBodyNeitherValueNorVoidCompatible at the body once,
whichever candidate the lambda is then typed against. JLS 15.27.2 makes
such a body neither void-compatible nor value-compatible. Javac's
`DeferredAttr` structural check reports
`compiler.err.lambda.body.neither.value.nor.void.compatible` against
each such candidate while the diagnostic log keeps one. An explicitly
typed or zero-parameter lambda passed as a direct argument, or a lambda
whose function type returns `void`, MUST NOT report J10007. The
lambda-return checks report J08009 LambdaReturnNotConvertible, J08042
LambdaReturnLossyConversion, J08043 LambdaReturnsValueForVoid, J08044
LambdaMissingReturnValue or J08048 LambdaConditionalBodyForVoid. A lone
inapplicable generic candidate reports J11003 as specified by
`REQ-5638`.

## REQ-5522

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When a Java generic method call's inference gives one variable two
proper upper bounds that are class types, neither a subclass of the
other, as `List<? super S>` arguments of `List<Integer>` and
`List<String>` give `S`, the inference MUST report J10002
IncompatibleInferenceBounds at the call, because the variable's upper
bounds have no greatest lower bound (JLS 5.1.10, 18.3) and javac 25
reports `compiler.misc.incompatible.upper.bounds` there, from the
`CheckUpperBounds` step of its incorporation.

## REQ-5632

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When two arguments of a Java generic method call have
wildcard-parameterized types whose captures meet one inference variable
in an invariant position, as `m(list, list)` with `List<? super X> list`
meets `<T> void m(List<T>, List<T>)`, the inference MUST treat the two
captures as distinct types and report J10002 IncompatibleInferenceBounds
at the call, because javac 25 captures each argument's type afresh
(`Types.capture`, called per argument by `Attr.checkMethod`) and `Infer`
reports `compiler.misc.incompatible.eq.bounds` for the variable.

## REQ-5633

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_anonymous_unchecked_argument_negative.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

When a Java diamond creation of a generic class declares a class body,
and the class type arguments inference gives it from its arguments and
its target include one a program can't write, a capture or an
intersection type, as `new Box<>(any) {}` with `List<?> any` gives
`List<capture of ?>`, the inference MUST report J10001
DiamondInferenceFailure at the creation, because javac 25's
`Attr.visitNewClass` checks each inferred argument with
`Check.checkDiamondDenotable` before the anonymous class takes the type
as its supertype and reports `compiler.err.cant.apply.diamond.1` with
`compiler.misc.diamond.invalid.arg` or
`compiler.misc.diamond.invalid.args`. A creation that applies only by an
unchecked conversion, as `new Both<>(any, raw) {}` with a raw `List`,
MUST NOT report it: its type is the erased class, which has no type
arguments, and the anonymous class MUST extend that raw type (JLS
15.12.2.6, 18.5.2.1).

## REQ-5642

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

When a Java diamond creation passes a reference conditional expression,
one whose arms aren't both numeric or both boolean, Java type inference
MUST constrain the constructor parameter by each arm in turn rather than
by the conditional's standalone type, so `new Box<>(flag ? 1: "s") {}`
infers the intersection of `Integer`'s and `String`'s supertypes and
reports J10001, while arms of one class, or a target that decides the
argument, infer a type a program can write and report nothing, because
javac 25 reduces `‹e1 ? e2: e3 → T›` to `‹e2 → T›` and `‹e3 → T›` and
`Check.checkDiamondDenotable` rejects the intersection as
`compiler.err.cant.apply.diamond.1` (JLS 18.2.1, 15.9.5).

## REQ-5644

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

When a Java diamond creation, or any invocation, passes a generic method
call or a diamond creation as an argument, alone or as an arm of a
reference conditional, Java type inference MUST type that argument
against the constructor's or method's parameter with the type parameters
the other arguments and the target solve, a reference conditional whose
arms each fit the parameter taking the parameter's type, rather than
judge it by the type it has with no target, so
`new Entry<>(key, value, flag ? loader: Optional.empty())` against
`Entry(K, V, Optional<Loader<K, V>>)` reports no J10001, because javac
25's `DeferredAttr` attributes a generic call argument against each
candidate's inference variables and types a poly reference conditional
by its target (JLS 15.12.2.2, 15.25.3, 18.5.2).

## REQ-5685

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds.java,
  tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds_003.java]

When a Java class instance creation or enum constant selects a generic
constructor one of whose parameters is a type parameter of the
constructor itself, and the argument for it, no poly expression, has a
type, boxed when primitive, that isn't a subtype of a declared bound of
that type parameter which names no type parameter, the inference MUST
report J10003 InferredTypeViolatesBounds at the creation, its `new` or
the `(` of the constant's arguments, because the argument bounds the
type parameter from below and its declared bound from above, no type
lies between them (JLS 18.3.1), and javac 25's `Infer.instantiateMethod`
reports `cant.apply.symbol` with `incompatible.bounds` there.
`new N("one")` against `<T extends Number> N(T t)` reported nothing.

## REQ-5686

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When a Java generic method invocation is an argument whose parameter
type is `? super` of a type that names the enclosing method's type
parameter, and the nested invocation's type parameter appears at any
depth of its result in that position, inference MUST let the nested type
parameter take its lower bounds from the enclosing invocation as well as
from its own arguments, so hamcrest's
`assertThat(items, containsInAnyOrder(a))` with a `List<Item>` and a
`Free` that implements `Item` reports no J10002 and no J11002, because
javac 25 infers the nested call in the enclosing call's inference
context (JLS 18.5.2) and `T <: Iterable<? extends U>` with
`T:> List<Item>` gives `U` the lower bound `Item`.

## REQ-5688

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

When a Java diamond creation passes an argument of a
wildcard-parameterized type to a constructor parameter that names a
class type parameter as a type argument, constructor selection MUST find
that constructor applicable, so `new FromStage<>(stage)` with a
`CompletionStage<?>` against `FromStage(CompletionStage<T>)`, and
`new Switch<>(sources, identity(), false)` with a
`Publisher<? extends Source>`, report no J10001, because javac 25's
`Resolve` checks a diamond's constructors as generic methods over the
class's type parameters, whose inference solves each such parameter to
the argument's capture (JLS 15.9.3, 18.5.1).

## REQ-5694

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

When a Java invocation's argument has a capture as its type and the
parameter it meets is not that capture, applicability and inference MUST
check the argument as the capture's upper bound, so
`new Box<>(numbers.get(0)) {}` on a `List<? extends Number>` infers
`Box<Number>` and reports no J10001, because javac 25 checks each
argument through `Resolve.MethodResultInfo.U`, which takes
`Types.cvarUpperBound` of an argument type that isn't the parameter
type.

## REQ-5695

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java reference conditional expression is an argument of a generic
method invocation, inference MUST constrain the method's type parameters
by each arm's type against the parameter, not by the conditional's least
upper bound, so `build(c ? new Single<>(loader): new Single<>(loader))`
on a `Loader<? super K1, V1>` returned as a `Cache<K1, V1>` reports no
J08001, because JLS 18.2.1 reduces `‹e1 ? e2: e3 → T›` to `‹e2 → T›` and
`‹e3 → T›`, which javac 25's `Attr.visitConditional` checks arm by arm
against the target in an invocation context.

## REQ-5700

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java lambda argument has no target while overload resolution
runs, because the candidates' parameter types disagree at its position
or it sits past a variable-arity member's fixed parameters, type
inference MUST attribute it, once resolution has selected the method or
constructor, against the selected member's parameter type at that
position, or its component type past the fixed parameters, unless that
type names the member's own type parameters, names its declaring class's
own parameters through an explicit receiver, is erased by a raw site, or
the creation is a diamond, so the diagnostics of its body, such as
J08001 TypeMismatch and J30002 DeprecatedApiUse, are reported, because
javac 25's `DeferredAttr` attributes a deferred lambda against the
parameter of the method `Resolve` selected (JLS 15.12.2.5, 15.27.3).

## REQ-5709

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Type inference MUST read a Java lambda whose parameters are declared
`var` as implicitly typed, its parameters typed from its target's
function type and the lambda read as implicitly typed for applicability
and most-specific selection, so its body's diagnostics, such as J08001
TypeMismatch, are reported against the inferred type, because JLS
15.27.1 makes a lambda whose parameters are declared `var` implicitly
typed and javac 25's `Attr.visitLambda` infers their types from the
target as for bare parameters.

## REQ-5719

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java]

Overload resolution MUST NOT take as potentially applicable a Java
method whose parameter at a lambda or method reference argument's
position is an interface known to have other than exactly one abstract
method, declared or inherited, so another overload is selected and
nothing about the excluded one, such as J30001 ForRemovalApiUse, is
reported, because JLS 15.12.2.1 makes a lambda potentially compatible
only with a functional interface type (JLS 9.8), and javac 25's
`Resolve` leaves out a method whose parameter there is no functional
interface, as spring-framework's `value(Function, Matcher)` beside
`value(Function, Consumer)` shows.

## REQ-5730

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When a Java implicitly typed lambda is an argument whose target names a
type variable that is rigid in the enclosing body, inference MUST type
the lambda as that target, with no `? super` argument of it taking the
body's type, so vavr's
`scanLeft(source, zero, (u, t) -> operation.apply(t, u), finisher)`
inside
`<T, U, R> R scanRight(..., BiFunction<? super T, ? super U, ? extends U> operation,...)`
reports no J10002, because javac 25's `Attr.visitLambda` gives a lambda
the type of its target and the body's capture of `? extends U` meets
only the function type's `? extends U` result.

## REQ-5731

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds.java,
  tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds_003.java]

When a Java generic method invocation is an argument whose target is not
yet a proper type, and no instantiation of its type parameters, each
within its declared bound, meets what the enclosing invocation's
arguments and target ask, inference MUST report J10003 at the enclosing
invocation, so `assertThat(strings, num(1))` with a `List<String>` and
`<T extends Number> Matcher<Iterable<? extends T>> num(T)` reports
J10003 and `assertThat(ints, num(1))` with a `List<Integer>` reports
nothing, because javac 25's `Infer` adds a nested invocation's inference
variables and bounds to the enclosing inference context (JLS 18.5.2) and
reports `cant.apply.symbol` with `incompatible.bounds` at the enclosing
invocation.

## REQ-5732

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java generic method invocation is an argument of a diamond class
instance creation and only the creation's target gives the type
arguments the nested invocation's type parameters meet, inference MUST
NOT report J08001 at the creation when the type arguments the target
gives meet the nested invocation's result, so guava's
`return new MapMakerInternalMap<>(builder, Helper.instance());` in a
method returning
`MapMakerInternalMap<K, V, ? extends InternalEntry<K, V, ?>, ?>` reports
nothing, because javac 25 infers a diamond as a generic method (JLS
15.9.3) and its nested invocation in the same inference context (JLS
18.5.2).

## REQ-5735

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java `instanceof` type pattern names its type by a simple name
that the scope of the test resolves, a member class of an enclosing
class among them, inference MUST give the pattern variable that type
wherever the test holds, so
`if (o instanceof Custom custom) { Integer i = custom; }` for a nested
`Custom` reports J08001 and `assertThat(custom.processCount).isZero()`
selects `assertThat(int)` and reports no J06005, because javac 25's
`Attr.visitTypeTest` attributes the pattern's type in the test's
environment (JLS 6.5.5.1, 14.30.1) and the binding's type is that type.

## REQ-5736

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java block lambda's `return` statements carry values of different
reference types, the null type among them, inference MUST type the
lambda's result as their least upper bound, so
`map(v -> { if (c) return (Registrar) value; return null; })` gives a
`Stream<Registrar>` and `.findFirst().orElse(null)` assigned to a
`Registrar` reports no J08001, because javac 25 constrains the function
type's return type by each result expression (Java Language
Specification 18.2.1, `Attr.checkLambdaCompatible`), and the null type
lies below every reference type (4.1).

## REQ-5737

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java method reference names a generic method whose own type
parameters a wildcard-typed parameter of the function type determines,
inference MUST type the reference with the function type's parameters,
so
`Arrays.stream(classes).map(ServiceLoader::load).collect(Collectors.toList())`
over a `Class<?>[]` meets a `List<ServiceLoader<?>>` target with no
J08001, because javac 25 checks the compile-time declaration as an
invocation with the function type's parameter types (Java Language
Specification 15.13.1, 15.13.2), which a capture of the wildcard
satisfies.

## REQ-5738

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_capture_meets_an_unrelated_variable_negative.java,
  tests/diagnostics/java/10-type-inference/RecursiveStreamCapture.java,
  tests/layers/types/java/CaptureKeepsTypeVariable.java]

When Java capture conversion captures wildcard arguments of a
parameterized class type, each fresh capture variable's upper bound MUST
substitute every capture variable minted for the class's type
parameters—both other type parameters and the captured parameter itself
for F-bounded parameters—into that parameter's declared bounds (JLS
5.1.10, `Types.capture`), so `new PublisherPartBuilder<>(name, entity)`
with an `entity` of type `PublisherEntity<?, ?>` (where
`PublisherEntity<T, P extends Publisher<T>>` and
`PublisherPartBuilder<S, P extends Publisher<S>>`), `Self<T, ?>` for
`<T, S extends Self<T, S>>` (capturing `S` below `Self<T, CAP>`), and
`new GeneralSpliteratorOfPrimitive<>(split, consumerizer)` with a
`Spliterator.OfPrimitive<E, C, ?>` report no J10001.

## REQ-5739

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_annotation_element.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_anonymous_class_field_argument_negative.java]

When a Java call passes an explicitly typed lambda or an exact method
reference to two applicable overloads whose parameter types are a
functional interface and a subinterface of it, overload resolution MUST
select the overload whose parameter is the subinterface, so netty's
`bootstrap.channelFactory(() -> channel)` uses
`channelFactory(io.netty.channel.ChannelFactory)` and reports no J30002
for the deprecated `channelFactory(io.netty.bootstrap.ChannelFactory)`,
because javac 25 compares two functional interfaces by their function
types only when they are unrelated
(`Resolve.MostSpecificCheckContext.unrelatedFunctionalInterfaces`, Java
Language Specification 15.12.2.5), and otherwise by subtyping alone.

## REQ-5740

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java method's type parameter is bounded by a type variable of its
enclosing class, inference MUST treat it as a subtype of that variable,
so `return self();` in `<T extends B> T addFilters(...)` of
`Builder<B extends Builder<B>>`, with `<T extends B> T self()`, reports
no J08001, because the Java Language Specification makes a type variable
a direct subtype of its bound (4.10.2) and resolves an inference
variable with proper upper bounds `B` and `T` to their greatest lower
bound `T` (18.4), as javac 25's `Infer` does through `Types.glb`.

## REQ-5742

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java diamond class instance creation whose constructor is known
is an argument of a generic method invocation or of another diamond, and
its class type arguments are bounded only from above by its own
arguments, inference MUST solve the creation's class type parameters in
the enclosing invocation's bound set, so spoon's
`var calls = model.getElements(new TypeFilter<>(CtConstructorCall.class))`
against `<E extends CtElement> List<E> getElements(Filter<E>)` types
`calls` as `List<CtConstructorCall>` and reports J08001 where it is
assigned to a `String`, because javac 25 attributes a diamond argument
as a `ResolvedConstructorType` whose partially inferred constructor type
joins the enclosing inference context (`ArgumentAttr.visitNewClass`,
`Infer.PartiallyInferredMethodType.check`, JLS 15.9.3, 18.5.2).

## REQ-5743

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When an operand of a Java reference conditional expression that is an
argument of a generic method invocation, or a result of a lambda that is
one, is a generic method invocation or a diamond creation, inference
MUST solve that operand's type parameters in the enclosing invocation's
bound set, so `var c = unbox(flag ? new Box<>(): mk())` against
`<E extends Number> E unbox(Box<? extends E>)` types `c` as `Number` and
reports J08001 where it is assigned to a `String`, because javac 25's
`ArgumentAttr.ConditionalType` checks each operand against the
conditional's target and a poly operand's partially inferred type joins
the enclosing inference context there (JLS 15.25.3, 18.2.1).

## REQ-5744

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java implicitly typed or parameterless value-compatible lambda is
an argument of a generic method invocation and one of its result
expressions is a generic method invocation or a diamond creation whose
target holds the enclosing invocation's inference variables, inference
MUST bound the function type's result by every result expression,
solving the nested invocation's type parameters in the enclosing
invocation's bound set, so micronaut's
`connect(...).flatMap(h -> { if (failed) return ExecutionFlow.error(e); return sendRawRequest(h); })`
infers `flatMap`'s `R` as the response type and reports no J06005 on the
next `flatMap`'s use of it, because javac 25 reduces `‹lambda → T›` to
one constraint per result expression (JLS 18.2.1) and a generic call
there propagates its inference context into the enclosing one
(`Infer.instantiateMethod`, `shouldPropagate`).

## REQ-5745

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: REQ-2311
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Java constructor reference `C::new` is an argument whose target
function type's result is still an inference variable of the enclosing
invocation, inference MUST bound that result by the class the referenced
constructor creates, with a generic class's type arguments inferred from
the function type's parameters as a diamond's are and left unknown where
they don't inform them, so
`IntStream.range(0, 3).mapToObj(Timer::new).collect(toList())` is a
`List<Timer>` and `Stream.of("a").map(Box::new)` a
`Stream<Box<String>>`, because javac 25's
`Attr.checkReferenceCompatible` takes a `new` reference's result as its
qualifier's type, or the return type of the constructor resolution chose
for a raw generic qualifier, and makes it compatible with the function
type's result (JLS 15.13.1, 15.13.2).

## REQ-5746

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_block_lambda_results_checked_each_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_blocks_that_complete_abruptly_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_value_returned_to_void_target.java]

When a Java generic method invocation is the expression body of a lambda
whose function type's result is `void`, inference MUST give the
invocation's return type no bound from that `void`, so caffeine's
`Consumer<Cache<Integer, Integer>> c = cache -> cache.invoke(key, (entry, arguments) -> { entry.setValue(v); return null; })`
infers `invoke`'s `T` from the inner lambda and reports neither J08009
nor J08019, because javac 25's
`Attr.ExpressionLambdaReturnContext.compatible` accepts any type of a
statement expression against a `void` result (JLS 15.27.3), so
`Infer.generateReturnConstraints` adds no bound.

## REQ-5747

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When a Java argument's type and its parameter's type hold, in an
invariant type argument position, the same member class of a generic
class under enclosing types that name the same type variables, inference
MUST take the two as one type and report no J11003, so micronaut's
`List<IntroducedAlias>` inside `AbstractAnnotationMetadataBuilder<T, A>`
passes to a method declaring a `List<IntroducedAlias>` parameter,
because javac 25 compares a member class's enclosing types as type
arguments (`Types.isSameType`, JLS 4.10.2) and a type variable is the
same type wherever it is named.

## REQ-5748

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java method is invoked on a value whose type is a type variable
of a local class, inference MUST look the method up in that variable's
declared bounds, resolved in the declaring file's scope with the local
class's and the enclosing class's type variables, and report J06005 only
when none of them has it, so error-prone's
`class MatchAttempt<N extends Number & Comparable<? super N>>` inside a
lambda calls `constantValue.compareTo(minValue)` and `byteValue()` with
no J06005, because javac 25 gives a type variable the members of the
intersection of its bounds (JLS 4.4, 4.9) wherever the variable is
declared.

## REQ-5749

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java method is invoked on a value whose type is a type variable
bounded by another type variable, inference MUST look the method up in
the bounds of that other variable as well, at any depth, so
`held.length()` with `T held` in
`class VarBound<E extends CharSequence, T extends E>` reports no J06005,
because javac 25 gives a type variable the members of its bound (JLS
4.4, 4.9), and a type variable's members are its own bounds' members.

## REQ-5750

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When Java code reads a field of a class file whose declared type names
one of that class's type variables, qualified or by its simple name in a
subclass, inference MUST type the read with the subclass's or the
receiver's argument for that variable, so spring's
`HttpHeadersAssert extends AbstractObjectAssert<HttpHeadersAssert, HttpHeaders>`
reads AssertJ's `protected final ACTUAL actual` as an `HttpHeaders` and
reports no J06005 on `assertThat(actual.getFirst(name)).asLong()`,
because javac 25 gives an inherited member its type with the supertype's
arguments substituted (JLS 8.2, 4.5.2), whether the member comes from
source or from a class file.

## REQ-5755

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java,
  tests/diagnostics/java/08-type-compatibility/ArrayRequired_array_switch_index_negative.java]

When a Java switch expression is a standalone expression whose results
are reference types, inference MUST type it as the least upper bound of
its results' types, each result's own capture included, so error-prone's
`var arguments = switch (tree) { case MethodInvocationTree m -> m.getArguments();... }`
has `List`'s members and reports no J06005 on `arguments.stream()`,
because javac 25 types a standalone switch expression like a standalone
conditional (JLS 15.28.1, `Attr.visitSwitchExpression` with `condType`
over the results).

## REQ-5756

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java call to a class-file method has a variable-arity overload
whose arity the arguments fit and another overload whose parameter type
at an argument's position differs, inference MUST give that argument no
target before overload selection, so reactor's
`Flux.concat(stringBufferMono("<pojo>"), Flux.error(new RuntimeException()))`
beside `concat(Publisher<? extends Publisher<? extends T>>, int)` joins
`Flux.error`'s `T` with `concat`'s and reports no J08001 against a
`Flux<DataBuffer>`, because javac 25 attributes an argument of an
overloaded call as a deferred poly expression until a candidate is
selected (JLS 15.12.2.1, `DeferredAttr`), and a variable-arity method is
a candidate for every argument count from its fixed arity up.

## REQ-5758

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When a Java method or constructor of a local or anonymous class declares
a type variable, inference MUST read the variable's declared bounds
wherever the variable appears, in the method's own body and at its
callers, so `<T extends JTree> T copy(T t)` in a
`new TreeCopier<Void>() {... }` passes `t` to a `Tree` parameter with no
J11003, selects `copy(T, P)` over `copy(List<T>, P)` for
`super.copy(t, null)` with no J11006, and reports J11003 where `t` of a
`<T extends Number>` is passed to a `String` parameter, because javac 25
attributes a local class's method like any other
(`Attr.visitMethodDef`), so its type variable's bound is the declared
one (`Types.isSubtype` through `TypeVar.getUpperBound`), and
error-prone's `UUnary` and `UPlaceholderExpression` compile.

## REQ-5759

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When a Java lambda argument—implicitly typed, explicitly typed, or
parameterless—reduced against its parameter's function type returns a
lambda or a method reference while the function type's result is still
an inference variable, type inference MUST take no bound on that result
variable from the returned expression's own shape and MUST leave the
variable to the call's other constraints and its target, checking the
returned poly expression only after the variable is resolved, so
`assertAll(names.stream().map(name -> () -> check(name)))` selects
`assertAll(Stream<Executable>)` with no J11002 and
`registerBean("int", SmartInitializingSingleton.class, () -> () -> { throw ...; })`
for `<T> registerBean(String, Class<T>, Supplier<T>, ...)` infers `T` as
`SmartInitializingSingleton` with no J10002, because a returned lambda
or method reference with an uninstantiated target is not pertinent to
applicability (JLS 15.12.2.2) and javac 25 keeps it stuck until the
result variable is resolved (`DeferredAttr`, `ArgumentAttr.visitLambda`,
JLS 18.2.1, 18.5.2.2).

## REQ-5760

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java implicitly typed lambda argument's results are all `null`,
or its body completes only by throwing, inference MUST take no bound on
the function type's result from them, so
`var result = cache.invoke(key, (entry, args) -> {...; return null; })`
infers `T` as `Object`, `assertThat(result)` selects
`assertThat(Object)` with no J11006, and `Thread t = result;` reports
J08001, because javac 25 reduces `‹null → α›` to true (`Infer` through
`Types.isSubtypeUnchecked` of the null type, JLS 18.2.2) and a result
that throws is compatible with any type (JLS 15.27.3), and caffeine's
`EventDispatcherTest` and `JCache*ExpiryTest` compile.

## REQ-5761

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/PossibleHeapPollutionVarargs_anonymous_constructor.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedAssignment_invocation_argument.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedGenericArrayCreation.java]

When a Java least upper bound merges two different type arguments of one
class that are type variables or captures whose upper bounds reach a
common type variable, inference MUST give the argument `? extends` the
first such variable, so `consumingForArray(a, b)` with `a` an
`Iterator<? extends T>` and `b` an `Iterator<? extends T>` infers `I` as
`Iterator<? extends T>` and reports J09016 under `-Xlint:unchecked`,
while two whose bounds share no variable keep `?`, because javac 25's
`Types.lub` keeps each type variable in a side's erased supertypes
(`erasedSupertypes`, `closureMin`), so the shared variable is the
minimal candidate, and `lcta` is `? extends` it, and guava's
`Iterators.concat` gets the warning javac gives.

## REQ-5762

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/PossibleHeapPollutionVarargs_anonymous_constructor.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedAssignment_invocation_argument.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedGenericArrayCreation.java]

When overload selection chooses a Java method for a call one of whose
arguments is a generic method invocation that it typed with no target,
inference MUST complete that argument, and the calls it joined, against
the parameter the chosen method gives it where that parameter names none
of the method's own type variables, and record their inferred type
arguments, so
`assertEquals(singletonMap(k0(), newHashSet(v0(), v3())), actual)` among
`assertEquals` overloads reports J09016 at `newHashSet` under
`-Xlint:unchecked`, as it does for one `assertEquals`, because javac 25
checks a poly argument against the selected method's formal once
resolution is done (`Attr.checkMethod`, `DeferredAttr` in `CHECK` mode,
JLS 15.12.2.6, 18.5.2), and guava's `SetMultimapAsMapTester` gets the
warning javac gives.

## REQ-5763

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java simple type name is written in the signature of a member of
a local or anonymous class, or names the class an anonymous class
creation in that member's body extends, analysis MUST resolve it first
to a member type that class, or a local or anonymous class around it,
declares or inherits, before the imports, so inside
`new Rule() { Handler matchAndApply(Handler input) { return new Handler(input) {}; } }`
with `org.eclipse.jetty.server.Handler` imported, `Handler` names
`Rule.Handler`, and no J13008, J06005 or J11010 is reported, because
javac 25 resolves a type name in the class's own member scope, inherited
members included, before the compilation unit's imports
(`Resolve.findType`, `findMemberType`, JLS 6.4.1), and jetty's
`MultipleRulesTest` compiles.

## REQ-5765

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_block_lambda_results_checked_each_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_blocks_that_complete_abruptly_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_value_returned_to_void_target.java]

When overload selection chooses a Java method for a call one of whose
arguments is a generic method invocation that it typed with no target,
and the chosen method's parameter there names none of the method's own
type variables, inference MUST report what checking that argument
against the parameter finds, attributing each implicitly typed lambda
argument of the invocation that it typed against an unknown result again
against the invocation's parameter instantiated by that completion, so
`take(names.stream().map(n -> () -> 1))` with
`take(Stream<Supplier<String>>)` beside `take(String)` reports J08009 at
`1`, as it does for one `take`, because javac 25 attributes a deferred
argument against the selected method's formal in its check phase and
reports what that attribution finds (`DeferredAttr`,
`DeferredType.check` in `CHECK` mode, `Attr.checkMethod`, JLS 15.12.2.6,
18.5.2), where javac reports `prob.found.req` with
`infer.no.conforming.assignment.exists`.

## REQ-5766

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_003.java]

When Java inference fixes a variable, each bound of another variable
that mentions it MUST be replaced by the bound with the instantiation
substituted, never kept beside it, so
`assertThat(annots, equalTo(Collections.singleton(new Value())))` with
`annots` a `PSet<Annot>` resolves `equalTo`'s `T` to the lub of
`PSet<Annot>` and `Set<Value>` and reports no J10002, because javac 25
rewrites an undetermined variable's bounds in place when a variable they
mention is instantiated (`Type.UndetVar.substBounds`, which keeps the
bounds that mention none and adds the substituted ones in place of the
rest), and a kept bound that mentions the fixed variable reads as proper
and takes part in the lub of the lower bounds (JLS 18.4).

## REQ-5770

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java call passes a lambda or a method reference where one
overload of the callee takes a primitive, or an array before a
variable-arity position, inference MUST leave that overload out of the
candidates the argument's target is read from, so caffeine's
`oldest(stream -> stream.map(Map.Entry::getKey).collect(toImmutableList()))`
beside `oldest(int limit)` solves
`oldest(Function<Stream<CacheEntry<K, V>>, T>)`'s `T` from the lambda's
result and `assertThat` of it reports no J06005, because JLS 15.12.2.1
makes a method potentially applicable to a lambda or method reference
argument only where the parameter can be a functional interface type,
and javac 25's `Resolve` drops the others before it reads any argument.

## REQ-5772

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When Java inference gives one variable two upper bounds whose least
upper bound names a generic class `G`, it MUST take each pair of type
arguments the two bounds give `G` that are both types as equal, so
`List<String> a = into(newList())` with
`<V, R extends Collection<V>> R into(R target)` solves `V` as `String`
and `newList()` as an `ArrayList<String>`, and reports no J08001,
because JLS 18.3.1 implies `Si = Ti` from `α <: G<S1..Sn>` and
`α <: G<T1..Tn>`, as javac 25's `Infer.CheckUpperBounds` adds it for the
common parameterized supertypes `getParameterizedSupers` reads from the
bounds' `lub`.

## REQ-5774

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Java inference MUST reduce a constraint `S <: I1 &.. & In` that mentions
an inference variable to `S <: Ii` for every `i`, so
eclipse-collections' `HashBag.newBag()` against a
`Bag<String> & Collection<String>` target infers `HashBag<String>` and
caffeine's `collectIf(..., HashBag.newBag())` reports no J08001, because
JLS 18.2.3 reduces a subtyping constraint against an intersection type
to one constraint per component.

## REQ-5776

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

A lambda or method reference argument of a Java call through a receiver
whose source class only inherits the method MUST take the inherited
method's parameter, as the receiver's type parameterizes it, as its
target, so caffeine's
`fixture.jcacheLoading().invoke(KEY_1, (entry, args) -> entry.exists())`
on a `LoadingCacheProxy`, which inherits `CacheProxy.invoke`, solves `T`
as `Boolean` and `assertThat` of it reports no J06005, because JLS
15.12.1 searches the receiver's type and its supertypes for the method,
and javac 25 checks the lambda against the selected method's formal
parameter wherever that method is declared.

## REQ-5778

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Java inference MUST take no bound on an inference variable from a lambda
or method reference passed where the parameter is that bare variable, so
caffeine's `new AtomicReference<>(TypesafeConfigurator::resolveConfig)`
for an `AtomicReference<ConfigSource>` infers `V` as `ConfigSource` and
reports no J08001, because a lambda or method reference has no type of
its own (JLS 15.13.2, 15.27.3), its constraint against an inference
variable waits for the variable to be resolved (JLS 18.5.2), and javac
25 leaves it stuck until then.

## REQ-5780

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_block_lambda_results_checked_each_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_blocks_that_complete_abruptly_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_value_returned_to_void_target.java]

Java inference MUST resolve the variables an untyped lambda or method
reference argument's function type mentions only in its parameters from
their other bounds, leaving unresolved only those its result mentions,
so guava's `CacheBuilder<Integer, Integer>.weigher((k, v) -> 1)`
resolves `<K1 extends K, V1 extends V>` to `Integer` and caffeine's
`weigher(...).build().asMap()` reports no J08009, because JLS 18.5.2.2
resolves a lambda's input variables before it adds the lambda's
constraint, which can only bound its result.

## REQ-5782

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/11-call-application/AmbiguousCall_poly_array_boxing_mref_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_002.java]

Java inference MUST reduce a constraint `I1 &.. & In <: G<..>` that
mentions an inference variable through the first component whose class
is a subtype of `G`, and take it as false when every component is a
class type and none is, so guava's
`CacheLoader.from((Function<Object, Object> & Serializable) key -> key)`
leaves `from(Supplier<V>)` inapplicable and caffeine reports no J11006,
because JLS 18.2.3 makes an intersection a subtype of `T` only through a
component that is, as javac 25's `Types.asSuper` reads it.

## REQ-5784

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

Inference MUST treat a variable whose declared bound names another
variable as uninformed while that other variable is, and push no type
resolved from it to a nested generic call as a proper target, so
eclipse-collections' `flatCollect(function, UnifiedSet.newSet())` for a
`Set<?>` target, with `<V, R extends Collection<V>>`, lets `newSet()`
join the inference and reports no J11003, because JLS 18.5.2 gives a
poly argument whose target mentions an inference variable no target of
its own, and javac 25 solves it with the enclosing invocation.

## REQ-5788

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Java inference MUST type an unbound method reference whose qualifier is
a parameterized type with that type as its receiver, and an exact one
whose target's receiver parameter is still unsolved with its qualifier
as the receiver, so `on(Box<String>::key)` for
`<F, T> on(Function<? super F, ? extends T>)` infers `F` as
`Box<String>`, `pick(String::length)` for
`<F> F pick(Function<? super F, ?>)` infers `F` as `String`, and guava's
`Equivalence.equals().onResultOf(ImmutableSortedMap<String, Integer>::comparator)`
reports no J08001, because JLS 15.13.1 searches the qualifier type
itself when it isn't raw and JLS 18.2.1 bounds an exact reference's
first parameter by `‹P1 <: ReferenceType›`.

## REQ-5804

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The Java capture of a wildcard argument MUST stand for itself in its
upper bound only where its parameter's declared bound names that
parameter, so a wildcard bound naming the class's own type variable, as
`Counts<? extends K>` written inside `Counts<K>` does, keeps naming that
variable, and guava's
`ObjectCountHashMap(ObjectCountHashMap<? extends K> map)` constructor,
whose `put(map.getKey(i),..)` never finished inference, is analyzed,
because JLS 5.1.10 substitutes the capture only into the declared bound.

## REQ-5806

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Java inference MUST reduce a constraint `T <: G<..>` whose left side is
a declared type variable through the bound of `T` that reaches `G`, with
that bound's own type arguments, so `first(t)` for
`<V, T extends Plain<V>> V first(T)` and a caller's `T extends Plain<A>`
infers `V` as `A` with no target, and error-prone's
`run(transfer).getAnalysis().getValue(expr)` in
`DataFlow.expressionDataflow` reports no J08001, because JLS 18.2.3
takes a type variable's supertypes from its declared bounds as written.

## REQ-5810

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds.java,
  tests/diagnostics/java/10-type-inference/InferredTypeViolatesBounds_003.java]

Java inference MUST reduce `S <: G<..>` with `S` a raw type whose erased
supertypes reach `G`'s class to true with no bound, so jenkins's
`getDescriptorList(JobProperty.class)` with a raw `JobProperty` meets
`T extends Describable<T>` and reports no J10003, while a class with no
`Describable` among its supertypes still reports J10003, because javac
25's incorporation checks an instantiation against its bound with
`Types.isSubtypeUnchecked`, which a raw type meets through an unchecked
conversion.

## REQ-5814

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

Java inference MUST type a bound method reference's method as a member
of its receiver expression's type, its class's type variables taking
that type's arguments, so `attempt::get` for a `Try<Set<String>>`
returns `Set<String>` and junit's
`var resource = assertDoesNotThrow(tryToGetResource::get)` infers
`Set<Resource>`, reporting no J06005 on
`assertThat(resource).hasSize(1)`, because JLS 15.13.1 searches the type
of the reference's expression and JLS 15.13.2 takes the method's result
as a member of that type.

## REQ-5820

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: [REQ-2416]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java method reference writes type arguments after its `::`, such
as `RegisteredDecoder::<T>getInstance`, inference MUST instantiate the
referenced generic method's type parameters with them rather than infer
them, so
`decoders.stream().map(RegisteredDecoder::<T>getInstance).collect(toList())`
against `<T extends Decoder> T getInstance()` is a `List<T>` and reports
no J08001 where it is assigned to one, because JLS 15.13.1 makes a
method reference with written type arguments exact and its invocation
type the method's with those arguments substituted, which javac 25 gives
it.

## REQ-5821

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: [REQ-2311]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java method reference that is an argument of a generic method
invocation elides its type arguments and denotes a generic method whose
return type mentions one of the method's own type parameters, inference
MUST solve those type parameters in the enclosing invocation's bound
set, the function type's parameters compatible with the method's and its
return type compatible with the function type's result, rather than
solve them apart from the target, so
`return merge(name, AnnotationMetadata::getAnnotationValuesByName)`
against
`<T extends Annotation> List<AnnotationValue<T>> getAnnotationValuesByName(String)`
and
`<T extends Annotation, V> List<AnnotationValue<T>> merge(V, BiFunction<AnnotationMetadata, V, List<AnnotationValue<T>>>)`
reports no J08001 in a method returning `List<AnnotationValue<T>>`,
because JLS 18.2.1 reduces the compatibility of an inexact method
reference to a generic method to the bound set B3 of JLS 18.5.2.1, whose
new inference variables join the enclosing call's, as javac 25 infers
it.

## REQ-5822

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: [REQ-2350]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a type parameter of a generic Java method invocation is bounded
only from above by the invocation's other arguments and its target, and
appears in the result of the function type of a lambda or method
reference argument but in none of that function type's parameters,
inference MUST NOT resolve the type parameter from those upper bounds
before it reads the argument's result, so
`until(ref::get, nullValue()).complete()` against
`<T> T until(Callable<T>, Matcher<? super T>)`, a
`Matcher<Object> nullValue()` and an `AtomicReference<Context> ref` is a
`Context` and reports no J06005, because javac 25 resolves only a
callback's input variables before it reduces the callback (JLS
18.5.2.2).

## REQ-5823

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: [REQ-2350]
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_block_lambda_results_checked_each_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_blocks_that_complete_abruptly_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_value_returned_to_void_target.java]

When a Java lambda is an argument of a generic method invocation that
inference completes, inference MUST check the lambda's body against the
function type of the parameter the invocation's inferred type arguments
instantiate, not against a target the other arguments gave it before the
lambda's results joined the inference, so
`until(() -> { if (names.isEmpty()) return false; return name; }, is("/bar"))`
against `<T> T until(Callable<T>, Matcher<? super T>)` and
`<T> Matcher<T> is(T)` reports no J08009 on `return false;`, because the
invocation's `T` is the least upper bound of `Boolean` and `String`, and
javac 25 checks a deferred lambda against the instantiated formal (JLS
15.12.2.6, 18.5.2).

## REQ-5824

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: [REQ-2408]
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/PossibleHeapPollutionVarargs_anonymous_constructor.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedAssignment_invocation_argument.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedGenericArrayCreation.java]

Java type inference MUST resolve the inference variables of one bound
set in the order javac 25 resolves them: a group of variables that
depend on each other, and on no variable outside the group, before the
variables that depend on the group, and within the group a variable with
a proper equality, lower or upper bound before one whose bounds still
name another open variable, taking a proper lower bound over an equality
with another open variable, so
`PriorityQueue.of(Tuple.of(1, "a"), Tuple.of(2, "b"))` against
`<T extends Comparable<? super T>> PriorityQueue<T> of(T...)` infers `T`
as `Tuple2<Integer, String>` and reports J09016 under
`-Xlint:unchecked`, because javac's `GraphSolver` solves the strongly
connected components of the dependency graph leaves first and its
`solveBasic` instantiates proper bounds alone (JLS 18.4).

## REQ-5825

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-5821]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_overloaded_reference_result_bounds.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_deferred_callback_result_bounds.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_overloaded_reference_result_conversion.java]

When a Java lambda or inexact method reference joins the inference of
the generic invocation it is an argument of, Java type inference MUST
resolve the inference variables its function type takes as parameters
before it reduces the argument's constraints, and an output variable of
the argument MUST depend on those inputs in the resolution order, so
`List<String> a = call(Probe::generate)` against
`<T, R> R call(Function<T, R>)` and `<X> List<X> generate(String)`
resolves `T` to `Object` and reports J11003 at the reference, because
javac 25 orders a stuck argument's inputs first (JLS 18.5.2.2) and
reports the argument mismatch as `prob.found.req` at the argument. A
released constraint that cannot reduce MUST be reported as an argument
mismatch; incompatible inference bounds produced by successful
reductions MUST retain their inference diagnostic (JLS 18.3).

## REQ-5826

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: [REQ-2350]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java generic method invocation has several lambda or method
reference arguments, inference MUST type a callback whose input variable
another callback's result decides after that callback, and MUST resolve
from its bounds an input variable that no callback decides or that
callbacks decide in a cycle, so `decided(t -> t.intValue(), () -> 1)`
against `<T> void decided(Function<T, Integer>, Supplier<T>)` reports
nothing while `cycle(t -> t.trim(), x -> x)` against
`<T, U> U cycle(Function<T, U>, Function<U, T>)` and
`alone(t -> t.length())` report J06005, because javac 25 reduces the
callbacks in the order their input and output variables give (JLS
18.5.2.2).

## REQ-5828

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: [REQ-5824]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

When a Java inference variable has no proper bound and only bounds that
name the variable itself, inference MUST instantiate it as a fresh type
variable of those bounds, which an expression's type reads as its upward
projection, the variable a wildcard bounded by its own bound, so
`var made = make()` against `<T extends Comparable<T>> T make()` is a
`Comparable<? extends Comparable<?>>` and `made.compareTo(made)` reports
J11003, because javac 25's resolution instantiates such a variable by
its capture step (JLS 18.4).

## REQ-6019

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

Type inference MUST report J10001 DiamondInferenceFailure when a class
instance creation expression with a diamond (`new Foo<>()`) resolves to
a class that declares no type parameters.

## REQ-6020

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/DiamondInferenceFailure.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_003.java]

Semantic analysis MUST report J10001 DiamondInferenceFailure when a
diamond class instance creation expression also specifies explicit
constructor type arguments after `new` (such as `new <A> Foo<>()`),
because JLS 15.9 forbids combining explicit constructor type arguments
with a diamond and javac 25 reports `compiler.err.cant.apply.diamond.1`
with `compiler.misc.diamond.and.explicit.params`.

## REQ-6031

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-2311]
- tests:
  [tests/diagnostics/java/08-type-compatibility/MethodReferenceAmbiguous_ambiguous_static_and_instance_search.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceNotApplicable_method_reference_arity_selects_the_overload_negative.java,
  tests/diagnostics/java/08-type-compatibility/MethodReferenceNotApplicable_wrong_arity_method_reference.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_overloaded_reference_unboxes_and_widens_negative.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_overloaded_reference_unboxes_and_widens_shapes_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_overloaded_reference_cannot_narrow.java]

When a Java invocation whose method is selected has a method reference
argument, Java type inference MUST check the reference against the
parameter type that the selected method gives it after instantiating the
inferred type arguments, so `each(Probe::over, 1)` against
`<T> void each(Consumer<T>, T)` with `over(String)` and `over(Thread)`
reports J11003 and `plain(Probe::over)` against
`plain(Consumer<Integer>)` reports J08010, matching javac 25 (JLS
15.12.2.6, 15.13.1). An inexact reference MUST accept a resolved
callback input that converts to the referenced method's parameter by
unboxing followed by primitive widening, and MUST reject an incompatible
conversion such as unboxing and narrowing (JLS 5.3, 18.5.2.2).

## REQ-6032

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-2311]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When an exact Java method reference is passed as an argument to a
generic invocation, Java type inference MUST use the exact reference's
own parameter and result types to bound the invocation's inference
variables regardless of any provisional target type, so
`each(Probe::one, 1)` against `<T> void each(Consumer<T>, T)` with the
single `one(String)` reports J10002 and
`Integer n = make(Probe::name, 1)` against `<T> T make(Supplier<T>, T)`
reports J08001, matching javac 25 (JLS 18.2.1).
