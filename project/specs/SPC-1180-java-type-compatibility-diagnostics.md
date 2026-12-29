---
id: SPC-1180
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-6031,
    REQ-6032,
    REQ-6896,
    REQ-5814,
    REQ-6890,
    REQ-5806,
    REQ-6888,
    REQ-5832,
    REQ-6886,
    REQ-5788,
    REQ-5721,
    REQ-5723,
    REQ-5647,
    REQ-5635,
    REQ-6864,
    REQ-5697,
    REQ-5700,
    REQ-5709,
    REQ-5712,
    REQ-5402,
    REQ-5403,
    REQ-5404,
    REQ-5405,
    REQ-5406,
    REQ-5407,
    REQ-5408,
    REQ-2347,
    REQ-4500,
    REQ-4501,
    REQ-4502,
    REQ-4503,
    REQ-4504,
    REQ-4505,
    REQ-4506,
    REQ-4507,
    REQ-4508,
    REQ-9734,
    REQ-4510,
    REQ-9735,
    REQ-9776,
    REQ-9780,
    REQ-9782,
    REQ-5464,
    REQ-5465,
    REQ-5466,
    REQ-5467,
    REQ-5468,
    REQ-5469,
    REQ-5470,
    REQ-5471,
    REQ-5472,
    REQ-5473,
    REQ-5474,
    REQ-5475,
    REQ-5476,
    REQ-5477,
    REQ-6757,
    REQ-6758,
    REQ-6760,
    REQ-4196,
    REQ-6762,
    REQ-6764,
    REQ-6768,
    REQ-5634,
    REQ-6845,
    REQ-6806,
    REQ-6807,
    REQ-5732,
    REQ-5735,
    REQ-5736,
    REQ-5737,
    REQ-5740,
    REQ-5742,
    REQ-5743,
    REQ-5744,
    REQ-5745,
    REQ-5820,
    REQ-5821,
    REQ-5822,
    REQ-5823,
    REQ-5746,
    REQ-5750,
    REQ-5755,
    REQ-5756,
    REQ-5765,
    REQ-6868,
    REQ-6882,
    REQ-6872,
    REQ-6874,
    REQ-6878,
    REQ-5760,
    REQ-5763,
  ]
---

# Java type-compatibility diagnostics (theme 08)

## Status

Theme `08` defines **43 implemented codes** (`J08001`–`J08034`,
`J08040`–`J08048`; numbers `J08035`–`J08039` are unused holes): 42
`Error`-level codes and 1 `Warning`-level code (`J08012`, in javac lint
category `lossy-conversions`, off by default), matching
`crates/vlie-common/src/diagnostics/kind.rs`.

The Fixtures column counts distinct files across `tests/diagnostics/`
that explicitly name a condition for the code in an annotation or a
`//! tests:` header (REQ-9433, REQ-9434). Each file counts once per
code, even when it targets several conditions. For `J08001`, 191 files
in theme `08` and 11 files in other themes target the rule.

| Code     | Variant                                         | Level   | Lint                | Fixtures | Emitting crates               |
| -------- | ----------------------------------------------- | ------- | ------------------- | -------- | ----------------------------- |
| `J08001` | `TypeMismatch`                                  | Error   | —                   | 202      | `vlie-infer`, `vlie-analysis` |
| `J08002` | `LossyConversion`                               | Error   | —                   | 13       | `vlie-infer`                  |
| `J08003` | `CannotDereference`                             | Error   | —                   | 1        | `vlie-infer`                  |
| `J08004` | `ArrayRequired`                                 | Error   | —                   | 3        | `vlie-infer`                  |
| `J08005` | `IncomparableTypes`                             | Error   | —                   | 6        | `vlie-infer`                  |
| `J08006` | `UnexpectedType`                                | Error   | —                   | 8        | `vlie-infer`, `vlie-parser`   |
| `J08007` | `InconvertibleCast`                             | Error   | —                   | 19       | `vlie-infer`                  |
| `J08008` | `OperatorNotApplicable`                         | Error   | —                   | 5        | `vlie-infer`                  |
| `J08009` | `LambdaReturnNotConvertible`                    | Error   | —                   | 17       | `vlie-infer`                  |
| `J08042` | `LambdaReturnLossyConversion`                   | Error   | —                   | 1        | `vlie-infer`                  |
| `J08043` | `LambdaReturnsValueForVoid`                     | Error   | —                   | 5        | `vlie-infer`                  |
| `J08044` | `LambdaMissingReturnValue`                      | Error   | —                   | 6        | `vlie-infer`                  |
| `J08048` | `LambdaConditionalBodyForVoid`                  | Error   | —                   | 1        | `vlie-infer`                  |
| `J08010` | `MethodReferenceNotApplicable`                  | Error   | —                   | 15       | `vlie-infer`                  |
| `J08045` | `MethodReferenceAmbiguous`                      | Error   | —                   | 1        | `vlie-infer`                  |
| `J08046` | `BoundMethodReferenceToStatic`                  | Error   | —                   | 1        | `vlie-infer`                  |
| `J08047` | `MethodReferenceInaccessible`                   | Error   | —                   | 1        | `vlie-infer`                  |
| `J08011` | `ReferenceTypeRequired`                         | Error   | —                   | 4        | `vlie-infer`, `vlie-parser`   |
| `J08012` | `CompoundAssignmentNarrowing`                   | Warning | `lossy-conversions` | 2        | `vlie-infer`                  |
| `J08013` | `IllegalInitializerForType`                     | Error   | —                   | 2        | `vlie-infer`                  |
| `J08014` | `ForeachNotApplicable`                          | Error   | —                   | 2        | `vlie-infer`                  |
| `J08015` | `ResourceNotAutoCloseable`                      | Error   | —                   | 2        | `vlie-infer`                  |
| `J08016` | `DeconstructionPatternOnlyRecords`              | Error   | —                   | 2        | `vlie-infer`                  |
| `J08017` | `DeconstructionPatternVarNotAllowed`            | Error   | —                   | 1        | `vlie-infer`                  |
| `J08018` | `IncorrectNumberOfNestedPatterns`               | Error   | —                   | 1        | `vlie-infer`                  |
| `J08019` | `LambdaBodyNotStatementExpression`              | Error   | —                   | 4        | `vlie-infer`                  |
| `J08020` | `NotAFunctionalInterface`                       | Error   | —                   | 2        | `vlie-infer`                  |
| `J08021` | `FunctionalInterfaceWithoutAbstractMethod`      | Error   | —                   | 2        | `vlie-infer`                  |
| `J08022` | `FunctionalInterfaceWithSeveralAbstractMethods` | Error   | —                   | 4        | `vlie-infer`                  |
| `J08023` | `IncompatibleFunctionDescriptors`               | Error   | —                   | 2        | `vlie-infer`                  |
| `J08024` | `GenericLambdaTarget`                           | Error   | —                   | 2        | `vlie-infer`                  |
| `J08025` | `IntersectionTargetComponentNotInterface`       | Error   | —                   | 1        | `vlie-infer`                  |
| `J08026` | `LambdaParameterTypesMismatch`                  | Error   | —                   | 7        | `vlie-infer`                  |
| `J08027` | `MethodReferenceReturnIncompatible`             | Error   | —                   | 5        | `vlie-infer`                  |
| `J08028` | `NoFunctionalInterfaceInstance`                 | Error   | —                   | 2        | `vlie-infer`                  |
| `J08029` | `BadForEachVariable`                            | Error   | —                   | 1        | `vlie-parser`                 |
| `J08030` | `PrimitiveTypeArgument`                         | Error   | —                   | 3        | `vlie-analysis`               |
| `J08031` | `TypeVariableWithTypeArguments`                 | Error   | —                   | 1        | `vlie-analysis`               |
| `J08032` | `VariableRequired`                              | Error   | —                   | 2        | `vlie-analysis`               |
| `J08033` | `TooManyArrayDimensions`                        | Error   | —                   | 2        | `vlie-analysis`               |
| `J08034` | `MethodReferenceArityMismatch`                  | Error   | —                   | 5        | `vlie-infer`                  |
| `J08040` | `ConstantStringTooLong`                         | Error   | —                   | 4        | `vlie-analysis`               |
| `J08041` | `ConstantStringEncodingTooLong`                 | Error   | —                   | 2        | `vlie-analysis`               |

- **Emitting stages**: `vlie-parser`
  (`parser/java/statements/02_statement_parsers.rs`,
  `analysis/java/structure.rs`), `vlie-infer` (`walk/flow.rs`,
  `walk/call.rs`, `walk/resolve.rs`, `walk/expr.rs`,
  `walk/kind_check.rs`, `walk/func.rs`, `walk/functional.rs`,
  `walk/overload.rs`, `walk/lint.rs`), and `vlie-analysis`
  (`semantic/java/checked.rs`, `semantic/java/generics.rs`,
  `semantic/java/compatibility.rs`, `semantic/java/string_limits.rs`).

## Scope

Theme `08` covers Java type-compatibility errors and narrowing warnings
across 43 codes (`J08001`–`J08034`, `J08040`–`J08048`): assignment and
conversion mismatches, lossy narrowing conversions, dereferencing
primitives, indexing non-arrays, comparing or casting incomparable
types, misplaced type names in value positions, inapplicable operators,
lambda and method-reference compatibility with functional interfaces,
array initializers, enhanced `for` and try-with-resources type
requirements, record deconstruction patterns, reference-type
requirements, lvalue requirements, array-dimension limits, and
class-file constant string limits.

## Boundary

- Emission spans three stages:
- `vlie-parser` emits `J08029` during parsing
  (`02_statement_parsers.rs`, `stage = Parser`) and emits `J08006`
  (primitive/array types standing as values) and `J08011` (`int::new`)
  during syntax analysis (`analysis/java/structure.rs`,
  `stage = Attribution`).
- `vlie-infer` emits `J08001`–`J08011`, `J08012` (warning),
  `J08013`–`J08028`, `J08034`, and `J08042`–`J08048` during body
  inference, overload selection, functional-expression checking, and
  lint post-passes.
- `vlie-analysis` emits `J08001` (`checked.rs`), `J08030`–`J08031`
  (`generics.rs`), `J08032`–`J08033` (`compatibility.rs`), and
  `J08040`–`J08041` (`string_limits.rs`).
- Each failing expression pins to the absorbing `TypeKind::Error`
  sentinel where needed so one root cause yields one diagnostic and
  sibling typing continues.
- For Java files, syntax errors do not suppress theme `08` attribution
  diagnostics during aggregation. Codes marked `stage = Flow` (`J08033`,
  `J08040`, `J08041`) mirror javac's class-file generation checks and
  are gated behind attribution errors.
- Every code has `Error` severity except `J08012` (`Warning`, javac lint
  category `lossy-conversions`, off by default).
- Every JLS 5 assignment context checks its expression against its
  target type: field and local initializers, `return` values, assignment
  right-hand sides, conditions, array indexes, array creation dimension
  expressions, switch expression results, and conditional operands
  (REQ-9776); invocation arguments are checked by overload resolution
  (theme `11`).
- Constant expressions (JLS 15.29) are folded via
  `vlie_resolve::constant` wherever constant values decide a check:
  narrowing in assignment contexts, case-label compatibility with switch
  selectors, duplicate case labels, and compound-assignment narrowing
  (REQ-9780).
- Lambda expressions and method references are checked for congruence
  with their target functional interfaces — including return types,
  parameter types, arity, and invocation-argument targets (REQ-9782);
  checked-exception compatibility for lambdas and method references
  belongs to theme `23`.

## Behaviour

### Shared typing rules

- **Operator typing**: Each Java operator is typed by one static table
  in `vlie-types`, keyed by operator and operand types after unboxing,
  returning either the result type or "not applicable" (REQ-9734). The
  table applies unary numeric promotion (JLS 5.6) to unary `+`, `-`,
  `~`, and each shift operand independently, and binary numeric
  promotion to arithmetic, bitwise, comparison, and numeric conditional
  operators. Conditional `? :` is classified from its operand types
  alone per JLS 15.25—independent of any surrounding target type, so
  `return` and local-initializer positions agree—rather than falling
  back to reference LUB (which would type mixed primitive/wrapper pairs
  like `boolean` and `Boolean` as `Object` and trigger spurious `J08001`
  mismatches): equal operand types keep that type, and two operands of
  the same wrapper class (`Boolean` and `Boolean`, `Integer` and
  `Integer`) have that wrapper type without unboxing, whether or not
  their nullability agrees (a `Boolean` narrowed non-null by `b == null`
  beside an unannotated `Boolean.FALSE`; the result is `Nullable` if
  either operand is). The results of a standalone switch expression
  follow the same rule; mixed boolean conditionals (`boolean`/`Boolean`)
  yield `boolean` (JLS 15.25.1); numeric conditionals preserve equal
  narrow types, widen `byte`+`short` to `short`, keep a narrow
  `byte`/`short`/`char` (primitive or boxed) paired with a fitting `int`
  constant (JLS 15.29), and otherwise apply binary numeric promotion
  after unboxing (JLS 15.25.2); only reference conditionals box
  primitive/literal operands and compute JLS 4.10.4 `lub` (or check each
  arm against the target in a poly assignment/invocation context, JLS
  15.25.3) (REQ-4501). Unresolved operands or type variables that may
  unbox through bounds raise no operator error; literal arithmetic
  preserves literal typing so constant expressions such as `1 + 2`
  remain narrowable.
- **String conversion**: Applies only to an operand of `+` whose other
  operand is `String` and to the right operand of `+=` on `String` (JLS
  5.4, 15.18.1, 15.26.2); any non-`void` operand converts, including
  `null` and arrays. A `void` invocation as a binary operand reports
  `J01072`.
- **Switch expression results**: A `switch` expression in an assignment
  context checks each arrow expression and `yield` value against the
  target type, reporting `J08001` at the offending result (JLS 15.28.1,
  REQ-9776).
- **Lambdas in bare calls**: A bare Java call reads argument targets
  from the innermost lexically enclosing class that declares or inherits
  a method of that name, resolving parameter types in that class's scope
  (JLS 15.12.1) so lambda arguments receive their function type and body
  checks run (REQ-9782).
- **Function types**: `walk::functional::descriptor` decides whether a
  target type is a functional interface and computes its function type
  (JLS 9.8, 9.9). Classes, enums, records, and annotation interfaces are
  not functional interfaces. An interface's declared and inherited
  abstract methods (excluding public `Object` methods and methods
  overridden by a `default`) are grouped by override-equivalent
  signature: zero signatures trigger `J08021`, multiple signatures
  trigger `J08022`, and a single signature with no return type
  substitutable for all others triggers `J08023`. Intersections are
  functional when every non-`Object` component is an interface and their
  abstract methods agree on one function type.
  `walk::functional::check_java_functional_exprs` checks every lambda
  and method reference outside an invocation against its cast or
  assignment target, skipping targets containing errors, inference
  variables, or type variables.

