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

| Metric            | Value                                                                                                                                                |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `22` (`exhaustiveness`, compiler rule)                                                                                                               |
| Implemented codes | `6` (`K22002`–`K22007`; severity: `6` errors, `0` warnings; no `K22001`)                                                                             |
| Reserved codes    | `0`                                                                                                                                                  |
| Counterparts      | `6` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                     |
| Gold fixtures     | `15` (`K22002`: 2, `K22003`: 3, `K22004`: 1, `K22005`: 3, `K22006`: 3, `K22007`: 3, 3 clean fixtures; two fixtures state both `K22002` and `K22003`) |
| Emitting crate    | `vlie-parser` (`analysis/kotlin/when.rs`)                                                                                                            |

## Scope

Theme `22` covers the completeness and structural shape of Kotlin `when`
expressions and statements: duplicate or misplaced `else` branches,
empty value-producing `when` expressions, destructuring declarations in
a `when` subject, non-exhaustive `when` expressions, and invalid guard
or comma-separated condition combinations. Six error codes (`K22002`
through `K22007`) are defined, and `K22001` is unallocated.

## Boundary

- Every implemented check in this theme runs in syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`), registered as a
  `kind_scoped_check` on `KT_WHEN_EXPR`.
- `K22004` and `K22006` determine value position via `is_value_required`
  (`crates/vlie-parser/src/analysis/kotlin/mod.rs`). The helper inspects
  the enclosing position through any `KT_ANNOTATED_EXPR` wrappers.
  Direct children of `KT_BLOCK`, `KT_LABELED_EXPR`, and `KT_WHEN_ENTRY`,
  the branch slots of `KT_IF_EXPR`, and the body slots of
  `KT_WHILE_STMT`, `KT_DO_WHILE_STMT`, and `KT_FOR_STMT` can serve as
  statements. Other parent slots, including initializers, expression
  bodies, arguments, conditions, iterable slots, and operands, require a
  value. `K01065` AssignmentInExpressionContext and `K01067`
  InvalidIfAsExpression share this helper.
- The `when` guard language-version gate is `K27005`
  WhenGuardBelowMinVersion (theme `27`), which can coexist with
  `K22007`.

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                            | Level | Lint | Counterpart (`kind.rs`)                                                                                                        | Stage           |
| -------- | ---------------------------------- | ----- | ---- | ------------------------------------------------------------------------------------------------------------------------------ | --------------- |
| `K22002` | `KMultipleElseBranches`            | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis |
| `K22003` | `KElseBranchNotLast`               | Error | none | `kotlinc["ELSE_MISPLACED_IN_WHEN"]`                                                                                            | syntax analysis |
| `K22004` | `KEmptyWhenExpression`             | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis |
| `K22005` | `KIllegalDeclarationInWhenSubject` | Error | none | `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`                                                                               | syntax analysis |
| `K22006` | `KNoElseInWhen`                    | Error | none | `kotlinc["NO_ELSE_IN_WHEN"]`                                                                                                   | syntax analysis |
| `K22007` | `KWhenStructureError`              | Error | none | `kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"]` | syntax analysis |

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

### K22005 IllegalDeclarationInWhenSubject

- **Trigger**: `IllegalDeclarationInWhenSubject` fires when the
  `KT_PROPERTY_DECL` in a `KT_WHEN_EXPR`'s `KT_WHEN_SUBJECT` is anything
  but one named `val` with an `=` initializer: a `var`, a destructuring
  declaration, a delegated property, or a variable with no initializer.
  (REQ-6655)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  part that is not allowed: the `var` keyword, the
  `KT_DESTRUCTURING_DECL`, the delegate, or the `val` keyword of a
  variable with no initializer. The first of them in that order reports.
- **Message template**:
  `"The subject of a 'when' can only declare one named 'val' with an '=' initializer. Declare it that way, or move the declaration before the 'when'."`
- **Counterpart**: `kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"]`.
- **Gold fixtures** (each states its condition: `mutable-subject`,
  `destructuring-subject`, `delegated-subject`,
  `subject-without-initializer`, and the near miss
  `initialized-subject`):
  `tests/diagnostics/kotlin/22-exhaustiveness/DestructuringInWhenSubjectIsFlagged.kt`,
  `tests/diagnostics/kotlin/22-exhaustiveness/IllegalDeclarationInWhenSubject.kt`,
  `tests/diagnostics/kotlin/22-exhaustiveness/IllegalDeclarationInWhenSubject_negative.kt`.

### K22006 NoElseInWhen

- **Trigger**: `NoElseInWhen` fires on a subjectless `KT_WHEN_EXPR` (no
  `KT_WHEN_SUBJECT` child) with at least one `KT_WHEN_ENTRY`, no `else`
  entry, and a parent where `is_value_required` returns `true`. A
  non-exhaustive `when` statement over a plain or open type (neither
  `enum`, `sealed`, nor `Boolean`) is never flagged under `K22006`,
  unlike a `when` expression over a plain type, which requires an `else`
  branch. (REQ-6656, REQ-7557) The CFG separately reads positive proof
  of subject coverage for flow analysis (`SPC-0620`).
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/when.rs`); anchored on the
  `KT_WHEN_KW` token (falling back to the `KT_WHEN_EXPR` range).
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
  `"A 'when' used as an expression must be exhaustive. This subjectless 'when' needs an 'else' branch."`
- **Counterpart**: `kotlinc["NO_ELSE_IN_WHEN"]`.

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
- `K22005`: HIR lowers destructured bindings as `Stmt::Let` statements
  in a synthetic `Expr::Block` preceding the `Expr::Match` and uses a
  `Literal(true)` scrutinee sentinel, keeping branch bodies resolvable.
  Any other subject variable is lowered as a local variable.
- `K22006`: HIR lowers the written entries directly with no synthetic
  `else` arm, and `schedule_match` computes the expression's type as the
  least upper bound of the written branch bodies.
