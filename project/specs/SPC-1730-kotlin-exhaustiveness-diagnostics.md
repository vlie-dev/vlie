---
id: SPC-1730
artifact: spec
status: live
revised: 2027-01-02
states:
  [REQ-6652, REQ-6653, REQ-6654, REQ-6655, REQ-6656, REQ-6657, REQ-7557]
---

# Kotlin when-exhaustiveness diagnostics (K22)

## Status

| Metric            | Value                                                                                                               |
| ----------------- | ------------------------------------------------------------------------------------------------------------------- |
| Theme             | `22` (`exhaustiveness`, compiler rule)                                                                              |
| Implemented codes | `6` (`K22002`–`K22007`; severity: `6` errors, `0` warnings; no `K22001`)                                            |
| Reserved codes    | `0`                                                                                                                 |
| Counterparts      | `6` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                    |
| Gold fixtures     | One per condition under [Conditions](#conditions)                                                                   |
| Emitting crates   | `vlie-syntax-check-kotlin` (`when.rs`); `vlie-cfg-queries` (`kotlin_flow.rs`, `K22006` for a `when` with a subject) |

## Scope

Theme `22` covers the completeness and structural shape of Kotlin `when`
expressions and statements: duplicate or misplaced `else` branches,
empty value-producing `when` expressions, illegal declarations in a
`when` subject, subjectless `when` expressions without `else`, and
invalid guard or comma-separated condition combinations. Six error codes
(`K22002` through `K22007`) are defined, and `K22001` is unallocated.

## Boundary

- The checks in this theme run in syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/when.rs`), registered as
  a `kind_scoped_check` on `KT_WHEN_EXPR`, except `K22006` for a `when`
  with a subject, which needs the subject's type and runs in flow
  analysis (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`).
- `K22004` and a subjectless `K22006` report a `when` whose value is
  used, as `is_used_as_expression`
  (`crates/syntax/vlie-syntax-check-kotlin/src/lib.rs`) decides. A
  branch of an `if`, `when` or `try`, and the last statement of such a
  branch's block, is used when the whole construct is; the branches of
  an `if` without `else` are not. Annotations and labels are
  transparent. The body of a function, lambda, loop, `init` or `finally`
  block supplies no value. Every other position follows
  `is_value_required`: the condition of an `if` or loop, an initializer,
  an expression body, an argument, an operand or a parenthesized
  expression is used, and a statement of a block or a script is not.
  `K01067` InvalidIfAsExpression shares `is_used_as_expression`.
- The `when` guard language-version gate is `K27005`
  WhenGuardBelowMinVersion (theme `27`), which can coexist with
  `K22007`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                            | Level | Lint | Counterpart (`kind.rs`)                                                                                                        | Stage                          |
| -------- | ---------------------------------- | ----- | ---- | ------------------------------------------------------------------------------------------------------------------------------ | ------------------------------ |
| `K22002` | `KMultipleElseBranches`            | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis                |
| `K22003` | `KElseBranchNotLast`               | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis                |
| `K22004` | `KEmptyWhenExpression`             | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis                |
| `K22005` | `KIllegalDeclarationInWhenSubject` | Error | none | `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`                                                                               | syntax analysis                |
| `K22006` | `KNoElseInWhen`                    | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis, flow analysis |
| `K22007` | `KWhenStructureError`              | Error | none | `kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"]` | syntax analysis                |

### K22002 MultipleElseBranches

- **Trigger**: `MultipleElseBranches` iterates the `KT_WHEN_ENTRY`
  children of a `KT_WHEN_EXPR` and flags every `else` entry (an entry
  with a direct `KT_ELSE_KW` token and no guard) after the first. An
  `else if condition` entry is an ordinary branch. (REQ-6652)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/when.rs`); anchored on
  each extra `else` `KT_WHEN_ENTRY`.
- **Message template**:
  `"A 'when' can have at most one 'else' branch. Remove the extra 'else'."`
- **Counterpart**: `kotlinc["ELSE_MISPLACED_IN_WHEN"]`.

### K22003 ElseBranchNotLast

- **Trigger**: `ElseBranchNotLast` iterates the `KT_WHEN_ENTRY` children
  of a `KT_WHEN_EXPR` and flags any `else` entry without a guard that is
  followed by at least one subsequent entry. (REQ-6653)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/when.rs`); anchored on
  the misplaced `else` `KT_WHEN_ENTRY`.