### J08001 TypeMismatch

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.inconvertible.types`)
- **Message**:
  `"Incompatible types: '{0}' cannot be converted to '{1}'. Convert the value, or change the declared type."`,
  where `{0}` is the found type and `{1}` is the expected type.

Fires when `check_java_assignment` (`vlie-infer/src/walk/flow.rs`)
cannot unify a value's inferred type with its target and
`is_assignable(actual, expected)` is false (REQ-4500, REQ-9776). Covers
local and field initializers, assignments, compound assignments whose
binary result cannot convert to the left-hand side (such as `i += "a"`
on an `int`), `return` values against declared return types,
array-initializer elements against component types, switch-expression
results, reference conditional operands, non-`boolean`/`Boolean`
conditions, non-`int`-promotable array indexes and array creation
dimension expressions (`check_java_index` on `Expr::ArrayNew` in
`vlie-infer/src/walk/expr.rs`), boxed switch case labels that fail
conversion (REQ-9780), and wildcard-lambda ground-target mismatches
(`functional.rs`). In-scope type variables are rigid (JLS 4.10.2), so
`return "x";` fires `J08001` in `<S> S make`. Rigidity also applies
inside invariant array type arguments: `List<T[]>` cannot be returned as
`List<String[]>`, `List<int[]>`, `List<String[][]>`, or `List<T[][]>`,
and `List<T>` cannot be returned as `List<String[]>` (SPC-0510). A
method reached through a raw type returns the erasure of its declared
return type (JLS 4.8, REQ-2347), resolving a generic method's own type
parameters under their method owner ahead of the declaring class's type
parameters so a shadowing method type parameter erases to its own bound
(JLS 6.4.1).

Assignment and return contexts leave a signature-polymorphic
invocation's declared `Object` result intact. Both
`int n = handle.invokeExact()` and `return handle.invoke()` in an `int`
method therefore report `J08001`. A direct cast supplies the erased
result type instead (`SPC-0580`).

At the declaration level, `CatchParameterTypeCheck`
(`crates/vlie-analysis/src/semantic/java/checked.rs`) also emits
`J08001` when a `catch` parameter's type is not `Throwable` or a subtype
of `Throwable` (JLS 14.20).

### J08002 LossyConversion

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.possible.loss.of.precision`)
- **Message**:
  `"Possible lossy conversion from '{0}' to '{1}'. Add an explicit '({1})' cast if the narrowing is intended."`,
  where `{0}` is the source type and `{1}` is the narrower target type.

Fires in `vlie-infer/src/walk/flow.rs` when an implicit narrowing
primitive conversion occurs without a cast: a constant expression of
type `byte`, `short`, `char`, or `int` (folded by
`vlie_resolve::constant`) is accepted when its value fits `byte`,
`short`, or `char` and reported as `J08002` otherwise; non-constant
narrowing conversions and `long`, `float`, or `double` array indexes or
array creation dimension expressions (`check_java_index`) also fire
`J08002` (REQ-4502, REQ-9780). Constant case labels on a primitive
switch selector use the same rule (JLS 14.11.1); compound-assignment
narrowing is warning `J08012` instead.

### J08003 CannotDereference

- **Severity**: Error
- **javac ref:** `compiler.err.cant.deref`
- **Message**:
  `"'{0}' cannot be dereferenced. Use a wrapper type, or a static helper."`,
  where `{0}` is the primitive type.

Fires in `vlie-infer` (`walk/call.rs`, `walk/resolve.rs`) when a
`.member` field access or method call receiver infers to a primitive
type (REQ-4503).

### J08004 ArrayRequired

- **Severity**: Error
- **javac ref:** `compiler.err.array.req.but.found`
- **Message**:
  `"Array required, but '{0}' found. Index an array type, or use an accessor method."`,
  where `{0}` is the found type.

Fires in `infer_index` (`vlie-infer/src/walk/resolve.rs`) when the
indexed expression in `a[i]` infers to a non-array type (REQ-4504).

### J08005 IncomparableTypes

- **Severity**: Error
- **javac ref:** `compiler.err.incomparable.types`
- **Message**:
  `"Incomparable types: '{0}' and '{1}' can never be equal with '=='. Use '.equals(...)', or compare compatible types."`,
  where `{0}` and `{1}` are the operand types.

Fires in `vlie-infer/src/walk/flow.rs` when `==` or `!=` compares two
reference types (neither `Error` nor `null`) with no casting conversion
in either direction, rewriting captures in type-argument positions to
their wildcards as javac's `Types.rewriteQuantifiers` does (REQ-4505,
REQ-4505).

### J08006 UnexpectedType

- **Severity**: Error
- **javac ref:** `compiler.err.cant.resolve.location`,
  `compiler.err.unexpected.type`
- **Message**:
  `"Unexpected type: '{0}' is a type, but a value is required here. Reference a static member, or use '.class'."`,
  where `{0}` is the type name.

Emitted by two stages:

- `vlie-infer` (`walk/kind_check.rs`, `check_unexpected_type`): flags a
  `Path` resolved to `ResolvedName::Type` standing in a value position
  other than a static-access receiver (`System.out`, `Math.max(..)`,
  `Type::ref`), such as `return Foo;`, `Object o = Foo;`, `g(Foo)`, or
  `arr[Foo]`, matching javac's `compiler.err.cant.resolve.location`
  (REQ-4506).
- `vlie-parser` (`analysis/java/structure.rs`, `stage = Attribution`):
  flags a primitive type or array type standing directly as an
  expression (`Object c = int;`, `String[] + 3`), reported alongside
  `J01089`, matching javac's `compiler.err.unexpected.type`.

### J08007 InconvertibleCast

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.inconvertible.types`)
- **Message**:
  `"Inconvertible types: '{0}' cannot be cast to '{1}'. Cast to a related type, or convert the value."`,
  where `{0}` is the operand type and `{1}` is the target type.

Fires in `vlie-infer/src/walk/flow.rs` when a cast has no casting
conversion between the operand and target types — no subtype relation in
either direction and no boxing/unboxing path (REQ-4507).

A `void` invocation has no value to cast. Among primitive types,
`boolean` casts only to itself and numeric types cast to one another.
Between primitive and reference types (JLS 5.5), a primitive casts to a
reference only by boxing followed by widening reference conversion
(`boxed(p) <: target`, so casting an `int` to a type variable, an array,
`String`, `Long`, or `Comparable<String>` fires `J08007`), and a
reference casts to a primitive only by unboxing a wrapper followed by
primitive widening or by casting the reference to the target wrapper
class (so casting `null`, an array, `String`, `Integer` to `byte`, or
`Number` to `boolean` fires `J08007`). Under Java 25 preview
(`java_preview`), the same primitive castability relation also checks
`instanceof`, switch case patterns, and nested record pattern components
whenever either side is primitive (`REQ-9753`). This rule also checks
the fixed return types of `VarHandle.compareAndSet` and `VarHandle.set`.

Also fires via `vlie_infer::castability` when the operand and target
have supertypes that are provably distinct parameterizations of the same
generic class (JLS 4.5, 5.5.1, REQ-4507), including disjoint enclosing
type arguments, wildcard bounds excluding the other side, type-variable
bounds resolved up the chain (`skipTypeVars`), and `final` classes cast
to unimplemented or disjointly parameterized interfaces. Captured types
on member reads through wildcard receivers (REQ-6845) are preserved so
`Cache<?, ?>`'s `Listener<CAP1, CAP2>` is compared as `Listener<?, ?>`,
while a capture against an in-scope type variable (such as
`List<? extends T>` to `List<T>`) remains an unchecked cast.

### J08008 OperatorNotApplicable

- **Severity**: Error
- **javac ref:** `compiler.err.operator.cant.be.applied`,
  `compiler.err.operator.cant.be.applied.1`
- **Message**:
  `"Operator '{0}' cannot be applied to {1}. Convert the operand, or use an operator its type has."`,
  where `{0}` is the operator and `{1}` describes the operand type(s).

Fires in `vlie-infer/src/walk/flow.rs` at the operator token when the
operator table answers "not applicable" for a unary, binary, compound
assignment, or increment/decrement operator and its operand types,
typing the expression as `TypeKind::Error` so downstream checks do not
cascade (REQ-9735). Compound assignment `E1 op= E2` checks `E1 op E2`
followed by the implicit JLS 15.26.2 narrowing cast. String
concatenation under `+=` accepts a result that can cast to the left-hand
type, including `Object` and `CharSequence`; `i += "a"` on `int` reports
`J08001`. The operators `++`/`--` require a numeric operand after
unboxing (JLS 15.14, 15.15).

### J08009 LambdaReturnNotConvertible

A lambda body's value doesn't convert to the function type's result (JLS
15.27.3) (`REQ-6758`, `REQ-6768`, `REQ-9782`).

- **Level:** Error
- **javac ref:**
  `compiler.err.prob.found.req(incompatible.ret.type.in.lambda)`
- **Message:**
  `"Bad return type in lambda expression: '{0}' cannot be converted to '{1}'. Return what the target's function type expects."`

### J08042 LambdaReturnLossyConversion

A lambda body's value converts to the function type's result only by a
narrowing that loses information (`REQ-6758`, `REQ-6768`, `REQ-9782`).

- **Level:** Error
- **javac ref:**
  `compiler.err.prob.found.req(incompatible.ret.type.in.lambda)`
- **Message:**
  `"Bad return type in lambda expression: possible lossy conversion from '{0}' to '{1}'. Cast the value, or return what the target's function type expects."`

### J08043 LambdaReturnsValueForVoid

A lambda body returns a value where its function type returns `void`
(`REQ-6758`, `REQ-6768`, `REQ-9782`).

- **Level:** Error
- **javac ref:** `compiler.err.prob.found.req(unexpected.ret.val)`
- **Message:**
  `"Bad return type in lambda expression: unexpected return value. The target's function type returns 'void'; remove the value."`

### J08044 LambdaMissingReturnValue

A lambda body gives no value where its function type returns one
(`REQ-6758`, `REQ-6768`, `REQ-9782`).

- **Level:** Error
- **javac ref:**
  `compiler.err.prob.found.req(incompatible.ret.type.in.lambda)`
- **Message:**
  `"Bad return type in lambda expression: missing return value. Return a value of the type the target's function type expects."`

### J08048 LambdaConditionalBodyForVoid

A lambda body is a conditional or `switch` expression where its function
type returns `void`, which such a poly expression can't be (`REQ-6758`,
`REQ-6768`, `REQ-9782`).

- **Level:** Error
- **javac ref:**
  `compiler.err.prob.found.req(incompatible.ret.type.in.lambda)`
- **Message:**
  `"Bad return type in lambda expression: a conditional or switch expression can't be 'void'. Use a statement expression or a block body."`

### J08010 MethodReferenceNotApplicable

A method reference whose qualifier has methods of its name, none of
which accepts the parameters of the target's function type (`REQ-5635`,
`REQ-6757`, `REQ-9782`).

- **Level:** Error
- **javac ref:** `compiler.err.prob.found.req(invalid.mref)`
- **Message:**
  `"Invalid method reference to '{0}' of '{1}': no method of the name accepts the parameters of the target's function type. Reference a method the target's function type can call."`

### J08045 MethodReferenceAmbiguous

A method reference where two methods of the name accept the target's
parameters and neither is more specific (`REQ-5635`, `REQ-6757`,
`REQ-9782`).

- **Level:** Error
- **javac ref:** `compiler.err.prob.found.req(invalid.mref)`
- **Message:**
  `"Invalid method reference to '{0}' of '{1}': two methods of the name take the target's parameters, and neither is more specific. Reference one method unambiguously."`

### J08046 BoundMethodReferenceToStatic

A bound method reference that finds a static method (`REQ-5635`,
`REQ-6757`, `REQ-9782`).

- **Level:** Error
- **javac ref:** `compiler.err.prob.found.req(invalid.mref)`
- **Message:**
  `"Invalid method reference to '{0}' of '{1}': the method is static, but the reference is bound to an instance. Qualify it with the type."`

### J08047 MethodReferenceInaccessible

A method reference to a method that is not accessible (`REQ-5635`,
`REQ-6757`, `REQ-9782`).

- **Level:** Error
- **javac ref:** `compiler.err.prob.found.req(invalid.mref)`
- **Message:**
  `"Invalid method reference to '{0}' of '{1}': the method isn't accessible here. Reference an accessible method."`

### J08011 ReferenceTypeRequired

- **Severity**: Error
- **javac ref:** `compiler.err.type.found.req`
- **Message**:
  `"Unexpected type '{0}': a reference type is required here. Use an object, or box the value."`,
  where `{0}` is the primitive type.

Emitted by two stages:

- `vlie-infer` (`walk/expr.rs`): fires at a `synchronized` lock
  expression whose inferred type is primitive, recording `reported_at`
  on the `synchronized` keyword (REQ-4508, JLS 14.19).
- `vlie-parser` (`analysis/java/structure.rs`, `stage = Attribution`):
  fires on a primitive constructor reference such as `int::new`.

### J08012 CompoundAssignmentNarrowing

- **Severity**: Warning (`lint = "lossy-conversions"`, off by default)
- **javac ref:** `compiler.warn.possible.loss.of.precision`
- **Message**:
  `"This compound assignment converts '{0}' to '{1}', which can lose precision. Cast explicitly, or widen the variable."`,
  where `{0}` is the right-operand primitive type and `{1}` is the
  left-operand primitive type.

Emitted by `vlie-infer` (`walk/lint.rs` post-pass). Fires at the right
operand of a compound assignment when its primitive type converts to the
left operand's primitive type by neither identity, widening (JLS 5.1.2),
nor constant narrowing of an `int`, `short`, `char`, or `byte` constant
that fits `byte`, `short`, or `char` (JLS 5.2, 15.26.2, REQ-4510).

### J08013 IllegalInitializerForType

- **Severity**: Error
- **javac ref:** `compiler.err.illegal.initializer.for.type`
- **Message**:
  `"An array initializer can't initialize a '{0}'. Use an array type, or give a single value."`,
  where `{0}` is the target type.

Fires in `check_java_assignment` (`vlie-infer/src/walk/flow.rs`) at a
bare array initializer `{...}` (including nested initializers) whose
resolved target type is not an array type (REQ-5402, JLS 10.6).

### J08014 ForeachNotApplicable

- **Severity**: Error
- **javac ref:** `compiler.err.foreach.not.applicable.to.type`
- **Message**:
  `"An enhanced 'for' can't iterate over '{0}', which is neither an array nor an 'Iterable'. Iterate over an array or a collection."`,
  where `{0}` is the expression's type.

Fires in `vlie-infer/src/walk/call.rs` at the iterable expression of an
enhanced `for` when its synthetic `iterator` call finds no method on a
known non-array type, replacing `J06005` (REQ-5403, JLS 14.14.2).

### J08015 ResourceNotAutoCloseable

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.try.not.applicable.to.type`)
- **Message**:
  `"A resource of a 'try' must be an 'AutoCloseable', and '{0}' isn't. Declare an 'AutoCloseable' resource, or close it in a 'finally'."`,
  where `{0}` is the resource type.

Fires in `vlie-infer/src/walk/call.rs` at a `try`-with-resources
resource when its synthetic `close` call finds no method on a known
type, replacing `J06005` (REQ-5404, JLS 14.20.3).

### J08016 DeconstructionPatternOnlyRecords

- **Severity**: Error
- **javac ref:** `compiler.err.deconstruction.pattern.only.records`
- **Message**:
  `"Only a record can be deconstructed, and '{0}' isn't one. Use a type pattern, or a record type."`,
  where `{0}` is the non-record type.

Fires in `infer_pat` (`vlie-infer/src/walk/flow.rs`) at a record
deconstruction pattern whose resolved type is a class, interface, enum,
or annotation type rather than a record (REQ-5405, JLS 14.30.1).
Unresolved types and local classes are skipped.

### J08017 DeconstructionPatternVarNotAllowed

- **Severity**: Error
- **javac ref:** `compiler.err.deconstruction.pattern.var.not.allowed`
- **Message**:
  `"A record pattern can't name its type 'var'. Name the record type."`

Fires in `infer_pat` (`vlie-infer/src/walk/flow.rs`) at a record
deconstruction pattern whose type is written `var` (REQ-5406, JLS
14.30.1).

### J08018 IncorrectNumberOfNestedPatterns

- **Severity**: Error
- **javac ref:** `compiler.err.incorrect.number.of.nested.patterns`
- **Message**:
  `"This record pattern needs one nested pattern per component ({0}), but has {1}. Match each component once."`,
  where `{0}` lists the record's component types and `{1}` is the
  provided pattern count.

Fires in `infer_pat` (`vlie-infer/src/walk/flow.rs`) at a record
deconstruction pattern whose nested pattern count differs from the
resolved record's declared component count (REQ-5407, JLS 14.30.1).

