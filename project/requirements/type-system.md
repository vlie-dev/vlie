---
artifact: requirements
topic: type-system
revised: 2026-12-30
---

# Type System requirements

## REQ-2000

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-type-tests/tests/it/type_model/structure.rs]

Every resolved `Type` MUST be Salsa-interned so that two types compare
for equality in constant time.

## REQ-2001

- class: functional
- status: approved
- revised: 2026-12-27
- verification: static
- tests: [tests/crates/vlie-type-tests/tests/it/type_model/kind.rs,
  tests/crates/vlie-type-tests/tests/it/type_model/nullability.rs,
  tests/crates/vlie-type-tests/tests/it/type_model/type_nullability.rs]

The type representation MUST keep `Nullability::Unknown` as a third
state for platform types, distinct from `NotNull` and `Nullable`.

## REQ-2002

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs]

A `Nullable(T)` value MUST NOT be assignable to a `NotNull(T)` position.

## REQ-2003

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_initializer.kt]

When a platform-typed `Unknown(T)` value flows into a `NotNull(T)`
position, the analyzer MUST report a coercion warning for a possible
null pointer exception.

## REQ-2004

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/source_nullability.rs,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-annotation-family-nullability.kt,
  tests/crates/vlie-inference-tests/tests/restored/java_nullability_checks.rs,
  tests/crates/vlie-inference-tests/tests/restored/java_nullability.rs,
  tests/crates/vlie-declaration-tests/tests/it/source_nullability_candidates.rs,
  tests/crates/vlie-declaration-tests/tests/it/source_nullability.rs]

The analyzer MUST recognize nullability annotations from the
`org.jetbrains.annotations`, JSR-305, AndroidX,
`org.eclipse.jdt.annotation`, Spring, Checker Framework, and JSpecify
packages at the declaration boundary.

## REQ-2005

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/kotlin_builtins.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

Declaration-site variance, such as Kotlin `class List<out T>`, MUST be
recorded on the type parameter declaration (`TypeParamDecl.variance`),
with no copy on a `TypeArg`.

## REQ-2006

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs,
  tests/crates/vlie-type-tests/tests/it/type_model/structure.rs]

Java wildcards and Kotlin use-site projections MUST share one
type-argument model, in which `? extends T` and `out T` are covariant,
`? super T` and `in T` are contravariant, and `?` and `*` are a star
projection.

## REQ-2007

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [tests/crates/vlie-type-tests/tests/it/type_model/infer_ty.rs]

An inference-only `InferTy` value MUST NOT be stored in a Salsa output.

## REQ-2008

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/diagnostics/java/08-type-compatibility/LossyConversion_wider_literals.java,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_integer-literal-out-of-range.kt]

A numeric literal with an `L`, `f`, or `F` suffix MUST resolve to `Long`
or `Float` whatever its expected type, never narrowing or widening to
that expected type.

## REQ-2009

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_literals-beside-a-reference-take-its-parameter-type.kt,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/constants.rs,
  tests/crates/vlie-inference-tests/tests/it/inference_table.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs]

A numeric literal with no suffix MUST resolve to its expected type when
that type is numeric, and otherwise to its default type, `Int` for an
integer literal and `Double` for a floating literal.

## REQ-2010

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

An unannotated Java reference type MUST map to a Vlie type with
`Nullability::Unknown`.

## REQ-2011

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/mapped_types.rs,
  tests/crates/vlie-declaration-tests/tests/it/jvm_projection.rs,
  tests/crates/vlie-declaration-tests/tests/it/mapped_types.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_unit_callback.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

Kotlin built-in types MUST keep Kotlin semantics when mapped to JVM
declarations: `Nothing` is the bottom type, `Unit` maps to `void` or
`kotlin.Unit` depending on the boundary, `Any` maps to
`java.lang.Object`, and `Function<N>` maps to
`kotlin.jvm.functions.FunctionN`.

## REQ-2012

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

The `Error` type MUST be both a subtype and a supertype of every type in
subtyping and assignability checks.

## REQ-2013

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/inference_table.rs,
  tests/crates/vlie-inference-tests/tests/it/type_relations.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

The unification, subtyping, and assignability checks MUST NOT panic on
any input; each answers with a boolean.

## REQ-2014

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/LossyConversion_unresolved_operand.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_unresolved_type_argument_cascade.java,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_error-subterms.kt]

When either side of a type-mismatch check is already `Error`, the
analyzer MUST NOT report a type mismatch, so one root-cause diagnostic
never cascades into a second.

## REQ-2050

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_alias-subtyping.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_initializer-type.kt,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

The subtype checker MUST apply its thirteen subtyping rules in the order
identity, alias transparency, error absorption, bottom, top,
nullability, nominal, variance, array covariance, type parameter bounds,
intersection, function types, and flexible types.

