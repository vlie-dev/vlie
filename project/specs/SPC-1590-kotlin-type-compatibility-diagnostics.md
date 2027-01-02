---
id: SPC-1590
artifact: spec
status: live
revised: 2026-12-30
states: [REQ-5951]
---

# Kotlin type compatibility diagnostics (K08)

## Status

- **Descriptors in `kind.rs`:** 1 (`K08001`), `Error`, emitted, with
  `Counterpart::Kotlinc`, and 75 gold fixtures under
  `tests/diagnostics/kotlin/08-type-compatibility/`, 52 of which fire
  `K08001`.
- **Reserved cards:** 0.
- **Emitting crate:** `vlie-inference-bodies` (`walk/flow.rs`, in
  `let_binding_type`).

## Scope

Theme `08` covers core assignability in Kotlin via `K08001 TypeMismatch`
at the initializers of local `val`/`var` declarations, reporting when an
initializer expression's type is not a subtype of the declared variable
type.

## Boundary

- `K08001` is a model by-product of the `inference` walk
  (`vlie-inference-bodies`, `walk/flow.rs`). Its range is relative to
  the declaring body, and `type_diagnostics` adds the current
  declaration base before publishing file diagnostics.
- It relies on the classpath-independent Kotlin builtin type provider
  (`Int`, `String`, `Boolean`, `Any`, `Number`, `CharSequence`,
  `Comparable`, and their subtype chains), so it stays sound without a
  `kotlin-stdlib` JAR.
- **Nullability hand-off**: A mismatch caused purely by nullability
  belongs to theme `12` Nullability (`K12001`, `K12002`) or theme `46`
  Nullness (`K46001` for Java platform-type coercion). A platform type
  of a class the declared type doesn't take, `String!` for `Int`, is a
  `K08001` mismatch and no coercion. `K08001` skips mismatches whose
  non-null forms are assignable — rather than reporting all
  assignability failures under one code like `kotlinc`'s `TYPE_MISMATCH`
  family — so nullability `quickfix` code actions (`?.`, `!!`, null
  guards) attach to the dedicated theme-12 nullability diagnostics
  without double-reporting `K08001` on the same root cause. As a
  consequence, `K08001` performs a second assignability check on the
  non-null forms before emitting, and Vlie does not map 1:1 onto
  `kotlinc`'s `TYPE_MISMATCH` (nullability-only mismatches produce a
  theme-12 diagnostic on that line instead of `K08001`). This split
  holds unless nullability `quickfix` code actions move to key on
  `K08001` with a nullability flag instead of a separate theme-12 code,
  or a mismatch whose non-null forms are assignable differs in more than
  nullability (such as generic type-argument variance), causing the skip
  to hide a real `K08001`.

## Behaviour

Every descriptor in this theme has severity `Error` and carries
`Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Descriptor      | Level | Counterpart                                             | Stage     | Status  |
| -------- | --------------- | ----- | ------------------------------------------------------- | --------- | ------- |
| `K08001` | `KTypeMismatch` | Error | `kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"]` | Inference | Emitted |

### K08001 TypeMismatch

