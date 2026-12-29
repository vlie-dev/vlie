---
id: SPC-1720
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-6601, REQ-6602, REQ-6603]
---

# Kotlin definite-assignment and finality diagnostics (K21)

## Status

| Metric            | Value                                                                                                                                        |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `21` (`definite-assignment-and-finality`, compiler rule)                                                                                     |
| Implemented codes | `3` (`K21001`–`K21003`; severity: `3` errors, `0` warnings)                                                                                  |
| Counterparts      | `3` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                             |
| Gold fixtures     | `64` (`K21001`: 16, `K21002`: 12, both: 9, `K21003`: 7, `K20003` only: 1, other errors only: 1, clean: 18)                                   |
| Emitting crates   | `vlie-cfg` (`src/kotlin_flow.rs`), `vlie-parser` (`analysis/kotlin/syntax_shape.rs`), `vlie-infer` (`walk/expr.rs`, `walk/setter_access.rs`) |

## Scope

Theme `21` covers Kotlin definite-assignment and finality errors:
reading a local variable before it is definitely assigned, reassigning
an immutable `val` or parameter, and assigning to a non-lvalue
expression. Three error codes (`K21001` through `K21003`) are defined.

## Boundary

- `K21001`, and `K21002` for a local or a parameter, run in flow
  analysis (`crates/vlie-cfg/src/kotlin_flow.rs`) over each function
  body's CFG (`builder::kotlin_cfg`), reusing the shared `vlie-cfg`
  definite-assignment and finality passes rather than separate
  Kotlin-only dataflow passes because those passes consume only
  `CfgOp::Declare`, `CfgOp::Read`, and `CfgOp::Write` operations without
  depending on `clean_parse`. `builder::kotlin_cfg` stays free of
  `InferenceResult`, taking predicates and expression IDs as explicit
  side inputs. Inference supplies compound-assignment rebinding, so
  in-place `*Assign` mutations do not emit local writes, the in-place
  lambda and non-local loop-jump facts, and `KotlinInputs` with the
  non-returning call IDs and proven exhaustive `when` IDs (`SPC-0620`).
  Such calls end normal flow, and exhaustive matches join the arms that
  complete normally. Neither contributes a bypass path to a live
  assignment join. The source map identifies jumps to unknown labels, so
  the jump leads nowhere. Conditions that the shared CFG cannot detect
  soundly without risking false positives (such as uninitialized
  properties, uninitialized enum entries, and captured `val`
  initialization inside closures) are omitted from this stage rather
  than approximated with heuristics.
- Kotlin flow analysis diverges from the shared Java CFG only when a
  Kotlin HIR construct is mis-modeled by Java CFG semantics (for
  example, `when` break targets, elvis control flow, or inline
  scope-function lambdas) or when a Kotlin flow rule requires type-model
  facts inside CFG construction. Flow analysis supplies the
  compound-assignment rebinding predicate, the in-place lambda
  predicate, the non-local loop-jump facts,
  `KotlinInputs::nothing_calls`, `KotlinInputs::exhaustive`, and the
  unknown-label predicate to the type-free CFG builder.
- Both codes also check the graph of every lambda, anonymous function
  and local function in the body, for the locals and parameters declared
  there (`REQ-6601`, `REQ-6602`). A local such a body captures is
  checked only in the body that declares it.
- `K21002` for the property of a Java getter runs in type inference
  (`crates/vlie-infer/src/walk/setter_access.rs`), which resolves the
  setter a write calls.