### J08019 LambdaBodyNotStatementExpression

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.stat.expr.expected`)
- **Message**:
  `"A lambda for a 'void' function type needs a statement expression as its body, such as a call or an assignment. Use a block body, or drop the value."`

Fires in `vlie-infer/src/walk/func.rs` at an expression lambda targeting
a `void` function type whose body is not a statement expression
(including a parenthesized statement expression) (REQ-5408, JLS 15.27.3,
14.8). Conditional and `switch` expression bodies against `void` report
`J08009`.

### J08020 NotAFunctionalInterface

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.not.a.functional.intf`)
- **Message**:
  `"'{0}' is no interface, so a lambda or method reference can't implement it. Target a functional interface."`,
  where `{0}` is the target type.

Fires in `vlie-infer/src/walk/functional.rs` (`report_not_functional`)
at a lambda or method reference whose target type is a class, enum,
record, or annotation interface (REQ-5464, JLS 9.8, 15.13.2, 15.27.3).

### J08021 FunctionalInterfaceWithoutAbstractMethod

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.not.a.functional.intf.1`)
- **Message**:
  `"'{0}' has no abstract method, so it is no functional interface for a lambda or method reference. Target an interface with exactly one abstract method."`,
  where `{0}` is the target interface.

Fires in `vlie-infer/src/walk/functional.rs` (`report_not_functional`)
at a lambda or method reference whose target interface declares and
inherits no abstract method (REQ-5465, JLS 9.8).

### J08022 FunctionalInterfaceWithSeveralAbstractMethods

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.not.a.functional.intf.1`)
- **Message**:
  `"'{0}' has more than one abstract method, so it is no functional interface for a lambda or method reference. Target an interface with exactly one abstract method."`,
  where `{0}` is the target interface or intersection.

Fires in `vlie-infer/src/walk/functional.rs` (`report_not_functional`)
at a lambda or method reference whose target interface or intersection
has abstract methods of more than one signature (REQ-5466, JLS 9.8).

### J08023 IncompatibleFunctionDescriptors

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.incompatible.descs.in.functional.intf`)
- **Message**:
  `"The abstract methods '{0}' inherits have one signature but incompatible return types, so it has no function type. Override the method in '{0}' with one return type."`,
  where `{0}` is the target interface or intersection.

Fires in `vlie-infer/src/walk/functional.rs` (`report_not_functional`)
at a lambda or method reference whose target inherits
override-equivalent abstract methods with no return type substitutable
for every other's (REQ-5467, JLS 9.9).

### J08024 GenericLambdaTarget

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.invalid.generic.lambda.target`)
- **Message**:
  `"The method of '{0}' is generic, which a lambda can't implement. Use a method reference, or make the method non-generic."`,
  where `{0}` is the target functional interface.

Fires in `vlie-infer/src/walk/functional.rs` (`check_lambda`) at a
lambda whose target functional interface's single abstract method
declares type parameters (REQ-5468, JLS 15.27.3).

### J08025 IntersectionTargetComponentNotInterface

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.bad.intersection.target.for.functional.expr`)
- **Message**:
  `"A lambda or method reference cast to an intersection needs every component to be an interface, and '{0}' isn't one. Remove it from the cast."`,
  where `{0}` is the non-interface component.

Fires in `vlie-infer/src/walk/functional.rs` (`report_not_functional`)
at a lambda or method reference cast to an intersection containing a
non-interface component other than `Object` (REQ-5469, JLS 9.9, 15.16).

### J08026 LambdaParameterTypesMismatch

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.incompatible.arg.types.in.lambda`)
- **Message**:
  `"The parameters of this lambda don't match those of '{0}''s function type. Declare one parameter per parameter of the method, of its type."`,
  where `{0}` is the target functional interface.

Fires in `vlie-infer` (`walk/functional.rs` and `walk/overload.rs`) at a
lambda whose parameter count or explicit (non-`var`) parameter types
differ from its target function type, compared by mutual subtyping
(REQ-5470, JLS 15.27.3). Dimensions after a Java lambda parameter's name
are part of its declared array type (JLS 10.2), so `int x[]` matches
`int[]`. Also fires during overload selection when a lambda argument's
arity mismatches the function type of the sole candidate taking the
call's argument count (REQ-5683, `SPC-1240`).

### J08027 MethodReferenceReturnIncompatible

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.incompatible.ret.type.in.mref`)
- **Message**:
  `"Bad return type in method reference: '{0}' cannot be converted to '{1}'. Reference a method returning what the target's function type expects."`,
  where `{0}` is the referenced method's return type and `{1}` is the
  function type's return type.

Fires in `vlie-infer/src/walk/functional.rs` at an exact method
reference (qualifier declaring a single method of that name) targeting a
non-`void` function type when the referenced method returns `void` or a
concrete type not convertible to the target result in an assignment
context (REQ-5471, JLS 15.13.2).

### J08028 NoFunctionalInterfaceInstance

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.no.suitable.functional.intf.inst`)
- **Message**:
  `"No parameterization of '{0}' takes this lambda's parameter types within its type parameters' bounds. Declare parameter types within the bounds."`,
  where `{0}` is the wildcard-parameterized target interface.

Fires in `vlie-infer/src/walk/functional.rs` (`check_lambda`) when JLS
18.5.3 inference for an explicitly typed lambda against a
wildcard-parameterized functional interface infers a type argument
outside its type parameter's bounds or conflicts with a fixed parameter
type (REQ-5472).

### J08029 BadForEachVariable

- **Severity**: Error (`stage = Parser`)
- **javac ref:** `compiler.err.bad.initializer`
- **Message**:
  `"An enhanced 'for' declares its variable with a type, and this one has none. Write its type, or 'var', before the name."`

Emitted by the Java parser
(`vlie-parser/src/parser/java/statements/02_statement_parsers.rs`).
Fires at a bare variable name with no preceding type before `:` in an
enhanced `for` header (REQ-5473, JLS 14.14.2).

### J08030 PrimitiveTypeArgument

- **Severity**: Error
- **javac ref:** `compiler.err.type.found.req`
- **Message**:
  `"A type argument must be a reference type, and '{0}' is primitive. Use its box, such as 'Integer' for 'int'."`,
  where `{0}` is the primitive type.

Emitted by `vlie-analysis` (`semantic/java/generics.rs`). Fires at a
primitive type written as a type argument or a wildcard bound (REQ-5474,
JLS 4.5.1).

### J08031 TypeVariableWithTypeArguments

- **Severity**: Error
- **javac ref:** `compiler.err.type.found.req`
- **Message**:
  `"'{0}' is a type variable, which takes no type arguments. Remove them."`,
  where `{0}` is the type variable name.

Emitted by `vlie-analysis` (`semantic/java/generics.rs`). Fires at a
type reference naming an in-scope type variable by simple name with type
arguments (REQ-5475, JLS 4.5).

### J08032 VariableRequired

- **Severity**: Error
- **javac ref:** `compiler.err.unexpected.type`
- **Message**:
  `"A variable is required here, but this is a value. Assign to a variable, a field or an array element."`

Emitted by `vlie-analysis` (`semantic/java/compatibility.rs`). Fires on
an assignment, compound assignment, increment, or decrement whose
operand (unwrapping parentheses) is a non-variable expression: a
literal, invocation, operator result, object or array creation, cast,
`instanceof`, class literal, or `switch` expression (REQ-5476, JLS
15.26, 15.14.2, 15.15.1).

### J08033 TooManyArrayDimensions

- **Severity**: Error (`stage = Flow`)
- **javac ref:** `compiler.err.limit.dimensions`
- **Message**:
  `"This array type has more than 255 dimensions, which a class file can't describe. Use fewer dimensions."`

Emitted by `vlie-analysis` (`semantic/java/compatibility.rs`). Fires on
a field, local variable, parameter, or array creation whose array type
exceeds 255 dimensions, counting brackets after a declarator name and
varargs `...` (REQ-5477, JVMS 4.3.2). Carries `stage = Flow` because
javac reports it during bytecode generation only when attribution
succeeds.

### J08034 MethodReferenceArityMismatch

- **Severity**: Error
- **javac ref:** `compiler.err.prob.found.req` (fragment
  `compiler.misc.incompatible.arg.types.in.mref`)
- **Message**:
  `"No method '{0}' takes the {1} parameter(s) of the function type this reference is passed as. Reference a method of that many parameters, or pass a lambda."`,
  where `{0}` is the method name and `{1}` is the function type's
  parameter count.

Fires in `vlie-infer/src/walk/overload.rs` at an inexact method
reference passed to an invocation with one applicable-arity candidate
when none of the qualifier's methods (none varargs) matches the
candidate function type's parameter count, counting an unbound receiver
(REQ-5634, JLS 15.12.2.1). Multiple candidates ruled out report
`J11002`.

### J08040 ConstantStringTooLong

- **Severity**: Error (`stage = Flow`)
- **javac ref:** `compiler.err.limit.string`
- **Message**:
  `"This constant string is 65,535 characters or longer, which a class file can't hold. Split it, or read it from a resource."`

Emitted by `vlie-analysis` (`semantic/java/string_limits.rs`). Inspects
the outermost folded constant string expressions a class writes to its
constant pool (`Gen.checkStringConstant`, REQ-6806) and reports the
first string of 65,535 or more UTF-16 code units per class, anonymous
class, or enum constant body (JVMS 4.4.7). Checks constant `static`
field values, then methods/constructors and instance initializers
(ordered by source position), then `static` initializers. Carries
`stage = Flow` because javac emits it during bytecode generation only
when no earlier error exists.

### J08041 ConstantStringEncodingTooLong

- **Severity**: Error (`stage = Flow`)
- **javac ref:** `compiler.err.limit.string.overflow`
- **Message**:
  `"A constant string starting '{0}' takes more than 65,535 bytes in the class file. Split it, or read it from a resource."`,
  where `{0}` is the string's first 20 characters.