- Trigger: in `let_binding_type`
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`)
  at a Kotlin `val`/`var` initializer,
  `ctx.table.unify(init_ty, declared_ty)` fails, both `actual` and
  `expected` are `InferTy::Resolved`, and
  `SubtypeChecker::is_assignable(actual, expected)` returns `false`.
  (REQ-5951)
- The assignability check takes Kotlin's SAM rule (`SamRule::Kotlin`,
  `SPC-0510`): a lambda or callable reference initializer converts to a
  Kotlin `fun interface` or a Java interface with one effective abstract
  method, and to no Kotlin interface declared without `fun`, including
  one that inherits its sole abstract method. For a Kotlin
  `interface Plain`, `val p: Plain = { }` reports a mismatch with actual
  `() -> Unit` and `val p: Plain = task::act` one with actual
  `KFunction0<Unit>`, as kotlinc's `INITIALIZER_TYPE_MISMATCH` does. A
  lambda written without a parameter list converts to an interface whose
  method takes one parameter, so `val c: Check = { it.isEmpty() }` for a
  `fun interface Check` with one parameter is clean.
- An implicitly typed lambda initializer,
  `val m: Measure = { value -> 1 }` for a Kotlin `interface Measure`
  declared without `fun`, or for a complete Java interface with zero or
  multiple abstract methods (`java.io.Serializable`, `CharSequence`),
  still has the inference variable Case C gave it, which `unify` would
  bind to that interface. `deferred_lambda_meets_no_interface` checks it
  before `unify` and reports `K08001` at the lambda with actual
  `(???) -> ???`, one `???` for each parameter, as kotlinc's actual of
  unknown parameter and result types. The variable stays unbound, so
  `K10006` reports the parameter.
- A property selected from an object expression supplies its declared
  type to this check. For `val o = object { val z: String = "OK" }`,
  `o.z` is assignable to `String` and the check reports a mismatch when
  the declared type is `Int`.
- A package-qualified read of a Kotlin source or library property
  supplies the property's type to the initializer check.
- A binary Kotlin enum's generated `entries` property supplies
  `EnumEntries<Owner>` (`SPC-0730`), including the enum element type
  when the initializer indexes the entries.
- A generic method whose own type parameter shadows the declaring
  class's resolves its return type through the method's own type
  parameter across Kotlin source, classpath, local, and anonymous
  owners, and non-generic expression-bodied member methods supply their
  inferred return type through the shared owner-aware member reader
  (`walk/candidate.rs::declared_method_return`).
- Skipped when the mismatch is purely due to nullability (non-null forms
  are assignable; handed off to theme `12`).
- A generic type is compared with its arguments: `Cell<String?>` is no
  `Cell<String>`, and a read-only `List<String>` is no
  `MutableList<String>`.
- An `if`, `when`, `try` or elvis initializer is also accepted when each
  of its results fits the declared type, whatever supertype the results
  share.
- Skipped when either type contains a nested `TypeKind::Error` subterm.
- An untyped integer constant has every integer type that holds its
  value (`val b: Byte = 1`, but not `val b: Byte = 300`), and so does a
  lambda literal's literal result against the declared function type's
  result: `val f: () -> Long = { 1 }` is clean. A lambda literal takes
  `suspend` from the declared function type; an anonymous `fun` doesn't,
  so `val s: suspend () -> Int = fun() = 1` reports a mismatch with
  actual `() -> Int`. A single non-generic callable reference that
  cannot adapt to the declared type reports its declared reflective
  signature as the actual type (SPC-0560).
- Message:
  `"Initializer type mismatch: expected '{1}', actual '{0}'. Convert the value, or change the declared type."`
- Emission: inference
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`);
  FIR `TYPE_MISMATCH` family (`INITIALIZER_TYPE_MISMATCH`, with
  `isMismatchDueToNullability = false`).

Kotlin collection literals construct `kotlin.Array<T>` with the inferred
component type, or the expected Kotlin primitive-array class when its
components fit. An expected component type informs each child and is
retained when the elements fit it. An incompatible element preserves its
inferred component evidence, so an annotation array default of a
different enum type reports `K08001`.

### Conditions

The initializer rule has the following fixture coverage (`REQ-9433`).

