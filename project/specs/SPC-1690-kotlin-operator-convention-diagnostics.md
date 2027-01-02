---
id: SPC-1690
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-6451, REQ-6452, REQ-6453, REQ-6454, REQ-6455]
---

# Kotlin operator and convention diagnostics (K18)

## Status

| Metric            | Value                                                                                        |
| ----------------- | -------------------------------------------------------------------------------------------- |
| Theme             | `18` (`operators-and-conventions`, compiler rule)                                            |
| Implemented codes | `5` (`K18001`–`K18005`; severity: `5` errors, `0` warnings)                                  |
| Counterparts      | `5` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                             |
| Gold fixtures     | Source fixtures under the theme directory                                                    |
| Emitting crates   | `vlie-analysis` (`K18002`, `K18004`), `vlie-inference-bodies` (`K18001`, `K18003`, `K18005`) |

## Scope

Theme `18` covers Kotlin operator and convention diagnostics. Two codes
judge a declaration: `K18002` an `operator` modifier its convention
rules out, and `K18004` an `infix` modifier on a function that can't be
called infix. Three judge a use: `K18001` an assignment operator whose
function returns a value, `K18003` a comparison whose `compareTo`
returns no `Int`, and `K18005` an operator whose function lacks the
`operator` modifier.

## Boundary