- **Message template**:
  `"An 'else' branch must appear last in a 'when'. Move it to the end, or remove the entries that follow it."`
- **Counterpart**: `kotlinc["ELSE_MISPLACED_IN_WHEN"]`.

### K22004 EmptyWhenExpression

- **Trigger**: `EmptyWhenExpression` fires on a `KT_WHEN_EXPR` that has
  no `KT_WHEN_ENTRY` children and whose value is used. An empty `when`
  statement is not flagged by this code. (REQ-6654)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/when.rs`); anchored on
  the `KT_WHEN_EXPR`.
- **Message template**:
  `"Add at least one branch, or an 'else' branch, to this 'when'."`
- **Counterpart**: `kotlinc["NO_ELSE_IN_WHEN"]`.

### K22005 IllegalDeclarationInWhenSubject

- **Trigger**: `IllegalDeclarationInWhenSubject` fires when the
  `KT_PROPERTY_DECL` in a `KT_WHEN_EXPR`'s `KT_WHEN_SUBJECT` is anything
  but one named `val` with an `=` initializer: a `var`, a destructuring
  declaration, a delegated property, or a variable with no initializer.
  (REQ-6655)
- **Compiler release**: A destructuring declaration, a `var` one too, is
  reported for a compiler from 2.0.20 on, and another variable for every
  one (SPC-0180). `K02025` reports a destructuring declaration with no
  initializer at every release.
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/when.rs`); anchored on
  the part that is not allowed: the `var` keyword, the
  `KT_DESTRUCTURING_DECL`, the delegate, or the `val` keyword of a
  variable with no initializer. The first of them in that order reports.
- **Message template**:
  `"The subject of a 'when' can only declare one named 'val' with an '=' initializer. Declare it that way, or move the declaration before the 'when'."`
- **Counterpart**: `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`.

### K22006 NoElseInWhen

- **Trigger without a subject**: `NoElseInWhen` fires on a
  `KT_WHEN_EXPR` with no `KT_WHEN_SUBJECT`, at least one
  `KT_WHEN_ENTRY`, no `else` entry, and a used value. (REQ-6656)
- **Trigger with a subject**: flow analysis reports a `when` with no
  unguarded `else` whose unguarded conditions, with what data flow ruled
  out, leave a value of the subject without a branch
  (`vlie_inference_branch_coverage::flow_match::kotlin_when_coverage`,
  `SPC-0620`), when the value of the `when` is used or the subject is a
  `Boolean`, an enum or a sealed type. The last statement of a lambda
  literal counts as unused; the body of a local or anonymous function
  does not. A `when` with no entries whose value is used is `K22004`.
  (REQ-7557, REQ-9717)