- `K21003` runs in two complementary passes: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`) checks
  simple assignments (`=`) whose CST left-hand-side shape can never be
  an assignable variable, and type inference
  (`crates/vlie-infer/src/walk/expr.rs` using
  `walk/call.rs::value_lacks_operators`) checks augmented assignments
  (`+=`, `-=`, `*=`, `/=`, `%=`) whose non-lvalue target type provably
  lacks a matching `*Assign` member or in-scope extension operator.
  Parenthesized left-hand sides report `K01066` WrappedLhsInAssignment
  and bare `super` reports `K01064` SuperIsNotAnExpression (theme `01`).

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                  | Level | Lint | Counterpart (`kind.rs`)                                                                             | Stage                      |
| -------- | ------------------------ | ----- | ---- | --------------------------------------------------------------------------------------------------- | -------------------------- |
| `K21001` | `KUninitializedVariable` | Error | none | `kotlinc["UNINITIALIZED_VARIABLE", "UNINITIALIZED_PARAMETER", "INITIALIZATION_BEFORE_DECLARATION"]` | flow analysis              |
| `K21002` | `KValReassignment`       | Error | none | `kotlinc["VAL_REASSIGNMENT", "VAL_REASSIGNMENT_VIA_BACKING_FIELD_ERROR"]`                           | flow analysis, inference   |
| `K21003` | `KVariableExpected`      | Error | none | `kotlinc["VARIABLE_EXPECTED"]`                                                                      | syntax analysis, inference |

### K21001 UninitializedVariable

- **Trigger** — `vlie_cfg::definite_assignment` reports a `CfgOp::Read`
  when the binding is absent from the intersection of assigned bindings
  on incoming paths. Code after a jump (`return`, `throw`, `break`,
  `continue`) is dead, and is checked from the state the jump leaves,
  which the CFG's dead edge carries into it (`SPC-0620`): the rest of
  the expression that holds the jump, the branches of a condition that
  jumps, the condition of a `do`-`while` whose body jumps, and the
  statements after it. When every path to a point jumps, such as every
  arm of a `when`, it is checked from the intersection of the states
  those jumps leave. A jump inside an expression that can also complete,
  such as `a ?: return`, leaves the code after that expression live and
  passes no state to it. A declaration or an assignment whose value
  never completes still assigns its local in the dead code after it. The
  code after a loop whose condition is the constant `true` starts from
  the state that condition leaves. The code after a `try` that control
  enters and whose `finally` no path completes into starts with every
  local assigned. A dead read of a local the code before the jump left
  unassigned fires, and a dead read of one it assigned doesn't
  (`REQ-6601`). Reads include every `when` condition, even a later
  alternative of the same entry. A local assigned in every completing
  arm of a proven exhaustive `when` is definitely assigned after it,
  including a sealed, enum or Boolean subject without `else`
  (`SPC-0620`). A guarded condition does not cover its subject case by
  itself. A property of a class declared in a body isn't read by a name
  that a local of a body around it hides. A lambda that a call runs in
  place at least once (`NestedGraph::called_in_place`, from a
  `callsInPlace` contract of `EXACTLY_ONCE` or `AT_LEAST_ONCE`, as of
  `run`, `let`, `also`, `apply` and `with`) assigns at its call site
  what it assigns on every path on which it completes normally, so
  `val v: Int; 1.also { v = it }; return v` reads an assigned `v`. A
  `return@label` completes the lambda it names: with that lambda's own
  label it is one of its normal completions, and out of a nested lambda
  it carries the state at the jump to the end of the lambda it names, so
  `run { if (c) { v = 1; return@run }; v = 2 }` assigns `v`. A lambda
  that may not run, such as one passed to `forEach`, assigns nothing
  there. A property read covered by the K10001 cycle rule (SPC-1610) is
  excluded from K21001. So is a read of a `lateinit` local
  (`Body::lateinit_locals`), which throws at run time when nothing has
  assigned it. So is a read of a component of a destructuring
  declaration, whose value never comes from an assignment: a missing
  initializer is the declaration's own error. A forward read such as
  `val a = c` before `val c = "p" + c` still reports K21001 at the read
  in `a`.
- **Stage and range**: flow analysis
  (`crates/vlie-cfg/src/kotlin_flow.rs`); anchored on the read
  expression.
- **Message template**:
  `"Variable '{0}' is read before it is assigned. Assign it on every path before this use."`
- **Counterpart**:
  `kotlinc["UNINITIALIZED_VARIABLE", "UNINITIALIZED_PARAMETER", "INITIALIZATION_BEFORE_DECLARATION"]`
  in `kind.rs`.

### K21002 ValReassignment

- **Trigger**: `vlie_cfg::final_write_violations` over the function
  body's CFG, classifying immutable bindings from HIR
  (`!binding.is_mutable` for `val` locals and for parameters other than
  a primary constructor's `var`), reports every `FinalViolation`
  (`Param`, `Initialized`, `MightAlreadyBeAssigned`, `AssignedInLoop`)
  on a `CfgOp::Write`. A deferred `val x: Int` assigned once on each
  path without reassignment is accepted. An assignment in dead code
  after a jump is checked from the possibly-assigned state the jump
  leaves, along the same dead edge, so it fires on a `val` the code
  before the jump assigned, a deferred `val` included, and not on one
  the jump leaves unassigned. A `val` whose initializer never completes
  counts as assigned in the dead code after it. Dead code never changes
  a live join (`REQ-6602`). For a compound assignment, an inferred value
  operator (`plus`, …) writes the local. An inferred assignment operator
  (`plusAssign`, …) only reads it. Flow treats an undecided operator on
  a `val` as a read (`SPC-0620`).
- **Java properties**: `setter_access::check` in type inference reports
  a write to the property of a Java getter that no setter is paired
  with, by `=`, `++`, `--` or a compound assignment that writes back
  (`REQ-9971`, `SPC-0550`). It stays silent when a supertype of the
  receiver doesn't resolve. A property whose getter is hidden and has no
  setter reports `K04002` too, as `kotlinc` does.
- **Stage and range**: flow analysis
  (`crates/vlie-cfg/src/kotlin_flow.rs`), anchored on the write
  expression, and type inference
  (`crates/vlie-infer/src/walk/setter_access.rs`), anchored on the
  property's name.
- **Message template**:
  `"'{0}' is a 'val' and cannot be reassigned. Change it to 'var', or remove the assignment."`
- **Counterpart**:
  `kotlinc["VAL_REASSIGNMENT", "VAL_REASSIGNMENT_VIA_BACKING_FIELD_ERROR"]`
  in `kind.rs`.

### K21003 VariableExpected

- **Trigger**: Checked in two complementary passes:
  - Syntax analysis (`VariableExpected` in
    `crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`) visits
    every simple assignment (`KT_ASSIGNMENT_STMT` or `KT_BINARY_EXPR`
    carrying `=`) whose left-hand side is one of the definitely
    non-lvalue expression shapes (`KT_LITERAL_EXPR`,
    `KT_STRING_TEMPLATE_EXPR`, `KT_CALL_EXPR`, `KT_BINARY_EXPR`,
    `KT_UNARY_EXPR`, `KT_POSTFIX_EXPR`, `KT_INFIX_EXPR`, `KT_IF_EXPR`,
    `KT_WHEN_EXPR`, `KT_TRY_EXPR`, `KT_LAMBDA_EXPR`,
    `KT_ANONYMOUS_FUN_EXPR`, `KT_THIS_EXPR`, `KT_IS_EXPR`, `KT_AS_EXPR`,
    `KT_IN_EXPR`, `KT_ELVIS_EXPR`, `KT_RANGE_EXPR`, or
    `KT_COLLECTION_LITERAL_EXPR`).
  - Type inference (`check_kotlin_compound_assignment` in
    `crates/vlie-infer/src/walk/expr.rs`) visits Kotlin
    `Expr::CompoundAssign` (`+=`, `-=`, `*=`, `/=`, `%=`) whose target
    is a definitely non-lvalue HIR expression and uses
    `value_lacks_operators` (`crates/vlie-infer/src/walk/call.rs`) to
    verify that neither the target's type closure nor any applicable
    in-scope extension declares the corresponding `*Assign` convention
    (`plusAssign`, `minusAssign`, `timesAssign`, `divAssign`,
    `remAssign`/`modAssign`), staying silent whenever the supertype
    closure is incomplete or an operator cannot be ruled out. Source
    candidates must declare or inherit `operator`. The call resolver
    checks visibility, arity, the right operand and the extension
    receiver together with any generic constraints. A known non-`Unit`
    result disqualifies an assignment operator.
  - Assignable forms (bare names, member accesses `a.b`, index accesses
    `a[i]`), parenthesized LHS (`K01066`), and bare `super` (`K01064`)
    are skipped. (REQ-6603)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`) for simple
  assignments and type inference (`crates/vlie-infer/src/walk/expr.rs`)
  for augmented assignments; anchored on the left-hand-side expression.
- **Message template**:
  `"The left-hand side of an assignment must be a variable. Assign to a 'var' or a mutable property."`
- **Counterpart**: `kotlinc["VARIABLE_EXPECTED"]` in `kind.rs`.

## Failure paths

- A local declared with `lateinit val` reports `K02016` on its
  declaration. A read of that binding is exempt from `K21001` because
  recovery retains the `lateinit` modifier in HIR.
- `K21001` and `K21002`: run even when `Expr::Missing` recovery nodes
  appear elsewhere in the body because `Expr::Missing` lowers as an
  inert `CfgOp::Expr` and a malformed `Stmt::Let` initializer still
  records its `CfgOp::Write`, avoiding spurious cascades.
- `K21003`: the assignment remains in the CST so its operands continue
  lowering and type checking.