- `K18002` runs in HIR analysis
  (`crates/analysis/vlie-analysis-hir-kotlin/src/hir/operator_modifier.rs`),
  because the rules that read a return type read the inferred type of an
  expression body. `K18004` reads only syntax and runs in semantic
  analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/operators.rs`).
- `K18001`, `K18003` and `K18005` run in type inference, on the function
  an operator selects (`SPC-0560`). A declaration with a wrong return
  type is reported at the declaration (`K18002`) and at each operator
  that calls it, and a call by name reports nothing.
- An operator that calls a missing, ambiguous or inapplicable function
  reports the code a named call does: `K06004`, `K06008`, `K06011`
  (`SPC-1570`) or `K11003` (`SPC-1620`).
- Ambiguous convention resolution over a receiver's member closure
  reports `K06015` ConventionCallAmbiguity (theme `06`).
- Nullable-receiver `for`-loop and destructuring conventions report
  `K12009` IteratorOnNullable and `K12010` ComponentFunctionOnNullable
  (theme `12`).
- Property-delegate uses (`provideDelegate`, `getValue`, `setValue`)
  report `K16006`, `K16007` and `K16014`–`K16017` (theme `16`).
- Expression result-type mismatches report `K08001` TypeMismatch (theme
  `08`).

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                          | Level | Lint | Counterpart (`kind.rs`)                             | Stage             |
| -------- | -------------------------------- | ----- | ---- | --------------------------------------------------- | ----------------- |
| `K18001` | `KAssignmentOperatorReturnsUnit` | Error | none | `kotlinc["ASSIGNMENT_OPERATOR_SHOULD_RETURN_UNIT"]` | type inference    |
| `K18002` | `KInapplicableOperatorModifier`  | Error | none | `kotlinc["INAPPLICABLE_OPERATOR_MODIFIER"]`         | HIR analysis      |
| `K18003` | `KCompareToOperatorReturnsInt`   | Error | none | `kotlinc["COMPARE_TO_TYPE_MISMATCH"]`               | type inference    |
| `K18004` | `KInapplicableInfixModifier`     | Error | none | `kotlinc["INAPPLICABLE_INFIX_MODIFIER"]`            | semantic analysis |
| `K18005` | `KOperatorModifierRequired`      | Error | none | `kotlinc["OPERATOR_MODIFIER_REQUIRED"]`             | type inference    |

### K18001 AssignmentOperatorReturnsUnit

- **Trigger**: a compound assignment selects the assignment operator
  (`plusAssign`, `minusAssign`, `timesAssign`, `divAssign`, `remAssign`)
  and the function returns a known type other than non-null `Unit`. A
  call by name, a compound assignment that writes the value operator's
  result back, and a result that doesn't resolve report nothing. A plain
  `=` that the assignment compiler plugin turns into a call of `assign`
  reports the same for that function (`SPC-1720`). (REQ-6451)
- **Stage and range**: type inference
  (`crates/infer/vlie-inference-expressions/src/assign_operator.rs`, and
  `walk/assign_plugin.rs` for `=`); anchored on the operator.
- **Message template**:
  `"Assignment operator '{0}' must return 'Unit', not '{1}'. Change the declared return type to 'Unit'."`
- **Counterpart**: `kotlinc["ASSIGNMENT_OPERATOR_SHOULD_RETURN_UNIT"]`
  in `kind.rs`.

### K18002 InapplicableOperatorModifier

- **Trigger**: a function declaration writes `operator` and fails one of
  the checks its name takes. An override that doesn't write the modifier
  is not judged. A declaration that fails several checks is reported
  once. (REQ-6452, REQ-9716)

| Names                                            | Checks                                                                                                           |
| ------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------- |
| any other name, `mod` and `modAssign` included   | illegal function name                                                                                            |
| `get`                                            | member or extension; at least one parameter                                                                      |
| `set`                                            | member or extension; at least two parameters; last one without default or `vararg`                               |
| `getValue`, `setValue`                           | member or extension; no default or `vararg`; two or three parameters; second takes `KProperty<*>`; not `suspend` |
| `provideDelegate`                                | member or extension; no default or `vararg`; exactly two parameters; second takes `KProperty<*>`; not `suspend`  |
| `invoke`                                         | member or extension                                                                                              |
| `contains`                                       | member or extension; one parameter; no default or `vararg`; returns `Boolean`                                    |
| `iterator`, `next`, `componentN`                 | member or extension; no parameters                                                                               |
| `hasNext`                                        | member or extension; no parameters; returns `Boolean`                                                            |
| `compareTo`                                      | member or extension; returns `Int`; one parameter; no default or `vararg`                                        |
| `plus`, `minus`, `times`, `div`, `rem`, `range*` | member or extension; one parameter; no default or `vararg`                                                       |
| `unaryPlus`, `unaryMinus`, `not`                 | member or extension; no parameters                                                                               |
| `inc`, `dec`                                     | member or extension; returns a subtype of the receiver                                                           |
| `plusAssign` to `remAssign`                      | member or extension; returns `Unit`; one parameter; no default or `vararg`                                       |
| `equals`                                         | member; one parameter of type `Any?`                                                                             |

- A member is a function whose nearest enclosing body is a class body. A
  return type that an expression body gives is the inferred one. An
  omitted return type of a block body is `Unit`.
- A second parameter of `getValue`, `setValue` or `provideDelegate`
  takes `KProperty<*>` when its type is `Any`, `KAnnotatedElement`, or
  `KProperty` or `KCallable` with `*`, `kotlin.Any?`, or
  `out kotlin.Any?` arguments. The argument's identity and nullability
  are resolved in the declaration's scope, including type aliases.
- **Language versions**: the upper parameter count of `getValue` and
  `setValue` applies from 2.4
  (`ForbidGetSetValueWithTooManyParameters`). `equals` of an enum entry
  or an object expression is judged from 2.5
  (`ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects`). Below those
  versions kotlinc warns, and Vlie reports nothing.
- **What stays silent**: a parameter or return type that doesn't
  resolve, `equals` of a value class, `of` (collection literals are
  experimental), and a receiver of `inc` or `dec` whose class cannot be
  identified. An unnamed object or enum entry accepts its own inferred
  receiver type or non-null `Nothing`; a known incompatible return type
  is reported. The subtype check of `inc` and `dec` compares classes and
  nullability, not type arguments.
- **Stage and range**: HIR analysis
  (`crates/analysis/vlie-analysis-hir-kotlin/src/hir/operator_modifier.rs`);
  anchored on the `operator` modifier.
- **Message template**:
  `"'operator' modifier does not apply to '{0}' as it is declared. Match the name, receiver, parameters and return type of an operator convention, or remove 'operator'."`
- **Counterpart**: `kotlinc["INAPPLICABLE_OPERATOR_MODIFIER"]` in
  `kind.rs`.

### K18003 CompareToOperatorReturnsInt

- **Trigger**: a comparison (`<`, `>`, `<=`, `>=`) selects a `compareTo`
  that returns a known type other than non-null `Int`, `Int?` and
  `Nothing` included. A call by name and a result that doesn't resolve
  report nothing. (REQ-6453)
- **Stage and range**: type inference
  (`crates/infer/vlie-inference-expressions/src/operator_attribution.rs`);
  anchored on the operator.
- **Message template**:
  `"Operator 'compareTo' must return 'Int', not '{0}'. Change the declared return type to 'Int'."`
- **Counterpart**: `kotlinc["COMPARE_TO_TYPE_MISMATCH"]` in `kind.rs`.

A name `operator` inside an annotation argument does not supply the
modifier to the annotated function. An ordinary `compareTo` returning
another type is legal.

### K18004 InapplicableInfixModifier

- **Trigger**: a function declaration writes `infix` and is no member or
  extension, or doesn't declare exactly one value parameter, or that
  parameter is `vararg`. A default value is allowed. (REQ-6454)
- **Stage and range**: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/operators.rs`);
  anchored on the `infix` modifier.
