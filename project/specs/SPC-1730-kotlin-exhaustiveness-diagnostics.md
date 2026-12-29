---
id: SPC-1730
artifact: spec
status: live
revised: 2026-12-19
states:
  [REQ-6652, REQ-6653, REQ-6654, REQ-6655, REQ-6656, REQ-6657, REQ-7557]
---

# Kotlin when-exhaustiveness diagnostics (K22)

## Status

| Metric            | Value                                                                                                                                                 |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `22` (`exhaustiveness`, compiler rule)                                                                                                                |
| Implemented codes | `6` (`K22002`–`K22007`; severity: `6` errors, `0` warnings; no `K22001`)                                                                              |
| Reserved codes    | `0`                                                                                                                                                   |
| Counterparts      | `6` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                      |
| Gold fixtures     | `31` (`K22002`: 2, `K22003`: 3, `K22004`: 1, `K22005`: 1, `K22006`: 12, `K22007`: 3, 8 clean fixtures; two fixtures state both `K22002` and `K22003`) |
| Emitting crates   | `vlie-parser` (`analysis/kotlin/when.rs`); `vlie-cfg` (`kotlin_flow.rs`, `K22006` for a `when` with a subject)                                        |

## Scope

Theme `22` covers the completeness and structural shape of Kotlin `when`
expressions and statements: duplicate or misplaced `else` branches,
empty value-producing `when` expressions, destructuring declarations in
a `when` subject, non-exhaustive `when` expressions, and invalid guard
or comma-separated condition combinations. Six error codes (`K22002`
through `K22007`) are defined, and `K22001` is unallocated.

## Boundary

- The checks in this theme run in syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`), registered as a
  `kind_scoped_check` on `KT_WHEN_EXPR`, except `K22006` for a `when`
  with a subject, which needs the subject's type and runs in flow
  analysis (`crates/vlie-cfg/src/kotlin_flow.rs`).
- `K22004` and a subjectless `K22006` determine value position via
  `is_value_required` (`crates/vlie-parser/src/analysis/kotlin/mod.rs`).
  The helper inspects the enclosing position through any
  `KT_ANNOTATED_EXPR` wrappers. Direct children of `KT_BLOCK`,
  `KT_LABELED_EXPR`, and `KT_WHEN_ENTRY`, the branch slots of
  `KT_IF_EXPR`, and the body slots of `KT_WHILE_STMT`,
  `KT_DO_WHILE_STMT`, and `KT_FOR_STMT` can serve as statements. Other
  parent slots, including initializers, expression bodies, arguments,
  conditions, iterable slots, and operands, require a value. `K01065`
  AssignmentInExpressionContext and `K01067` InvalidIfAsExpression share
  this helper.
- The `when` guard language-version gate is `K27005`
  WhenGuardBelowMinVersion (theme `27`), which can coexist with
  `K22007`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                       | Level | Lint | Counterpart (`kind.rs`)                                                                                                        | Stage                          |
| -------- | ----------------------------- | ----- | ---- | ------------------------------------------------------------------------------------------------------------------------------ | ------------------------------ |
| `K22002` | `KMultipleElseBranches`       | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis                |
| `K22003` | `KElseBranchNotLast`          | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis                |
| `K22004` | `KEmptyWhenExpression`        | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis                |
| `K22005` | `KDestructuringInWhenSubject` | Error | none | `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`                                                                               | syntax analysis                |
| `K22006` | `KNoElseInWhen`               | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis, flow analysis |
| `K22007` | `KWhenStructureError`         | Error | none | `kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"]` | syntax analysis                |

### K22002 MultipleElseBranches

- **Trigger**: `MultipleElseBranches` iterates the `KT_WHEN_ENTRY`
  children of a `KT_WHEN_EXPR` and flags every `else` entry (an entry
  with a direct `KT_ELSE_KW` token and no guard) after the first. An
  `else if condition` entry is an ordinary branch. (REQ-6652)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on each
  extra `else` `KT_WHEN_ENTRY`.
- **Message template**:
  `"A 'when' can have at most one 'else' branch. Remove the extra 'else'."`
- **Counterpart**: `kotlinc["ELSE_MISPLACED_IN_WHEN"]`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/22-exhaustiveness/MultipleElseBranchesIsFlagged.kt`.

### K22003 ElseBranchNotLast

- **Trigger**: `ElseBranchNotLast` iterates the `KT_WHEN_ENTRY` children
  of a `KT_WHEN_EXPR` and flags any `else` entry without a guard that is
  followed by at least one subsequent entry. (REQ-6653)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  misplaced `else` `KT_WHEN_ENTRY`.
- **Message template**:
  `"An 'else' branch must appear last in a 'when'. Move it to the end, or remove the entries that follow it."`
- **Counterpart**: `kotlinc["ELSE_MISPLACED_IN_WHEN"]`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/22-exhaustiveness/ElseBranchNotLastIsFlagged.kt`
  and `MultipleElseBranchesIsFlagged.kt`.

