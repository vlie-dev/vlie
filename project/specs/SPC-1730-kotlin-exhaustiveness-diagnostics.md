---
id: SPC-1730
artifact: spec
status: live
revised: 2026-12-29
states:
  [REQ-6652, REQ-6653, REQ-6654, REQ-6655, REQ-6656, REQ-6657, REQ-7557]
---

# Kotlin when-exhaustiveness diagnostics (K22)

## Status

| Metric            | Value                                                                               |
| ----------------- | ----------------------------------------------------------------------------------- |
| Theme             | `22` (`exhaustiveness`, compiler rule)                                              |
| Implemented codes | `6` (`K22002`–`K22007`; severity: `6` errors, `0` warnings; no `K22001`)            |
| Reserved codes    | `0`                                                                                 |
| Counterparts      | `6` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                    |
| Gold fixtures     | One per condition under [Conditions](#conditions)                                   |
| Emitting crate    | `vlie-parser` (`analysis/kotlin/when.rs`)                                           |

## Scope

Theme `22` covers the completeness and structural shape of Kotlin `when`
expressions and statements: duplicate or misplaced `else` branches,
empty value-producing `when` expressions, illegal declarations in a
`when` subject, subjectless `when` expressions without `else`, and
invalid guard
or comma-separated condition combinations. Six error codes (`K22002`
through `K22007`) are defined, and `K22001` is unallocated.

## Boundary

- Every implemented check in this theme runs in syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`), registered as a
  `kind_scoped_check` on `KT_WHEN_EXPR`.
- `K22004` and `K22006` report a `when` whose value is used, as
  `is_used_as_expression`
  (`crates/vlie-parser/src/analysis/kotlin/mod.rs`) decides. A branch of
  an `if`, `when` or `try`, and the last statement of such a branch's
  block, is used when the whole construct is; the branches of an `if`
  without `else` are not. Annotations and labels are transparent. The
  body of a function, lambda, loop, `init` or `finally` block supplies no
  value. Every other position follows `is_value_required`: the condition
  of an `if` or loop, an initializer, an expression body, an argument, an
  operand or a parenthesized expression is used, and a statement of a
  block or a script is not. `K01067` InvalidIfAsExpression shares
  `is_used_as_expression`.
- The `when` guard language-version gate is `K27005`
  WhenGuardBelowMinVersion (theme `27`), which can coexist with
  `K22007`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                       | Level | Lint | Counterpart (`kind.rs`)                                                                                                        | Stage           |
| -------- | ----------------------------- | ----- | ---- | ------------------------------------------------------------------------------------------------------------------------------ | --------------- |
| `K22002` | `KMultipleElseBranches`       | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis |
| `K22003` | `KElseBranchNotLast`          | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis |
| `K22004` | `KEmptyWhenExpression`        | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis |
| `K22005` | `KDestructuringInWhenSubject` | Error | none | `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`                                                                               | syntax analysis |
| `K22006` | `KNoElseInWhen`               | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis |
| `K22007` | `KWhenStructureError`         | Error | none | `kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"]` | syntax analysis |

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

### K22004 EmptyWhenExpression

- **Trigger**: `EmptyWhenExpression` fires on a `KT_WHEN_EXPR` that has
  no `KT_WHEN_ENTRY` children and whose value is used. An empty `when`
  statement is not flagged by this code. (REQ-6654)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  `KT_WHEN_EXPR`.
- **Message template**:
  `"Add at least one branch, or an 'else' branch, to this 'when'."`
- **Counterpart**: `kotlinc["NO_ELSE_IN_WHEN"]`.

### K22005 DestructuringInWhenSubject

- **Trigger**: `DestructuringInWhenSubject` fires when the
  `KT_PROPERTY_DECL` of a `KT_WHEN_SUBJECT` is not a simple `val` with
  an initializer: a destructuring declaration, a `var`, a delegated
  property, or a variable without an initializer. (REQ-6655)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  `KT_DESTRUCTURING_DECL`, or on the whole `KT_PROPERTY_DECL` for the
  other shapes.
- **Message template**:
  `"Declare the 'when' subject as a simple 'val' with an initializer."`
- **Counterpart**: `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`.

### K22006 NoElseInWhen

- **Trigger**: `NoElseInWhen` fires on a subjectless `KT_WHEN_EXPR` (no
  `KT_WHEN_SUBJECT` child) with at least one `KT_WHEN_ENTRY`, no `else`
  entry, and a used value. A `when` with a subject is not reported,
  whatever its subject type. (REQ-6656) The CFG separately reads
  positive proof of subject coverage for flow analysis (`SPC-0620`).
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  `KT_WHEN_KW` token (falling back to the `KT_WHEN_EXPR` range).
- **Message template**:
  `"A 'when' used as an expression must be exhaustive. This subjectless 'when' needs an 'else' branch."`
- **Counterpart**: `kotlinc["NO_ELSE_IN_WHEN"]`.

### K22007 WhenStructureError

- **Trigger**: `WhenStructureError` inspects each `KT_WHEN_ENTRY` of a
  `KT_WHEN_EXPR` for a comma token (`has_comma`, a trailing comma
  included) and a `KT_WHEN_GUARD` child (`has_guard`) against whether
  `KT_WHEN_SUBJECT` is absent (`subjectless`). It fires once per
  offending entry when
  `(subjectless && (has_guard || has_comma)) || (has_comma && has_guard)`.
  (REQ-6657)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on each
  offending `KT_WHEN_ENTRY`.
- **Message template**:
  `"This 'when' is structurally invalid. A comma-separated condition needs a subject, and a guard cannot stand without one."`
- **Counterpart**:
  `kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"]`.

### Conditions

| Code     | Condition                    | Kind      | What the fixture shows                                                            |
| -------- | ---------------------------- | --------- | --------------------------------------------------------------------------------- |
| `K22002` | `second-else`                | fires     | A second `else` entry.                                                            |
| `K22002` | `guarded-else`               | near-miss | An `else if` entry beside the `else` entry.                                       |
| `K22002` | -                            | unknown   | the rule reads only the syntax tree; no name or type is resolved                  |
| `K22002` | -                            | gate      | the rule is the same at every language level                                      |
| `K22002` | -                            | binary    | the rule reads only the syntax tree; no declaration is read                       |
| `K22002` | `recovery`                   | recovery  | A type error in the extra `else` body is still reported.                          |
| `K22003` | `else-before-entry`          | fires     | An `else` entry with an entry after it.                                           |
| `K22003` | `else-last`                  | near-miss | The only `else` entry is last.                                                    |
| `K22003` | `guarded-else`               | near-miss | Entries follow an `else if` entry.                                                |
| `K22003` | -                            | unknown   | the rule reads only the syntax tree; no name or type is resolved                  |
| `K22003` | -                            | gate      | the rule is the same at every language level                                      |
| `K22003` | -                            | binary    | the rule reads only the syntax tree; no declaration is read                       |
| `K22003` | `recovery`                   | recovery  | A type error in the entry after the `else` is still reported.                     |
| `K22004` | `expression-body`            | fires     | An empty `when` as an expression body.                                            |
| `K22004` | `initializer`                | fires     | An empty `when` as a property initializer.                                        |
| `K22004` | `if-branch`                  | fires     | An empty `when` as a branch of an `if` whose value is used.                       |
| `K22004` | `statement`                  | near-miss | An empty `when` statement, with and without a subject.                            |
| `K22004` | `lambda-tail`                | near-miss | An empty `when` last in a `Unit` lambda.                                          |
| `K22004` | -                            | unknown   | the rule reads only the syntax tree; no name or type is resolved                  |
| `K22004` | -                            | gate      | the rule is the same at every language level                                      |
| `K22004` | -                            | binary    | the rule reads only the syntax tree; no declaration is read                       |
| `K22004` | `recovery`                   | recovery  | A later type error is still reported.                                             |
| `K22005` | `destructuring`              | fires     | A destructuring declaration as the subject.                                       |
| `K22005` | `var-subject`                | fires     | A `var` subject variable.                                                         |
| `K22005` | `delegated-subject`          | fires     | A delegated subject variable.                                                     |
| `K22005` | `no-initializer`             | fires     | A subject variable without an initializer.                                        |
| `K22005` | `val-subject`                | near-miss | A `val` subject variable with an initializer.                                     |
| `K22005` | -                            | unknown   | the rule reads only the syntax tree; no name or type is resolved                  |
| `K22005` | -                            | gate      | the rule is the same at every language level                                      |
| `K22005` | -                            | binary    | the rule reads only the syntax tree; no declaration is read                       |
| `K22005` | `recovery`                   | recovery  | The branches still see the variable and report a type error.                      |
| `K22006` | `expression-body`            | fires     | A subjectless `when` as an expression body.                                       |
| `K22006` | `initializer`                | fires     | A subjectless `when` as an initializer.                                           |
| `K22006` | `return-value`               | fires     | A subjectless `when` as a `return` value.                                         |
| `K22006` | `if-branch`                  | fires     | The last statement of a block branch of a used `if`.                              |
| `K22006` | `when-branch`                | fires     | A branch of a used `when`.                                                        |
| `K22006` | `try-value`                  | fires     | The last statement of a `catch` block of a used `try`.                            |
| `K22006` | `labeled`                    | fires     | A labeled `when` as an initializer.                                               |
| `K22006` | `else-branch`                | near-miss | An `else` entry closes the `when`.                                                |
| `K22006` | `statement`                  | near-miss | A `when` statement.                                                               |
| `K22006` | `discarded-branch`           | near-miss | Branches of statements, loop bodies, `finally` blocks and `Unit` lambdas.         |
| `K22006` | -                            | unknown   | the rule reads only the syntax tree; no name or type is resolved                  |
| `K22006` | -                            | gate      | the rule is the same at every language level                                      |
| `K22006` | -                            | binary    | the rule reads only the syntax tree; no declaration is read                       |
| `K22006` | `recovery`                   | recovery  | A branch type error is still reported.                                            |
| `K22007` | `guard-without-subject`      | fires     | A guard in a subjectless `when`.                                                  |
| `K22007` | `else-guard-without-subject` | fires     | An `else if` entry in a subjectless `when`.                                       |
| `K22007` | `comma-without-subject`      | fires     | Comma-separated conditions without a subject.                                     |
| `K22007` | `trailing-comma`             | fires     | One condition with a trailing comma without a subject.                            |
| `K22007` | `comma-with-guard`           | fires     | Comma-separated conditions with a guard.                                          |
| `K22007` | `comma-with-subject`         | near-miss | Comma-separated conditions with a subject.                                        |
| `K22007` | `guard-with-subject`         | near-miss | A guard and an `else if` entry with a subject.                                    |
| `K22007` | -                            | unknown   | the rule reads only the syntax tree; no name or type is resolved                  |
| `K22007` | -                            | gate      | the result is the same at every language level; `K27005` owns the level of guards |
| `K22007` | -                            | binary    | the rule reads only the syntax tree; no declaration is read                       |
| `K22007` | `recovery`                   | recovery  | A type error in a later branch is still reported.                                 |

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