- **Message template**:
  `"'infix' function '{0}' must be a member or extension function that takes a single value parameter."`
- **Counterpart**: `kotlinc["INAPPLICABLE_INFIX_MODIFIER"]` in
  `kind.rs`.

A name `infix` inside an annotation argument does not supply the
modifier to the annotated function. An ordinary member named `plus` may
take more than one parameter.

### K18005 OperatorModifierRequired

- **Trigger**: `operator_selection::report` finds that no `operator`
  function takes an operator's operands and that a member or an
  extension of the convention's name without the modifier does. An
  override of an `operator` function and a Java method need no modifier.
  A Java method whose result type an assignment operator or a comparison
  rejects reports K18005 beside K18001 or K18003. An operand of an
  unknown type reports nothing. A function that a body declares counts
  as an operator, because its declaration keeps no modifiers in HIR.
  (REQ-6455, REQ-6458) The `iterator`, `hasNext`, `next` and
  `componentN` functions of a `for` loop or a destructuring declaration,
  and the `invoke` of a called value, report it when only a function
  without the modifier answers.
- **Stage and range**: type inference
  (`crates/infer/vlie-inference-expressions/src/operator_overload_selection.rs`
  and `convention.rs`); anchored on the operator between or after
  operands, on the whole expression for a prefix operator and an index
  expression, on the whole assignment for an assignment operator, on the
  iterable or the destructured expression, and on the call of a value.
- **Message template**:
  `"'{0}' is called as an operator but isn't declared 'operator'. Add the modifier, or call it by name."`
- **Counterpart**: `kotlinc["OPERATOR_MODIFIER_REQUIRED"]` in `kind.rs`.

### Conditions