Emitted by `vlie-analysis` (`semantic/java/string_limits.rs`). Fires at
the class header when a class has no `J08040` but holds a constant
string whose modified UTF-8 encoding exceeds 65,535 bytes
(`ClassWriter.StringOverflow`, REQ-6807, JVMS 4.4.7). Carries
`stage = Flow`.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                          | What the fixture shows                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| -------- | ------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J08004` | `array-switch-index`                                               | near miss: A standalone switch with reference array results joins the component types and produces an array that supports indexing.                                                                                                                                                                                                                                                                                                                                                                             |
| `J08009` | `poly-switch-lambda`                                               | near miss: The function result target reaches generic calls in switch result expressions, including a switch inside a nested lambda.                                                                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `import-beside-inaccessible-inherited-member-type`                 | near miss: a class of package `app` extends `lib.Base`, whose package-private member class `Entry` it doesn't inherit (JLS 8.5), so its `Entry` is the imported `java.util.Map.Entry`, in a field and in a parameter a call passes a `Map.entry` to                                                                                                                                                                                                                                                             |
| `J08001` | `overriding-default-reached-on-a-longer-path`                      | near miss: a bare `ancestors()` in a class that reaches `Node` through an interface in two steps and `GenericNode`, whose `ancestors()` overrides `Node`'s, in four; the call is `GenericNode`'s (JLS 8.4.8, 9.4.1)                                                                                                                                                                                                                                                                                             |
| `J08001` | `anonymous-subclass-reads-enclosing-field`                         | near miss: an anonymous subclass of a nested class assigns `1` to `separator` and passes it to `helper`, which name the enclosing class's `int` field and method, because the nested class's private `String separator` and `helper(String)` are no members of the subclass (JLS 8.2)                                                                                                                                                                                                                           |
| `J08001` | `local-initializer`                                                | a local variable's initializer has a type its declared type can't take                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `in-static-initializer`                                            | an assignment of a `String` to an `int` field inside a static initializer block                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J08001` | `in-instance-initializer`                                          | the same assignment inside an instance initializer block                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `enum-constant-body-method`                                        | a mismatch in a method of an enum constant's class body                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `bare-enum-constant`                                               | an enum constant named by its simple name, in a constant's class body, a method or a nested class of its enum, initializes an `int`, a `String` or an `Integer`: the constant has its enum's type (JLS 8.9.3); near miss: the same names initialize the enum, `Enum<Color>` and `Comparable<Color>` and receive calls                                                                                                                                                                                           |
| `J08001` | `local-class-own-method-call`                                      | a local and an anonymous class's own methods, called by their simple names and through `this`, initialize `int` locals with a `String` and a `List<String>`                                                                                                                                                                                                                                                                                                                                                     |
| `J08001` | `local-class-own-method-call-types`                                | near miss: a local class's own methods return types named by its own, the declaring method's and the enclosing class's type parameters, and a generic one infers its own, each initializing a variable of that type                                                                                                                                                                                                                                                                                             |
| `J08001` | `member-type-shadows-body-local-class`                             | near miss: inside a local class `Box`, `int count = new Item().name` reads `Box.Item`'s `int`, which shadows the local class `Item` of the body around `Box`                                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `anonymous-class-of-enclosing-local-class`                         | near miss: a method of a local class `Task` returns `new Task() {}`, an anonymous class extending the local class its own name is in scope in                                                                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `anonymous-class-own-field`                                        | an anonymous class's `String`, `List<String>` and `List<String> grid[]` fields, read by their simple names in its method and in a method of an anonymous class created there, initialize `int` locals (REQ-5721)                                                                                                                                                                                                                                                                                                |
| `J08001` | `qualified-anonymous-class-supertype`                              | in `outer.new Inner() {}` with an `Outer<String> outer`, `this` initializes an `Outer<Integer>.Inner` and the inherited `T` field an `Integer`; near miss: `this` initializes an `Outer<String>.Inner` and a raw `Outer.Inner`, and the field a `String` (REQ-5723)                                                                                                                                                                                                                                             |
| `J08001` | `anonymous-class-own-field-types`                                  | near miss: the same fields initialize variables of their declared types, and their members are read in the inner anonymous class                                                                                                                                                                                                                                                                                                                                                                                |
| `J08001` | `lambda-argument-of-overloaded-call`                               | mismatches in the bodies of lambdas passed to variable-arity, overloaded and both methods and constructors, which get no target until the member is selected                                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `lambda-argument-of-overloaded-call-types`                         | near miss: lambdas passed to overloaded and variable-arity JDK and local methods and constructors, a diamond's included, use the selected function type's parameter types                                                                                                                                                                                                                                                                                                                                       |
| `J08001` | `var-lambda-parameter`                                             | `var` lambda parameters, implicitly typed from the target, used where their types don't fit; near miss: the same parameters used where they fit (REQ-5709)                                                                                                                                                                                                                                                                                                                                                      |
| `J08001` | `for-each-dims-after-name`                                         | `for (String name[] : names)` and `for (String name @Mark [] : names)` over a `List<String>`, whose variables are `String[]` (REQ-5712)                                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `diamond-infers-from-selected-constructor`                         | near miss: diamonds of a class with `(T...)`, `(CountDownLatch, CountDownLatch, T...)` and `(T, int)` constructors initialize `TestObservable<String>` locals, each inferring `T` from the constructor JLS 15.12.2 selects: the first phase's `(T, int)` for `("hello", Integer.MAX_VALUE)` and the more specific variable-arity one for two latches                                                                                                                                                            |
| `J08001` | `anonymous-generic-method-type-parameter`                          | in a generic method of an anonymous class and of an enum constant's class body, inside a class with a type parameter of the same name, a `String` or `Integer` local doesn't take the method's own type parameter, and a local typed by that parameter, never the class's of its name, reports nothing                                                                                                                                                                                                          |
| `J08001` | `in-anonymous-class-of-field-initializer`                          | the same mismatch in a method of an anonymous class created in a field initializer                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `in-anonymous-class-field-initializer`                             | a field initializer of an anonymous class created in a method has a type its field's type can't take                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `in-anonymous-class-initializer-block`                             | a local initializer in an initializer block of an anonymous class has a type the local's type can't take                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `in-local-class-field-initializer`                                 | a field initializer of a local class has a type its field's type can't take                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08001` | `in-class-nested-in-an-anonymous-class-method`                     | a field initializer of an anonymous class created in a method of another anonymous class has a type its field's type can't take                                                                                                                                                                                                                                                                                                                                                                                 |
| `J08001` | `error-not-suppressible`                                           | `@SuppressWarnings("J08001")` leaves the error in place                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `boxed-constant`                                                   | near miss: an `int` constant that fits narrows and boxes to `Byte`, `Short` or `Character`                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08001` | `pattern-binding-of-member-type`                                   | an `instanceof` pattern variable of a member class named by its simple name, assigned to `Integer` in the enclosing class, after a negated test and in a sibling nested class, and its `int` field assigned to `String` (REQ-5735)                                                                                                                                                                                                                                                                              |
| `J08001` | `nested-call-takes-diamond-target`                                 | near miss: guava's `new MapMakerInternalMap<>(builder, Helper.instance())`, a generic call whose type parameters only the diamond's target bounds, solved with the diamond (JLS 18.5.2, REQ-5732)                                                                                                                                                                                                                                                                                                               |
| `J08001` | `nested-call-variable-met-with-itself`                             | near miss: micronaut's `Optional.map(p -> ....collect(Collectors.toMap(Entry::getKey, Entry::getValue))).orElse(emptyMap())` as a `Map<String, String>`: `collect`'s two parameterizations of `R` meet `toMap`'s `U` with itself, which bounds nothing (JLS 18.2.2)                                                                                                                                                                                                                                             |
| `J08001` | `block-lambda-results-meet-at-their-lub`                           | near miss: a block lambda passed to `map` returning a `Registrar` and `null`, or two subclasses, over a raw and a parameterized stream element: its return type is their least upper bound, not `void` (REQ-5736)                                                                                                                                                                                                                                                                                               |
| `J08001` | `generic-method-reference-of-captured-argument`                    | near miss: `map(ServiceLoader::load)` over `Class<?>` and `Class<? extends Number>` elements collected to a `List<ServiceLoader<?>>` and a `List<ServiceLoader<? extends Number>>` (REQ-5737)                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `reference-search-reads-a-type-variable-input`                     | near miss: `zip(right.fmap(Fn2.fn2(Objects::equals))).orElse(true)` as a `boolean` over a `Maybe<S>`, captures of `?` (an intersection bound's included) and a bounded or intersection `T`: the inexact reference's second search runs only for a first parameter whose bounds reach `Objects`, so `zip`'s `B` is `Boolean`; `Box::same`, whose static method takes a `String`, finds the instance `same(Object)` for a `T extends Box` and a `? extends Box` capture (JLS 15.13.1, 4.10.2)                     |
| `J08001` | `method-variable-bounded-by-class-variable`                        | near miss: `return self();` and `T result = self();` in a `<T extends B> T` method of a `Builder<B extends Builder<B>>` whose `self()` is `<T extends B> T`: the glb of `T` and `B` is `T` (REQ-5740)                                                                                                                                                                                                                                                                                                           |
| `J08001` | `nested-call-with-unknown-argument-stays-apart`                    | near miss: `Stream.concat(a.stream().flatMap(n -> { ... return Stream.of(); ... return process(n); }), ...).toList()` as a `List<Processed>`: a nested call whose own argument Vlie can't type keeps out of the joint solve                                                                                                                                                                                                                                                                                     |
| `J08001` | `class-file-generic-call-takes-target`                             | near miss: `Stream.collect`, a generic method read from a class file, returned or assigned as a `List<CharSequence>`, `List<Base>` or `Set<Base>` with `Collectors.toList()`, `Collectors.toSet()` or a source collector as its argument, whose type parameter the call's target decides                                                                                                                                                                                                                        |
| `J08001` | `c-style-array-declarator`                                         | near miss: fields declared `int cstyle[]`, `int[] mixed[]`, `int deep[][][]`, `String names[] = {"a"}` and `int plain, extra[]`, a parameter `String args[]` and a method `int sizes()[]`, each initialized, indexed or returned as the array its dimensions after the name make it (JLS 8.3, 8.4)                                                                                                                                                                                                              |
| `J08001` | `method-type-variable-shadows-class`                               | near miss: locals, an array local, a for-each variable and a return typed `Item` in `<Item>` methods beside a top-level class `Item` and a member class `Entry`, which the method's type variable shadows, and a local class `Item` that shadows the type variable in turn (JLS 6.4.1)                                                                                                                                                                                                                          |
| `J08001` | `class-type-variable-shadows-class`                                | near miss: locals typed `Item`, `List` and `Entry` in classes `Box<Item>`, `Pair<List>` and `Sub<Entry>`, from a constructor, a method, an inner class and an anonymous class, beside a package class `Item`, an imported `List` and an inherited member class `Entry`, which the class's type variable shadows, and a member class `Entry` declared in `Own<Entry>` that shadows the type variable in turn (JLS 6.4.1, javac's `Resolve.findType`)                                                             |
| `J08001` | `primitive-conditional`                                            | near miss: a numeric and a boolean conditional take their JLS 15.25 primitive types                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08001` | `c-style-array-declarators`                                        | near miss: each declarator of `T a[], b[][];` takes the shared type plus its own `[]`                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `diamond-argument-joins-enclosing-call`                            | a `List<Call>` and a `List<El>` from `getElements(new TypeFilter<>(Call.class))`, the diamond's `T` solved with `getElements`'s `E`, assigned to a `String` (`REQ-5742`)                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `diamond-argument-joins-enclosing-call-types`                      | near miss: the same calls' elements used as `Call` and `El`, and a diamond argument of a diamond (REQ-5742)                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08001` | `conditional-operand-joins-enclosing-call`                         | `unbox(flag ? new Box<>() : make())` and `unbox(flag ? new Box<>() : new Box<>())`, each operand solved with `unbox`'s `E`, a `Number` assigned to a `String` (REQ-5743)                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `conditional-operand-joins-enclosing-call-types`                   | near miss: the same calls as a `Number` and an `Integer`, and `id(flag ? emptyList() : new ArrayList<>())` as a `List<String>` (REQ-5743)                                                                                                                                                                                                                                                                                                                                                                       |
| `J08001` | `lambda-result-call-joins-enclosing-call`                          | `flatMap` over a block lambda returning `Flow.error(e)` and `send(s)`, and over a conditional of the two, a `Flow<Resp>` assigned to a `String` (REQ-5744)                                                                                                                                                                                                                                                                                                                                                      |
| `J08001` | `lambda-result-call-joins-enclosing-call-types`                    | near miss: the same chain continued with the response's members, and lambdas returning `null` beside a generic call (REQ-5744)                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08001` | `constructor-reference-result-bounds-call`                         | `mapToObj(Timer::new)` collected, `map(Box::new)` and `apply(StringBuilder::new)`, each typed by the class the constructor creates, assigned to a `String` (REQ-5745)                                                                                                                                                                                                                                                                                                                                           |
| `J08009` | `void-expression-body-gives-its-call-no-target`                    | near miss: a generic `invoke` as the expression body of a `Consumer` lambda, assigned and cast, takes no bound from `void`, so its inner lambdas' `return null;`, `"x"` and `return key.length();` are values (REQ-5746)                                                                                                                                                                                                                                                                                        |
| `J08001` | `class-file-field-of-class-type-variable`                          | `this.dataModel.getElementAt(0)` and `dataModel.getElementAt(0)` in a `JComboBox<String>` subclass, a `String`, assigned to an `Integer` (REQ-5750)                                                                                                                                                                                                                                                                                                                                                             |
| `J08001` | `nested-call-of-class-file-varargs-overload`                       | near miss: generic calls passed beside `List.of`, `Set.of` and `String.join`'s variable-arity and fixed-arity overloads, and beside a class file's variable-arity `concat` declared after a fixed-arity sibling, take the selected method's types (REQ-5756)                                                                                                                                                                                                                                                    |
| `J08001` | `standalone-switch-of-captured-results`                            | `var` locals initialized by switch expressions whose results are two `List<? extends Expr>` captures, or one and a `List<Expr>`, a `List<capture of ? extends Expr>`, assigned to an `Integer` (REQ-5755)                                                                                                                                                                                                                                                                                                       |
| `J08001` | `class-file-field-of-class-type-variable-types`                    | near miss: the same reads as `String`s, and `length()` called on one (REQ-5750)                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J08001` | `constructor-reference-result-bounds-call-types`                   | near miss: the same references as their types, and raw `ArrayList::new` and `TreeMap::new` suppliers the target decides (REQ-5745)                                                                                                                                                                                                                                                                                                                                                                              |
| `J08002` | `wider-literal-to-narrower-type`                                   | a `long`, `float` or `double` literal initializes a narrower type, while a literal of the same or a narrower type initializes without error                                                                                                                                                                                                                                                                                                                                                                     |
| `J08002` | `integral-narrowing`                                               | a non-constant `int` or `long` initializes a narrower integral type                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08002` | `floating-narrowing`                                               | a non-constant `double` initializes a `float`                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08002` | `constant-out-of-range`                                            | an `int` constant outside `byte`'s range initializes a `byte`                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08002` | `constant-in-range`                                                | near miss: `int` constants within the target's range initialize `byte`, `char` and `short`                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08002` | `promoted-operand`                                                 | `b + b`, `-s`, `~c`, `b << 1` and `b & b` initialize their narrow operand types, each an `int`                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08002` | `constant-expression-out-of-range`                                 | the constant `100 + 100` initializes a `byte`                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08002` | `constant-variable-in-range`                                       | near miss: a `final` `int` constant and `'a' + 1` that fit initialize `byte` and `char`                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `compound-string-to-number`                                        | `i += "a"` on an `int` gives a `String` the target can't take                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `field-initializer`                                                | a field's initializer has a type the field's type can't take                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `return-value`                                                     | a `return` value has a type the method's return type can't take                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J08001` | `signature-polymorphic-assignment`                                 | assigning the Object result of `invokeExact` directly to an `int`                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `signature-polymorphic-return`                                     | returning the Object result of `invoke` directly from an `int` method                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `platform-class-over-foreign-stub`                                 | near miss: a `MethodHandle` local, in a module that depends on another module's source `java.lang.invoke.MethodHandle`, takes the platform handle `findVirtual` returns                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `assignment`                                                       | `x = e` with an `e` the variable's type can't take                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `array-initializer-element`                                        | an array initializer's element has a type the component type can't take                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `return-to-rigid-type-variable`                                    | `return "x";` in `<S> S make()`, a `String` being no `S` (JLS 4.10.2)                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `rigid-array-arguments`                                            | returning `List<T[]>` as `List<String[]>`, `List<int[]>`, `List<String[][]>`, or `List<T[][]>`, and `List<T>` as `List<String[]>` with `T` rigid; returning the same array argument type is accepted (JLS 4.10.2, SPC-0510)                                                                                                                                                                                                                                                                                     |
| `J08001` | `conditional-operand`                                              | a reference conditional's operand that the target can't take, reported at the operand                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `non-boolean-condition`                                            | an `int` or a `String` as the condition of a `while`, an `if` and a `?:`                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `non-integral-array-index`                                         | a `String` array index                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `assignment-contexts-compatible`                                   | near miss: a constant narrowing, widening, boxing, a numeric and a reference conditional, a `Boolean` condition and `byte`, `char` and `Integer` indexes                                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `list-as-sequenced-collection`                                     | Java 21 accepts a `List<T>` return value for `SequencedCollection<T>` because its platform hierarchy preserves the element type.                                                                                                                                                                                                                                                                                                                                                                                |
| `J08001` | `lub-is-an-intersection`                                           | near miss: `List.of(1, "a")`'s element and `c ? 1 : "b"` are `Serializable` and `Comparable`, their lub an intersection                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `lub-of-three-classes-through-an-intersection`                     | near miss: `List.of(field, constant, parameter)` of three records whose shared supertypes are `Record` and `Expression` is an `Expression` list, the lub of the first two being an intersection whose components carry the supertypes into the lub with the third (JLS 4.10.4)                                                                                                                                                                                                                                  |
| `J08001` | `assigned-poly-takes-the-variable-type`                            | near miss: a generic call and a diamond assigned to a field and a local infer against the variable's type, as an initializer does                                                                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `inner-class-enclosing-argument`                                   | a member of `Outer<String>.Inner<Integer>` typed by `Outer`'s `T` is a `String`, and one typed by `Inner`'s `U` an `Integer`                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `inner-class-of-parameterized-outer`                               | near miss: a field, a parameter and a qualified creation of `Outer<String>.Inner<Integer>` type each member by the class that declares its parameter                                                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `qualified-member-class-of-parameterized-outer`                    | near miss: a `T` field and a `T` method of `Mid.In`, named `Mid.In` in `Out<T>`'s body and in a sibling inner class, read into a `T`, and read through `Out<String>` into a `String`, because the name is `Out<T>.Mid.In`                                                                                                                                                                                                                                                                                       |
| `J08001` | `subclass-qualified-member-class`                                  | near miss: `Mid.In`'s `T` field read through `Sub.Mid.In` into a `String`, with `Sub extends Out<String>`, through `Wrap<String>.Mid.In` into a `List<String>`, with `Wrap<A> extends Out<List<A>>`, and through `Swap<Integer, String>.Mid.In` into a `String`, with `Swap<A, B> extends Out<B>`, because the qualifier names the supertype `Out` it inherits the member class from                                                                                                                            |
| `J08001` | `qualified-inner-supertype`                                        | near miss: the `T` and `List<T>` fields of `Out<T>.A`, inherited by `Sub extends Out<Long>.A` and `Gen<X> extends Out<List<X>>.A`, read bare, through `this` and through a `Sub` and a `Gen<String>`, because the clause's qualifier gives `A` its enclosing type                                                                                                                                                                                                                                               |
| `J08001` | `local-class-body-member-class-argument`                           | an unqualified `In` in the body of a local class and of an anonymous class, each extending `Out<String>`, and in the body of a member class of such a local class, has a `String` field, which an `Integer` can't take, and in the body of a local `Loc<X> extends Out<X>` an `X` field, which a `String` can't take, the message naming `X`                                                                                                                                                                    |
| `J08001` | `local-class-method-type-variable`                                 | a local `Loc extends Out<B>` declared in `<B> void k()` gives `Out<T>`'s `T` the method's `B`, so the `T` field read through an unqualified `In` in `Loc`'s body and through `Loc.In`, and `get()` called on a `new Loc()`, are a `B`, which a `String` can't take, and a `Loc` is an `Out<B>`, which an `Out<String>` can't take; near miss: the same reads into a `B` and a `Loc` into an `Out<B>`                                                                                                            |
| `J08001` | `inner-class-enclosing-type-mismatch`                              | an `Outer<String>.Inner<Integer>` assigned to an `Outer<Object>.Inner<Integer>`, whose enclosing types differ                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `inner-class-supertype-enclosing-argument`                         | an inner class's supertype read through its enclosing type: an `Outer<String>.Sub` is no `Outer<Object>.Inner`, and an `Inner<T>` supertype's `T` a `String`                                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `anonymous-class-method-type-params`                               | near miss: an anonymous class's method in a static and an instance generic method returns and takes the declaring method's and the class's type parameters                                                                                                                                                                                                                                                                                                                                                      |
| `J08001` | `local-class-signature-names-method-type-parameter`                | near miss: beside a class `p.T`, a use of a local or anonymous class's method, generic method, field and parameter whose signature names the declaring method's type parameter `T`, which shadows the class (JLS 6.4.1)                                                                                                                                                                                                                                                                                         |
| `J08001` | `diamond-anonymous-super-member`                                   | near miss: `super.stream().onClose(..)` in an anonymous `new ArrayList<>(..) {..}`, whose diamond infers the supertype's arguments, so nothing reached through `super` is erased                                                                                                                                                                                                                                                                                                                                |
| `J08001` | `inner-class-supertypes-and-lub`                                   | near miss: inner class supertypes and the lub of two inner class types keep the enclosing type's arguments, `? extends` their lub where they differ                                                                                                                                                                                                                                                                                                                                                             |
| `J08001` | `inner-class-clause-argument`                                      | a supertype clause's argument naming an inner class by its simple name takes the enclosing type the clause's class gives it, so an element of `Outer<String>.Mid extends ArrayList<Inner>`, or of `Sub.Local` with `Sub extends Outer<String>`, is an `Outer<String>.Inner` and no `Outer<Integer>.Inner`; the near miss assigns it to `Outer<String>.Inner`                                                                                                                                                    |
| `J08043` | `value-returned-to-void-target`                                    | a block lambda for a `Runnable` or Java `Consumer` returns a value                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08043` | `kotlin-unit-callback`                                             | near miss: a Java block lambda returning `kotlin.Unit.INSTANCE` for a Kotlin receiver function type `Bundle.() -> Unit`, whose JVM signature is `Function1<Bundle, Unit>`, alongside a real void-returning `Consumer<Bundle>`                                                                                                                                                                                                                                                                                   |
| `J08042` | `lossy-conversion`                                                 | an expression and a block lambda return a `long` for an `IntSupplier`                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08044` | `no-value-returned-to-value-target`                                | a block lambda for a `Supplier<Integer>` returns no value                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J08044` | `kotlin-unit-callback`                                             | an empty Java block lambda for a Kotlin receiver function type `Bundle.() -> Unit`, whose JVM signature `Function1<Bundle, Unit>` requires a return value                                                                                                                                                                                                                                                                                                                                                       |
| `J08019` | `non-statement-body-for-void-target`                               | an expression lambda for a `Runnable` whose body is no statement expression                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08019` | `kotlin-unit-callback`                                             | near miss: a Java expression lambda returning `kotlin.Unit.INSTANCE` for a Kotlin receiver function type `Bundle.() -> Unit`, whose JVM signature is `Function1<Bundle, Unit>`                                                                                                                                                                                                                                                                                                                                  |
| `J08009` | `void-body-for-value-target`                                       | an expression lambda for a `Supplier<Integer>` whose body is a `void` call                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08009` | `congruent-lambdas`                                                | near miss: statement, assignment and empty bodies for `Runnable`, value bodies for `Supplier`, and method references by arity, varargs, unbound and bound                                                                                                                                                                                                                                                                                                                                                       |
| `J08010` | `exact-reference-argument-arity`                                   | an exact reference to a two-parameter method passed for a one-parameter function type to a generic and to a plain lone candidate                                                                                                                                                                                                                                                                                                                                                                                |
| `J08034` | `inexact-reference-arity`                                          | an inexact reference to two two-parameter overloads passed for a one-parameter function type to a generic and to a plain lone candidate                                                                                                                                                                                                                                                                                                                                                                         |
| `J08034` | `reference-fits-a-candidate`                                       | near miss: inexact, unbound, constructor and variable-arity references whose methods take the function type's parameters, and array constructor references to arrays of parameterized classes, `Class<?>[]::new` (REQ-5647)                                                                                                                                                                                                                                                                                     |
| `J08034` | `local-class-constructor-ref`                                      | near miss: `map(Wrapper::new)` names the constructor of a local class declared in the method                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08010` | `wrong-arity-method-reference`                                     | a reference to a one-parameter method for a two-parameter `BiFunction`                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08010` | `constructor-argument-inherits-no-target`                          | near miss: a method reference passed to a constructor whose creation is itself an argument meets the constructor's parameter, never the creation's target, and an abstract class is never a functional interface (JLS 15.9.3, 9.8)                                                                                                                                                                                                                                                                              |
| `J08010` | `inherited-overload-takes-the-reference`                           | near miss: a class declaring only a `BiFunction` overload still has the inherited `Function` one among its members (JLS 15.12.2.1), so `Pair::second` gets no target from the class's own overload                                                                                                                                                                                                                                                                                                              |
| `J08010` | `method-reference-arity-selects-the-overload`                      | near miss: `Bar::of` with one parameter makes only the `Function` constructor overload potentially applicable, never the `BiFunction` one (JLS 15.12.2.1)                                                                                                                                                                                                                                                                                                                                                       |
| `J08001` | `instanceof-leaves-the-subject-its-declared-type`                  | near miss: `t = ...` after `t instanceof E e` is checked against `t`'s declared type, because Java narrows only the pattern variable (JLS 15.20.2)                                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `array-type-argument-of-a-supertype`                               | near miss: a member inherited through `extends Builder<boolean[]>` returns `boolean[]`                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `value-returning-function-type-is-more-specific-than-void`         | near miss: an explicitly typed lambda takes the overload whose functional interface returns a value over the one returning `void` (JLS 15.12.2.5)                                                                                                                                                                                                                                                                                                                                                               |
| `J08002` | `long-array-index`                                                 | a `long` array index                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `unbounded-wildcard-outside-a-bounded-wildcard`                    | a `List<?>` assigned to an `Iterable<? extends Iterable<?>>`, whose `?` captures to a variable bounded by `Object`, no `Iterable` (JLS 4.5.1)                                                                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `get-class-takes-the-receiver-erasure`                             | `getClass()` is a `Class<? extends` the erasure of its receiver's type, or of the enclosing class when unqualified `>` (JLS 4.3.2), so a `RuntimeException`'s is no `Class<? extends String>`                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `get-class-type-variable-erases-to-its-bound`                      | `t.getClass()` for `<T extends EventListener>` is a `Class<? extends EventListener>` and a captured `? extends Runnable` receiver's a `Class<? extends Runnable>`, because a type variable, a capture and an intersection erase to their leftmost bound (JLS 4.3.2, 4.6), so neither is a `Class<? extends String>`                                                                                                                                                                                             |
| `J08001` | `generic-method-reference-joins-enclosing-call`                    | near miss: `return merge(name, Metadata::valuesByName)` for `<T extends Annotation> List<Value<T>> valuesByName(String)` and `<T, V> List<Value<T>> merge(V, BiFunction<Metadata, V, List<Value<T>>>)` takes the caller's `T`, because an inexact reference to a generic method whose return type names its own type parameters joins the enclosing inference (JLS 18.2.1, 18.5.2.1; `REQ-5821`)                                                                                                                |
| `J08001` | `method-reference-explicit-type-arguments`                         | near miss: `map(Registered::<T>getInstance)` for `<T extends Decoder> T getInstance()` is a `Stream<T>`, because type arguments written after the `::` instantiate the method's type parameters (JLS 15.13.1; `REQ-5820`)                                                                                                                                                                                                                                                                                       |
| `J08001` | `callback-output-waits-for-the-callback`                           | near miss: `until(ref::get, nullValue())` for `<T> T until(Callable<T>, Matcher<? super T>)` and an `AtomicReference<Context> ref` is a `Context`: an output of a callback bounded above alone waits for it (JLS 18.5.2.2; REQ-5822)                                                                                                                                                                                                                                                                            |
| `J08009` | `results-widen-a-plain-argument-bound`                             | near miss: `until(() -> { ...; return false; ...; return name; }, is("/bar"))` checks the lambda against the lub of `Boolean` and `String` the call infers, not the `String` of `is` alone (JLS 15.12.2.6; REQ-5823)                                                                                                                                                                                                                                                                                            |
| `J08001` | `inner-class-result-of-a-method-reference`                         | near miss: `names.stream().map(this::toProcessed).flatMap(this::flatten).map(this::addDefaults)` for an inner class `Processed` of `Builder<T, A>`: the reference's result and the declared parameter name one `Builder<T, A>.Processed`, an enclosing type having no nullness (JLS 4.1, 8.1.3)                                                                                                                                                                                                                 |
| `J08001` | `callback-result-meets-an-incompatible-target`                     | `int flat = lines.flatMap(line -> split(line))`, `lines.map(line -> 1)` and `lines.flatMap(Probe::split)`: a class file's callback output takes the callback's result, a literal its standalone type, and the target then fails (JLS 18.5.2.1)                                                                                                                                                                                                                                                                  |
| `J08001` | `upper-bounds-share-a-generic-class`                               | near miss: `into(newList())`, `collectIf(..., newList())` and `collectWith(..., newList())` for `<V, R extends Collection<V>>` methods assigned to `List<String>` and `ArrayList<Integer>`: the target's bound and `R`'s declared bound share `Collection`, so `V` is the target's element type (JLS 18.3.1, REQ-5772), and a `Bag<String>` target, which shares only `Iterable` with `Collection`, bounds the nested `newBag()` through each part of `Bag<String> & Collection<String>` (JLS 18.2.3, REQ-5774) |
| `J08001` | `method-reference-bounds-no-bare-variable`                         | near miss: `new AtomicReference<>(Probe::resolve)` and `new AtomicReference<>(Probe::make)` for `AtomicReference<ConfigSource>` and `AtomicReference<Supplier<String>>`, whose method references bound no bare `V` (JLS 18.5.2, REQ-5778)                                                                                                                                                                                                                                                                       |
| `J08001` | `lambda-blinds-only-its-result`                                    | near miss: a class file's `weigher((k, v) -> 1)` on a `Builder<Integer, Integer>` resolves `<K1 extends K, V1 extends V>` to `Integer` before the lambda, and `build().asMap()` is a `ConcurrentMap<Integer, Integer>` (JLS 18.5.2.2, REQ-5780)                                                                                                                                                                                                                                                                 |
| `J08001` | `bound-through-an-uninformed-variable`                             | near miss: a class file's `flatCollect(function, UnifiedSet.newSet())` for `<V, R extends Collection<V>>` assigned to `Set<?>` and passed for one, where `R`'s instantiation from the target alone is no proper target for `newSet()` (JLS 18.5.2, REQ-5784)                                                                                                                                                                                                                                                    |
| `J08001` | `get-class-reference-takes-the-qualifier-erasure`                  | near miss: a method reference to `getClass`, unbound, bound or through `this`, returns `Class<? extends` the erasure of its qualifier's type `>`, so `nodes.stream().map(Node::getClass)` collects into a `List<Class<? extends Node>>` (JLS 4.3.2, 15.13.2; REQ-6882)                                                                                                                                                                                                                                          |
| `J08001` | `anonymous-class-reads-the-enclosing-class-arguments`              | near miss: an anonymous class's unqualified call to a method, and read of a field, that its enclosing class inherits take the enclosing class's type arguments (JLS 15.12.1)                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `void-class-literal-is-a-class-of-void`                            | `void.class` is a `Class<Void>` (JLS 15.8.2), so it passes for a `Class<T>` with `T` `Void` and is no `Class<Integer>`                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `throwing-lambda-body-is-value-compatible`                         | near miss: `() -> { throw ...; }` is value-compatible (JLS 15.27.2), so it meets a `Supplier` and the overload taking one is chosen over one whose parameter is a class                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `object-bound-is-the-implicit-bound`                               | near miss: a nested generic call whose parameters are written `extends Object` takes its arguments from the enclosing call's target, as an unbounded one does (JLS 18.1.3)                                                                                                                                                                                                                                                                                                                                      |
| `J08001` | `lambda-results-agree-once-boxed`                                  | near miss: a block lambda returning an `Integer` and an `int` returns `Integer`, each result constraining the return type on its own (JLS 18.2.1)                                                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `case-label-inconvertible`                                         | `case 1` on a `String`, `case "a"` on an `int`, `'a'` and `1L` on an `Integer`, and `300` on a `Byte`                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `var-component-takes-the-component-type`                           | a `var` component of a record pattern holds the component's type, here `int` assigned to `String`                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `generic-record-component-from-the-matched-type`                   | near miss: a raw record pattern on a `Box<String>` types its `var` component `String`                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `method-reference-argument-never-meets-a-non-functional-parameter` | near miss: `Collector.of(..., this::finish)` takes the overload with a finisher, because a method reference is potentially compatible only with a functional interface, never with `Characteristics...` (JLS 15.12.2.1)                                                                                                                                                                                                                                                                                         |
| `J08001` | `anonymous-supertype-names-the-shadowing-type-variable`            | near miss: `new Iter<N>() { ... }` inside a static nested `Inner<N>` of `Outer<N>` names `Inner`'s `N`, and one inside a generic method names the method's (JLS 6.4.1)                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `anonymous-supertype-type-argument-mismatch`                       | a member inherited by an anonymous `Iter<N>` or `Iter<I>` returns that `N` or `I`, assigned to `String` or `Integer`                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `explicit-lambda-picks-the-more-specific-function`                 | near miss: `spy((Throwable t) -> { return future; })` takes the `AsyncFn` overload over the `Fn` one (JLS 18.5.4), and a lambda returning `20` or a `String` leaves `AsyncFn`, whose result is a `Future`, inapplicable (JLS 15.12.2.2)                                                                                                                                                                                                                                                                         |
| `J08001` | `class-literals-lub-to-a-bounded-wildcard`                         | near miss: `asList(PutTester.class, RemoveTester.class)` meets `List<? extends Class<? extends Tester>>`, the lub of the class literals being `Class<? extends Tester>` (JLS 4.10.4)                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `local-class-in-type-arguments`                                    | near miss: `Token<TwoTypeArgs<?, ?>> t = new Token<TwoTypeArgs<?, ?>>() {}` names a local `TwoTypeArgs` that shadows a top-level one on both sides, and an anonymous subclass of a local class has its methods (JLS 6.3, 6.4.1)                                                                                                                                                                                                                                                                                 |
| `J08001` | `wildcard-within-its-declared-bound`                               | near miss: `UseIterable<? extends CharSequence>` is a `UseIterable<? extends Iterable<?>>` for `UseIterable<T extends Iterable<?>>`, its capture bounded by the declared bound too (JLS 4.10.2, 5.1.10)                                                                                                                                                                                                                                                                                                         |
| `J08001` | `wildcard-outside-its-declared-bound`                              | `UseNumber<? extends Comparable<?>>` is no `UseNumber<? extends Integer>`: neither the wildcard's bound nor `Number` reaches `Integer`                                                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `unbounded-wildcard-into-an-invariant-argument`                    | a `Class<?>` assigned to a `Class<Class<?>>`, and a `List<?>` to a `List<List<?>>`, a `List<Object>` and a `List<? super Integer>`, the `?` capturing to a fresh variable (JLS 4.10.2, 5.1.10)                                                                                                                                                                                                                                                                                                                  |
| `J08001` | `bounded-wildcard-into-an-invariant-argument`                      | a `List<? extends Integer>` assigned to a `List<Number>`, a `List<? super Integer>` to a `List<Integer>` and a `Map<String, ? extends Number>` to a `Map<String, Number>`, each wildcard capturing to a fresh variable no invariant argument contains (JLS 4.5.1, 4.10.2)                                                                                                                                                                                                                                       |
| `J08001` | `wildcard-return-meets-an-invariant-target`                        | a generic call returning `List<? extends X>`, `List<? super X>` or `Map<X, ? extends X>` assigned to a type whose argument there is invariant, which the capture bound of the return type can't equal (JLS 18.3.2, 18.5.2.1)                                                                                                                                                                                                                                                                                    |
| `J08001` | `wildcard-return-meets-a-wildcard-target`                          | near miss: the same calls assigned to wildcard targets their capture meets, and a member of the result read through the capture's bound (JLS 18.5.2.1, 4.9)                                                                                                                                                                                                                                                                                                                                                     |
| `J08001` | `raw-supertype`                                                    | near miss: a `Right<String>` whose class extends a raw `Either` is an `Either<String, String>`, and a class implementing a raw `Callable` a `Callable<List<String>>`, by unchecked conversion (JLS 4.8, 5.1.9)                                                                                                                                                                                                                                                                                                  |
| `J08001` | `raw-field-access`                                                 | near miss: a raw `Settings`'s `Class<T> type` read into the class's own `Class<T>` field is the erased `Class`, taken by unchecked conversion (JLS 4.8)                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `raw-member-return-type`                                           | a method reached through a raw receiver or unqualified in a class extending the raw type returns its erased return type, `CharSequence` or `Object`, assigned to `String`, for a source and a classpath member (JLS 4.8)                                                                                                                                                                                                                                                                                        |
| `J08001` | `raw-member-return-erasure`                                        | near miss: the erased return types of a raw type's members, `CharSequence`, `Object` and a raw `List`, assigned to `CharSequence`, `Object` and, by unchecked conversion, `List<String>` (JLS 4.8, 5.1.9)                                                                                                                                                                                                                                                                                                       |
| `J08001` | `raw-receiver-shadowing-method-type-param`                         | a generic instance method whose type parameter shadows the declaring class's, reached through a raw receiver or raw supertype for both source and classpath owners, erases its return type through the method's own bound (`EPR` or `Object`) rather than the class's (JLS 4.8, 6.4.1)                                                                                                                                                                                                                          |
| `J08001` | `method-ref-explicit-type-args-shadowing`                          | near miss: an explicit-type-argument method reference (`e::<SubEPR>get`) to a generic method whose type parameter shadows the receiver class's type parameter resolves its return type against the method's own type parameter rather than the receiver's class argument, across source, classpath, local, and anonymous owners (JLS 6.4.1, 15.13.1)                                                                                                                                                            |
| `J08001` | `conditional-of-diamonds-takes-the-lambda-target`                  | near miss: `ThreadLocal.withInitial(() -> c ? new ArrayList<>(16) : new Fast<>(...))` assigned to a `ThreadLocal<List<Object>>` infers both diamonds from the lambda's target, not their lub (JLS 15.25.3, 15.27.3)                                                                                                                                                                                                                                                                                             |
| `J08001` | `enhanced-for-declared-type`                                       | an enhanced `for` declares `String` over a `List<Object>`, its element not converting to the declared type (JLS 14.14.2), reported at the iterable                                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `class-file-type-variable-beside-a-same-named-class`               | near miss: in a class named `T`, `Optional<String>.orElseThrow(IllegalStateException::new)` returns `String`, because a class file's `T` names its own type variable and never the caller's class (JVMS 4.7.9.1)                                                                                                                                                                                                                                                                                                |
| `J08001` | `unconstrained-variable-result-is-an-object`                       | `var v = make();` on `<X> X make()` types `v` as `Object`, which a `String` can't take (JLS 18.4)                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `lambda-for-a-bare-type-variable`                                  | near miss: `Set<Callable<String>> s = singleton(() -> "x")` takes `T` from the target, because a lambda says nothing about a bare inference variable (JLS 18.2.1, 18.5.2)                                                                                                                                                                                                                                                                                                                                       |
| `J08001` | `member-type-by-static-import`                                     | near miss: a nested class implements a member interface brought in by `import static Factory.CharSourceFactory` and is returned as one (JLS 7.5.3)                                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `member-type-by-type-import-on-demand`                             | near miss: under `import java.util.concurrent.Flow.*;` a class implementing `Publisher<String>` is returned as one, and a `new Into<>()` as the `Fn<T, Publisher<U>>` it implements, the import naming a class (JLS 7.5.2)                                                                                                                                                                                                                                                                                      |
| `J08001` | `package-qualified-member-type`                                    | near miss: the same returns with `java.util.concurrent.Flow.Publisher` written in full in each supertype clause, a package, a class and its member type (JLS 6.5.5.2)                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `type-obscures-package`                                            | near miss: in `app`, beside a class `app.lib` and a package `lib` that both hold `Outer.Inner`, a class implementing `lib.Outer.Inner` is returned as an `app.lib.Outer.Inner`, the type obscuring the package (JLS 6.4.2)                                                                                                                                                                                                                                                                                      |
| `J08001` | `member-type-obscures-package`                                     | near miss: the same with `lib` a member class of the enclosing class, in scope in its body (JLS 6.4.2)                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `unnamed-package-type-from-named-package`                          | near miss: in `app`, a class implementing `Outer.Inner` is returned as an `app.Outer.Inner` beside an unnamed-package `Outer`, which no named package sees (JLS 7.4.2)                                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `inherited-member-type-by-type-import-on-demand`                   | under `import p.A.*;`, where `A` inherits `I` from `S`, a class implementing `I` implements no type and is returned as an `S.I`, the import bringing in only the member types `A` declares (JLS 7.5.2)                                                                                                                                                                                                                                                                                                          |
| `J08001` | `supertype-ambiguous-by-type-imports-on-demand`                    | under `import a.A.*;` and `import b.B.*;`, each supplying a member type `Item`, a class implementing `Item` implements neither and is returned as an `a.A.Item` (JLS 6.4.1)                                                                                                                                                                                                                                                                                                                                     |
| `J08001` | `single-import-shadows-package-type`                               | near miss: under `import lib.Outer;` beside an `app.Outer` of another compilation unit, a class implementing `Outer.Inner` calls a `lib.Outer.Inner` method and is returned as one, the import shadowing `app.Outer` (JLS 6.4.1)                                                                                                                                                                                                                                                                                |
| `J08001` | `on-demand-type-beside-java-lang-type-of-later-release`            | near miss: at release 21 under `import lib.*;` a class extending `IO` is returned as a `lib.IO`, the release having no `java.lang.IO` to make the name ambiguous (JLS 7.3, 7.5.2)                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `on-demand-type-beside-package-private-java-lang-type`             | near miss: a class implementing a `lib` type named like a package-private `java.lang` one, such as `Terminator`, through an on-demand import is a `lib` type, no inaccessible type being imported (JLS 7.3, 7.5.2)                                                                                                                                                                                                                                                                                              |
| `J08001` | `declaring-method-type-variable-in-an-anonymous-class`             | near miss: an anonymous class's method declares a local of its declaring method's bounded type variable `I` and assigns a generic call on a captured `I` parameter                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `cast-to-method-type-variable-shadowing-a-class-type-variable`     | near miss: a static method casts to its own type variable `K`, which shadows the class's `K` (JLS 6.4.1)                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `constructor-type-variable-in-its-body`                            | near miss: a generic constructor declares locals of its own type variable `T` and assigns its parameter and a call returning `T` to them                                                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `unresolved-type-argument-cascade`                                 | near miss: `List<Missing> names = new ArrayList<String>()` with `Missing` unresolved reports only `J06007` at `Missing`: a class that didn't resolve is an error type, which makes the comparison a cascade (`REQ-2205`)                                                                                                                                                                                                                                                                                        |
| `J08001` | `lambda-result-of-receiver-capture`                                | near miss: `counts.computeIfPresent("a", (key, value) -> value)` on a `Map<String, ? extends Number>` returns the receiver's one capture of `V`, which the argument check meets with that capture, not a fresh one (JLS 6.5.6.1, 15.12.2.6)                                                                                                                                                                                                                                                                     |
| `J08001` | `array-element-varargs`                                            | near miss: `new String[]{…}` is the one argument of a varargs `E...` whose `E` is `String[]`, so its elements are checked against `String`, the creation's own element type (JLS 15.10.1)                                                                                                                                                                                                                                                                                                                       |
| `J08001` | `string-conversion`                                                | near miss: concatenations of a `String` with `int`, `char`, `Object`, an array and `null`, `+=` on a `String`, and `1 + 2 + "x"` assigned to `String` and `'a' + 'b' + "c"` to `Object` (JLS 5.4, 15.18.1)                                                                                                                                                                                                                                                                                                      |
| `J08001` | `local-of-type-var-below-release-10`                               | at release 8 with a class `var` declared, `var count = 1;` and `var name = "name";` declare locals of type `var` (JLS 3.9)                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08002` | `case-label-out-of-range`                                          | `case 300` and `case -129` on a `byte`, `case -1` on a `char` and `case 1L` on an `int`                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08002` | `case-label-fits-selector`                                         | near miss: constant labels that fit, `SMALL + 27` and `(byte) 3` among them, and boxed `Byte`, `Short` and `Character` selectors                                                                                                                                                                                                                                                                                                                                                                                |
| `J08008` | `binary-operand-types`                                             | `+`, `<`, `-` and `<<` are applied to a `boolean` or a `String` they don't take                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J08008` | `unary-operand-types`                                              | `-`, `!`, `~` and `+` are applied to a `boolean`, an `int`, a `double` and a `String`                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08008` | `compound-assignment`                                              | `z += 1` on a `boolean`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08008` | `increment`                                                        | `z++` and `--z` on a `boolean`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08008` | `operators-that-apply`                                             | near miss: compound, increment, boxed and shift operators whose operand types JLS 15 takes                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08003` | `primitive-receiver`                                               | a method is called on a local of primitive type                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J08004` | `primitive-indexed`                                                | a local of primitive type is indexed                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08004` | `reference-indexed`                                                | a `String` is indexed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08005` | `unrelated-classes`                                                | `==` or `!=` compares two source classes neither of which extends the other                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08005` | `jdk-classes`                                                      | `==` compares a `String` with an `Integer`                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08005` | `class-and-interface`                                              | near miss: `==` compares a non-final class with an interface                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08005` | `super-wildcard-of-a-captured-wildcard`                            | near miss: `Class<?>.getSuperclass()`, a `Class<? super T>` reached through a `?` or `? extends` receiver, compared with `Enum.class`; the capture has no lower bound, so the result projects to `Class<?>` (JLS 4.10.5)                                                                                                                                                                                                                                                                                        |
| `J08005` | `class-of-a-generic-array`                                         | near miss: `a.getClass() == Object[].class` for an `E[]`, whose erasure is the array of its element's erasure, `Object[]` (JLS 4.3.2, 4.6)                                                                                                                                                                                                                                                                                                                                                                      |
| `J08005` | `class-of-an-unrelated-array`                                      | `a.getClass() == Integer[].class` for a `String[]`: a `Class<? extends String[]>` is no `Class<Integer[]>`                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08005` | `super-wildcard-of-a-super-bounded-receiver`                       | a `Class<? super T>` reached through a `? super Integer` receiver compared with `String.class`                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08005` | `unbounded-wildcard-and-a-parameterized-class`                     | near miss: `==` compares a `Deser<Object>` with a `Deser<?>`, whose `?` may be `Object` (JLS 4.5, 15.21.3)                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08006` | `return-value`                                                     | a `return` statement returns a type name                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08006` | `initializer`                                                      | a local variable's initializer is a type name                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08006` | `argument`                                                         | a call passes a type name as an argument                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08006` | `static-member-receiver`                                           | near miss: a type name qualifies a static field read                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08006` | `primitive-type-as-a-value`                                        | `Object type = int;`, which javac reports at the primitive beside `dot.class.expected`                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08006` | `reference-array-type-as-a-value`                                  | `String[] + 3` and `java.lang.String[][] + 3`, which javac reports at the first `[` (REQ-4196)                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08006` | `primitive-array-type-as-a-value`                                  | `int size = int[] + 3;`, which javac reports at the first `[`                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08007` | `fixed-boolean-return`                                             | A cast requests an integer from a boolean access mode.                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08007` | `fixed-void-return`                                                | A cast requests an object from a void access mode.                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08007` | `unrelated-classes`                                                | a cast converts between two source classes neither of which extends the other                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08007` | `jdk-classes`                                                      | a cast converts an `Integer` to a `String`                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08007` | `boolean-and-numeric-primitive`                                    | a cast converts a numeric literal, a numeric variable or a `boolean` literal or variable between `boolean` and a numeric primitive                                                                                                                                                                                                                                                                                                                                                                              |
| `J08007` | `non-final-class-to-interface`                                     | near miss: a cast converts a non-final class to an interface                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08007` | `unbounded-wildcard-to-a-parameterized-class`                      | near miss: an unchecked cast converts a `Cont<?>` to a `Ser<Object>` for `Cont<T> extends Ser<T>` (JLS 5.5)                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08007` | `primitive-pattern-inconvertible`                                  | with preview enabled, inconvertible primitive `instanceof` operands/patterns, switch patterns, and record pattern components (`String instanceof int`, `int instanceof String`, `Integer instanceof byte`, `null instanceof int`, `int instanceof X`, `Box(int)` over `String`)                                                                                                                                                                                                                                 |
| `J08007` | `primitive-pattern-convertible`                                    | near miss: with preview enabled, valid primitive `instanceof` and switch/record patterns (`Object`/`Number` to `int`, `Integer` to `long`, `int` to `Integer`/`Number`/`Object`/`Comparable<?>`/`double`, `<X extends Number> x instanceof int`)                                                                                                                                                                                                                                                                |
| `J08011` | `primitive-lock`                                                   | `synchronized (n)` on an `int`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08011` | `reference-lock`                                                   | near miss: `synchronized` on an `Integer` and on an `Object`                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08011` | `primitive-constructor-reference`                                  | `consume(int::new)`, which javac reports at `int` as `type.found.req`                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08011` | `array-constructor-reference`                                      | near miss: `int[]::new`, an array constructor reference                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08012` | `compound-assignment-narrows`                                      | with `-Xlint:lossy-conversions`, `byte += long`, `int += double`, `int -= long` and `float += double`                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08012` | `widening-or-fitting-constant`                                     | near miss: `byte += 1`, `int *= 'c'`, `short += short` and `long += int`                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08001` | `local-class-qualified-member-class`                               | near miss: `Out<T>.In`'s `T` field read through `Loc.In` and `l.new In()`, with a local `Loc extends Out<String>`, through `Loc<String>.In`, with a local `Loc<A> extends Out<List<A>>`, through a local `Low` that extends one, and through a local `Down extends Base.Mid` whose declaring class `Mid` is itself inner, because a local qualifier gives the member class the supertype it inherits it through                                                                                                 |
| `J08001` | `local-class-qualified-member-class-argument`                      | the `T` and `List<T>` fields of `Out<T>.In`, read through `Loc.In` with a local `Loc extends Out<String>` and through `Loc<String>.In` with a local `Loc<A> extends Out<List<A>>`, are a `String`, a `List<String>` and a `List<String>`, which an `Integer` and a `List<Integer>` can't take                                                                                                                                                                                                                   |
| `J08001` | `local-class-body-member-class`                                    | near miss: an unqualified `In` in the body of a local class extending `Out<String>` or `Out<List<A>>`, and of an anonymous `Out<String>`, takes that class's arguments for `Out`, because the innermost class around the name inherits the member class (JLS 8.5)                                                                                                                                                                                                                                               |
| `J08001` | `local-class-body-member-class-argument`                           | an unqualified `In` in the body of a local class and of an anonymous class, each extending `Out<String>`, has a `String` field, which an `Integer` can't take                                                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `method-of-qualified-inner-supertype`                              | near miss: methods returning and taking `T`, inherited from `Pair<T>.Node<U>` by `Sub extends Pair<String>.Node<Integer>`, called on a `Sub`, on `p.new Node<Integer>()` and on a `Loc.Node<Integer>`, with a local `Loc extends Pair<String>`, because the supertype's enclosing type and the creation's type arguments reach the method                                                                                                                                                                       |
| `J08001` | `method-of-qualified-inner-supertype-argument`                     | the `T` result of `first()` on a `Sub extends Pair<String>.Node<Integer>` and on a `Loc.Node<Integer>`, with a local `Loc extends Pair<String>`, is a `String`, which an `Integer` can't take                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `local-record-and-enum-supertypes`                                 | near miss: a local record is a `Record` and a local enum an `Enum` of itself, as member ones are                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J08013` | `initializer-for-a-scalar`                                         | `int size = { 1 };`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08013` | `initializer-for-a-reference-type`                                 | `String label = { "a", "b" };`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08013` | `nested-initializer-for-a-component`                               | `int[] row = { { 1 } };`, whose `{ 1 }` initializes an `int`                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08013` | `initializer-for-an-array`                                         | near miss: initializers of one- and two-dimensional arrays, an `Object[]` of mixed elements and a widened `long[]`                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08014` | `foreach-over-a-non-iterable`                                      | an enhanced `for` over a `String` and over an `Object`                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08014` | `foreach-over-an-array-or-iterable`                                | near miss: over an array, a `List`, an `entrySet()`, a type variable bounded by `Iterable` and a lambda-made `Iterable`                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08015` | `resource-not-autocloseable`                                       | a `String` declared as a resource                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08015` | `autocloseable-resources`                                          | near miss: a `StringReader`, a local `AutoCloseable` class and an effectively final variable as resources                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J08016` | `pattern-type-not-a-record`                                        | `o instanceof String(var content)`                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08016` | `well-formed-record-patterns`                                      | near miss: nested record patterns, a generic record with a type pattern and a `case` record pattern                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08017` | `pattern-type-written-var`                                         | `var(var x, var y)` nested in a record pattern                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08018` | `too-few-nested-patterns`                                          | `Point(var x)` for a record of two components                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08018` | `too-many-nested-patterns`                                         | `Point(var x, var y, var z)` for a record of two components                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08048` | `conditional-or-switch-body-for-void-target`                       | `() -> c ? a : b` and `() -> switch (i) { ... }` for a `Runnable`                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08019` | `value-expression-body`                                            | `() -> 1 + 1` for a `Runnable`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08019` | `parenthesized-statement-expression`                               | `() -> (next())` and `() -> (count = 2)` for a `Runnable`                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J08019` | `statement-expression-bodies`                                      | near miss: a call, an assignment, an increment and a creation for a `Runnable`, and a parenthesized call for an `IntSupplier`                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08020` | `class-target`                                                     | a lambda and a method reference for an abstract class                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08020` | `functional-targets`                                               | near miss: an interface redeclaring its inherited method, one redeclaring `Object` methods, one overriding with a default, `Comparator`, and intersections with `Serializable` and `Cloneable`                                                                                                                                                                                                                                                                                                                  |
| `J08021` | `marker-interface`                                                 | a lambda for an interface with no method                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08021` | `default-overrides-the-abstract-method`                            | a lambda for an interface whose default overrides `Runnable.run`                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J08021` | `functional-targets`                                               | near miss: the targets of `J08020`'s near miss                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08022` | `two-signatures`                                                   | a lambda for an interface declaring `take(String)` and `take(Integer)`                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08022` | `declared-beside-inherited`                                        | a lambda for an interface declaring `stop()` beside the `run()` it inherits                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08022` | `intersection-of-two-functions`                                    | a lambda cast to `Runnable & Consumer<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08022` | `intersection-of-two-names`                                        | a lambda cast to `R & D`, `run()` beside `test()` (REQ-6886)                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08022` | `intersection-of-two-signatures`                                   | a lambda cast to `S & D`, `test(String)` beside `test()` (REQ-6886)                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08022` | `intersection-of-one-method`                                       | near miss: a lambda cast to `E & D`, a `void test()` in each, and to `D & Named` with `test()` from a generic superinterface (JLS 9.9, REQ-6886)                                                                                                                                                                                                                                                                                                                                                                |
| `J08022` | `functional-targets`                                               | near miss: the targets of `J08020`'s near miss                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08023` | `return-types-not-substitutable`                                   | a lambda for an interface inheriting `Integer count(String)` and `String count(String)`                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08023` | `one-return-substitutable-for-the-other`                           | near miss: an interface inheriting `Object get()` and `String get()`                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08024` | `generic-method`                                                   | a lambda for an interface whose method is `<T> T apply(T)`                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08024` | `method-reference`                                                 | near miss: a method reference for that interface                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J08025` | `class-component`                                                  | a lambda cast to `String & Runnable`                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08026` | `parameter-count`                                                  | a one-parameter lambda for a `Runnable` and a two-parameter one for a `Consumer<Integer>`                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J08026` | `declared-type`                                                    | `(String s) -> {}` for a `Consumer<Integer>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08026` | `lone-candidate-argument`                                          | a lambda argument with another number of parameters than the function type of the one method, generic method, constructor or enum constructor taking the argument count, in javac's compact form                                                                                                                                                                                                                                                                                                                |
| `J08026` | `lone-candidate-argument-matches`                                  | near miss: lambda arguments whose number of parameters the method or constructor takes, and one an overload of another function type takes                                                                                                                                                                                                                                                                                                                                                                      |
| `J08026` | `matching-parameters`                                              | near miss: declared, generic, `var`, implicit and wildcard-target parameters that match                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08026` | `kotlin-function-with-continuation`                                | near miss: a two-parameter lambda for a `Function2<? super String, ? super Continuation<? super T>, ?>`, the class file's interface Java sees (REQ-6896)                                                                                                                                                                                                                                                                                                                                                        |
| `J08026` | `explicit-parameters-conflict-on-one-type-argument`                | `(String x, Integer y) -> {}` for an `F2<?>` whose method takes two `A`s: JLS 18.5.3 can't make `A` both, and javac parameterizes `F2` by the first (REQ-5844); near miss: `(String x, String y)`                                                                                                                                                                                                                                                                                                               |
| `J08001` | `explicit-lambda-parameterization-outside-wildcard-target`         | `(Integer i) -> true` for a `Predicate<? super Number>` and `(Integer i) -> 1` for a `Function<? super String, ?>`: the parameterization JLS 18.5.3 infers from the parameter types is no subtype of the target (REQ-5844); near miss: a `Predicate<? extends Number>` and a `Function<?, ?>`                                                                                                                                                                                                                   |
| `J08027` | `value-not-converted`                                              | a `String` method referenced for a `Supplier<Integer>`                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08027` | `void-method-for-a-value`                                          | a `void` method referenced for a `Supplier<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08027` | `compatible-results`                                               | near miss: a widened, a discarded, a boxed and a primitive result                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08027` | `reference-to-an-abstract-redeclaration-of-a-default`              | near miss: `ClassType::getSymbol` for a `Function<ClassType, ClassSym>`, where `ClassType`'s abstract `ClassSym getSymbol()` overrides its superinterface's default `Sym getSymbol()`, so the reference denotes the override (JLS 8.4.8, 9.4.1)                                                                                                                                                                                                                                                                 |
| `J08027` | `get-class-takes-the-qualifier-erasure`                            | `RuntimeException::getClass` for a `Function<RuntimeException, Class<? extends String>>`, and `failure::getClass` for a `Supplier` of one: the reference returns `Class<? extends RuntimeException>` (JLS 4.3.2, 15.13.2; REQ-6882)                                                                                                                                                                                                                                                                             |
| `J08027` | `default-of-the-qualifier-returns-the-supertype`                   | `Mirror::getSymbol` for a `Function<Mirror, ClassSym>`: the qualifier's own default returns `Sym`, whatever a subinterface redeclares                                                                                                                                                                                                                                                                                                                                                                           |
| `J08028` | `declared-type-outside-bound`                                      | `(String s) -> {}` for a `Sink<?>` whose `X extends Number`                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08028` | `declared-type-within-bound`                                       | near miss: an `Integer` and a `Long` parameter for `Sink<?>` and `Sink<? extends Number>`                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J08029` | `name-without-type`                                                | `for (name : names)`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08030` | `primitive-argument`                                               | `List<int>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08030` | `primitive-wildcard-bound`                                         | `List<? extends long>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08030` | `commented-primitive-argument`                                     | `List</* count */ int>`, whose message names `int` without the comment                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08030` | `reference-arguments`                                              | near miss: `List<int[]>`, `List<Integer>` and `List<? extends long[]>`                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J08031` | `type-variable-with-arguments`                                     | `List<T<Integer>>` in a class declaring `T`                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08032` | `literal-assigned`                                                 | `5 = x;`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J08032` | `invocation-assigned`                                              | `next() = 2;`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08032` | `operator-result-incremented`                                      | `(x + 1)++` and `--(x * 2)`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08032` | `variables`                                                        | near miss: a parenthesized local, a compound assignment, a field, an array element and a chained assignment                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08033` | `field-type`                                                       | a field of 256 dimensions                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J08033` | `array-creation`                                                   | an array creation of 256 dimensions                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08033` | `at-the-limit`                                                     | near miss: a field of 255 dimensions split between its type and its declarator                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08040` | `constant-field-value`                                             | a constant `static` field whose folded value is 81,920 characters                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08040` | `once-per-class`                                                   | a method's long string after a field's, which javac doesn't report                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08040` | `local-variable-value`                                             | a local variable initialized with a long constant expression                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08040` | `nested-class-field-value`                                         | a nested class's instance field, reported for its own class file                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J08040` | `at-the-limit`                                                     | near miss: a constant string of 65,534 characters                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08040` | `escaped-characters`                                               | near miss: 12,800 `A` escapes folded into one constant, 76,800 characters of source but 12,800 of value                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08041` | `three-byte-characters`                                            | a constant string of 40,960 characters of three bytes each                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08041` | `at-the-limit`                                                     | near miss: a constant string of 20,480 characters of three bytes each                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08010` | `inapplicable-parameter-types`                                     | `String` methods referenced for a function type taking an `Integer`, one of them overloaded                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J08046` | `static-method-in-bound-lookup`                                    | `new References()::shared` for a static `shared`                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J08047` | `inaccessible-method`                                              | `o::clone` on an `Object`, its protected method out of reach through that qualifier                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08010` | `exact-reference-argument-parameters`                              | exact static, bound and unbound references to methods taking a `String`, passed where the function type passes an `Integer`, to a lone candidate and to an overload set, in javac's compact form (REQ-5684)                                                                                                                                                                                                                                                                                                     |
| `J08010` | `exact-reference-argument-parameters-fit`                          | near miss: exact references whose methods take the function type's parameters by subtyping, unboxing or as an unbound receiver, and one passed to a generic candidate whose type variable inference decides                                                                                                                                                                                                                                                                                                     |
| `J08010` | `array-constructor-arity`                                          | `String[]::new` for a `Runnable`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J08010` | `checked-against-the-selected-parameter`                           | `plain(Probe::over)` for `plain(Consumer<Integer>)` and `over(String)`, `over(Thread)`: checked against the selected parameter the reference finds no method; near miss: `words(Probe::over)` for a `Consumer<String>` (JLS 15.13.1)                                                                                                                                                                                                                                                                            |
| `J08001` | `exact-reference-result-is-its-own`                                | `Integer number = make(Probe::name, 1)` for `<T> T make(Supplier<T>, T)` and `String name()`: an exact reference's result is its own, so `T` is the lub of `String` and `Integer`; near miss: the same assigned to an `Object` (JLS 18.2.1)                                                                                                                                                                                                                                                                     |
| `J08010` | `declarations-found`                                               | near miss: widened, varargs, bound, unbound, `Object` and array constructor references that each find a method                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J08045` | `ambiguous-static-and-instance-search`                             | `Integer::toString` for a `Function<Integer, String>` and `Both::name` for a `Function<Both, String>`: the first search finds a static method and the second an instance one, javac's `invalid.mref` with `ref.ambiguous` (JLS 15.13.1)                                                                                                                                                                                                                                                                         |
| `J08010` | `second-search-skips-an-open-array`                                | `take(Foo::baz)` for `<T> void take(Function<T[], String>)` and an instance `baz()`: an array is no subtype of `Foo` while `T` is open, so the second search doesn't run (JLS 15.13.1, 4.10.3)                                                                                                                                                                                                                                                                                                                  |
| `J08010` | `one-search-finds-the-declaration`                                 | near miss: `Integer::toString` for an `IntFunction<String>`, whose `int` parameter is no subtype of `Integer`, so the second search doesn't run; a bound `boxed::toString` and `Object::toString`, each searched once with one result (JLS 15.13.1)                                                                                                                                                                                                                                                             |
| `J08010` | `second-search-needs-a-bound-reaching-the-qualifier`               | `h.take(Eq::name)` for `take(Function<T, String>)` and an `Eq` whose two `name` methods are instance methods, with `T` an `S`, a capture of `?`, `? extends Number` or `? super Eq`, or a `T extends Number`: no bound reaches `Eq`, so the second search doesn't run and the reference has no declaration; near miss: a capture of `? extends Eq` and `Eq` itself (JLS 15.13.1, 4.10.2, REQ-5887)                                                                                                              |
| `J08010` | `reference-through-an-unread-local-class-bound`                    | near miss: `h.take(Loc::nm)` and `h.take(Foo::nm)` for local classes whose type variables are bounded by the class itself, a sibling local class or the enclosing method's type variable: such a bound reaches its class, so the second search runs (JLS 15.13.1, REQ-5887)                                                                                                                                                                                                                                     |
| `J08010` | `reference-through-an-unresolved-bound`                            | near miss: `h.take(Known::nm)` for a `T extends Missing` that names no type: javac reports only the name, so the second search isn't ruled out (JLS 15.13.1, REQ-5887)                                                                                                                                                                                                                                                                                                                                          |
| `J08009` | `value-not-converted`                                              | `() -> ""` and `return "x";` for a function type returning `Integer`                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08044` | `block-without-return-for-value-target`                            | an empty block and a block of a declaration and an increment for a `Supplier<String>`                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08043` | `lone-candidate-lambda-argument`                                   | lambda arguments of a lone candidate whose bodies miss its result: an empty block, a `return;`, an explicitly typed body with both kinds of `return`, and a value returned to a `Consumer`                                                                                                                                                                                                                                                                                                                      |
| `J08044` | `lone-candidate-lambda-argument`                                   | lambda arguments of a lone candidate whose bodies miss its result: an empty block, a `return;`, an explicitly typed body with both kinds of `return`, and a value returned to a `Consumer`                                                                                                                                                                                                                                                                                                                      |
| `J08009` | `lambda-argument-meets-its-candidate`                              | near miss: throwing and looping bodies, a value body, and an overloaded call or `submit` that picks the candidate the body fits                                                                                                                                                                                                                                                                                                                                                                                 |
| `J08009` | `poly-argument-completed-against-overload`                         | `take(names.stream().map(n -> () -> 1))` among `take` overloads: the `map` call is completed against the chosen `take(Stream<Supplier<String>>)`, and its lambda is attributed against `Function<String, Supplier<String>>` (REQ-5765); near miss: lambdas that return a String, one naming its parameter and one a local of a block body                                                                                                                                                                       |
| `J08009` | `blocks-that-complete-abruptly`                                    | near miss: a block that throws, one that loops forever and one that returns on every path                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J08007` | `provably-distinct-parameterizations`                              | `(List<String>)` of a `List<Integer>` and `(ArrayList<String>)` of an anonymous `ArrayList<Object>`                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J08007` | `parameterizations-that-may-meet`                                  | near miss: casts from wildcard, supertype and type-variable parameterizations                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J08007` | `disjoint-wildcard-argument`                                       | `(Outer<? super Number>.Inner<Long>)` of an `Outer<Integer>.Inner<Long>` and `(List<? extends String>)` of a `List<Integer>`                                                                                                                                                                                                                                                                                                                                                                                    |
| `J08007` | `type-variable-bound`                                              | `(List<String>)` of a `T extends List<T>` and `(String)` of an `N extends Number`                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J08007` | `final-class-to-interface`                                         | `(List<String>)` and `(Comparable<Integer>)` of a `String`                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J08007` | `castable-through-bounds-and-wildcards`                            | near miss: downcasts keeping type variables, wildcard operands, enclosing types' wildcards, a final class to an interface it implements, casts to and from type variables and a type variable bounded by a collection                                                                                                                                                                                                                                                                                           |
| `J08007` | `related-through-variable-bounds`                                  | near miss: an `AsyncWeigher<K1, V1>`, a `Weigher<K1, CompletableFuture<V1>>`, cast to `Weigher<K1, V1>` with `V1 extends V`, a builder to an F-bounded `Builder<M, B>`, and a `Cache<?, ?>`'s `Listener<K, V>` to `AsyncListener<?, ?>`                                                                                                                                                                                                                                                                         |
| `J08007` | `capture-bound-holds-a-capture`                                    | near miss: an `AbstractProject<?, ?>` of the F-bounded `<P extends AbstractProject<P, R>, R extends AbstractBuild<P, R>>` cast to `MatrixProject` and `FreeStyleProject`: a capture inside a capture's bound reads as its wildcard (REQ-5738)                                                                                                                                                                                                                                                                   |
| `J08007` | `inner-method-bound-names-enclosing-member-type`                   | near miss: beside a final class `p.Bar`, an anonymous class's `<T extends Bar>` method names the enclosing class's member `Bar` (JLS 6.4.1), so `(T) new Bar()` in an anonymous class inside it casts to a subtype of that `Bar`                                                                                                                                                                                                                                                                                |
| `J08007` | `conditional-same-boxed-operands-keep-box-class`                   | near miss: `(T) (b == null ? Boolean.FALSE : b)` and `(T) (b == null ? Integer.valueOf(0) : b)` cast a conditional of two same-wrapper operands, typed as that wrapper rather than the unboxed primitive, to a type variable (JLS 15.25 Tables A and B)                                                                                                                                                                                                                                                         |
| `J08007` | `switch-same-boxed-results-keep-box-class`                         | near miss: `var r = switch (k) { case 0 -> Boolean.FALSE; default -> b; }` with `b` narrowed non-null by an earlier null check, then `(T) r`, types the switch as `Boolean` rather than `boolean` (JLS 15.28)                                                                                                                                                                                                                                                                                                   |
| `J08001` | `switch-expression-result`                                         | an arrow result and a `yield` value of a `switch` expression its target can't take                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `lambda-body-in-a-bare-call`                                       | mismatches in the bodies of lambdas passed to a bare instance and a bare static call                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `array-creation-without-a-size`                                    | `int[] a = new int[];`, typed `int`, which javac reports at the `new`                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J08001` | `captured-values-convert`                                          | near miss: values typed by a capture unbox, concatenate, iterate, throw, compare, call their bound's members, lock, feed lambdas and inference, and assign back to their wildcard type (REQ-6845)                                                                                                                                                                                                                                                                                                               |
| `J08001` | `primitive-array-constructor-reference`                            | near miss: `double[][]::new` and `int[][]::new` passed to `Stream.toArray` and to a generic `IntFunction<A[]>` parameter, and `int[]::new` assigned and cast (REQ-6864)                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `captures-meet-narrowed-and-nested-targets`                        | near miss: an F-bounded self type's capture assigned back to a loop variable narrowed by `b != null`, and a diamond inside a generic call taking a captured argument, inferred from the call's target (REQ-6845)                                                                                                                                                                                                                                                                                                |
| `J08001` | `null-lambda-result`                                               | `var value = get(() -> null)` infers `T` as `Object`, so `Thread thread = value` is rejected, while `Thread targeted = get(() -> null)` takes `T` from its target (REQ-5760)                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `local-class-names-itself-in-its-signature`                        | near miss: two blocks of one method each declare a local `class C`, and the second's `C setFoos(...) { return this; }` names itself, not the first (REQ-5763)                                                                                                                                                                                                                                                                                                                                                   |
| `J08001` | `reference-to-an-abstract-redeclaration-of-a-default`              | near miss: `types.map(ClassType::getSymbol)` collected into a `List<ClassSym>`, where `ClassType` redeclares abstract, with a narrower return type, the default `getSymbol` of its superinterface, which it therefore overrides and doesn't inherit (JLS 9.4.1)                                                                                                                                                                                                                                                 |
| `J08001` | `char-constant-boxed-to-byte-or-short`                             | near miss: `Byte b = '\n'`, a `char` constant to `Byte`, `'a'` to `Short`, a `short` constant and `65` to `Character`, and `(char) 10` to `Byte`, each narrowing and boxing a constant it fits (JLS 5.2, REQ-6868)                                                                                                                                                                                                                                                                                              |
| `J08001` | `char-constant-out-of-range-for-byte`                              | a `char` constant of value 255 to `Byte`, one of value 65535 to `Short`, and a non-constant `char` to `Byte` (REQ-6868)                                                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `variable-arity-method-reference-result`                           | near miss: `provideArguments().map(Arguments::of).limit(10)` with `of(Object...)` is a `Stream<Arguments>` with no target, a `Stream<String>` mapped likewise, and `Object[]` rows mapped at fixed arity (REQ-6872)                                                                                                                                                                                                                                                                                             |
| `J08001` | `capture-of-raw-bound-meets-f-bound-unchecked`                     | near miss: `EnumSet.noneOf(asEnumType(type))` with a `Class<? extends Enum>` is an unchecked invocation whose erased `EnumSet` a `Collection<E>` takes (REQ-5796)                                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `capture-of-raw-declared-bound`                                    | near miss: the capture of `?` for `T extends Collection`, and a `T extends Collection`, assigned to a `Collection<String>` unchecked (REQ-6874)                                                                                                                                                                                                                                                                                                                                                                 |
| `J08001` | `capture-of-raw-declared-bound-to-subtype`                         | that capture assigned to a `List<String>` (REQ-6874)                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `bound-method-reference-receiver-arguments`                        | `var a = both(attempt::get)` and `var b = only(attempt::get)` for a `Try<Set<String>>` assigned to an `int`, and as a near miss to a `Set<String>` (JLS 15.13.2, REQ-5814)                                                                                                                                                                                                                                                                                                                                      |
| `J08001` | `capture-with-equal-bounds`                                        | near miss: a `List<? super Object>`, read directly and through `ref.get()`, taken by a `List<Object>` (REQ-6890)                                                                                                                                                                                                                                                                                                                                                                                                |
| `J08001` | `exact-capture-reaches-later-parameters`                           | a `<B extends A, A>` class with `? super Object` for both assigned to its `<Object, Object>` type; the same for `<A, B extends A>` is a near miss (REQ-6890)                                                                                                                                                                                                                                                                                                                                                    |
| `J08001` | `type-variable-argument-reduces-through-its-bound`                 | near miss: `run(transfer).getValue()` returning `A` and `var a = first(t)` returning `A`, the argument's type variable reduced through its bound `Transfer<A, S>` or `Plain<A>` (JLS 18.2.3, REQ-5806)                                                                                                                                                                                                                                                                                                          |
| `J08001` | `anonymous-class-field-read`                                       | a `boolean` field of an anonymous class read into an `int` directly, through a `var` local and through a `var` resource (JLS 15.9.5, REQ-6888)                                                                                                                                                                                                                                                                                                                                                                  |
| `J08001` | `lambda-result-of-disagreeing-overloads`                           | `flatMap(s -> List.of(s))` among generic `flatMap(Function<..>)` and `flatMap(Extractor<..>)` assigned to an `int`, its `List<String>` result given by the lambda's result expression in the selected method's inference, and to a `List<String>` as a near miss (JLS 18.5.2, REQ-5832)                                                                                                                                                                                                                         |
| `J08001` | `method-reference-qualifier-bounds-its-receiver`                   | near miss: `on(Box<String>::key)` and `pick(Name::length)` assigned through `var`, the parameterized qualifier the receiver and an exact reference's qualifier bounding the unsolved receiver (JLS 15.13.1, 18.2.1, REQ-5788)                                                                                                                                                                                                                                                                                   |
| `J08001` | `lombok-lazy-getter-field-is-a-holder`                             | `@Getter(lazy = true)`'s field reads as `AtomicReference<Object>` in the class body, so assigning it to its declared `Map<String, Integer>` is a mismatch, while `Object` and `AtomicReference<Object>` take it (REQ-1493)                                                                                                                                                                                                                                                                                      |
| `J08001` | `lombok-var-takes-initializer-type`                                | at release 8, a `lombok.var` local takes `int` from its initializer and may be assigned another `int` but not a `String` (REQ-1471)                                                                                                                                                                                                                                                                                                                                                                             |
| `J08001` | `lombok-extension-method-precedence`                               | near miss: `@ExtensionMethod`'s `concat(String, Object)` returning `int` wins over `String.concat(String)` by default, and loses to it with `suppressBaseMethods = false` (REQ-1499)                                                                                                                                                                                                                                                                                                                            |
| `J08001` | `inherited-abstract-methods-most-specific-return`                  | near miss: the AWS SDK's `GetObjectResponse.builder().build()`, whose builder inherits `S3Response build()` and `SdkBuilder`'s `GetObjectResponse build()`, is a `GetObjectResponse` (REQ-6878)                                                                                                                                                                                                                                                                                                                 |
| `J08009` | `nested-call-callback-waits-for-the-outer-candidate`               | near miss: `seq.two(Comparator.comparingInt(i -> i))` for a `Seq<Character>` whose `two` is overloaded; `comparingInt`'s `T` is inferred with each candidate, so `i` is a `Character`, never `Object` (JLS 15.12.2.2, 18.5.2, REQ-5830)                                                                                                                                                                                                                                                                         |
| `J08009` | `lambda-result-constrains-not-its-provisional-type`                | near miss: `collect(Collectors.toMap(i -> i, i -> i))` is a `Map<Integer, Integer>` collector, and `choose(s -> unify(s), expr -> unary(expr))` takes `T` from `unify`'s result; a lambda adds only its result expressions (JLS 18.2.1, REQ-5832)                                                                                                                                                                                                                                                               |
| `J08009` | `nested-call-not-retyped-against-its-own-guess`                    | near miss: `collect(Collectors.toMap(Object::getClass, v -> v, (a, b) -> a))` over a `Stream<String>`; `toMap` and `collect` share one inference context, so `v` stays a `String` (JLS 18.5.2.1, REQ-5830)                                                                                                                                                                                                                                                                                                      |
| `J08009` | `block-lambda-results-checked-each`                                | near miss: `inner().map(handler -> { if (flag) return NO_OP; return handler; })` with an `Optional<?>` receiver; each result is checked alone, so a capture result doesn't make the lambda `void` (JLS 15.27.3, 18.2.1, REQ-5834)                                                                                                                                                                                                                                                                               |
| `J08009` | `explicit-lambda-parameter-keeps-its-declared-type`                | near miss: `concat((Unit input) -> input.decls())` over a `Fluent<JUnit>`; `input` stays a `Unit`, so `decls()` is `Unit`'s (JLS 15.27.1, REQ-5833)                                                                                                                                                                                                                                                                                                                                                             |
| `J08009` | `unchecked-lambda-result-erases-the-invocation`                    | near miss: `switchIfEmpty(Fx.defer(() -> (Fx) ev()))`; the raw result makes `defer` unchecked, so its type is erased and the chain after it is raw (JLS 15.12.2.6, 18.5.2.1, REQ-5840)                                                                                                                                                                                                                                                                                                                          |
| `J08001` | `explicit-lambda-parameter-decides-applicability`                  | near miss: `String s = m((Integer i) -> i)` against `int m(a.Fn)` and `String m(b.Fn)`, where only `b.Fn` takes an `Integer`, and `int t = m((String x) -> x.length())`, whichever overload is declared first (JLS 15.12.2.1, REQ-5841)                                                                                                                                                                                                                                                                         |
| `J08001` | `lub-merges-differing-type-arguments`                              | near miss: `pick(List.of("a"), List.of(1)).get(0)` assigned to `Serializable` and to `Comparable<?>`, because the least upper bound keeps `? extends` the bound of the differing arguments (JLS 4.10.4, REQ-5847)                                                                                                                                                                                                                                                                                               |
| `J08001` | `lub-of-lower-bounds-in-any-order`                                 | near miss: `pick3` over `List<Integer>`, `List<Long>` and `List<Number>` in three orders, each giving one least upper bound (JLS 4.10.4, REQ-5846)                                                                                                                                                                                                                                                                                                                                                              |
| `J08001` | `lub-reads-object-bounded-wildcards-as-unbounded`                  | near miss: `pick(a, b)` and `c ? a : b` over an `ArrayList<List<?>>` and an `ArrayList<List<? extends Object>>` stay an `ArrayList<List<?>>`, also inside an array (JLS 4.5.1, 4.10.4, REQ-5847)                                                                                                                                                                                                                                                                                                                |
| `J08001` | `lub-of-a-raw-operand-is-raw`                                      | a raw `Wide`, or a `Child` that extends a raw class, with another class below `Scale<String>` gives a raw type in either order, which is no `int`; near miss: it meets `Scale<O>` by unchecked conversion (JLS 4.8, 4.10.2, REQ-5846)                                                                                                                                                                                                                                                                           |
| `J08001` | `raw-supertypes-erased`                                            | a member that a raw `Wide` of `class Wide<X> extends Scale<String>`, or a class extending a raw one, inherits from `Scale` has an erased type, `Object` and no `String` (JLS 4.8, REQ-2347)                                                                                                                                                                                                                                                                                                                     |
| `J08001` | `clause-arguments-of-a-parameterized-class`                        | near miss: a `Wide<P>` or `Wide<?>` receiver, `this`, `super`, an enclosing instance, a bound, a method reference and a diamond keep the `String` that `Wide`'s clause gives `Scale` (JLS 4.8, 8.1.4)                                                                                                                                                                                                                                                                                                           |
| `J08001` | `wildcard-method-reference-result-resolved-first`                  | below Java 26, a method reference returning `List<?>` makes `T` resolve before the target is read, so `List<capture of ?>` doesn't convert to `Set<O>` or `List<String>` (JLS 18.5.2.1, REQ-5845)                                                                                                                                                                                                                                                                                                               |
| `J08001` | `enclosing-generic-inner-class-swapped-args`                       | near miss: an inner class `Inverse extends BidiTest<V, K>` overrides `getKeys()` to return `V[]` from the enclosing `BidiTest<K, V>`, because the swapped arguments substitute into the inherited signatures                                                                                                                                                                                                                                                                                                    |
| `J08001` | `exact-method-ref-enclosing-type-param`                            | near miss: `describe(fn::apply)` with `fn` a `Function<String, D>` returns a `Given<D>`, because the exact reference's return type `D` infers `T`                                                                                                                                                                                                                                                                                                                                                               |
| `J08001` | `generic-call-in-loop-condition-target-boolean`                    | near miss: `while`, `do` and `for` conditions `m.getArg(n)` with `<T> T getArg(int)`, because a loop's condition has the `boolean` target an `if`'s has                                                                                                                                                                                                                                                                                                                                                         |
| `J08001` | `generic-call-in-if-condition-target-boolean`                      | near miss: `if (m.getArg(0))` with `<T> T getArg(int)`, because the condition's `boolean` target infers `T` as `Boolean`                                                                                                                                                                                                                                                                                                                                                                                        |

