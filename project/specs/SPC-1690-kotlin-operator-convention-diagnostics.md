---
id: SPC-1690
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-6451, REQ-6452, REQ-6453, REQ-6454, REQ-6455]
---

# Kotlin operator and convention diagnostics (K18)

## Status

| Metric            | Value                                                                                                                                        |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `18` (`operators-and-conventions`, compiler rule)                                                                                            |
| Implemented codes | `5` (`K18001`–`K18005`; severity: `5` errors, `0` warnings)                                                                                  |
| Counterparts      | `5` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                             |
| Gold fixtures     | `17` firing one or more theme codes (`K18001`: 4, `K18002`: 5, `K18003`: 4, `K18004`: 5, `K18005`: 1)                                        |
| Emitting crates   | `vlie-analysis` (`crates/vlie-analysis/src/semantic/kotlin/operators.rs`), `vlie-infer` (`crates/vlie-infer/src/walk/operator_selection.rs`) |

## Scope

Theme `18` covers Kotlin operator and convention diagnostics. Its four
implemented declaration-shape error codes (`K18001` through `K18004`)
check `operator` and `infix` function declarations: return types on
compound-assignment operators and `compareTo`, fixed-arity operator
parameter counts, and `infix` receiver and arity rules. The use-site
code `K18005` reports an operator whose function lacks the `operator`
modifier.

## Boundary

- `K18001` through `K18004` run as semantic analysis checks in
  `crates/vlie-analysis/src/semantic/kotlin/operators.rs`, decidable
  from a single function declaration: its modifiers, name,
  value-parameter list, receiver type, enclosing body, and written
  return type.
- **Why these checks run on declarations in semantic analysis:**
  Checking at the declaration reports a malformed operator once where it
  is fixed, rather than repeating it at every call site or missing
  unused operators. Keeping the arity and modifier checks (`K18002`,
  `K18004`) alongside the resolved-return-type checks (`K18001`,
  `K18003`) in `crates/vlie-analysis/src/semantic/kotlin/operators.rs`
  avoids splitting theme `18`'s declaration-shape rules across two
  stages; new declaration-shape operator rules belong in `operators.rs`.
- **Trade-offs and reversal conditions:** Fixed-arity convention names
  are maintained in a hand-written table in `operators.rs`, and omitted
  return types are not checked here (under-reporting `K18001`/`K18003`).
  The table describes declaration constraints independently of the
  argument counts used for operator call selection.
- An operator that calls a missing, ambiguous or inapplicable function
  reports the code a named call does: `K06004`, `K06008`, `K06011`
  (`SPC-1570`) or `K11003` (`SPC-1620`). `SPC-0560` describes the
  selection.
- Ambiguous convention resolution over a receiver's member closure
  reports `K06015` ConventionCallAmbiguity (theme `06`).
- Nullable-receiver `for`-loop and destructuring conventions report
  `K12009` IteratorOnNullable and `K12010` ComponentFunctionOnNullable
  (theme `12`).
- Property-delegate operator contracts (`provideDelegate`, `getValue`,
  `setValue`) report `K16006`, `K16007` and `K16014`–`K16017` (theme
  `16`).
- Expression result-type mismatches report `K08001` TypeMismatch (theme
  `08`).

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                          | Level | Lint | Counterpart (`kind.rs`)                             | Stage             |
| -------- | -------------------------------- | ----- | ---- | --------------------------------------------------- | ----------------- |
| `K18001` | `KAssignmentOperatorReturnsUnit` | Error | none | `kotlinc["ASSIGNMENT_OPERATOR_SHOULD_RETURN_UNIT"]` | semantic analysis |
| `K18002` | `KInapplicableOperatorModifier`  | Error | none | `kotlinc["INAPPLICABLE_OPERATOR_MODIFIER"]`         | semantic analysis |
| `K18003` | `KCompareToOperatorReturnsInt`   | Error | none | `kotlinc["COMPARE_TO_TYPE_MISMATCH"]`               | semantic analysis |
| `K18004` | `KInapplicableInfixModifier`     | Error | none | `kotlinc["INAPPLICABLE_INFIX_MODIFIER"]`            | semantic analysis |
| `K18005` | `KOperatorModifierRequired`      | Error | none | `kotlinc["OPERATOR_MODIFIER_REQUIRED"]`             | type inference    |

### K18001 AssignmentOperatorReturnsUnit