### K22004 EmptyWhenExpression

- **Trigger**: `EmptyWhenExpression` fires on a `KT_WHEN_EXPR` that has
  no `KT_WHEN_ENTRY` children and appears in a position where
  `is_value_required` returns `true`. An empty `when` in statement
  position is valid Kotlin and is not flagged. (REQ-6654)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  `KT_WHEN_EXPR`.
- **Message template**:
  `"Add at least one branch, or an 'else' branch, to this 'when'."`
- **Counterpart**: `kotlinc["NO_ELSE_IN_WHEN"]`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/22-exhaustiveness/EmptyWhenExpressionIsFlagged.kt`.

### K22005 DestructuringInWhenSubject

- **Trigger**: `DestructuringInWhenSubject` fires when a
  `KT_WHEN_EXPR`'s `KT_WHEN_SUBJECT` contains a `KT_PROPERTY_DECL` child
  with a `KT_DESTRUCTURING_DECL` child. (REQ-6655)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  `KT_DESTRUCTURING_DECL`.
- **Message template**:
  `"Declare one named subject variable, or destructure the value before the 'when'."`
- **Counterpart**: `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/22-exhaustiveness/DestructuringInWhenSubjectIsFlagged.kt`.

### K22006 NoElseInWhen

- **Trigger without a subject**: `NoElseInWhen` fires on a
  `KT_WHEN_EXPR` with no `KT_WHEN_SUBJECT`, at least one
  `KT_WHEN_ENTRY`, no `else` entry, and a parent where
  `is_value_required` returns `true`. (REQ-6656)
- **Trigger with a subject**: flow analysis reports a `when` with no
  unguarded `else` whose unguarded conditions, with what data flow ruled
  out, leave a value of the subject without a branch
  (`kotlin_when_coverage`, `SPC-0620`), when the value of the `when` is
  used or the subject is a `Boolean`, an enum or a sealed type. The last
  statement of a lambda literal counts as unused; the body of a local or
  anonymous function does not. A `when` with no entries whose value is
  used is `K22004`. (REQ-7557, REQ-9717)
- **Covered values**: only a literal `true` or `false`, an enum entry,
  an object or a type test covers a case; a constant or another
  expression covers none. No branch covers an `expect` type. An
  unresolved subject, condition or tested type and an unreadable
  hierarchy report nothing, except that a nullable subject without a
  `null` branch is reported.
- **Data flow**: from language version 2.3, or under
  `-Xdata-flow-based-exhaustiveness`, an enum entry, object, `Boolean`
  or type that an earlier comparison, type test, `when` branch or
  contract excluded needs no branch, when the subject is a stable smart
  cast sink (`SPC-0560`).
- **Stage and range**: syntax analysis without a subject and flow
  analysis with one; anchored on the `when` keyword.
- **Single-code and severity rationale**: `K22006` is the sole code for
  non-exhaustive `when` diagnostics across expression and statement
  positions, with no separate statement-warning code. From Kotlin 1.7
  onward, `kotlinc` reports non-exhaustive `when` statements over
  `enum`, `sealed`, or `Boolean` subjects as hard errors via
  `NO_ELSE_IN_WHEN`, and K2 `FirErrors` defines no separate
  `NON_EXHAUSTIVE_WHEN_STATEMENT` warning factory. Introducing a
  dedicated statement-form code or downgrading statement position to a
  warning is warranted only if K2 introduces a separate statement-form
  factory, downgrades the statement case to a warning, or a
  `kotlinc`-accepted corpus project triggers a false `K22006` on a
  `when` statement.
- **Message template**:
  `"This 'when' isn't exhaustive. Add the missing branches or an 'else' branch."`
- **Counterpart**: `kotlinc["NO_ELSE_IN_WHEN"]`.
- **Quick fix**: none.

### Conditions

Each condition for `K22006`, paired with its fixtures under
`tests/diagnostics/kotlin/22-exhaustiveness/` (`REQ-9433`):

| Code     | Condition                                    | Kind         | Fixture and what it shows                                                                                     |
| -------- | -------------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------- |
| `K22006` | `subjectless-assignment`                     | `fires`      | `NoElseInWhenAssignment.kt`: a subjectless `when` assigned                                                    |
| `K22006` | `subjectless-expression-body`                | `fires`      | `NoElseInWhenExprBody.kt`: a subjectless `when` as a function body                                            |
| `K22006` | `subjectless-return`                         | `fires`      | `NoElseInWhenReturn.kt`: a subjectless `when` returned                                                        |
| `K22006` | `non-constant-conditions`                    | `fires`      | `NoElseInWhenBooleanSubject.kt`: comparisons cover no `Boolean` value                                         |
| `K22006` | `const-val-is-not-a-literal`                 | `fires`      | `NoElseInWhenBooleanSubject.kt`: a constant beside `false`                                                    |
| `K22006` | `one-literal-branch`                         | `fires`      | `NoElseInWhenBooleanSubject.kt`: one literal of two                                                           |
| `K22006` | `const-vals-only`                            | `fires`      | `NoElseInWhenBooleanSubject.kt`: only constants                                                               |
| `K22006` | `repeated-const-val`                         | `fires`      | `NoElseInWhenBooleanSubject.kt`: a constant twice                                                             |
| `K22006` | `static-field-is-not-an-entry`               | `fires`      | `NoElseInWhenJavaEnumSubject.kt`: a static field of a Java enum                                               |
| `K22006` | `any-subject`                                | `fires`      | `NoElseInWhenNonEnumSubject.kt`: entries of an `Any` subject                                                  |
| `K22006` | `any-subject-asserted`                       | `fires`      | `NoElseInWhenNonEnumSubject.kt`: the same behind `!!`                                                         |
| `K22006` | `string-subject`                             | `fires`      | `NoElseInWhenNonEnumSubject.kt`: a `String` subject                                                           |
| `K22006` | `sampled-shape`                              | `fires`      | `NoElseInWhenSampledShapes.kt`: constant and comparison conditions, open and Java enum subjects               |
| `K22006` | `top-level-initializer`                      | `fires`      | `NoElseInWhenSealedAcrossFiles.kt`: a top-level property over another file's type                             |
| `K22006` | `property-initializer`                       | `fires`      | `NoElseInWhenSealedAcrossFiles.kt`: a class property                                                          |
| `K22006` | `enum-statement`                             | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a statement over an enum                                         |
| `K22006` | `sealed-statement`                           | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a statement over a sealed type                                   |
| `K22006` | `nullable-boolean-without-null`              | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: no `null` branch                                                 |
| `K22006` | `empty-statement`                            | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: no entries                                                       |
| `K22006` | `lambda-result-over-enum`                    | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`, `NoElseInWhenFunctionValue.kt`: a finite subject ending a lambda |
| `K22006` | `value-of-a-branch`                          | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a `when` as another branch's value                               |
| `K22006` | `write-forgets-the-comparison`               | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: an assignment after the comparison                               |
| `K22006` | `compared-on-one-path`                       | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a comparison on one path only                                    |
| `K22006` | `local-function-body`                        | `fires`      | `NoElseInWhenFunctionValue.kt`: a local `fun` uses its value                                                  |
| `K22006` | `anonymous-function-body`                    | `fires`      | `NoElseInWhenFunctionValue.kt`: an anonymous `fun` uses its value                                             |
| `K22006` | `mutable-property`                           | `fires`      | `NoElseInWhenUnstableSubject.kt`: a `var` property is not stable                                              |
| `K22006` | `custom-getter`                              | `fires`      | `NoElseInWhenUnstableSubject.kt`: a computed property is not stable                                           |
| `K22006` | `mutable-property-copy`                      | `fires`      | `NoElseInWhenUnstableSubject.kt`: a copy of a `var` property is no alias                                      |
| `K22006` | `reassigned-alias`                           | `fires`      | `NoElseInWhenUnstableSubject.kt`: a write ends an alias                                                       |
| `K22006` | `joined-alias`                               | `fires`      | `NoElseInWhenUnstableSubject.kt`: an alias of one path only                                                   |
| `K22006` | `closure-write`                              | `fires`      | `NoElseInWhenUnstableSubject.kt`: a closure writes the variable                                               |
| `K22006` | `closure-write-read-in-class`                | `fires`      | `NoElseInWhenUnstableSubject.kt`: the same, read in a local class                                             |
| `K22006` | `class-body-unchecked-value`                 | `fires`      | `NoElseInWhenUnstableSubject.kt`: a local class reads a value nothing compared                                |
| `K22006` | `expect-sealed`                              | `fires`      | `NoElseInWhenExpectSubject.kt`: an `expect` sealed type                                                       |
| `K22006` | `expect-enum`                                | `fires`      | `NoElseInWhenExpectSubject.kt`: an `expect` enum                                                              |
| `K22006` | `expect-statement`                           | `fires`      | `NoElseInWhenExpectSubject.kt`: a statement over an `expect` sealed type                                      |
| `K22006` | `context-sensitive-missing-entry`            | `fires`      | `NoElseInWhenContextSensitiveNames.kt`: a bare entry leaves another                                           |
| `K22006` | `context-sensitive-missing-subclass`         | `fires`      | `NoElseInWhenContextSensitiveNames.kt`: a bare subclass leaves an object                                      |
| `K22006` | `context-sensitive-missing-after-comparison` | `fires`      | `NoElseInWhenContextSensitiveNames.kt`: a bare comparison excludes the wrong entry                            |
| `K22006` | `context-sensitive-names`                    | `near-miss`  | `WhenContextSensitiveNamesAreClean.kt`: bare entries and subclasses in branches, `is` checks and comparisons  |
| `K22006` | `both-boolean-literals`                      | `near-miss`  | `WhenBooleanSubjectWithBothLiteralsIsClean.kt`: both literals                                                 |
| `K22006` | `every-java-entry`                           | `near-miss`  | `WhenJavaEnumSubjectWithAllEntriesIsClean.kt`: every entry                                                    |
| `K22006` | `else-branch`                                | `near-miss`  | `WhenNonEnumSubjectWithElseIsClean.kt`, `WhenWithElseOrStatementIsClean.kt`: `else`                           |
| `K22006` | `ruled-out-by-data-flow`                     | `near-miss`  | `WhenRuledOutByDataFlowIsClean.kt`: values earlier checks excluded                                            |
| `K22006` | `ruled-out-through-alias`                    | `near-miss`  | `WhenRuledOutThroughAliasIsClean.kt`: exclusions through copies, assignments and class bodies                 |
| `K22006` | `open-subject-lambda-result`                 | `near-miss`  | `NoElseInWhenFunctionValue.kt`: an open subject ending a lambda or a block body                               |
| `K22006` | `unresolved-types`                           | `unknown`    | `NoElseInWhenUnknownSubject.kt`: unresolved subject type, tested type and entry                               |
| `K22006` | `condition-that-resolves-to-nothing`         | `unknown`    | `NoElseInWhenSealedAcrossFiles.kt`: an unresolved condition reports nothing                                   |
| `K22006` | `comparison-rules-nothing-out`               | `gate`       | `NoElseInWhenBelowDataFlowExhaustiveness.kt`: language version 2.2 ignores data flow                          |
| `K22006` | `data-flow-flag`                             | `gate`       | `WhenRuledOutByFlagIsClean.kt`: the flag turns data flow on at 2.2                                            |
| `K22006` | `binary-enum`                                | `binary`     | `NoElseInWhenBinaryEnumSubject.kt`: an enum read from a class file                                            |
| `K22006` | `report-after-unknown`                       | `recovery`   | `NoElseInWhenUnknownSubject.kt`: a later `when` is still reported, once                                       |
| `K22006` | -                                            | `configured` | Does not apply: a compiler error cannot be turned off                                                         |
| `K22006` | -                                            | `suppressed` | Does not apply: a compiler error cannot be suppressed                                                         |