| Code     | Condition                                           | Kind      | What the fixture shows                                                                                                     |
| -------- | --------------------------------------------------- | --------- | -------------------------------------------------------------------------------------------------------------------------- |
| `K08001` | -                                                   | gate      | The initializer assignability rule does not depend on a language level.                                                    |
| `K08001` | `a-construction-has-its-written-type-arguments`     | fires     | Explicit constructor type arguments determine the constructed result type.                                                 |
| `K08001` | `alias-subtyping`                                   | near-miss | Expanded type aliases participate in ordinary subtype checks.                                                              |
| `K08001` | `library-property-type`                             | `fires`   | A package-qualified library property supplies its declared type.                                                           |
| `K08001` | `default-argument-from-inherited-generic-invoke`    | near-miss | An inherited generic invoke supplies the declared type in both a parameter default and a local initializer.                |
| `K08001` | `anonymous-fun-to-suspend-function-type`            | fires     | An anonymous nonsuspend function cannot initialize a suspend function type.                                                |
| `K08001` | `bare-this-of-object`                               | fires     | An object expression's bare this means the object itself.                                                                  |
| `K08001` | `bare-type-test-substitution`                       | fires     | A bare generic type test or cast recovers the member type from its type arguments.                                         |
| `K08001` | `binary-index-result-compatible`                    | near-miss | A library index operator yields a value compatible with the target.                                                        |
| `K08001` | `callable-reference-reflection`                     | fires     | A callable reference's reflection kind and type arguments constrain assignment.                                            |
| `K08001` | `callable-reference-to-interface-without-fun`       | fires     | A callable reference cannot initialize an ordinary Kotlin interface.                                                       |
| `K08001` | `callback-parameter`                                | fires     | A lambda passed to `sink.it` has the parameter type that `it` declares.                                                    |
| `K08001` | `catch-parameter-is-its-caught-type`                | fires     | The catch parameter carries its declared exception type.                                                                   |
| `K08001` | `class-reference-result`                            | fires     | A class literal preserves the type returned by a generic class-based factory.                                              |
| `K08001` | `common-property-type`                              | fires     | A common property read in a platform implementation retains its declared type.                                             |
| `K08001` | `companion-object-member`                           | fires     | A companion object member body contains an incompatible initializer.                                                       |
| `K08001` | `compatible-vararg-array`                           | near-miss | Vararg array elements and properties fit compatible declared types.                                                        |
| `K08001` | `complementary-branches`                            | fires     | Branches that each leave a type argument open complete each other's.                                                       |
| `K08001` | `constructor-shadows-companion-invoke`              | fires     | A constructor selected before a companion invoke has its constructed class as the result.                                  |
| `K08001` | `declared-supertype`                                | near-miss | A subtype expression can initialize a variable of its supertype.                                                           |
| `K08001` | `definitely-non-null-type-variable`                 | fires     | A non-null type-variable result still retains its inferred class.                                                          |
| `K08001` | `elvis-results-fit`                                 | near-miss | Both results of an elvis initializer fit its declared type.                                                                |
| `K08001` | `error-subterms`                                    | unknown   | An unresolved generic type argument absorbs the mismatch.                                                                  |
| `K08001` | `function-type-signature`                           | fires     | Function-type class arguments, variance, arity, receiver and result constrain assignment.                                  |
| `K08001` | `generic-argument-nullability`                      | fires     | Invariant generic arguments with different nullability are incompatible.                                                   |
| `K08001` | `if-results-fit`                                    | near-miss | Both branches of an if initializer fit its declared type.                                                                  |
| `K08001` | `implicit-it-sam`                                   | near-miss | A lambda without a parameter list adapts to a one-parameter fun interface.                                                 |
| `K08001` | `implicit-parameter-smart-cast`                     | fires     | The implicit lambda parameter keeps its smart-cast type in the branch.                                                     |
| `K08001` | `implicitly-typed-lambda-to-interface-without-fun`  | fires     | A deferred lambda cannot unify with an ordinary Kotlin interface.                                                          |
| `K08001` | `implicitly-typed-lambda-to-java-non-sam-interface` | binary    | A JDK interface with no single abstract method rejects a deferred lambda conversion.                                       |
| `K08001` | `incompatible-branch-result`                        | fires     | An if or when result falls outside the declared type even when other results fit.                                          |
| `K08001` | `incompatible-initializer`                          | fires     | A String expression cannot initialize a Boolean or Int variable.                                                           |
| `K08001` | `independent-stages`                                | recovery  | An incompatible initializer and a later independent unresolved reference both report.                                      |
| `K08001` | `increment-result-smart-cast`                       | near-miss | `++` and `--` give their variable the subtype that the operator returns.                                                   |
| `K08001` | `index-operator-gives-the-value-type`               | binary    | A library index operator yields its declared value type.                                                                   |
| `K08001` | `inherited-interface-without-fun`                   | fires     | An interface inheriting its only abstract method still rejects a lambda unless declared fun.                               |
| `K08001` | `init-block-reads-constructor-parameter`            | fires     | A constructor parameter read from an init block retains its declared type.                                                 |
| `K08001` | `initializer-type`                                  | fires     | An initializer with an incompatible resolved type reports a mismatch.                                                      |
| `K08001` | `inner-class-member`                                | fires     | An inner class member body contains an incompatible initializer.                                                           |
| `K08001` | `integer-argument-inference`                        | fires     | Generic and overloaded calls infer their result types from integer arguments.                                              |
| `K08001` | `integer-literal-fits`                              | near-miss | An untyped integer literal adapts to a representable target integral type.                                                 |
| `K08001` | `integer-literal-out-of-range`                      | fires     | An integer literal cannot adapt outside its range or to an incompatible target type.                                       |
| `K08001` | `invoked-parameter-result`                          | fires     | Calling a function-valued parameter yields the declared function result.                                                   |
| `K08001` | `invoked-property-result`                           | fires     | Calling a function-valued property yields the declared function result.                                                    |
| `K08001` | `java-optional-result`                              | binary    | A JDK Optional call retains its inferred element type.                                                                     |
| `K08001` | `java-primitive-result`                             | fires     | A Java primitive result retains its Kotlin builtin type without the stdlib.                                                |
| `K08001` | `java-raw-supertype-compatible`                     | near-miss | The Java raw-supertype member result fits a compatible target.                                                             |
| `K08001` | `java-raw-supertype-keeps-its-clause-arguments`     | fires     | A raw Java supertype preserves the written clause's arguments when selecting a member.                                     |
| `K08001` | `kept-in-generated-source`                          | fires     | A generated source with an incompatible initializer still reports the compiler error.                                      |
| `K08001` | `labeled-this-of-enclosing-extension`               | fires     | A labeled this expression inside an object literal selects the enclosing extension receiver.                               |
| `K08001` | `lambda-literal-integer-result`                     | near-miss | A lambda literal adapts its constant result to the expected integral return type.                                          |
| `K08001` | `lambda-receiver-isolated-from-extension`           | fires     | A lambda receiver smart cast does not narrow the enclosing extension receiver.                                             |
| `K08001` | `lambda-skips-ordinary-interface`                   | near-miss | An ordinary Kotlin interface is excluded from lambda overload conversion.                                                  |
| `K08001` | `lambda-to-interface-without-fun`                   | fires     | A lambda cannot initialize an ordinary Kotlin interface.                                                                   |
| `K08001` | `lambda-to-sealed-java-interface`                   | fires     | A lambda cannot initialize a sealed Java interface, but can a non-sealed one that extends it.                              |
| `K08001` | `lambda-to-sealed-java-interface-language-21`       | gate      | At language version 2.1 a lambda is accepted for a sealed Java interface parameter.                                        |
| `K08001` | `lambda-unit-coercion`                              | near-miss | A lambda can discard its expression result when Unit is expected.                                                          |
| `K08001` | `legal-sam-conversion`                              | near-miss | A lambda converts to a Kotlin fun interface or a valid Java SAM.                                                           |
| `K08001` | `library-suspend-function-result`                   | binary    | A library suspend receiver function determines its sequence element type.                                                  |
| `K08001` | `local-class-member-class-parameterized-supertype`  | fires     | A local nested class inherits the substituted member return type.                                                          |
| `K08001` | `local-function-result`                             | fires     | Recursive and overloaded local functions retain their inferred or declared return type.                                    |
| `K08001` | `loop-and-range-result`                             | fires     | Iterator element, range and unary operator result types constrain the declared type.                                       |
| `K08001` | `mapped-java-property-is-nullable`                  | fires     | A Java property mapped from the caught exception retains its declared class.                                               |
| `K08001` | `matching-initializer`                              | near-miss | A matching initializer type is accepted.                                                                                   |
| `K08001` | `nearer-member-wins`                                | fires     | A nearer implicit receiver member retains its declared type beside an outer smart cast.                                    |
| `K08001` | `nested-class-init-block`                           | fires     | An initializer in a nested class init block reads its own constructor parameter type.                                      |
| `K08001` | `nested-class-member`                               | fires     | Incompatible initializers in nested member bodies are checked.                                                             |
| `K08001` | `nested-member-compatible`                          | near-miss | Compatible initializers in nested and anonymous member bodies produce no mismatch.                                         |
| `K08001` | `nested-object-member`                              | fires     | A nested object member body contains an incompatible initializer.                                                          |
| `K08001` | `null-and-int-resolve-to-int-or-null`               | fires     | A generic call constrained by null and an integer yields a nullable integral type.                                         |
| `K08001` | `nullability-only`                                  | near-miss | Nullability-only mismatches report the corresponding theme-12 code.                                                        |
| `K08001` | `object-expression-in-function-member`              | fires     | A member of an object expression in a function is checked for an incompatible initializer.                                 |
| `K08001` | `object-expression-in-property-member`              | fires     | A member of an object expression in a property is checked for an incompatible initializer.                                 |
| `K08001` | `object-expression-init-block`                      | fires     | An object expression's initialization body is checked.                                                                     |
| `K08001` | `object-expression-member-type`                     | fires     | An object expression's property keeps its own declared type.                                                               |
| `K08001` | `object-function-implicit-return-type`              | fires     | A function of an anonymous object supplies its inferred return type.                                                       |
| `K08001` | `object-in-a-top-level-object-property`             | fires     | An object expression in a top-level object property initializer contains an incompatible initializer.                      |
| `K08001` | `object-in-an-object-init-block`                    | fires     | An object expression in another object init block contains an incompatible initializer.                                    |
| `K08001` | `object-in-an-object-property-initializer`          | fires     | An object expression in another object property initializer contains an incompatible initializer.                          |
| `K08001` | `object-init-block`                                 | fires     | An object init block contains an incompatible initializer.                                                                 |
| `K08001` | `object-member-compatible`                          | near-miss | A property read from an object expression fits its declared type.                                                          |
| `K08001` | `other-lambda-receiver-not-narrowed`                | fires     | A smart cast on one lambda receiver leaves a different lambda receiver at its original type.                               |
| `K08001` | `own-parameter-shadows-enclosing`                   | fires     | An object member parameter shadows its enclosing namesake.                                                                 |
| `K08001` | `package-qualified-construction`                    | fires     | A package-qualified constructor yields its declared class type.                                                            |
| `K08001` | `package-qualified-property`                        | fires     | A package-qualified source property supplies its declared type.                                                            |
| `K08001` | `primitive-array-type`                              | fires     | Primitive arrays retain their Kotlin array class in the mismatch.                                                          |
| `K08001` | `primitive-result-compatible`                       | near-miss | Primitive operator results fit matching builtin types.                                                                     |
| `K08001` | `primitive-vararg-parameter-is-a-primitive-array`   | fires     | A primitive vararg parameter has the corresponding primitive array type.                                                   |
| `K08001` | `primitive-vararg-property-is-a-primitive-array`    | fires     | A primitive vararg constructor property has its corresponding primitive array type.                                        |
| `K08001` | `qualified-construction`                            | fires     | A qualified nested-class constructor yields its declared class type.                                                       |
| `K08001` | `read-only-list`                                    | fires     | A read-only List cannot initialize a MutableList target.                                                                   |
| `K08001` | `receiver-function-interchange`                     | fires     | Receiver and ordinary function types compare the complete signature.                                                       |
| `K08001` | `recovery-declared-type`                            | recovery  | A rejected initializer leaves the declared type available to later expressions.                                            |
| `K08001` | `safe-cast-alias`                                   | near-miss | A safe cast through a type alias retains the expanded nullable type.                                                       |
| `K08001` | `script-initializer`                                | fires     | A script variable's declared type constrains its initializer.                                                              |
| `K08001` | `script-template`                                   | fires     | A string template has String type in a script.                                                                             |
| `K08001` | `shadowing-method-type-parameter`                   | binary    | A generic method's own parameter shadows its owner's across source and binary declarations.                                |
| `K08001` | `the-written-type-argument-decides-the-result`      | fires     | An explicit function type argument determines the call result type.                                                        |
| `K08001` | `top-level-object-expression-member`                | fires     | A member of a top-level object expression contains an incompatible initializer.                                            |
| `K08001` | `try-results-fit`                                   | near-miss | The try and catch results both fit the declared type.                                                                      |
| `K08001` | `type-mismatch`                                     | fires     | An expanded type alias retains its type argument in an incompatible assignment.                                            |
| `K08001` | `unreadable-sam-signature`                          | unknown   | An unreadable abstract parameter type leaves the SAM conversion uncertain.                                                 |
| `K08001` | `unsigned-companion-constants`                      | binary    | Unsigned constants from the stdlib retain their unsigned types.                                                            |
| `K08001` | `unsigned-literal-tree`                             | near-miss | Unsigned literals nested in `and`, `xor`, `or` and `+` take the outer `ULong` type.                                        |
| `K08001` | `value-class-companion-property`                    | binary    | A stdlib value-class companion property retains its declared type.                                                         |
| `K08001` | `vararg-array-type`                                 | fires     | Vararg parameters and properties carry the corresponding array and element type.                                           |
| `K08001` | `when-entry-smart-cast`                             | fires     | A when entry supplies its own smart-cast type and the refinement ends with the entry.                                      |
| `K08001` | `when-results-fit`                                  | near-miss | Every completing when entry fits its declared type.                                                                        |
| `K08001` | `supertype-delegate`                                | fires     | The object an interface is delegated to has another type.                                                                  |
| `K08001` | `binary-enum-entries`                               | binary    | A binary enum entries index retains its enum element type and rejects an incompatible initializer.                         |
| `K08001` | `bound-singleton-reference-arity`                   | fires     | A bound object callable reference cannot supply an extra receiver parameter.                                               |
| `K08001` | `branch-common-supertype-commutative`               | fires     | Both branch orders produce the same common supertype and initializer mismatch.                                             |
| `K08001` | `annotation-array-elements`                         | near-miss | The Java enum constants fit the expected Kotlin annotation array component.                                                |
| `K08001` | `annotation-array-element-mismatch`                 | fires     | A different enum type cannot initialize the declared annotation array.                                                     |
| `K08001` | `replaced-equals`                                   | fires     | Equality through a replaced `equals` gives no smart cast.                                                                  |
| `K08001` | `elvis-result-type`                                 | fires     | An Elvis with incompatible value types has their common type, which may not fit the initializer target.                    |
| `K08001` | `cast-exception-flow`                               | fires     | A cast that may throw supplies no narrowed type on its exceptional edge.                                                   |
| `K08001` | `delegated-boolean-result`                          | fires     | A delegated Boolean setter and getter do not carry the condition implication of the value supplied to the setter.          |
| `K08001` | `extension-lambda-receiver-parameter`               | near-miss | A branch of an extension-function value may declare the receiver as its first lambda parameter.                            |
| `K08001` | `generic-local-class-nullable-supertype-arg`        | fires     | A generic local class preserves its nullable supertype argument when instantiated.                                         |
| `K08001` | `suspend-sam-interface-mismatch`                    | fires     | A `suspend` function cannot convert to a non-suspend SAM interface, and mixed `suspend`/non-`suspend` methods form no SAM. |

`K08001` has no evident automatic repair because the intended type or
conversion depends on the initializer's purpose.

## Failure paths

- The declared type remains the bound variable's type on a best-effort
  basis, so downstream expressions see the intended shape and the
  offending initializer is not re-flagged.
- When either the declared or initializer type is not confidently known
  (unsolved inference variable or `TypeKind::Error`), nothing is
  reported.