| Code     | Condition                                | Kind      | What the fixture shows                                                                                    |
| -------- | ---------------------------------------- | --------- | --------------------------------------------------------------------------------------------------------- |
| `K18001` | `plus-assign`                            | fires     | a member `plusAssign` that returns a value                                                                |
| `K18001` | `extension`                              | fires     | an extension assignment operator                                                                          |
| `K18001` | `indexed`                                | fires     | a compound assignment to an index expression                                                              |
| `K18001` | `read-only-target`                       | fires     | a `val` target that takes the assignment operator beside `plus`                                           |
| `K18001` | `plugin-assign`                          | fires     | an `assign` that the assignment plugin calls returns a value                                              |
| `K18001` | `unit-result`                            | near-miss | `Unit` written, omitted, aliased or inferred                                                              |
| `K18001` | `explicit-call`                          | near-miss | a call by name                                                                                            |
| `K18001` | `value-operator`                         | near-miss | `-=` that writes `minus` back                                                                             |
| `K18001` | `unknown-operand`                        | unknown   | an operand of an unresolved type                                                                          |
| `K18001` | -                                        | gate      | no language version or feature changes the result                                                         |
| `K18001` | `java-method`                            | binary    | a Java `plusAssign` from a class file that returns `int`                                                  |
| `K18001` | `library-collection`                     | binary    | standard library collection operators                                                                     |
| `K18001` | `recovery`                               | recovery  | the code after the report is analyzed                                                                     |
| `K18002` | `top-level`                              | fires     | a function with no receiver                                                                               |
| `K18002` | `local-function`                         | fires     | a local function with no receiver                                                                         |
| `K18002` | `illegal-name`                           | fires     | a name no convention has                                                                                  |
| `K18002` | `mod-name`                               | fires     | `mod` and `modAssign`                                                                                     |
| `K18002` | `binary-parameter-count`                 | fires     | other than one parameter                                                                                  |
| `K18002` | `unary-parameter-count`                  | fires     | a parameter on a unary operator                                                                           |
| `K18002` | `default-value`                          | fires     | a default value                                                                                           |
| `K18002` | `vararg`                                 | fires     | a `vararg` parameter                                                                                      |
| `K18002` | `get-without-index`                      | fires     | `get` without a parameter                                                                                 |
| `K18002` | `set-without-index`                      | fires     | `set` with one parameter                                                                                  |
| `K18002` | `set-default-value`                      | fires     | `set` whose last parameter is defaulted or `vararg`                                                       |
| `K18002` | `no-parameter-conventions`               | fires     | parameters on `iterator`, `next`, `hasNext` or `componentN`                                               |
| `K18002` | `boolean-result`                         | fires     | `contains` or `hasNext` that returns no `Boolean`                                                         |
| `K18002` | `compare-to-result`                      | fires     | `compareTo` that returns no `Int`                                                                         |
| `K18002` | `assignment-result`                      | fires     | an assignment operator that returns no `Unit`                                                             |
| `K18002` | `inferred-result`                        | fires     | a wrong type that an expression body gives                                                                |
| `K18002` | `step-result`                            | fires     | `inc` or `dec` that returns no subtype of the receiver                                                    |
| `K18002` | `delegate-parameter-count`               | fires     | too few parameters on a delegate operator                                                                 |
| `K18002` | `delegate-property-type`                 | fires     | a second parameter that takes no `KProperty<*>`                                                           |
| `K18002` | `delegate-suspend`                       | fires     | a `suspend` delegate operator                                                                             |
| `K18002` | `equals-not-overriding`                  | fires     | `equals` with another parameter type                                                                      |
| `K18002` | `equals-extension`                       | fires     | an `equals` extension                                                                                     |
| `K18002` | `valid-signatures`                       | near-miss | a signature each convention accepts                                                                       |
| `K18002` | `parenthesized-types`                    | near-miss | a receiver or return type in parentheses                                                                  |
| `K18002` | `without-modifier`                       | near-miss | the same names without `operator`                                                                         |
| `K18002` | `step-with-parameter`                    | near-miss | `inc` with a value parameter                                                                              |
| `K18002` | `unresolved-type`                        | unknown   | an unresolved parameter type                                                                              |
| `K18002` | `delegate-extra-parameter`               | gate      | too many parameters from 2.4                                                                              |
| `K18002` | `delegate-extra-parameter-before-2-4`    | gate      | the same below 2.4                                                                                        |
| `K18002` | `equals-in-object-expression`            | gate      | `equals` of an object expression from 2.5                                                                 |
| `K18002` | `equals-in-object-expression-before-2-5` | gate      | the same below 2.5                                                                                        |
| `K18002` | `jdk-receiver`                           | binary    | a receiver from the JDK                                                                                   |
| `K18002` | `recovery`                               | recovery  | a call of the rejected operator still resolves                                                            |
| `K18002` | `annotated-parameter-arity`              | fires     | annotation arguments or parameter names spelling `vararg` do not alter arity                              |
| `K18002` | `nullable-and-generic-returns`           | fires     | assignment or comparison declarations with nullable, generic, aliased, parenthesized or annotated results |
| `K18002` | `annotation-argument-is-no-modifier`     | near-miss | an annotation argument named `operator` is not a modifier                                                 |
| `K18003` | `member`                                 | fires     | a member that returns `Boolean`                                                                           |
| `K18003` | `extension`                              | fires     | an extension that returns `String`                                                                        |
| `K18003` | `nullable-result`                        | fires     | `Int?`                                                                                                    |
| `K18003` | `nothing-result`                         | fires     | `Nothing`                                                                                                 |
| `K18003` | `int-result`                             | near-miss | `Int`, aliased or inferred                                                                                |
| `K18003` | `explicit-call`                          | near-miss | a call by name                                                                                            |
| `K18003` | `annotation-argument-is-no-modifier`     | near-miss | a constant named `operator` as an annotation argument                                                     |
| `K18003` | `unknown-operand`                        | unknown   | an operand of an unresolved type                                                                          |
| `K18003` | -                                        | gate      | no language version or feature changes the result                                                         |
| `K18003` | `java-method`                            | binary    | a Java `compareTo` from a class file that returns `String`                                                |
| `K18003` | `library-comparable`                     | binary    | `Comparable` implementations of the libraries                                                             |
| `K18003` | `recovery`                               | recovery  | the comparison is still `Boolean`                                                                         |
| `K18004` | `top-level`                              | fires     | a top-level function with no receiver                                                                     |
| `K18004` | `local-function`                         | fires     | a local function with no receiver, in a block or a lambda                                                 |
| `K18004` | `parameter-count`                        | fires     | other than one parameter                                                                                  |
| `K18004` | `vararg`                                 | fires     | a `vararg` parameter                                                                                      |
| `K18004` | `member-or-extension`                    | near-miss | members and extensions                                                                                    |
| `K18004` | `default-value`                          | near-miss | a defaulted parameter                                                                                     |
| `K18004` | `without-modifier`                       | near-miss | two parameters without `infix`                                                                            |
| `K18004` | `annotation-argument-is-no-modifier`     | near-miss | a constant named `infix` as an annotation argument                                                        |
| `K18004` | -                                        | unknown   | the rule reads only modifiers, a receiver and the parameter count                                         |
| `K18004` | -                                        | gate      | no language version or feature changes the result                                                         |
| `K18004` | -                                        | binary    | the rule reads only the source declaration it reports                                                     |
| `K18004` | `recovery`                               | recovery  | a call of the rejected function still resolves                                                            |
| `K18004` | `annotated-parameter-arity`              | fires     | an annotation argument or parameter name spelling `vararg` does not alter arity                           |
| `K18005` | `plus`                                   | fires     | a binary operator on a member                                                                             |
| `K18005` | `extension`                              | fires     | an operator on an extension function                                                                      |
| `K18005` | `unary-minus`                            | fires     | a prefix operator                                                                                         |
| `K18005` | `inc`                                    | fires     | a postfix operator                                                                                        |
| `K18005` | `compare-to`                             | fires     | a comparison                                                                                              |
| `K18005` | `contains`                               | fires     | `in`                                                                                                      |
| `K18005` | `range-to`                               | fires     | `..`                                                                                                      |
| `K18005` | `get`                                    | fires     | an index read                                                                                             |
| `K18005` | `set`                                    | fires     | an indexed assignment                                                                                     |
| `K18005` | `times-assign`                           | fires     | a compound assignment, reported at the whole assignment                                                   |
| `K18005` | `iterator`                               | fires     | `for` over an `iterator` without the modifier                                                             |
| `K18005` | `has-next-and-next`                      | fires     | `for` over an iterator without them                                                                       |
| `K18005` | `component`                              | fires     | a destructuring declaration                                                                               |
| `K18005` | `invoke`                                 | fires     | a call of a value                                                                                         |
| `K18005` | `java-signature`                         | fires     | a Java method whose result type the convention rejects                                                    |
| `K18005` | `declared-operators`                     | near-miss | `operator` members and extensions                                                                         |
| `K18005` | `declared-constructs`                    | near-miss | delegates, loops, destructuring and `invoke`                                                              |
| `K18005` | `convention-references`                  | near-miss | references to operator functions                                                                          |
| `K18005` | `unknown-operand`                        | unknown   | an operand of an unresolved type                                                                          |
| `K18005` | -                                        | gate      | no language version or feature changes the result                                                         |
| `K18005` | `library-operators`                      | binary    | operators of the JDK and the standard library                                                             |
| `K18005` | `recovery`                               | recovery  | the rejected operator has an error type and no cascade                                                    |

## Failure paths

- A rejected declaration stays registered, so calls and later stages
  continue without a cascade.
- A type that doesn't resolve leaves the rule that reads it silent.
- `K18005` types the operator as `TypeKind::Error` and records no
  function for it.