- **Covered values**: only a literal `true`, `false` or `null`, an
  expression of type `Nothing?`, an enum entry, an object (including a
  bare class name denoting its companion object) or a type test
  (including positive and negated function-type aliases mapped to
  `FunctionN` or `SuspendFunctionN` and flexible platform types
  unwrapped to their lower bound) covers a case; a constant or another
  expression covers none. Unbounded Kotlin type parameters (and star
  projections over them) carry Kotlin's implicit `kotlin.Any?` upper
  bound. Each declared type-parameter bound keeps its own nullability
  (matching `kotlinc`'s `unwrapTypeParameterAndIntersectionTypes`),
  while a nullable captured type carries its nullability onto its upper
  bound unless overridden by a non-null intersection such as `T & Any`.
  Unavailable or out-of-range type-parameter declarations, capture
  self-placeholders, empty intersections, and unresolved compound parts
  mark the expansion incomplete so uncovered matches stay
  `WhenCoverage::Unknown` while preserving positive
  `WhenCoverage::Exhaustive` proofs from sibling components. No branch
  covers an `expect` type other than `kotlin.Boolean`.
- **`None` vs. `WhenCoverage::Unknown` contract**:
  `in_progress_when_coverage` and `kotlin_when_coverage` return `None`
  (or omit the match from the published list) for non-`Match`
  expressions, matches with an unguarded `else` branch, synthetic
  non-`LocalRef` subjects absent from `source_map`, unattributed
  published subjects, and in-progress subjects carrying transient solver
  state (`SOLVER_STATE`). They return `WhenCoverage::Unknown` (reporting
  nothing) when a subject, condition, or tested type is unresolved, a
  hierarchy is unreadable, or a type-parameter owner/index is missing or
  corrupt and no other component of a compound subject is proven
  exhaustive.
- **Data flow**: from language version 2.3, or under
  `-Xdata-flow-based-exhaustiveness`, an enum entry, object, `Boolean`
  or type that an earlier comparison, type test, `when` branch or
  contract excluded needs no branch, when the subject is a stable smart
  cast sink (`SPC-0560`).
- **Compiler release**: a `when` statement whose subject is an
  intersection or a captured type with a `Boolean`, an enum or a sealed
  type as a part or bound needs every value covered for a compiler from
  2.1.20 on. One over a type parameter with such a bound does from
  language version 2.1 on too (SPC-0180). A used `when` does at every
  version. The result of a member or an extension of a value with a
  projected type argument, such as `box.value` for a `Box<out Mode>`,
  has a captured type (SPC-0560).
- **Stage and range**: syntax analysis without a subject and flow
  analysis with one; anchored on the `when` keyword.
- **Single-code and severity rationale**: `K22006` is the sole code for
  non-exhaustive `when` diagnostics across expression and statement
  positions, with no separate statement-warning code. `kotlinc` reports
  non-exhaustive `when` statements over `enum`, `sealed`, or `Boolean`
  subjects as hard errors via `NO_ELSE_IN_WHEN`, and K2 `FirErrors`
  defines no separate `NON_EXHAUSTIVE_WHEN_STATEMENT` warning factory.
  Introducing a dedicated statement-form code or downgrading statement
  position to a warning is warranted only if K2 introduces a separate
  statement-form factory, downgrades the statement case to a warning, or
  a `kotlinc`-accepted corpus project triggers a false `K22006` on a
  `when` statement.
- **Message template**:
  `"This 'when' isn't exhaustive. Add the missing branches or an 'else' branch."`
- **Counterpart**: `kotlinc["NO_ELSE_IN_WHEN"]`.
- **`quickfix` code action**: none.

### Conditions

Each condition for `K22006` of a `when` with a subject, paired with its
fixtures under `tests/diagnostics/kotlin/22-exhaustiveness/`
(`REQ-9433`). The table of the theme lists those without a subject.

| Code     | Condition                                    | Kind         | Fixture and what it shows                                                                                                                 |
| -------- | -------------------------------------------- | ------------ | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `K22006` | `non-constant-conditions`                    | `fires`      | `NoElseInWhenBooleanSubject.kt`: comparisons cover no `Boolean` value                                                                     |
| `K22006` | `const-val-is-not-a-literal`                 | `fires`      | `NoElseInWhenBooleanSubject.kt`: a constant beside `false`                                                                                |
| `K22006` | `one-literal-branch`                         | `fires`      | `NoElseInWhenBooleanSubject.kt`: one literal of two                                                                                       |
| `K22006` | `const-vals-only`                            | `fires`      | `NoElseInWhenBooleanSubject.kt`: only constants                                                                                           |
| `K22006` | `repeated-const-val`                         | `fires`      | `NoElseInWhenBooleanSubject.kt`: a constant twice                                                                                         |
| `K22006` | `static-field-is-not-an-entry`               | `fires`      | `NoElseInWhenJavaEnumSubject.kt`: a static field of a Java enum                                                                           |
| `K22006` | `any-subject`                                | `fires`      | `NoElseInWhenNonEnumSubject.kt`: entries of an `Any` subject                                                                              |
| `K22006` | `any-subject-asserted`                       | `fires`      | `NoElseInWhenNonEnumSubject.kt`: the same behind `!!`                                                                                     |
| `K22006` | `string-subject`                             | `fires`      | `NoElseInWhenNonEnumSubject.kt`: a `String` subject                                                                                       |
| `K22006` | `sampled-shape`                              | `fires`      | `NoElseInWhenSampledShapes.kt`: constant and comparison conditions, open and Java enum subjects                                           |
| `K22006` | `top-level-initializer`                      | `fires`      | `NoElseInWhenSealedAcrossFiles.kt`: a top-level property over another file's type                                                         |
| `K22006` | `property-initializer`                       | `fires`      | `NoElseInWhenSealedAcrossFiles.kt`: a class property                                                                                      |
| `K22006` | `enum-statement`                             | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a statement over an enum                                                                     |
| `K22006` | `sealed-statement`                           | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a statement over a sealed type                                                               |
| `K22006` | `nullable-boolean-without-null`              | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: no `null` branch                                                                             |
| `K22006` | `empty-statement`                            | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: no entries                                                                                   |
| `K22006` | `lambda-result-over-enum`                    | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`, `NoElseInWhenFunctionValue.kt`: a finite subject ending a lambda                             |
| `K22006` | `value-of-a-branch`                          | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a `when` as another branch's value                                                           |
| `K22006` | `write-forgets-the-comparison`               | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: an assignment after the comparison                                                           |
| `K22006` | `compared-on-one-path`                       | `fires`      | `NoElseInWhenStatementOverFiniteSubject.kt`: a comparison on one path only                                                                |
| `K22006` | `local-function-body`                        | `fires`      | `NoElseInWhenFunctionValue.kt`: a local `fun` uses its value                                                                              |
| `K22006` | `anonymous-function-body`                    | `fires`      | `NoElseInWhenFunctionValue.kt`: an anonymous `fun` uses its value                                                                         |
| `K22006` | `mutable-property`                           | `fires`      | `NoElseInWhenUnstableSubject.kt`: a `var` property is not stable                                                                          |
| `K22006` | `custom-getter`                              | `fires`      | `NoElseInWhenUnstableSubject.kt`: a computed property is not stable                                                                       |
| `K22006` | `mutable-property-copy`                      | `fires`      | `NoElseInWhenUnstableSubject.kt`: a copy of a `var` property is no alias                                                                  |
| `K22006` | `reassigned-alias`                           | `fires`      | `NoElseInWhenUnstableSubject.kt`: a write ends an alias                                                                                   |
| `K22006` | `joined-alias`                               | `fires`      | `NoElseInWhenUnstableSubject.kt`: an alias of one path only                                                                               |
| `K22006` | `closure-write`                              | `fires`      | `NoElseInWhenUnstableSubject.kt`: a closure writes the variable                                                                           |
| `K22006` | `closure-write-read-in-class`                | `fires`      | `NoElseInWhenUnstableSubject.kt`: the same, read in a local class                                                                         |
| `K22006` | `class-body-unchecked-value`                 | `fires`      | `NoElseInWhenUnstableSubject.kt`: a local class reads a value nothing compared                                                            |
| `K22006` | `expect-sealed`                              | `fires`      | `NoElseInWhenExpectSubject.kt`: an `expect` sealed type                                                                                   |
| `K22006` | `expect-enum`                                | `fires`      | `NoElseInWhenExpectSubject.kt`: an `expect` enum                                                                                          |
| `K22006` | `expect-statement`                           | `fires`      | `NoElseInWhenExpectSubject.kt`: a statement over an `expect` sealed type                                                                  |
| `K22006` | `context-sensitive-missing-entry`            | `fires`      | `NoElseInWhenContextSensitiveNames.kt`: a bare entry leaves another                                                                       |
| `K22006` | `context-sensitive-missing-subclass`         | `fires`      | `NoElseInWhenContextSensitiveNames.kt`: a bare subclass leaves an object                                                                  |
| `K22006` | `context-sensitive-missing-after-comparison` | `fires`      | `NoElseInWhenContextSensitiveNames.kt`: a bare comparison excludes the wrong entry                                                        |
| `K22006` | `unbounded-type-parameter-missing-null`      | `fires`      | `NoElseInWhenUnboundedTypeParameter.kt`: unbounded `T`, chained `U : T`, and `Box<*>.v` without `null`                                    |
| `K22006` | `nullable-bound-and-capture-missing-null`    | `fires`      | `NoElseInWhenNullableBoundAndCapture.kt`: `T : S?`, `U : T`, `BoxNull<*>.v`, and nullable `BoxOpt` captures without `null`                |
| `K22006` | `context-sensitive-names`                    | `near-miss`  | `WhenContextSensitiveNamesAreClean.kt`: bare entries and subclasses in branches, `is` checks and comparisons                              |
| `K22006` | `unbounded-type-parameter-covered`           | `near-miss`  | `WhenUnboundedTypeParameterIsClean.kt`: `is Any` + `null` on `T`, `U : T`, `Box<*>.v`, and `is Any` on `T & Any`                          |
| `K22006` | `nullable-bound-and-capture-covered`         | `near-miss`  | `WhenNullableBoundAndCaptureAreClean.kt`: nullable bounds and captures with `null` or `T & Any`, plus use-site `T?` over non-null `T : S` |
| `K22006` | `companion-and-function-alias-covered`       | `near-miss`  | `WhenCompanionAndFunctionAliasAreClean.kt`: bare companion objects, function aliases, and flexible exclusions                             |
| `K22006` | `both-boolean-literals`                      | `near-miss`  | `WhenBooleanSubjectWithBothLiteralsIsClean.kt`: both literals                                                                             |
| `K22006` | `every-java-entry`                           | `near-miss`  | `WhenJavaEnumSubjectWithAllEntriesIsClean.kt`: every entry                                                                                |
| `K22006` | `else-branch`                                | `near-miss`  | `WhenNonEnumSubjectWithElseIsClean.kt`, `NoElseInWhen_else_branch.kt`: `else`                                                             |
| `K22006` | `ruled-out-by-data-flow`                     | `near-miss`  | `WhenRuledOutByDataFlowIsClean.kt`: values earlier checks excluded                                                                        |
| `K22006` | `ruled-out-through-alias`                    | `near-miss`  | `WhenRuledOutThroughAliasIsClean.kt`: exclusions through copies, assignments and class bodies                                             |
| `K22006` | `open-subject-lambda-result`                 | `near-miss`  | `NoElseInWhenFunctionValue.kt`: an open subject ending a lambda or a block body                                                           |
| `K22006` | `unresolved-types`                           | `unknown`    | `NoElseInWhenUnknownSubject.kt`: unresolved subject type, tested type and entry                                                           |
| `K22006` | `condition-that-resolves-to-nothing`         | `unknown`    | `NoElseInWhenSealedAcrossFiles.kt`: an unresolved condition reports nothing                                                               |
| `K22006` | `comparison-rules-nothing-out`               | `gate`       | `NoElseInWhenBelowDataFlowExhaustiveness.kt`: language version 2.2 ignores data flow                                                      |
| `K22006` | `data-flow-flag`                             | `gate`       | `WhenRuledOutByFlagIsClean.kt`: the flag turns data flow on at 2.2                                                                        |
| `K22006` | `binary-enum`                                | `binary`     | `NoElseInWhenBinaryEnumSubject.kt`: an enum read from a class file                                                                        |
| `K22006` | `report-after-unknown`                       | `recovery`   | `NoElseInWhenUnknownSubject.kt`: a later `when` is still reported, once                                                                   |
| `K22006` | -                                            | `configured` | Does not apply: a compiler error cannot be turned off                                                                                     |
| `K22006` | -                                            | `suppressed` | Does not apply: a compiler error cannot be suppressed                                                                                     |

### K22007 WhenStructureError

- **Trigger**: `WhenStructureError` inspects each `KT_WHEN_ENTRY` of a
  `KT_WHEN_EXPR` for a comma token (`has_comma`, a trailing comma
  included) and a `KT_WHEN_GUARD` child (`has_guard`) against whether
  `KT_WHEN_SUBJECT` is absent (`subjectless`). It fires once per
  offending entry when
  `(subjectless && (has_guard || has_comma)) || (has_comma && has_guard)`.
  (REQ-6657)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/when.rs`); anchored on
  each offending `KT_WHEN_ENTRY`.