## Failure paths

| Code                         | Recovery                                                                                                                             |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `J08001`                     | pin the value to `TypeKind::Error` while keeping the target type as expected so completion, hover, and inlay hints work; report once |
| `J08002`                     | keep the target's declared type; quick-fix inserts the explicit narrowing cast                                                       |
| `J08003`                     | type the member access `TypeKind::Error`                                                                                             |
| `J08004`                     | type the element access `TypeKind::Error`                                                                                            |
| `J08005`                     | type the result `boolean`; quick-fix switches to `.equals(...)`                                                                      |
| `J08006`                     | resolve to `TypeKind::Error` and suppress cascading member errors                                                                    |
| `J08007`                     | type the cast result as the declared target type                                                                                     |
| `J08008`                     | type the operation `TypeKind::Error` so nothing cascades                                                                             |
| `J08009`, `J08019`           | keep typing the enclosing expression; report the body mismatch once                                                                  |
| `J08010`, `J08027`, `J08034` | leave the method reference without a compile-time declaration so downstream exception checks skip it                                 |
| `J08011`                     | keep checking the `synchronized` body or enclosing statement                                                                         |
| `J08012`                     | keep the compound assignment's left-operand type; report the warning only                                                            |
| `J08013`                     | stop checking initializer elements against the non-array target                                                                      |
| `J08014`, `J08015`           | type the loop/resource construct as `TypeKind::Error` in place of `J06005`                                                           |
| `J08016`–`J08018`            | bind malformed record pattern components to `TypeKind::Error` and continue checking the enclosing `instanceof` or `switch`           |
| `J08020`–`J08025`            | report the non-functional target at the lambda or method reference and skip further congruence checks                                |
| `J08026`, `J08028`           | report the parameter or parameterization mismatch at the lambda and skip cascading body errors                                       |
| `J08029`                     | emit the parser error and recover the enhanced `for` header                                                                          |
| `J08030`, `J08031`           | flag the invalid type argument or type-variable application and continue checking the declaration or expression                      |
| `J08032`                     | flag the non-variable target and continue checking the enclosing body                                                                |
| `J08033`                     | flag the array type at flow stage; gated behind attribution errors                                                                   |
| `J08040`, `J08041`           | report at most one constant-string limit error per class at flow stage; gated behind attribution errors                              |