### K22007 WhenStructureError

- **Trigger**: `WhenStructureError` inspects each `KT_WHEN_ENTRY` of a
  `KT_WHEN_EXPR` for its count of `KT_WHEN_CONDITION` children
  (`n_conditions`) and presence of a `KT_WHEN_GUARD` child (`has_guard`)
  against whether `KT_WHEN_SUBJECT` is absent (`subjectless`). It fires
  once per offending entry when
  `(subjectless && (has_guard || n_conditions >= 2)) || (n_conditions >= 2 && has_guard)`.
  (REQ-6657)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on each
  offending `KT_WHEN_ENTRY`.
- **Message template**:
  `"This 'when' is structurally invalid. A comma-separated condition needs a subject, and a guard cannot stand without one."`
- **Counterpart**:
  `kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"]`.

## Failure paths

- `K22002`, `K22003`, and `K22007`: syntax checks never mutate the CST,
  so all `when` entries remain in place for HIR lowering and type
  inference (`lower_kt_when_entry` lowers the first `KT_WHEN_CONDITION`
  of a comma-separated entry together with any guard and body).
- `K22004`: HIR lowers an empty `when` to `Expr::Match` with zero arms
  (using a `Literal(true)` scrutinee sentinel when subjectless) rather
  than `Expr::Missing`, and `schedule_match` in
  `crates/vlie-infer/src/walk/flow.rs` types a zero-arm match as
  `Never`.
- `K22005`: HIR lowers the destructured bindings as `Stmt::Let`
  statements in a synthetic `Expr::Block` preceding the `Expr::Match`
  and uses a `Literal(true)` scrutinee sentinel, keeping branch bodies
  resolvable.
- `K22006`: HIR lowers the written entries directly with no synthetic
  `else` arm, and `schedule_match` computes the expression's type as the
  least upper bound of the written branch bodies.