## REQ-2051

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

An intersection type `A & B` MUST be a subtype of `T` when any one of
its components is a subtype of `T` (JLS 4.9).

## REQ-2052

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

Array covariance MUST apply only to Java reference arrays.

## REQ-2053

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

Function-type subtyping MUST treat parameter types contravariantly and
the return type covariantly.

## REQ-2054

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-lowering-facts-tests/src/coercions.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/coercions_kotlin.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/lowering_facts.rs,
  tests/diagnostics/java/10-type-inference/InferLiteralNarrowing.java,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/sam_conversions.rs]

Assignability MUST accept, beyond subtyping, primitive widening, boxing,
unboxing, SAM conversion, platform coercion, literal narrowing, and raw
type coercion.

## REQ-2055

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a nullable wrapper value is unboxed, the analyzer MUST warn of a
possible null pointer exception.

## REQ-2056

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/UncheckedAssignment.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedAssignment_negative.java]

When a raw value is assigned to a parameterized type with a bounded or
concrete argument, the analyzer MUST accept an applicable unchecked
conversion with a configurable unchecked-conversion warning (J09011).
Assigning a parameterized value to its raw type or a raw value to a
parameterized type with only unbounded wildcards MUST NOT report that
warning.

## REQ-2057

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/InferLiteralNarrowing.java]

When a direct or negated integer literal initializes a `byte`, `short`,
or `char` variable and its value lies outside the target's range, the
analyzer MUST report `LossyConversion` (`J08002`).

## REQ-2058

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/it/java_kotlin_overload.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/diagnostics/java/08-type-compatibility/NotAFunctionalInterface_kotlin_interface_without_fun_negative.java,
  tests/diagnostics/java/08-type-compatibility/NotAFunctionalInterface_sealed_interface_target.java,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_java-sam-bounded-type-parameter.kt,
  tests/diagnostics/kotlin/14-class-kind-semantics/ObjectOrInterfaceInstantiated_inherited_java_sam_constructor.kt,
  tests/layers/types/kotlin/SamConversion.kt,
  tests/layers/types/kotlin/LambdaToLibraryKotlinInterface.kt,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_bytecode_sam_substituted_signatures.java,
  tests/diagnostics/java/15-annotations/FunctionalInterfaceSubstitutedDefault.java,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_implicit-it-sam.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_implicitly-typed-lambda-to-interface-without-fun.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_lambda-skips-ordinary-interface.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_lambda-to-interface-without-fun.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_lambda-to-sealed-java-interface-language-21.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_lambda-to-sealed-java-interface.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_lambda_to_sealed_java_interface_before_compiler_2_5.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_legal-sam-conversion.kt,
  tests/diagnostics/java/11-call-application/JavaLambdaToKotlinFunction1.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_cross_view_sam_substituted_signatures.java]

SAM conversion MUST accept any interface, Java `interface` or Kotlin
`fun interface`, that has exactly one abstract method and that Java does
not declare `sealed`. A Kotlin lambda or callable reference MUST NOT
convert to a Kotlin interface declared without `fun`, and MUST convert
to a `sealed` Java interface only for a compiler before 2.5.0. A Java
lambda or method reference MUST convert to any such interface, a Kotlin
one declared without `fun` included. A Kotlin SAM constructor MUST
retain the interface's declared type parameters while merging inherited
equivalent method descriptors, then instantiate the constructor's
function parameter from the call's type arguments.

## REQ-2060

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-bodies-tests/src/former_body_inference/receiver_types.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/WildcardReceiverCapturesMultiBound_negative.java]

When a wildcard instantiates a type parameter that declares more than
one upper bound, the captured type MUST be a subtype of every declared
bound (JLS 5.1.10).

## REQ-2061

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-bodies-tests/src/former_body_inference/receiver_types.rs,
  tests/crates/vlie-inference-call-completion-tests/src/receiver_applicability.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/WildcardReceiverCapturesMultiBound_negative.java]

Capture MUST yield the bound itself as a plain applied type for a type
parameter with exactly one declared bound, `Object` for one with no
declared bound, and never a one-element intersection.

## REQ-2062

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-bodies-tests/src/former_body_inference/receiver_types.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/WildcardReceiverCapturesMultiBound_negative.java]

Capture MUST apply each declared bound with wildcard arguments of its
own instead of substituting it recursively, so that an F-bounded
parameter such as `B extends MapperBuilder<M, B>` terminates.

## REQ-2063

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-bodies-tests/src/former_body_inference/overloads_and_callbacks.rs,
  tests/crates/vlie-inference-bodies-tests/src/former_body_inference/receiver_types.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_members-through-multi-bound-type-param-are.kt,
  tests/diagnostics/java/09-generics-and-type-arguments/LambdaParamOfMultiBoundTypeParam_negative.java]