- **Trigger**: `KotlinAssignmentOperatorCheck` visits every
  `KT_FUN_DECL` carrying the `operator` modifier whose name is
  `plusAssign`, `minusAssign`, `timesAssign`, `divAssign`, `remAssign`,
  or `modAssign` and whose explicitly written return type resolves to a
  type other than non-null `kotlin.Unit`, including nullable typealiases
  and annotated parenthesized types. The diagnostic names the full
  written return type. Declarations with an omitted return type
  (implicit `Unit` or expression body) or an unresolvable return type
  are skipped. (REQ-6451)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/operators.rs`); anchored on
  the return-type node.
- **Message template**:
  `"Assignment operator '{0}' must return 'Unit', not '{1}'. Change the declared return type to 'Unit'."`
- **Counterpart**: `kotlinc["ASSIGNMENT_OPERATOR_SHOULD_RETURN_UNIT"]`
  in `kind.rs`.

### K18002 InapplicableOperatorModifier

- **Trigger**: `KotlinOperatorArityCheck` compares the declared
  value-parameter count (excluding any extension receiver) of every
  `KT_FUN_DECL` carrying the `operator` modifier with a fixed-arity
  convention name against the required arity:
- `0` parameters: `unaryPlus`, `unaryMinus`, `not`.
- `1` parameter: `plus`, `minus`, `times`, `div`, `rem`, `mod`,
  `rangeTo`, `rangeUntil`, `contains`, `compareTo`, `plusAssign`,
  `minusAssign`, `timesAssign`, `divAssign`, `remAssign`, `modAssign`.
- Declarations whose parameter list contains a `vararg` modifier or a
  direct default value (`=`) are skipped. Tokens in annotation arguments
  or parameter names are not parameter modifiers or default values;
  variable-arity (`get`, `set`, `invoke`) and name-pattern
  (`componentN`) conventions are outside this check.
- Kotlin permits `inc` and `dec` declarations with value parameters.
  Their declaration checks in kotlinc constrain the receiver and return
  type, with no parameter-count constraint. K18002 therefore excludes
  both names. Increment and decrement expressions still select a
  convention call with zero arguments (`SPC-0560`). (REQ-6452, REQ-9716)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/operators.rs`); anchored on
  the `KT_PARAM_LIST` node.
- **Message template**:
  `"'operator' function '{0}' must declare {1} value parameter(s), but has {2}. Match the operator's arity, or remove 'operator'."`
- **Counterpart**: `kotlinc["INAPPLICABLE_OPERATOR_MODIFIER"]` in
  `kind.rs`.

### K18003 CompareToOperatorReturnsInt

- **Trigger**: `KotlinCompareToOperatorCheck` visits every `KT_FUN_DECL`
  carrying the `operator` modifier named `compareTo` whose explicitly
  written return type resolves to a type other than non-null
  `kotlin.Int`, including nullable typealiases. The diagnostic names the
  full written return type. Declarations with an omitted return type or
  an unresolvable return type are skipped. (REQ-6453)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/operators.rs`); anchored on
  the return-type node.
- **Message template**:
  `"Operator 'compareTo' must return 'Int', not '{0}'. Change the declared return type to 'Int'."`
- **Counterpart**: `kotlinc["COMPARE_TO_TYPE_MISMATCH"]` in `kind.rs`.

### K18004 InapplicableInfixModifier

- **Trigger**: `KotlinInfixModifierCheck` visits every `KT_FUN_DECL`
  carrying the `infix` modifier whose parameter list contains neither a
  `vararg` modifier nor a direct default value (`=`), and reports when
  either:
- the value-parameter count is not `1` (arity facet), or
- with one value parameter, the declaration has no `KT_RECEIVER_TYPE`
  child and its nearest enclosing block-like ancestor is not
  `KT_CLASS_BODY` (top-level or local non-extension function).
  (REQ-6454)
- **Stage and range**: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/operators.rs`); anchored on
  the `KT_PARAM_LIST` node.
- **Message template**:
  `"'infix' function '{0}' must be a member or extension function that takes a single value parameter."`
- **Counterpart**: `kotlinc["INAPPLICABLE_INFIX_MODIFIER"]` in
  `kind.rs`.

### K18005 OperatorModifierRequired

- **Trigger**: `operator_selection::report` finds that no `operator`
  function takes an operator's operands and that a member or an
  extension of the convention's name without the modifier does. An
  override of an `operator` function and a Java method need no modifier.
  An operand of an unknown type reports nothing. A function that a body
  declares counts as an operator, because its declaration keeps no
  modifiers in HIR. (REQ-6455, REQ-6458)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/operator_selection.rs`); anchored on the
  operator between or after operands, on the whole expression for a
  prefix operator and an index expression, and on the whole assignment
  for an assignment operator.
- **Message template**:
  `"'{0}' is called as an operator but isn't declared 'operator'. Add the modifier, or call it by name."`
- **Counterpart**: `kotlinc["OPERATOR_MODIFIER_REQUIRED"]` in `kind.rs`.

| Code     | Condition      | What the fixture shows                                  |
| -------- | -------------- | ------------------------------------------------------- |
| `K18005` | `plus`         | a binary operator on a member                           |
| `K18005` | `extension`    | an operator on an extension function                    |
| `K18005` | `unary-minus`  | a prefix operator                                       |
| `K18005` | `inc`          | a postfix operator                                      |
| `K18005` | `compare-to`   | a comparison                                            |
| `K18005` | `contains`     | `in`                                                    |
| `K18005` | `range-to`     | `..`                                                    |
| `K18005` | `get`          | an index read                                           |
| `K18005` | `set`          | an indexed assignment                                   |
| `K18005` | `times-assign` | a compound assignment, reported at the whole assignment |

## Failure paths

- `K18001` through `K18004` leave the function declaration registered in
  the item tree so callers and downstream stages continue without
  cascading errors.
- Unresolved return types and declarations with omitted return types,
  `vararg`, or default parameters stay silent rather than producing
  speculative errors.
- `K18005` types the operator as `TypeKind::Error` and records no
  function for it.