- **Message template**:
  `"This 'when' is structurally invalid. A comma-separated condition needs a subject, and a guard cannot stand without one."`
- **Counterpart**:
  `kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"]`.

### Conditions

| Code     | Condition                       | Kind        | What the fixture shows                                                                                                                     |
| -------- | ------------------------------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `K22002` | `second-else`                   | fires       | A second `else` entry.                                                                                                                     |
| `K22002` | `guarded-else`                  | near-miss   | An `else if` entry beside the `else` entry.                                                                                                |
| `K22002` | -                               | unknown     | the rule reads only the syntax tree; no name or type is resolved                                                                           |
| `K22002` | -                               | gate        | the rule is the same at every language level                                                                                               |
| `K22002` | -                               | binary      | the rule reads only the syntax tree; no declaration is read                                                                                |
| `K22002` | `recovery`                      | recovery    | A type error in the extra `else` body is still reported.                                                                                   |
| `K22003` | `else-before-entry`             | fires       | An `else` entry with an entry after it.                                                                                                    |
| `K22003` | `else-last`                     | near-miss   | The only `else` entry is last.                                                                                                             |
| `K22003` | `guarded-else`                  | near-miss   | Entries follow an `else if` entry.                                                                                                         |
| `K22003` | -                               | unknown     | the rule reads only the syntax tree; no name or type is resolved                                                                           |
| `K22003` | -                               | gate        | the rule is the same at every language level                                                                                               |
| `K22003` | -                               | binary      | the rule reads only the syntax tree; no declaration is read                                                                                |
| `K22003` | `recovery`                      | recovery    | A type error in the entry after the `else` is still reported.                                                                              |
| `K22004` | `expression-body`               | fires       | An empty `when` as an expression body.                                                                                                     |
| `K22004` | `initializer`                   | fires       | An empty `when` as a property initializer.                                                                                                 |
| `K22004` | `if-branch`                     | fires       | An empty `when` as a branch of an `if` whose value is used.                                                                                |
| `K22004` | `statement`                     | near-miss   | An empty `when` statement, with and without a subject.                                                                                     |
| `K22004` | `lambda-tail`                   | near-miss   | An empty `when` last in a `Unit` lambda.                                                                                                   |
| `K22004` | -                               | unknown     | the rule reads only the syntax tree; no name or type is resolved                                                                           |
| `K22004` | -                               | gate        | the rule is the same at every language level                                                                                               |
| `K22004` | -                               | binary      | the rule reads only the syntax tree; no declaration is read                                                                                |
| `K22004` | `recovery`                      | recovery    | A later type error is still reported.                                                                                                      |
| `K22005` | `destructuring-subject`         | `fires`     | A destructuring declaration as the subject.                                                                                                |
| `K22005` | `var-subject`                   | fires       | A `var` subject variable.                                                                                                                  |
| `K22005` | `delegated-subject`             | fires       | A delegated subject variable.                                                                                                              |
| `K22005` | `no-initializer`                | fires       | A subject variable without an initializer.                                                                                                 |
| `K22005` | `val-subject`                   | near-miss   | A `val` subject variable with an initializer.                                                                                              |
| `K22005` | `mutable-subject`               | `fires`     | A `var` subject, including with a declaration annotation.                                                                                  |
| `K22005` | `variable-subject`              | `fires`     | A `var` subject for a compiler that takes any destructured one.                                                                            |
| `K22005` | `subject-without-initializer`   | `fires`     | A bare, typed or annotated subject variable without an initializer.                                                                        |
| `K22005` | `initialized-subject`           | `near-miss` | Named initialized `val` subjects with and without annotations and ordinary expression subjects.                                            |
| `K22005` | -                               | unknown     | the rule reads only the syntax tree; no name or type is resolved                                                                           |
| `K22005` | -                               | gate        | the rule is the same at every language level                                                                                               |
| `K22005` | -                               | binary      | the rule reads only the syntax tree; no declaration is read                                                                                |
| `K22005` | `recovery`                      | recovery    | The branches still see the variable and report a type error.                                                                               |
| `K22006` | `expression-body`               | fires       | A subjectless `when` as an expression body.                                                                                                |
| `K22006` | `initializer`                   | fires       | A subjectless `when` as an initializer.                                                                                                    |
| `K22006` | `return-value`                  | fires       | A subjectless `when` as a `return` value.                                                                                                  |
| `K22006` | `if-branch`                     | fires       | The last statement of a block branch of a used `if`.                                                                                       |
| `K22006` | `when-branch`                   | fires       | A branch of a used `when`.                                                                                                                 |
| `K22006` | `try-value`                     | fires       | The last statement of a `catch` block of a used `try`.                                                                                     |
| `K22006` | `labeled`                       | fires       | A labeled `when` as an initializer.                                                                                                        |
| `K22006` | `else-branch`                   | near-miss   | An `else` entry closes the `when`.                                                                                                         |
| `K22006` | `statement`                     | near-miss   | A `when` statement.                                                                                                                        |
| `K22006` | `discarded-branch`              | near-miss   | Branches of statements, loop bodies, `finally` blocks and `Unit` lambdas.                                                                  |
| `K22006` | `recovery`                      | recovery    | A branch type error is still reported.                                                                                                     |
| `K22006` | `type-parameter-expression`     | fires       | A compiler before 2.1.20 reports a used `when` over a type parameter.                                                                      |
| `K22006` | `narrowed-class`                | fires       | A smart cast to a subtype gives the statement one enum or sealed class to cover.                                                           |
| `K22006` | `compound-statement`            | fires       | A statement over an intersection or a captured type at language version 2.0.                                                               |
| `K22006` | `captured-statement`            | fires       | A statement over the result of a projected receiver, for a compiler from 2.1.20 on.                                                        |
| `K22006` | `approximated-statement`        | fires       | A local, a branch, an argument or an operator approximates a captured type for each compiler.                                              |
| `K22006` | `declared-subject`              | fires       | A subject that the `when` declares has the type of its declaration to cover.                                                               |
| `K22006` | `nested-when-in-statement-when` | fires       | A `when` used as the subject or a branch condition of an outer statement `when` is evaluated as an expression and requires exhaustiveness. |
| `K22007` | `guard-without-subject`         | fires       | A guard in a subjectless `when`.                                                                                                           |
| `K22007` | `else-guard-without-subject`    | fires       | An `else if` entry in a subjectless `when`.                                                                                                |
| `K22007` | `comma-without-subject`         | fires       | Comma-separated conditions without a subject.                                                                                              |
| `K22007` | `trailing-comma`                | fires       | One condition with a trailing comma without a subject.                                                                                     |
| `K22007` | `comma-with-guard`              | fires       | Comma-separated conditions with a guard.                                                                                                   |
| `K22007` | `comma-with-subject`            | near-miss   | Comma-separated conditions with a subject.                                                                                                 |
| `K22007` | `guard-with-subject`            | near-miss   | A guard and an `else if` entry with a subject.                                                                                             |
| `K22007` | -                               | unknown     | the rule reads only the syntax tree; no name or type is resolved                                                                           |
| `K22007` | -                               | gate        | the result is the same at every language level; `K27005` owns the level of guards                                                          |
| `K22007` | -                               | binary      | the rule reads only the syntax tree; no declaration is read                                                                                |
| `K22007` | `recovery`                      | recovery    | A type error in a later branch is still reported.                                                                                          |

## Failure paths

- `K22002`, `K22003`, and `K22007`: syntax checks never mutate the CST,
  so all `when` entries remain in place for HIR lowering and type
  inference (`lower_kt_when_entry` lowers the first `KT_WHEN_CONDITION`
  of a comma-separated entry together with any guard and body).
- `K22004`: HIR lowers an empty `when` to `Expr::Match` with zero arms
  (using a `Literal(true)` scrutinee sentinel when subjectless) rather
  than `Expr::Missing`, and `schedule_match` in
  `crates/infer/vlie-inference-expressions/src/statement_attribution.rs`
  types a zero-arm match as `Never`.
- `K22005`: HIR lowers destructured bindings as `Stmt::Let` statements
  in a synthetic `Expr::Block` preceding the `Expr::Match` and uses a
  `Literal(true)` scrutinee sentinel, keeping branch bodies resolvable.
  Any other subject variable is lowered as a local variable.
- `K22006`: HIR lowers the written entries directly with no synthetic
  `else` arm, and `schedule_match` computes the expression's type as the
  least upper bound of the written branch bodies.