Resolving the bound of an enclosing function's type parameter MUST use
every declared bound, not only the first.

## REQ-2064

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/supertypes.rs]

The parameterized supertype closure of an intersection type MUST be the
union of its components' closures.

## REQ-2065

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-bodies-tests/src/former_body_inference/receiver_types.rs,
  tests/diagnostics/java/09-generics-and-type-arguments/WildcardReceiverCapturesMultiBound_negative.java]

Member lookup on an intersection-typed receiver MUST search each
component in declaration order, the first match winning (JLS 4.9).

## REQ-2100

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs]

A new `TypePrinter` MUST default to a maximum depth of 3, Kotlin-style
display, and short names.

## REQ-2101

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs]

The type printer MUST display each type kind according to the following
Kotlin-style and Java-style conventions:

| Kind                      | Kotlin style                       | Java style                  |
| ------------------------- | ---------------------------------- | --------------------------- |
| `Error`                   | `<error>`                          | `<error>`                   |
| `Never`                   | `Nothing`                          | `<never>`                   |
| `Unit`                    | `Unit`                             | `void`                      |
| `Primitive` (e.g., `Int`) | `Int` (`kotlin.Int` unshortened)   | `int`                       |
| `Applied`                 | `List<String>`                     | `List<String>`              |
| `Array(T)`                | `Array<T>`, `IntArray` for `int[]` | `T[]`                       |
| `Function`                | `(Int) -> String`                  | `(Int) -> String`           |
| `TypeParam`               | `T` (declared type parameter name) | `T`                         |
| `Intersection`            | `A & B`                            | `A & B`                     |
| `Flexible(L, U)`          | `L` with the `!` platform suffix   | `L` (no nullability suffix) |
| `Alias`                   | alias name (not expansion)         | alias name (not expansion)  |

## REQ-2102

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs]

The type printer MUST append `?` to a `Nullable` type, `!` to an
`Unknown` type, and nothing to a `NotNull` type, after the kind display
and before truncation.

## REQ-2103

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs]

The type printer MUST display a covariant argument as `out T` in Kotlin
style and `? extends T` in Java style, a contravariant argument as
`in T` or `? super T`, and a star projection as `*` or `?`.

## REQ-2104

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs]

When a function type or an intersection type carries a nullability
suffix, the type printer MUST wrap it in parentheses, so `((A) -> B)?`
and `(A & B)?` read differently from `(A) -> B?` and `A & B?`.

## REQ-2105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs]

When display recursion exceeds the printer's maximum depth, measured by
nesting of applied type arguments, intersection components, array
elements, and function parameter and return types, the type printer MUST
print `...` in place of the inner type.

## REQ-2106

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_primitive-array-type.kt,
  tests/crates/vlie-type-tests/tests/it/type_display.rs]

With short names on, the type printer MUST display an applied type by
the last segment of its class path, and with short names off, by its
fully qualified name. In Kotlin style the same holds for a primitive
(`Int`, `kotlin.Int`) and a primitive array (`IntArray`,
`kotlin.IntArray`).

## REQ-2107

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The type printer MUST display a type alias by the alias name, not by its
expansion.

## REQ-2150

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/kotlin_builtins.rs]

When no kotlin-stdlib is on the classpath, the hand-modelled Kotlin core
type table MUST answer with no members rather than inventing any.

## REQ-2151

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/mapped_types.rs,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-collection-of-collections-fits-kotlin-parameter.kt,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

The analyzer MUST treat a Kotlin core type and its JVM mapped
counterpart, such as `kotlin.collections.List<String>` and
`java.util.List<String>`, as the same type, neither a supertype of the
other. The same MUST hold for a type argument.

## REQ-2152

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-type-tests/tests/it/type_display.rs]

The type printer MUST show the Kotlin spelling of a mapped type in a
Kotlin file and the Java spelling in a Java file.

## REQ-2153

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-collection-of-collections-fits-kotlin-parameter.kt]

Type arguments MUST survive the Kotlin-to-JVM mapped-type correspondence
positionally and unchanged.

## REQ-2154

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs,
  tests/crates/vlie-declaration-tests/tests/it/kotlin_builtins.rs]

When kotlin-stdlib is on the classpath, a Kotlin core type such as
`kotlin.collections.List` MUST resolve to the real stdlib declaration,
with its members and type parameters, in preference to the hand-modelled
stand-in.

## REQ-2155

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every protobuf field number the `.kotlin_builtins` decoder relies on
MUST be verified empirically against a real kotlin-stdlib jar before it
is relied on.

## REQ-2156

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/mapped_types.rs]

Each row of the Kotlin-to-JVM mapped-type table SHOULD have its own
test, because a wrong entry silently equates two unrelated types.

