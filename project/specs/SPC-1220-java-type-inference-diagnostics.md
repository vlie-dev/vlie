---
id: SPC-1220
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-6031,
    REQ-6032,
    REQ-6019,
    REQ-6020,
    REQ-5810,
    REQ-5804,
    REQ-5738,
    REQ-5686,
    REQ-6845,
    REQ-5498,
    REQ-5500,
    REQ-5633,
    REQ-5642,
    REQ-5644,
    REQ-5688,
    REQ-4601,
    REQ-5522,
    REQ-5632,
    REQ-4602,
    REQ-4603,
    REQ-5412,
    REQ-5413,
    REQ-5520,
    REQ-5482,
    REQ-5685,
    REQ-5730,
    REQ-5731,
    REQ-5766,
    REQ-5759,
  ]
---

# Java type-inference diagnostics (theme 10)

## Status

Theme `10` defines **8 implemented codes** (`J10001`–`J10008`) and **0
reserved codes**. Every code has `Error` severity and no lint category,
matching `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                                   | Level | Emitting crates                                                            |
| -------- | ----------------------------------------- | ----- | -------------------------------------------------------------------------- |
| `J10001` | `DiamondInferenceFailure`                 | Error | `vlie-inference-bodies`, `vlie-analysis`                                   |
| `J10002` | `IncompatibleInferenceBounds`             | Error | `vlie-inference-bodies`                                                    |
| `J10003` | `InferredTypeViolatesBounds`              | Error | `vlie-inference-bodies`                                                    |
| `J10004` | `CannotInferLocalVariableType`            | Error | `vlie-inference-bodies`                                                    |
| `J10005` | `UnexpectedLambda`                        | Error | `vlie-parse-queries`                                                       |
| `J10006` | `UnexpectedMethodReference`               | Error | `vlie-parse-queries`                                                       |
| `J10007` | `LambdaBodyNeitherValueNorVoidCompatible` | Error | `vlie-inference-invocation-checks`, `vlie-inference-candidate-preparation` |
| `J10008` | `PatternTypeCannotInfer`                  | Error | `vlie-inference-bodies`                                                    |

- **Emitting stages**: `vlie-syntax-check-java` (`poly_context.rs`),
  `vlie-analysis-declarations-java` (`generics.rs`), and
  `vlie-inference-bodies` (`walk/call.rs`, `walk/expr.rs`,
  `walk/flow.rs`, `walk/func.rs`, `walk/overload.rs`, and the constraint
  inference engine).

## Scope

Theme `10` covers Java type-inference failures across 8 codes
(`J10001`–`J10008`): diamond (`<>`) inference failures, conflicting or
unsatisfiable inference-variable bounds, inferred types that violate
declared bounds, non-inferable `var` local-variable initializers,
lambdas and method references written where no target type reaches them,
lambda bodies that are neither value- nor void-compatible, and raw
generic record patterns whose type arguments cannot be inferred.

Theme `10` intentionally omits javac's pre-JLS-8
`compiler.err.type.var.more.than.once` diagnostic: JLS 18 inference
(Java 8+) defaults unconstrained type variables to their declared bound
or `Object`, while inference bound conflicts are covered by
`J10002 IncompatibleInferenceBounds` and
`J10003 InferredTypeViolatesBounds` (`REQ-2304`, `REQ-7909`).

## Boundary

- Emission spans three stages:
- `vlie-syntax-check-java` (`poly_context.rs`) emits `J10005` and
  `J10006`.
- `vlie-analysis` (`semantic/java/generics.rs`, `CreationFormCheck`)
  emits `J10001` for diamond creations that also write explicit
  constructor type arguments (`new <A> Box<>`).
- `vlie-inference-bodies` emits `J10001` (`walk/call.rs`,
  `walk/expr.rs`), `J10002` and `J10003` (constraint solving and bound
  checking), `J10004` (`walk/flow.rs`), and `J10008` (`walk/flow.rs`).
- `vlie-inference-invocation-checks` (`functional_argument_checks.rs`)
  and `vlie-inference-candidate-preparation`
  (`candidate_diagnostics.rs`) emit `J10007`.
- Each inference failure pins the unsolved variable or expression to
  `TypeKind::Error` (or falls back to bounds) so sibling solving and
  body typing continue.
- All theme `10` codes have `Error` severity and no lint category.

## Behaviour

### J10001 DiamondInferenceFailure

- **Severity**: Error
- **javac ref:** `compiler.err.cant.apply.diamond.1`,
  `compiler.err.cant.apply.diamond`
- **Message**:
  `"Cannot infer type arguments for the diamond '<>'. Supply explicit type arguments."`

Emitted by `vlie-inference-member-attribution` (`call.rs`),
`vlie-inference-bodies` (`expr.rs`) and
`vlie-analysis-declarations-java` (`generics.rs`):

- **Non-generic class**: fires on `new Foo<>` when the resolved class
  declares no type parameters (REQ-6019, REQ-6020).
- **Explicit constructor type arguments with diamond**:
  `CreationFormCheck` (`generics.rs`) reports `new <A> Box<>` (JLS 15.9,
  javac's `cant.apply.diamond.1` with `diamond.and.explicit.params`,
  REQ-6019, REQ-6020).
- **Generic constructor selection and applicability (JLS 15.9.3)**:
  across multiple constructors, diamond selection applies no arity
  pre-filter before reporting `J10001` (`Resolve.resolveDiamond` wraps
  `WRONG_MTHS` as `cant.apply.diamond`, whereas plain calls isolate a
  lone arity-matching overload to `J11003`). It fires when no
  constructor applies across multiple constructors
  (`cant.apply.diamond`) or when the sole constructor rejects the
  argument count or an argument whose parameter mentions a class type
  parameter (`cant.apply.diamond.1`, REQ-5498; a single constructor
  rejecting an argument whose parameter mentions no type parameter
  reports `J11003` or `J11004` instead). When a constructor matches,
  applicability inference solves the class's type parameters from
  arguments alone (JLS 18.5.1), constraining constructor parameters by
  each result of reference conditional and `switch` arguments (REQ-5642,
  REQ-5872), and fires when every arity-matching constructor yields a
  contradictory bound set (REQ-5500); a contradiction arising only
  against the target type reports `J08001`.
- **Anonymous class diamond (JLS 15.9.5)**: runs the same constructor
  selection and applicability inference (REQ-5545) and fires when an
  inferred class type argument is non-denotable (a capture or an
  intersection, such as `new Box<>(flag ? 1 : "s") {}`, REQ-5633,
  REQ-5642), matching javac's `Check.checkDiamondDenotable`. A creation
  that applies only by an unchecked conversion has the erased class as
  its type, so no argument is checked and the anonymous class extends
  the raw class (JLS 15.12.2.6, 18.5.2.1).

### J10002 IncompatibleInferenceBounds

- **Severity**: Error
- **javac ref:** `compiler.err.cant.apply.symbol`,
  `compiler.err.cant.apply.symbol` with
  `compiler.misc.infer.no.conforming.assignment.exists`, and
  `compiler.err.prob.found.req` with
  `compiler.misc.incompatible.bounds`,
  `compiler.misc.incompatible.eq.bounds`,
  `compiler.misc.incompatible.upper.bounds`, or
  `compiler.misc.invalid.mref` where the inferred type is a method
  reference's receiver
- **Message**:
  `"Cannot infer a consistent type: the inference variable has incompatible bounds. Provide explicit type arguments to resolve the constraints."`

Emitted by `vlie-inference-bodies`. The constraint solver collects
per-variable equality, upper, and lower bounds from
argument-to-parameter and return-to-target constraints, incorporates
them (crossing bounds and occurs checks), and reports inconsistent bound
sets (REQ-4601):

- Proper upper bounds containing two unrelated class types with no
  greatest lower bound (JLS 5.1.10, REQ-5522, `CheckUpperBounds`).
- Conflicting equality bounds, including two fresh captures of one
  wildcard argument meeting an invariant type variable (`m(list, list)`
  for `<T> void m(List<T>, List<T>)`, REQ-5632).
- Target-type constraints in an assignment or return context whose
  reduced bounds contradict consistent argument bounds
  (`List<Integer> l = one("x")`, javac's `prob.found.req` with
  `incompatible.bounds`), whereas a return type that cannot fit the
  target for any instantiation reports `J08001` (REQ-2464).
- A contradiction derived through a variable-to-variable declared bound
  (such as `<T, U extends T> m(U, List<T>)` called with
  `("s", List.of(1))`, REQ-5849), attributed as an incorporated bound
  conflict (`incompatible.bounds`) rather than `J10003`.

Calls with unknown or `Error` argument types are skipped. An invocation
whose overload diagnosis has already reported that no candidate applies
is typed through a recovery candidate. Inference of that candidate
reports no additional bound failure, and a contradictory recovery
solution carries an erroneous result to its consumers (JLS 15.12.2,
18.5.2.1, SPC-0550). For example, when a release-8 stream's mapper calls
an unavailable method, javac reports the missing method and the
inapplicable collector without an additional inference error.

### J10003 InferredTypeViolatesBounds

- **Severity**: Error
- **javac ref:** `compiler.err.cant.apply.symbol`,
  `compiler.err.prob.found.req` (fragment
  `compiler.misc.incompatible.bounds`)
- **Message**:
  `"The inferred type does not conform to the declared bound(s). Supply an explicit type argument within the bound."`

Emitted by `vlie-inference-bodies`. Each inferred type argument of a
solved generic invocation is checked against its type parameter's
declared upper bounds; a solution that is not a subtype of a concrete
resolved bound fires at most once per type parameter (REQ-4602).
Unresolved bounds, `Error` solutions, and generic instance methods
reached through raw types (which erase per JLS 4.8, REQ-2347, leaving
argument mismatches to `J11003`) are skipped. For a generic constructor
(including in anonymous creations and enum constants), an argument for a
parameter typed by the constructor's own type parameter that falls
outside a concrete declared bound also fires `J10003` (REQ-5685, JLS
18.3.1). A nested generic invocation whose declared bound contradicts
the enclosing call's bounds also reports `J10003` at the enclosing
invocation (REQ-5731). When a declared-bound violation arises during
invocation type inference after applicability selection—such as from an
implicitly typed lambda not pertinent to applicability—javac reports
`prob.found.req` with `incompatible.bounds`, while Vlie still attributes
it to `J10003`.

### J10004 CannotInferLocalVariableType

- **Severity**: Error
- **javac ref:** `compiler.err.cant.infer.local.var.type`
- **Message**:
  `"Cannot infer the type of this local variable from its initializer. Give it an explicit type."`

Emitted by `vlie-inference-expressions` (`flow.rs`). Fires on a Java
`var` declaration whose initializer has no denotable standalone type —
`null`, a lambda, a method reference, a bare array initializer `{}`, or
a `void` invocation — or whose initializer references the declared
variable itself outside a lambda or class body (`var x = m(x);`, javac's
`compiler.misc.local.self.ref`) (REQ-4603). A variable after the first
of a `var` declaration is inferred from its initializer with brackets
too, so `var h = 1, i[] = {2};` reports `i`, while brackets on the first
make it an array. The range covers the declaration's header, and
`reported_at` holds the variable's name, where javac reports it.

### J10005 UnexpectedLambda

- **Severity**: Error
- **javac ref:** `compiler.err.unexpected.lambda`
- **Message**:
  `"A lambda can't appear here, where no target type gives it a functional interface. Assign it, pass it, or cast it first."`

Emitted by syntax analysis (`UnexpectedFunctionalExpression` in
`vlie-parse-queries/src/analysis/java/poly_context.rs`). Fires when a
lambda expression (through any surrounding parentheses) stands as an
operand of a unary, postfix, binary, or `instanceof` operator, or as the
qualifier of a field access, method call, or array access, where no
assignment, invocation, or cast provides a target functional interface
(REQ-5412, JLS 15.27).

### J10006 UnexpectedMethodReference

- **Severity**: Error
- **javac ref:** `compiler.err.unexpected.mref`
- **Message**:
  `"A method reference can't appear here, where no target type gives it a functional interface. Assign it, pass it, or cast it first."`

Emitted by syntax analysis (`UnexpectedFunctionalExpression` in
`vlie-parse-queries/src/analysis/java/poly_context.rs`). Fires when a
method reference (through any surrounding parentheses) stands as an
operator operand or member/array-access qualifier where no target
functional interface reaches it (REQ-5413, JLS 15.13).

### J10007 LambdaBodyNeitherValueNorVoidCompatible

- **Severity**: Error
- **javac ref:**
  `compiler.err.lambda.body.neither.value.nor.void.compatible`
- **Message**:
  `"This lambda body returns a value on one path and nothing on another, so it fits no function type. Return a value on every path, or on none."`

Emitted by `vlie-inference-invocation-checks`
(`functional_argument_checks.rs`) and
`vlie-inference-candidate-preparation` (`candidate_diagnostics.rs`).
Fires on the block body of an implicitly typed lambda argument with one
or more parameters written without types or declared `var`, or any
result lambda of a non-pertinent conditional or switch argument. A poly
argument containing an implicitly typed lambda is non-pertinent as a
whole, including explicitly typed result lambdas. The block contains a
value `return expr;` and either a bare `return;` or can complete
normally (excluding nested lambdas and class bodies) when a candidate
function type returns a value or an uninferred type (REQ-5520, JLS
15.27.2). Direct explicitly typed and zero-parameter lambdas,
`void`-returning targets, and lambdas outside invocations are checked by
the lambda-return codes `J08009` and `J08042`–`J08044`, `J08048`. With a
single candidate, one of them (REQ-6768) or `J11003` for a generic
candidate (REQ-5638) also fires; with multiple candidates of the
argument count, `J10007` fires once when at least one expects a value
return, alongside `J11002` when no candidate remains applicable
(REQ-5520). `J10007` is an inference-stage diagnostic because javac logs
`lambda.body.neither.value.nor.void.compatible` only inside
`DeferredAttr`'s structural check against a non-`void` descriptor;
consequently, a lambda argument whose enclosing call cannot be typed
emits no `J10007`.

### J10008 PatternTypeCannotInfer

- **Severity**: Error
- **javac ref:** `compiler.err.pattern.type.cannot.infer`
- **Message**:
  `"The type arguments of record pattern '{0}' can't be inferred from the type it matches. Write them out, or match a type they fit."`,
  where `{0}` is the record pattern's type name.

Emitted by `vlie-inference-expressions` (`flow.rs`). When a raw generic
record pattern matches a parameterized supertype, JLS 18.5.5 equates
each bare type parameter in the record's supertype clause with the
matched type's corresponding argument (REQ-5482). Fires at the pattern
when a type parameter is equated to two different arguments or to an
argument outside a concrete declared bound; wildcard arguments,
unrelated matched types, and unreadable bounds are left unchecked.
Compatible arguments projected from the matched supertype supply the
record's component types for inference and switch coverage. Matching a
non-generic supertype leaves each unconstrained parameter at its
declared wildcard bound.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                      | What the fixture shows                                                                                                                                                                                                                                                                     |
| -------- | -------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `J10002` | `local-overloaded-reference`                                   | near miss: A bound reference on a local class selects the overload matching the inferred function parameters.                                                                                                                                                                              |
| `J10002` | `nested-mapped-list`                                           | near miss: A mapper producing `List<A>` determines `A` before another lambda consumes it.                                                                                                                                                                                                  |
| `J10002` | `nested-entry-callbacks`                                       | near miss: The input of an outer callback determines both element types of a nested entry adapter.                                                                                                                                                                                         |
| `J10002` | `nested-unfold-result`                                         | near miss: A pending lambda keeps the variables of nested result calls until its inputs are fixed.                                                                                                                                                                                         |
| `J10003` | `recursive-stream-capture`                                     | near miss: The capture of an upper-bounded wildcard retains its recursive declared bound both directly and through a generic receiver.                                                                                                                                                     |
| `J10003` | `lambda-on-captured-receiver`                                  | near miss: A lambda passed to a method of a capture variable, type variable or intersection receiver takes the capture of the wildcard-parameterized bound.                                                                                                                                |
| `J10003` | `lambda-wildcard-bound-mismatch`                               | An implicitly typed lambda returning a standalone wildcard-typed expression (`Class<? extends CharSequence>`) fails inference when the wildcard bound violates the target type parameter's declared bound (`B extends Number`).                                                            |
| `J10003` | `implicit-lambda-bound-mismatch`                               | An implicitly typed lambda returning a plain non-wildcard type (`String`) fails invocation type inference when the return type violates the target type parameter's declared bound (`B extends Number`).                                                                                   |
| `J10001` | `non-generic-class`                                            | `new Foo<>()` puts a diamond on a source class with no type parameters                                                                                                                                                                                                                     |
| `J10001` | `non-generic-member-class`                                     | `new Outer.Inner<>()` puts a diamond on a static member class with no type parameters                                                                                                                                                                                                      |
| `J10001` | `jdk-non-generic-class`                                        | `new String<>()` puts a diamond on a JDK class with no type parameters                                                                                                                                                                                                                     |
| `J10001` | `generic-class`                                                | near miss: `new Box<>("ok")` infers a generic class's type argument                                                                                                                                                                                                                        |
| `J10001` | `generic-class-in-argument`                                    | near miss: a diamond nested in a constructor argument infers from the parameter type                                                                                                                                                                                                       |
| `J10001` | `generic-local-class`                                          | near miss: a diamond on a generic local class, `new TestArrayList<>()` for `class TestArrayList<E>` declared in the method                                                                                                                                                                 |
| `J10001` | `non-generic-local-class`                                      | a diamond on a local class that declares no type parameters                                                                                                                                                                                                                                |
| `J10001` | `constructor-overloads-reject`                                 | no constructor of several applies to a diamond's arguments, one of them set aside only by its arity                                                                                                                                                                                        |
| `J10001` | `constructor-names-member-type`                                | near miss: diamonds of a nested class whose constructor names a sibling member type, `Async(Weigher<K, V>)`, given method type variables                                                                                                                                                   |
| `J10001` | `constructor-arity`                                            | a diamond's only constructor, or its default one, takes another number of arguments                                                                                                                                                                                                        |
| `J10001` | `inferred-bounds-contradict`                                   | a diamond's arguments alone bound a class type parameter above by its declared bound and below by an unrelated class, or make it equal two classes                                                                                                                                         |
| `J10001` | `inferred-bounds-hold`                                         | near miss: diamonds whose arguments meet the bounds, wildcard and target-informed diamonds, poly arguments, a generic constructor and an anonymous class's diamond                                                                                                                         |
| `J10001` | `anonymous-non-denotable-argument`                             | an anonymous class's diamond infers a capture from a `List<?>`, a `List<? extends Number>` and a `Map<?, ?>` argument                                                                                                                                                                      |
| `J10001` | `anonymous-poly-conditional-intersection`                      | an anonymous class's diamond passed `flag ? 1 : "s"` infers the intersection of the arms' supertypes                                                                                                                                                                                       |
| `J10001` | `poly-argument-retyped-against-class-parameters`               | near miss: `Optional.empty()` as an arm of a conditional passed to a diamond's `Optional<Loader<K, V>>` parameter, and a generic call taking a lambda as a diamond's only argument                                                                                                         |
| `J10001` | `anonymous-poly-conditional-denotable`                         | near miss: arms of one class, and a `Box<Object>` target, infer a type a program can write                                                                                                                                                                                                 |
| `J10001` | `anonymous-denotable-arguments`                                | near miss: anonymous classes' diamonds inferring classes, wildcard-parameterized types, from wildcard targets and for interfaces                                                                                                                                                           |
| `J10001` | `anonymous-unchecked-argument`                                 | near miss: an anonymous class's diamond passed a raw argument beside a captured one, with and without a target, has the erased class as its type (REQ-5633)                                                                                                                                |
| `J10001` | `captured-argument`                                            | near miss: diamonds whose constructor names a class type parameter as a type argument of a parameter take a `CompletionStage<?>`, a `CompletionStage<? extends Number>` and a `Publisher<? extends Source>` beside `identity()`, returned, assigned and passed on (REQ-5688)               |
| `J10001` | `capture-bound-names-another-capture`                          | near miss: `new PublisherPartBuilder<>(name, entity)` with a `PublisherEntity<?, ?>` for `<T, P extends Publisher<T>>`: `P`'s capture is bounded by `Publisher<CAP of T>` (JLS 5.1.10, REQ-5738)                                                                                           |
| `J10002` | `conflicting-equality-bounds`                                  | invariant `Box<X>` arguments force `X` to two different classes                                                                                                                                                                                                                            |
| `J10002` | `one-of-two-variables-conflicts`                               | of two inference variables, `X` is forced to two classes while `Y` agrees                                                                                                                                                                                                                  |
| `J10002` | `conflicting-upper-and-lower-bounds`                           | `List<? super X>` bounds `X` above by `String` while an `int` argument bounds it below by `Integer`                                                                                                                                                                                        |
| `J10002` | `unrelated-class-upper-bounds`                                 | two `List<? super S>` arguments bound `S` above by `Integer` and by `String`, beside an overload of another arity                                                                                                                                                                          |
| `J10002` | `two-captures-of-one-argument-type`                            | `m(list, list)` for `<T> void m(List<T>, List<T>)` with a `? super`, a `? extends` and two `?` arguments                                                                                                                                                                                   |
| `J10002` | `captures-meet-through-wildcards`                              | near miss: captures that meet a variable through wildcard parameters, as a lower bound, or one argument alone, and JDK calls such as `Collections.copy` and `Collections.swap`                                                                                                             |
| `J10002` | `upper-bounds-with-a-glb`                                      | near miss: upper bounds a class and its superclass, a class and an interface, and `Object`, and a declared bound met by a supertype's argument                                                                                                                                             |
| `J10002` | `agreeing-equality-bounds`                                     | near miss: both invariant arguments force `X` to the same class                                                                                                                                                                                                                            |
| `J10002` | `unconstrained-variable-resolves-to-object`                    | near miss: a variable no argument or target bounds resolves to `Object`                                                                                                                                                                                                                    |
| `J10002` | `upper-bounds-resolve-to-their-glb`                            | near miss: a variable with two proper upper bounds resolves to their intersection                                                                                                                                                                                                          |
| `J10002` | `lambda-returning-null-or-only-throwing-bounds-nothing`        | near miss: a variable whose only lower bound comes from a lambda returning `null` or only throwing resolves from its other bounds, to `Object` with none (JLS 15.27.3, 18.4)                                                                                                               |
| `J10002` | `constructor-reference-to-outer-member-class-from-inner-class` | near miss: an inner class's constructor reference names a member class of the class around it, which is in scope (JLS 6.4.1)                                                                                                                                                               |
| `J10002` | `raw-generic-constructor-reference-joins-the-invocation`       | near miss: `stream.collect(LinkedHashMap::new, (map, w) -> map.put(w, w.length()), LinkedHashMap::putAll)`, targeted and on its own; the raw constructor reference's class variables join the invocation as a diamond's do (JLS 15.13.1, 18.2.1, REQ-5836)                                 |
| `J10002` | `qualified-array-constructor-reference`                        | near miss: a qualified or enclosing-member array constructor reference (`a.b.Outer.Enum[]::new`, `a.b.Outer.Enum[][]::new`, `Inner[]::new`) keeps every qualifier segment and resolves in body scope (JLS 15.13)                                                                           |
| `J10002` | `expression-captures`                                          | near miss: a lambda typed against `? super CAP` meets the receiver's capture, a capture's fields are its upper bound's, a cast between a capture and the variable bounding it is checked, and a reversed iterator's capture flows through a generic call (REQ-6845)                        |
| `J10002` | `nested-call-under-super-wildcard`                             | near miss: hamcrest's `assertThat(items, containsInAnyOrder(a))`, a generic call whose result meets `? super T` deeper than its own type argument; the nested call's variable takes `items`' element type as a lower bound beside `a`'s (JLS 18.5.2, REQ-5686)                             |
| `J10002` | `generic-call-argument-under-a-super-wildcard`                 | near miss: `filter(bounds, not(equalTo(Object.class)))` passes a generic call where `Pred<? super T>` is expected, beside a `Class<T>` overload; the nested call's variable grows to meet `T` (JLS 18.2.3, 18.5.1)                                                                         |
| `J10003` | `class-bound`                                                  | the type inferred from the argument isn't a subclass of the type parameter's class bound                                                                                                                                                                                                   |
| `J10003` | `interface-bound`                                              | the type inferred from the argument doesn't implement the type parameter's interface bound                                                                                                                                                                                                 |
| `J10003` | `generic-constructor`                                          | a creation, an anonymous class creation and an enum constant pass a constructor's own type parameter a `String`, a `char` and an `int` outside its bound                                                                                                                                   |
| `J10003` | `bound-of-an-enclosing-class-variable`                         | `keys.each(action)` with an `Action<Integer>` on a `Table<String>.Keys`, whose `<T extends Action<K>> void each(T)` names `Table`'s `K`; also for the `each` a subclass of `Keys` inherits                                                                                                 |
| `J10003` | `generic-constructor-within-bound`                             | near miss: generic constructors whose arguments are within an own bound, a cast `null`, an F-bounded `Comparable<T>` and a `List<T>` parameter                                                                                                                                             |
| `J10003` | `subtype-of-bound`                                             | near miss: the type inferred from the argument is a subclass of the bound                                                                                                                                                                                                                  |
| `J10003` | `nested-call-bound-meets-enclosing-bound`                      | `assertThat(strings, num(1))`: the nested call's `T extends Number` takes `Integer` from its argument and `String` from the enclosing call's `List<String>`, solved together (JLS 18.5.2, REQ-5731); near miss: a `List<Integer>`, and an unbounded nested call                            |
| `J10002` | `lambda-target-names-rigid-variable`                           | near miss: vavr's `scanRight` passes `(u, t) -> operation.apply(t, u)` against `BiFunction<? super U, ? super T, ? extends U>` naming the enclosing method's own `U`; the body's capture of `? extends U` meets only the result (REQ-5730)                                                 |
| `J10002` | `nested-call-under-f-bounded-variable`                         | near miss: vavr's `TreeSet.of(Tuple.of(1, "a"), Tuple.of(2, "b"))`, nested generic calls solved with an F-bounded `T extends Comparable<? super T>` (JLS 18.5.2)                                                                                                                           |
| `J10002` | `nested-calls-meet-at-an-intersection`                         | near miss: guava's `uniqueIndex(concat(asList(...), asList(...)), ...)`, two nested calls' variables below a `T` that resolves to `Enum<?> & Impl`, an intersection with no nullness (JLS 4.1)                                                                                             |
| `J10002` | `joined-call-beside-method-reference`                          | near miss: micronaut's `Publishers.map(sse.eventStream(request, type, errorType), Event::getData)`, a joined nested call beside a method reference whose parameter echoes the call's earlier answer and bounds nothing (JLS 18.2.1)                                                        |
| `J10002` | `lambda-returning-lambda-bounds-nothing`                       | near miss: spring's `registerBean("int", SmartInitializingSingleton.class, () -> () -> { throw ...; })` and `Runnable task = make(() -> () -> {})`: a parameterless lambda's returned lambda bounds no variable (REQ-5768)                                                                 |
| `J10002` | `fixed-variable-bound-rewritten`                               | near miss: pmd's `assertThat(annots, equalTo(Collections.singleton(new Value())))`: fixing `singleton`'s `S` rewrites `equalTo`'s lower bound `Set<S>` to `Set<Value>` in place, so `T` is the lub of `PSet<Annot>` and `Set<Value>` (JLS 18.4, REQ-5766)                                  |
| `J10002` | `receiver-call-ignores-the-enclosing-method`                   | near miss: `spec.uri(u).exchange((req, resp) -> resp)` on a captured `S extends Spec<S>`, inside a method also named `exchange`, takes `Spec`'s `exchange` as the target: a receiver call names a member of the receiver's bound, never of the enclosing scope (JLS 15.12.1)               |
| `J10002` | `exact-reference-bounds-its-input`                             | `each(Probe::one, 1)` for `<T> void each(Consumer<T>, T)` and the one `one(String)`: an exact reference's own parameter bounds `T` by `String` (JLS 18.2.1); near miss: `each(Probe::one, "text")`                                                                                         |
| `J10002` | `exact-reference-outside-a-variables-bound`                    | `values.stream().map(String::length)` over a `List<T>` with `T` unbounded or a `T extends Number`: neither bound is a `String`, which the reference takes as its receiver (JLS 15.13.1, 18.2.1)                                                                                            |
| `J10002` | `overloaded-reference-unboxes-and-widens`                      | near miss: an overloaded inexact reference to a method taking `long` accepts a generic callback input inferred as `Integer`, including from an `int` argument (JLS 5.3, 18.5.2.2); constructor, varargs, bound wildcard and multi-argument references use the same conversion.             |
| `J10002` | `overloaded-reference-result-bounds`                           | an inexact callback returning `List<String>` gives `R = String` while a separate argument gives `Integer <: R`, or two callbacks give `R = String` and `R = Long` (JLS 18.3)                                                                                                               |
| `J10002` | `deferred-callback-result-bounds`                              | a generic method reference or implicitly typed lambda determines an invariant callback result `List<String>` while another argument gives the same element variable an incompatible `Integer` lower bound (JLS 18.3, 18.5.2.2)                                                             |
| `J10002` | `capture-keeps-a-narrower-type-variable`                       | near miss: `upstream.cached().flatMap(f)` for `Stream<? extends T>` with `<T extends Node>` and a `Function<? super T, ...>`: the capture is bounded by `T`, the narrower of `T` and the declared `Node`, whatever nullness each spells (JLS 4.1, 5.1.10)                                  |
| `J10002` | `capture-meets-an-unrelated-variable`                          | near miss: `upstream.head()` returned as `B` and `upstream.flatMap(f)` for `Stream<? extends B>` with an unbounded `B` and `Stream<T extends Node>`: the capture is bounded by `B & Node`, since neither bound is a subtype of the other (JLS 5.1.10)                                      |
| `J10002` | `distinct-caller-variables-in-an-equality`                     | `same(x, y)` for `<A> void same(Box<A>, Box<A>)` with a `Box<Cursor<X>>` and a `Box<Cursor<Y>>`: two distinct caller type variables give `A` incompatible equality bounds (JLS 18.2.4); near miss: `same(x, again)` with two `Box<Cursor<X>>`                                              |
| `J10002` | `joined-call-beside-unknown-argument`                          | near miss: micronaut's `traceBeanCollection(type, qualifier, registrations.stream().map(BeanRegistration::getBean).collect(Collectors.toList()))`: a nested call whose own argument is unknown still joins, and what it doesn't know bounds nothing                                        |
| `J10002` | `rejected-overload-recovery`                                   | near miss: A receiver call whose generic overload set is rejected reports J11002 without an additional bound error or a type mismatch from a contradictory recovery solution.                                                                                                              |
| `J10002` | `conflict-through-a-variable-bound`                            | `m("s", li)` for `<T, U extends T> m(U, List<T>)` and a `List<Integer>`: the bounds conflict only through `U <: T`, javac's `incompatible.bounds` (JLS 18.3.1, REQ-5849); near miss: a `List<Object>`                                                                                      |
| `J10002` | `nested-call-resolved-eagerly`                                 | near miss: `take(pick(a, b))` with an `ArrayList<String>` and an `ArrayList<Integer>`, whose lower bounds JLS 18.5.2.1 resolves before `take` meets them, and `long x = pick(1, 2)` (REQ-5845)                                                                                             |
| `J10002` | `captured-method-reference-result`                             | from Java 26, a method reference returning `List<?>` bounds `T` by its capture, which contradicts the target `Set<O>` or `List<String>` (JLS 18.2.1, 18.5.2.1)                                                                                                                             |
| `J10002` | `kotlin-declared-variance`                                     | `pass(cats, animals)`, `keep(cats, animal)` and `pick(number, decimal)` over a Kotlin `Producer<out T>`, `Consumer<in T>` and the standard library's `Pair<out A, out B>`: javac reads their parameters as invariant, so each argument pins `T` to its own class                           |
| `J10002` | `kotlin-declared-variance-is-invariant`                        | near miss: `id(consumerOfAnimal, cat)` for `<T> Consumer<T> id(Consumer<T>, T)` over a Kotlin `Consumer<in T>` infers `T = Animal` from the consumer, as javac does                                                                                                                        |
| `J10003` | `block-lambda-returning-a-literal-solves-its-result`           | near miss: a block lambda's `return 21;` bounds the result variable by `Integer`, the boxed type of the literal                                                                                                                                                                            |
| `J10003` | `intersection-bounded-type-variable-argument`                  | near miss: a class type variable bounded by `Future<Integer> & Settable<Integer>` meets a method type variable with the same intersection bound, reaching each component through its own bounds (JLS 4.10.2)                                                                               |
| `J10003` | `generic-method-of-a-raw-type`                                 | near miss: `<U extends T> void put(U u)` called through a raw `Box` with a `String` and through a raw `Outer.In` with a `1`, the method erased whole, so no type variable is inferred (JLS 4.8)                                                                                            |
| `J10003` | `f-bounded-capture-bounds-itself`                              | near miss: `take(any)` and `new Box<>(any)` for `<T, S extends Self<T, S>>` with a `Self<T, ?>`, whose capture of `?` is bounded by `Self<T, CAP>` (JLS 5.1.10, REQ-5786)                                                                                                                  |
| `J10003` | `capture-inside-its-own-class`                                 | near miss: `put(map.getKey(i), ..)` inside `Counts<K>` for a `Counts<? extends K>`, whose capture is bounded by the class's own `K` (JLS 5.1.10, REQ-5804)                                                                                                                                 |
| `J10003` | `raw-type-meets-bound-unchecked`                               | `list(String.class)` for `<T extends Describable<T>>`, and as a near miss `list(Property.class)` with a raw `Property` whose erased supertypes reach `Describable` (JLS 4.8, REQ-5810)                                                                                                     |
| `J10003` | `generic-method-of-a-raw-local-or-anonymous-subclass`          | near miss: an unqualified `put("x")` in a local class and in an anonymous class extending a raw `Box` calls the erased method, which infers no type variable (JLS 4.8)                                                                                                                     |
| `J10003` | `class-after-the-first-bound`                                  | near miss: `<Z extends A & B>` with two classes, whose bound javac drops after J14009, infers `Z` from `m(new A(), new B())` alone, and only returning it as an unrelated `T` reports J08001                                                                                               |
| `J10003` | `same-for-every-declaration-origin`                            | `Collections.max`-shaped `<T extends Comparable<? super T>> T max(List<T>)` called with a `List<Object>`, with the method declared in source, in a class file and in Kotlin, reported on the same line for each (REQ-5843)                                                                 |
| `J10003` | `kotlin-jvm-name-and-property-bounds`                          | Java calls to Kotlin `@JvmName`-renamed generic functions and generic extension-property getters on both a file facade and a class reject an `Unrelated` argument outside `T : Base` while accepting `Sub`                                                                                 |
| `J10003` | `caller-type-param-violates-callee-bound`                      | passing a caller method's unbounded `Class<U>` to an inherited `<A extends Annotation> A getAnnotation(Class<A>)` violates the callee bound, while a bounded caller `<A extends Annotation>`, self-recursive bounded call, local generic constructor and shadowed local `<T>` stay clean   |
| `J10004` | `null-initializer`                                             | `var x = null;` has no type to infer                                                                                                                                                                                                                                                       |
| `J10004` | `lambda-initializer`                                           | `var y = () -> 1;` has no target type for the lambda                                                                                                                                                                                                                                       |
| `J10004` | `array-initializer`                                            | `var z = {};` has no target type for the array initializer                                                                                                                                                                                                                                 |
| `J10004` | `array-initializer-after-a-later-var-name`                     | `var h = 1, i[] = {2};` infers `i` from its initializer, beside `J02001`                                                                                                                                                                                                                   |
| `J10004` | `method-reference-initializer`                                 | `var m = T::v;` has no target type for the method reference                                                                                                                                                                                                                                |
| `J10004` | `void-call-initializer`                                        | `var c = v();` initializes from a `void` call                                                                                                                                                                                                                                              |
| `J10004` | `cast-initializer`                                             | near miss: a cast gives a lambda and `null` a type to infer                                                                                                                                                                                                                                |
| `J10004` | `assignment-initializer`                                       | near miss: an assignment expression gives `var` its left-hand variable's type                                                                                                                                                                                                              |
| `J10001` | `diamond-with-explicit-type-arguments`                         | `new <Integer> Box<>()`                                                                                                                                                                                                                                                                    |
| `J10004` | `initializer-reads-the-variable`                               | `var total = echo(total);`                                                                                                                                                                                                                                                                 |
| `J10005` | `lambda-as-an-operand`                                         | a lambda as the operand of `instanceof`                                                                                                                                                                                                                                                    |
| `J10005` | `lambda-as-a-qualifier`                                        | `(() -> {}).run()`                                                                                                                                                                                                                                                                         |
| `J10005` | `functional-expressions-with-a-target`                         | near miss: lambdas and method references assigned, parenthesized, cast, as conditional operands, as a cast qualifier and as an argument                                                                                                                                                    |
| `J10006` | `method-reference-as-an-operand`                               | `!(Pipeline::size)`                                                                                                                                                                                                                                                                        |
| `J10006` | `method-reference-as-a-qualifier`                              | `(Pipeline::size).toString()`                                                                                                                                                                                                                                                              |
| `J10007` | `argument-returns-with-and-without-a-value`                    | a lambda argument for a `Function` with a `return;` and a `return x.trim();`                                                                                                                                                                                                               |
| `J10007` | `returns-of-nested-bodies`                                     | near miss: the `return;` statements are a nested lambda's and an anonymous class method's                                                                                                                                                                                                  |
| `J10007` | `overloaded-call`                                              | the argument for overloads taking a value-returning and a `void` function type                                                                                                                                                                                                             |
| `J10007` | `generic-function-type`                                        | an implicitly typed direct lambda or conditional/switch result lambda returning a value on some paths with a bare return or normal completion, against a generic value-returning function type                                                                                             |
| `J10007` | `poly-value-target`                                            | A non-pertinent conditional or switch argument contains a neither-compatible lambda against a value-returning target, including an explicitly typed result lambda.                                                                                                                         |
| `J10007` | `explicitly-typed-or-void-target`                              | near miss: an explicitly typed argument for a `Function` and an implicitly typed one for a `Consumer`, each `J08009` alone                                                                                                                                                                 |
| `J10008` | `argument-outside-bound`                                       | a raw `Measure<T extends Number>` pattern matching a `Shape<String>`                                                                                                                                                                                                                       |
| `J10008` | `inferable-patterns`                                           | near miss: the pattern matching a `Shape<Integer>`, a `Shape<?>` and an `Object`, and a raw `Box<T>` pattern a `Shape<String>`                                                                                                                                                             |
| `J10002` | `callback-target-not-taken-from-the-first-overload`            | near miss: `annotate(Deprecated.class, builder -> ...)` against `annotate(String, Consumer<Builder<T>>)` declared before `annotate(Class<T>, Consumer<Builder<T>>)`; the lambda is typed only against the chosen method, whose `T` is `Deprecated` (JLS 15.12.2.2, REQ-5829)               |
| `J10002` | `wildcard-argument-capture-reaches-the-lambda`                 | near miss: `map(pub, value -> unbox(value))` with a `Pub<?>` argument; the lambda's parameter is the wildcard's capture, never `Object` (JLS 5.1.10, 18.5.2.2, REQ-5835)                                                                                                                   |
| `J10002` | `unjoined-lambda-adds-no-provisional-type`                     | near miss: `printList((Collection<?>) value, null, obj -> write(obj))` with no nested call; the lambda adds only its body's constraints to `T` (JLS 18.2.1, REQ-5832)                                                                                                                      |
| `J10002` | `throwing-explicit-lambda-adds-no-result-bound`                | near miss: `select((Ty element) -> { count++; throw ...; })` against `<R extends El> select(Filter<R>)` whose method returns `boolean`; the body has no result expression, so it adds no constraint (JLS 15.27.2, 18.2.1, REQ-5871)                                                        |
| `J10002` | `lambda-without-result-fits-any-result`                        | near miss: a block lambda that only throws, explicitly or implicitly typed, against a `boolean` and an `Object` result and a bounded or unbounded variable, and one that also returns `true` (JLS 15.27.2, 18.2.1, REQ-5871)                                                               |
| `J10002` | `nested-call-resolved-eagerly-in-a-lambda-result`              | near miss: `toLong(x -> pick(1, 2), "s")` and `anyList(x -> pick(strings, numbers), "s")`; JLS 18.5.2.1 resolves `pick`'s variable before it meets a primitive target or one whose lower bounds are two parameterizations of `ArrayList`, as for `size(pick(strings, numbers))` (REQ-5830) |
| `J10002` | `nested-nullable-type-argument`                                | near miss: an exact reference to a method taking `Supplier<@Nullable String>` against `Supplier<String>`; nullness below the top level decides nothing (REQ-5850)                                                                                                                          |
| `J10002` | `not-null-array-element-of-an-exact-reference`                 | near miss: an exact `this::` reference to a `String...` or `String[]` method, whose own parameter's element carries no nullness that decides the bound (REQ-5850)                                                                                                                          |
| `J10002` | `nullness-only-wildcard-bound-mismatch`                        | near miss: `? extends` and `? super` bounds that differ from the argument only in nullness (REQ-5850)                                                                                                                                                                                      |
| `J10002` | `lambda-result-against-target-for-every-declaration-origin`    | `ex.submit(() -> "x")` assigned to `Future<Integer>`, with the method declared in source, in a class file and in Kotlin, reported on the same line for each (REQ-5843)                                                                                                                     |
| `J10002` | `target-bounds-contradict-the-arguments`                       | `one("x")` assigned to or returned as `List<Integer>`, and `id("x")` assigned to `Integer`; `one(1)` assigned to `Set<Integer>` and `List.of(1)` to `String` stay `J08001`, because their return types fit no instantiation (REQ-2464)                                                     |
| `J10001` | `diamond-arguments-of-a-nested-call-record-final-types`        | near miss: `new Holder<>(List.of(new First<>(), new Second<>()))` with `Holder(List<Binder<Object>>)`; `List.of` records `List<Binder<Object>>` from the enclosing inference, with no inference variable left in it (JLS 18.5.2, REQ-5831)                                                 |
| `J10002` | `nested-variable-the-return-type-does-not-reach`               | near miss: `take(keep("a", new ArrayList<>()))` against `take(String)` and `take(Integer)`, where `keep`'s self-bounded `E` is reached by nothing `keep` returns; the nested context joins each candidate minimized to `R` (JLS 18.5.2, REQ-5830)                                          |
| `J10002` | `outer-callback-waits-for-a-nested-callback`                   | near miss: `outer(make(i -> "x" + i), t -> t.length())`; `make`'s callback decides `U`, which `T` equals, so it is attributed first and `t` is a `String` (JLS 18.5.2.2, REQ-5832)                                                                                                         |
| `J10002` | `callback-of-a-call-in-a-lambda-result-informs-the-outer-call` | near miss: `run(s -> make(i -> s + i), t -> t.length())`; the callback of the call the first lambda returns is attributed in the outer invocation's order, so `T` is `String` (JLS 18.5.2.2, REQ-5832)                                                                                     |
| `J10002` | `numeric-conditional-lambda-return`                            | near miss: `Collectors.toMap(k -> k, k -> flag ? f : d)` returned as a `Map<String, Double>`, where the numeric conditional of a `float` and a `double` is a `double` that boxes to `Double`                                                                                               |
| `J10002` | `numeric-conditional-is-one-lambda-result`                     | near miss: a lambda body `zero ? 0.0f : 1.0` or `zero ? 0 : weight()` for a `Map<String, Double>`: a literal operand is numeric too, so the body is one `double` result (JLS 15.25.2)                                                                                                      |
| `J10002` | `numeric-conditional-lambda-result-promotes`                   | `zero ? 0.0f : 1.0` for a `Map<String, Float>` and `zero ? 0 : 1L` for a `Map<String, Integer>`: the promoted `Double` or `Long` is the variable's one lower bound                                                                                                                         |
| `J10002` | `primitive-array-generic-varargs`                              | near miss: `Arrays.asList(key)` with `key` a `byte[]` returned as a `List<byte[]>`, because a primitive array passes as one element of `T...`                                                                                                                                              |
| `J10002` | `qualified-new-outer-generic-call`                             | near miss: `lookup(QualifiedNewOuter.class).new Inner(1)`, where the generic call that qualifies the creation infers `T` as the outer class                                                                                                                                                |
| `J10002` | `record-secondary-ctor-canonical-ref`                          | near miss: `map(Result::new)` over `String` items, where the record declares a secondary `int` constructor beside its canonical `String` one                                                                                                                                               |
| `J10002` | `varargs-constructor-ref-same-arity`                           | near miss: `map(Event::new)` over a `Stream<String>`, where `Event`'s only constructor takes `String...` and applies by variable-arity invocation                                                                                                                                          |
| `J10002` | `target-contradicts-a-fixed-arity-varargs-call`                | `Integer i = m("s", null)` for `<T> T m(T t, Object... xs)`, unqualified and qualified: the call applies by fixed arity, so the target's contradiction is its inference failure, with no `J11008` beside it                                                                                |
| `J10002` | `target-contradicts-an-ambiguous-call`                         | `String s = m(new K(), new K())` between two generic `m` neither more specific: the ambiguity is `J11006`, and the first method's inference against the target fails at the call's `(`                                                                                                     |
| `J10001` | `diamond-callback-attributed-against-the-chosen-constructor`   | near miss: `new Task<>(s -> s.length())` and `new Task<>(Integer::valueOf)` against `Task(Supplier<T>)` and `Task(Function<String, T>)`; the diamond selects its constructor per candidate and attributes the callback against it, so `T` is `Integer` (JLS 15.9.3, 18.5.2.2, REQ-5832)    |
| `J10001` | `simultaneous-forward-capture-conversion`                      | near miss: `new Factory<>(p)` with `p` a `Provider<?, ?, ?>` whose type parameters bound each other forward, so capture conversion gives all three captures at once                                                                                                                        |
| `J10001` | `hidden-constructor-diamond`                                   | a diamond of a class with only private constructors passes a lone one no argument or one outside the bound, or compares several                                                                                                                                                            |
| `J10001` | `mutually-f-bounded-capture`                                   | near miss: `new Extractor<>(create())` and `new Extractor<>(s)` with a `Show<?, ?>` for `<S extends Shape<S, P>, P extends Para<S, P, ...>>`: the captures name each other (JLS 5.1.10)                                                                                                    |
| `J10001` | `mutually-f-bounded-capture-chain`                             | near miss: `new Holder<>(s)` where each of three type parameters is bounded by a type naming all three; a capture reached through a third is still the final one (JLS 5.1.10)                                                                                                              |
| `J10002` | `raw-in-nested-type-argument`                                  | `Box<List>`, `Box<? extends List>`, `Box<RawSubList>`, and `Box<List[]>` passed to `Box<List<T>>`, `Box<? extends List<T>>`, and `Box<? extends List<T>[]>`: raw-to-parameterized conversion is disallowed under JLS §18.2.3 subtyping and §18.2.4 equality                                |

### Target-type contradiction positioning (`J10002`)

Target-context `J10002` fires at the invocation's `(`, so it stands
beside a `J11006` reported at the call start when an ambiguous call
still infers its first applicable candidate against the target. It fires
whenever call diagnosis selected an applicable candidate (including
variable-arity applied by fixed arity) and never when the call was typed
only through recovery.

## Failure paths

| Code     | Recovery                                                                                                                  |
| -------- | ------------------------------------------------------------------------------------------------------------------------- |
| `J10001` | infer to the bounds or `Object`, or pin the failing variable to `TypeKind::Error` and fall back to the explicit supertype |
| `J10002` | pin the offending variable to `TypeKind::Error` and keep solving the others                                               |
| `J10003` | clamp the inferred type to the bound                                                                                      |
| `J10004` | type the variable `TypeKind::Error` and keep it usable for the rest of the body                                           |
| `J10005` | flag the lambda and type it `TypeKind::Error` so the enclosing expression continues typing                                |
| `J10006` | flag the method reference and type it `TypeKind::Error` so the enclosing expression continues typing                      |
| `J10007` | flag the lambda body and continue overload selection and enclosing expression typing                                      |
| `J10008` | leave the record pattern raw (emitting `J09010` if `rawtypes` is enabled) and type nested components best-effort          |