## REQ-2157

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_reduction.rs,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback-java-generic-rigid-and-target-fallback.kt]

When inference reduces a constraint between two applied types with
different bases, it MUST map a Kotlin core base to its JVM counterpart
before concluding that no parameterization exists, so a Kotlin target
informs a Java-declared generic call whose type parameter is nested in
the return type.

## REQ-2158

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/kotlin_builtins_public.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

A supertype read from a `.kotlin_builtins` fragment MUST keep its type
arguments, so `List<E>: Collection<E>` arrives parameterized and
inherited members substitute `E`.

## REQ-2159

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/kotlin_builtins_public.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_provider/bytecode.rs]

A type reference in a `.kotlin_builtins` declaration's signature MUST
carry non-null nullability, not platform nullability, because the
declaration is Kotlin source-level.

## REQ-2445

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_lambda_on_captured_receiver_negative.java]

A wildcard-parameterized receiver MUST be capture-converted at the
receiver of the member access, before the supertype walk, so
`EnumSet<?>.iterator()` answers `Iterator<Enum<?>>` (JLS 4.10.2).

## REQ-2446

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_mutually_f_bounded_capture_chain_negative.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_mutually_f_bounded_capture_negative.java]

A wildcard-typed argument MUST be captured before it binds a parameter's
inference variable (JLS 5.1.10), as for
`ClassUtil.createInstance(Class<? extends ObjectIdResolver>)`.

## REQ-7460

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/infer/vlie-inference-constraints/src/lib.rs,
  tests/crates/vlie-inference-tests/tests/it/java_type_views.rs,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-generic-member-platform-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-generic-setter-flexible-listener.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-mapped-member-nullability.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-nullability-merge.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-overrides-kotlin-generic-nullability.kt]

The type model MUST represent a Java type seen from Kotlin as a platform
type bounded below by its not-null form and above by its nullable form:
declared Java platform types carry `Nullability::Unknown` on their
ordinary `TypeKind` (with `Type::warning_enhancement` for warn-mode
annotations), while `TypeKind::Flexible { lower, upper }` represents
flexible intervals whose lower and upper bounds differ in more than
top-level nullability (Java reference arrays
`Array<T!>[?]..Array<out T!>[?]` read from Kotlin, and Kotlin
constraint-reduction lower and equality bounds on platform inference
variables).

## REQ-7461

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-type-tests/tests/it/type_model/type_nullability.rs]

Every type value MUST carry its nullability as part of the type itself,
not as an annotation layered over it.

## REQ-7464

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Comparing two types for equality SHOULD take constant time regardless of
the types' structure.

## REQ-9108

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/kotlin_builtins.rs,
  tests/crates/vlie-declaration-tests/tests/it/kotlin_builtins.rs,
  tests/crates/vlie-inference-tests/tests/restored/kotlin_view.rs,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_java-primitive-result.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BuiltinOverrideReturnsWithoutStdlibAreClean.kt]

When no kotlin-stdlib JAR is on the classpath, Kotlin core types such as
`Int`, `String`, and `Any` MUST still resolve with their supertype
chains.

## REQ-9309

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_reduction.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BuiltinOverrideReturnsWithoutStdlibAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnInPlatformView.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnsWithoutStdlib.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnsWithUnresolvedHierarchyAreClean.kt,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_kotlin_declared_variance.java,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_projected-argument-at-declared-variance-infers-its-argument.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_declared-variance-of-mapped-collections-infers-common-supertype.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_declared-variance-of-java-list-results-infers-common-supertype.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_declared-variance-contradiction.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_declared-out-variance-infers-common-supertype.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_declared-in-variance-infers-common-subtype.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_declared-variance-of-mapped-collection-argument.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_declared-variance-of-mapped-collection-argument-against-variance.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_declared-variance-argument.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_declared-variance-argument-against-variance.kt,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_kotlin_declared_variance_negative.java]

Nominal generic subtyping and unification MUST honor a type parameter's
declaration-site variance.

## REQ-6910

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/mapped_types.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_members_of_mapped_types.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_builtins-are-java-serializable.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/RdReceiverMappedDefaults.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/MappedJvmSuperScope.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-mapped-member-nullability.kt]

In a JVM or Android compilation, a mapped Kotlin type MUST show Kotlin
the members of its Java class that kotlinc shows, such as
`java.util.Map.computeIfAbsent` on a `MutableMap` and
`java.util.Collection.stream` on a `Collection`, and no other member the
Kotlin type doesn't declare, such as `String.getBytes` or `removeIf` on
a read-only `List`. A Kotlin builtin class whose JVM class implements
`java.io.Serializable`, and `java.lang.Cloneable` for an array, MUST be
a subtype of it.

The Kotlin declaration of a mapped type lists neither, so everyday calls
of the Java collections API would be reported as unresolved.
