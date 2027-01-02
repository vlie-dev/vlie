---
id: SPC-1720
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-6601, REQ-6602, REQ-6603]
---

# Kotlin definite-assignment and finality diagnostics (K21)

## Status

| Metric            | Value                                                                                                                                                                                   |
| ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `21` (`definite-assignment-and-finality`, compiler rule)                                                                                                                                |
| Implemented codes | `3` (`K21001`–`K21003`; severity: `3` errors, `0` warnings)                                                                                                                             |
| Counterparts      | `3` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                                                        |
| Gold fixtures     | `110` (`K21001`: 27, `K21002`: 29, both: 10, `K21003`: 9, other codes only: 7, clean: 28)                                                                                               |
| Emitting crates   | `vlie-cfg-queries` (`src/kotlin_flow.rs`), `vlie-syntax-check-kotlin` (`syntax_shape.rs`), `vlie-inference-bodies` (`expr.rs`), `vlie-inference-candidate-mapping` (`setter_access.rs`) |

## Scope

Theme `21` covers Kotlin definite-assignment and finality errors:
reading a local variable before it is definitely assigned, reassigning a
read-only variable or property, and assigning to a non-lvalue
expression. Three error codes (`K21001` through `K21003`) are defined.

## Boundary

- `K21001`, and `K21002` for a local or a parameter, run in flow
  analysis (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`) over
  each function body's CFG (`builder::kotlin_cfg`), reusing the shared
  `vlie-cfg-queries` definite-assignment and finality passes rather than
  separate Kotlin-only dataflow passes because those passes consume only
  `CfgOp::Declare`, `CfgOp::Read`, and `CfgOp::Write` operations without
  depending on `clean_parse`. `builder::kotlin_cfg` stays free of
  `InferenceResult`, consuming the shared structural graph and typed
  predicates and expression IDs as explicit side inputs. Inference
  supplies compound-assignment rebinding, so in-place `*Assign`
  mutations do not emit local writes, the in-place lambda invocation and
  completion facts, non-local loop-jump facts, and `KotlinInputs` with
  the dead normal exit expression IDs and proven exhaustive `when` IDs
  (`SPC-0620`). Those expressions end normal flow, and exhaustive
  matches join the arms that complete normally. Neither contributes a
  bypass path to a live assignment join. The scope tree identifies local
  function declarations, which do not bind property reads or writes. The
  source map identifies jumps to unknown labels, so the jump leads
  nowhere. Conditions that the shared CFG cannot detect soundly without
  risking false positives (such as uninitialized properties,
  uninitialized enum entries, and captured `val` initialization inside
  closures) are omitted from this stage rather than approximated with
  heuristics.
- Kotlin flow analysis diverges from the shared Java CFG only when a
  Kotlin HIR construct is mis-modeled by Java CFG semantics (for
  example, `when` break targets, elvis control flow, or inline
  scope-function lambdas) or when a Kotlin flow rule requires type-model
  facts inside CFG construction. Flow analysis supplies the
  compound-assignment rebinding predicate, the in-place lambda and
  completion predicates, the non-local loop-jump facts,
  `KotlinInputs::dead_normal_exits`, `KotlinInputs::exhaustive`, and the
  unknown-label predicate to the type-free CFG builder.
- Both codes also check the graph of every lambda, anonymous function
  and local function in the body (`REQ-6601`, `REQ-6602`). Each graph
  starts from the locals assigned where it appears, so it reports a read
  of a captured local that isn't assigned there. A property read and a
  local function's read of itself are left to the body that declares
  them. A write to a captured `val` or parameter that holds a value
  reports `K21002`.
- `K21002` for a property, a Java field, an enum entry and the implicit
  `it` runs in type inference
  (`crates/infer/vlie-inference-candidate-mapping/src/setter_access.rs`),
  which resolves the target of a write.
- `K21003` runs in two complementary passes: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/syntax_shape.rs`) checks
  simple assignments (`=`) whose CST left-hand-side shape can never be
  an assignable variable, and type inference
  (`crates/infer/vlie-inference-bodies/src/lib.rs` using
  `walk/call.rs::value_lacks_operators`) checks augmented assignments
  (`+=`, `-=`, `*=`, `/=`, `%=`) whose non-lvalue target type provably
  lacks a matching `*Assign` member or in-scope extension operator.
  Parenthesized left-hand sides report `K01066` WrappedLhsInAssignment
  and bare `super` reports `K01064` SuperIsNotAnExpression (theme `01`).

## Behaviour

Every implemented code in this theme has default severity `Error`, no
lint category, and `Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                  | Level | Lint | Counterpart (`kind.rs`)                                                                             | Stage                      |
| -------- | ------------------------ | ----- | ---- | --------------------------------------------------------------------------------------------------- | -------------------------- |
| `K21001` | `KUninitializedVariable` | Error | none | `kotlinc["UNINITIALIZED_VARIABLE", "UNINITIALIZED_PARAMETER", "INITIALIZATION_BEFORE_DECLARATION"]` | flow analysis              |
| `K21002` | `KValReassignment`       | Error | none | `kotlinc["VAL_REASSIGNMENT", "VAL_REASSIGNMENT_VIA_BACKING_FIELD_ERROR"]`                           | flow analysis, inference   |
| `K21003` | `KVariableExpected`      | Error | none | `kotlinc["VARIABLE_EXPECTED"]`                                                                      | syntax analysis, inference |

### K21001 UninitializedVariable

- **Trigger** — `vlie_cfg_queries::definite_assignment_with_lambdas`
  reports a `CfgOp::Read` when the binding is absent from the
  intersection of assigned bindings on incoming paths. Code after a jump
  (`return`, `throw`, `break`, `continue`) is dead, and is checked from
  the state the jump leaves, which the CFG's dead edge carries into it
  (`SPC-0620`): the rest of the expression that holds the jump, the
  branches of a condition that jumps, the condition of a `do`-`while`
  whose body jumps, and the statements after it. When every path to a
  point jumps, such as every arm of a `when`, it is checked from the
  intersection of the states those jumps leave. A jump inside an
  expression that can also complete, such as `a ?: return`, leaves the
  code after that expression live and passes no state to it. A
  declaration or an assignment whose value never completes still assigns
  its local in the dead code after it. The code after a loop whose
  condition is the constant `true` starts from the state that condition
  leaves. The code after a `try` that control enters and whose `finally`
  no path completes into starts with every local assigned. A dead read
  of a local the code before the jump left unassigned fires, and a dead
  read of one it assigned doesn't (`REQ-6601`). Reads include every
  `when` condition, even a later alternative of the same entry. A local
  assigned in every completing arm of a proven exhaustive `when` is
  definitely assigned after it, including a sealed, enum or Boolean
  subject without `else` (`SPC-0620`). A guarded condition does not
  cover its subject case by itself. A property of a class declared in a
  body isn't read by a name that a local value of a body around it
  hides. A captured local function does not hide the property. A lambda
  invoked in place (`NestedGraph::invoked_in_place`, from the attributed
  call's `callsInPlace` edges) contributes what it assigns on every path
  on which it completes normally. The bypass edge of an optional
  invocation contributes no assignment, so only a required invocation
  such as `run`, `let`, `also`, `apply` or `with` can definitely assign
  at its call site. For example,
  `val v: Int; 1.also { v = it }; return v` reads an assigned `v`. A
  callback that never completes normally contributes no new definite
  assignment to the dead code after its invocation. A `return@label`
  completes the lambda it names: with that lambda's own label it is one
  of its normal completions, and out of a nested lambda it carries the
  state at the jump to the end of the lambda it names, so
  `run { if (c) { v = 1; return@run }; v = 2 }` assigns `v`. A lambda
  that may not run, such as one passed to `forEach`, assigns nothing
  there. A parameter's default value that reads that parameter or a
  later one reports K21001, including a call whose selected callee is
  that parameter's callable value. A call to a same-named factory
  resolves to the factory declaration and reads no parameter binding. A
  local callable value is also read when invoked with a written
  extension receiver. A property read covered by the K10001 cycle rule
  (SPC-1610) is excluded from K21001. So is a read of a `lateinit` local
  (`Body::lateinit_locals`), which throws at run time when nothing has
  assigned it. So is a read of a component of a destructuring
  declaration, whose value never comes from an assignment: a missing
  initializer is the declaration's own error. A forward read such as
  `val a = c` before `val c = "p" + c` still reports K21001 at the read
  in `a`.
- **Compiler release**: a call of the local's value is a read for a
  compiler from 2.2.0 on (SPC-0180).
- **Stage and range**: flow analysis
  (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`); anchored on
  the read expression.
- **Message template**:
  `"Variable '{0}' is read before it is assigned. Assign it on every path before this use."`
- **Counterpart**:
  `kotlinc["UNINITIALIZED_VARIABLE", "UNINITIALIZED_PARAMETER", "INITIALIZATION_BEFORE_DECLARATION"]`
  in `kind.rs`.

### K21002 ValReassignment

- **Trigger**: `definite_assignment::kotlin_reassignments` over the
  function body's CFG and invoked callback CFGs, classifying immutable
  bindings from HIR (`!binding.is_mutable` for `val` locals and for
  parameters other than a primary constructor's `var`), reports writes
  where a prior assignment is possible. It reads the same
  possible-assignment analysis as `final_write_violations`. A local
  function of the same name does not turn a property assignment into a
  write to an immutable local. A deferred `val x: Int` assigned once on
  each path without reassignment is accepted. An assignment in dead code
  after a jump is checked from the possibly-assigned state the jump
  leaves, along the same dead edge, so it fires on a `val` the code
  before the jump assigned, a deferred `val` included, and not on one
  the jump leaves unassigned. A `val` whose initializer never completes
  counts as assigned in the dead code after it. Dead code never changes
  a live join (`REQ-6602`). A called-in-place lambda propagates possible
  assignments on completing paths to the call's normal continuation, and
  assignments that may occur before an exception to its handler. On a
  non-completing invocation's dead continuation, these assignments still
  count as possible. A write in an unreachable path within the lambda
  cannot reach a live handler. The possible-assignment state at each
  invocation also seeds the lambda itself, so a second write inside that
  invocation or a later invocation to the same captured `val` reports
  K21002. For a compound assignment, an inferred value operator (`plus`,
  …) writes the local. An inferred assignment operator (`plusAssign`, …)
  only reads it. Flow treats an undecided operator on a `val` as a read
  (`SPC-0620`).
- **Read-only members**: `setter_access::check` reports a write to a
  `val` property other than `lateinit`, a `final` Java field, an enum
  entry or the implicit `it`, from source or a class file. It checks a
  bare property reached through a lambda or extension receiver as well
  as a property with a written receiver. A write to a property of the
  implicit or `this` receiver in a body that is neither a function nor
  an accessor is left to flow analysis, because that body may initialize
  it. A compound assignment whose operator is undecided reports nothing.
  An accessor's `field` is mutable only for a `var`.
- **Assignment plugin**: in a compilation whose arguments configure the
  `org.jetbrains.kotlin.assignment` compiler plugin
  (`-P plugin:org.jetbrains.kotlin.assignment:annotation=...`), `=` is a
  call of `assign` when its target is a `val` property, a `final` Java
  field or the property of a Java getter with no setter, and the class
  of its value, or a supertype, carries a configured annotation. The
  class may come from source or a class file. The call writes nothing
  for flow analysis and takes any `assign` function in scope, `operator`
  or not. `walk/assign_plugin.rs` types it: no applicable function
  reports the overload diagnostic at `=` (`K06011`, `K11003`), and a
  function that doesn't return `Unit` reports `K18001` there. Every
  other `=`, on a `var`, a local, a parameter, a value of an unannotated
  type or in a compilation without the plugin, is an assignment.
- **Java properties**: `setter_access::check` in type inference reports
  a write to the property of a Java getter that no setter is paired
  with, by `=`, `++`, `--` or a compound assignment that writes back
  (`REQ-9971`, `SPC-0550`). It stays silent for a compound assignment
  whose operator is undecided or when a supertype of the receiver
  doesn't resolve. A property whose getter is hidden and has no setter
  reports `K04002` too, as `kotlinc` does.
- **Stage and range**: flow analysis
  (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`), anchored on
  the write expression, and type inference
  (`crates/infer/vlie-inference-candidate-mapping/src/setter_access.rs`),
  anchored on the property's name.
- **Message template**:
  `"'{0}' is a 'val' and cannot be reassigned. Change it to 'var', or remove the assignment."`
- **Counterpart**:
  `kotlinc["VAL_REASSIGNMENT", "VAL_REASSIGNMENT_VIA_BACKING_FIELD_ERROR"]`
  in `kind.rs`.

### K21003 VariableExpected

- **Trigger**: Checked in two complementary passes:
  - Syntax analysis (`VariableExpected` in
    `crates/syntax/vlie-syntax-check-kotlin/src/syntax_shape.rs`) visits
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
    `crates/infer/vlie-inference-bodies/src/lib.rs`) visits Kotlin
    `Expr::CompoundAssign` (`+=`, `-=`, `*=`, `/=`, `%=`) whose target
    is a definitely non-lvalue HIR expression and uses
    `value_lacks_operators`
    (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`),
    which gates on `walk/resolve.rs::member_closure_complete` (treating
    the class of a Kotlin function type as complete and checking
    `DeclOrigin::Source`, `DeclOrigin::Local`, and
    `DeclOrigin::Anonymous` supertypes through
    `vlie_resolve::resolved_supertypes_complete`) and delegates to
    `operator_selection::select` over the target's `member_classes`
    (including smart-cast intersections, function types, and local
    classes) and in-scope extensions for the corresponding `*Assign`
    convention (`plusAssign`, `minusAssign`, `timesAssign`, `divAssign`,
    `remAssign`/`modAssign`), staying silent whenever the supertype
    closure is incomplete or an operator cannot be ruled out. Source
    candidates must declare or inherit `operator`. A known non-`Unit`
    result disqualifies an assignment operator.
  - Syntax analysis also reports the operand of `++` and `--` that has
    one of those shapes, other than a unary or postfix expression.
  - Assignable forms (bare names, member accesses `a.b`, index accesses
    `a[i]`), parenthesized LHS (`K01066`), and bare `super` (`K01064`)
    are skipped. (REQ-6603)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/syntax_shape.rs`) for
  simple assignments and type inference
  (`crates/infer/vlie-inference-bodies/src/lib.rs`) for augmented
  assignments; anchored on the left-hand-side expression.
- **Message template**:
  `"The left-hand side of an assignment must be a variable. Assign to a 'var' or a mutable property."`
- **Counterpart**: `kotlinc["VARIABLE_EXPECTED"]` in `kind.rs`.

### Conditions

| Code     | Condition                                                  | Kind      | What the fixture shows                                                                                                                |
| -------- | ---------------------------------------------------------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `K21001` | `read-before-assignment`                                   | fires     | A local is read before its only assignment.                                                                                           |
| `K21001` | `assigned-on-one-path`                                     | fires     | One branch assigns the local and another does not.                                                                                    |
| `K21001` | `local-without-value`                                      | fires     | A local that nothing assigns is read.                                                                                                 |
| `K21001` | `compound-assignment-read`                                 | fires     | `+=` reads an unassigned local.                                                                                                       |
| `K21001` | `loop-body-may-not-run`                                    | fires     | Only the body of a `while` or `for` loop assigns the local.                                                                           |
| `K21001` | `catch-of-assigning-try`                                   | fires     | A `catch` reads a local that its `try` block assigns.                                                                                 |
| `K21001` | `non-exhaustive-when`                                      | fires     | A `when` that is not exhaustive, or has a guarded branch, assigns the local.                                                          |
| `K21001` | `java-sealed-not-covered`                                  | fires     | A `when` over a Java sealed class leaves a subtype out.                                                                               |
| `K21001` | `lambda-not-run-in-place`                                  | fires     | A lambda that may not run assigns the local.                                                                                          |
| `K21001` | `captured-read`                                            | fires     | A lambda or local function reads a local assigned nowhere before it.                                                                  |
| `K21001` | `later-parameter-default`                                  | fires     | A default value reads a later parameter.                                                                                              |
| `K21001` | `read-in-when-condition`                                   | fires     | A later `when` condition reads an unassigned local.                                                                                   |
| `K21001` | `safe-invocation-operand`                                  | fires     | `x?.(f)(n)` reads an unassigned function or argument.                                                                                 |
| `K21001` | `local-of-nested-body`                                     | fires     | A lambda, anonymous function or local function reads its own unassigned local.                                                        |
| `K21001` | `explicitly-typed-self-read`                               | fires     | A property with a written type reads itself.                                                                                          |
| `K21001` | `uninitialized-forward-read`                               | fires     | An initializer reads a property declared after it.                                                                                    |
| `K21001` | `init-block-local-read-before-assignment`                  | fires     | An `init` block reads its own unassigned local.                                                                                       |
| `K21001` | `read-in-dead-code`                                        | fires     | Code after `return` reads a local the jump left unassigned.                                                                           |
| `K21001` | `every-arm-jumps`                                          | fires     | Every arm of a `when` jumps and the code after it reads the local.                                                                    |
| `K21001` | `dead-code-after-jump`                                     | fires     | Dead code after `throw`, `break` or `continue` reads the local.                                                                       |
| `K21001` | `dead-code-after-finally`                                  | fires     | Dead code after a `try` with a `finally` reads the local.                                                                             |
| `K21001` | `dead-code-after-infinite-loop`                            | fires     | Dead code after `while (true)` reads the local.                                                                                       |
| `K21001` | `dead-code-in-each-body-kind`                              | fires     | Initializers, accessors and default values check dead code.                                                                           |
| `K21001` | `dead-loop`                                                | fires     | A loop in dead code is checked like a live one.                                                                                       |
| `K21001` | `do-while-condition-after-jump`                            | fires     | A `do`-`while` condition after a jumping body reads the local.                                                                        |
| `K21001` | `jump-in-condition-or-operand`                             | fires     | Operands and branches after a jump inside an expression.                                                                              |
| `K21001` | `jump-inside-expression`                                   | fires     | A jump in an expression that can complete leaves the rest live.                                                                       |
| `K21001` | `assigned-before-read`                                     | near-miss | The assignment precedes the read.                                                                                                     |
| `K21001` | `assigned-on-all-paths`                                    | near-miss | Every branch assigns the local.                                                                                                       |
| `K21001` | `loop-exit-assigns`                                        | near-miss | Every exit of a loop body assigns the local.                                                                                          |
| `K21001` | `nothing-branch`                                           | near-miss | The branch that does not assign calls a `Nothing` function.                                                                           |
| `K21001` | `assigned-in-try-and-catch`                                | near-miss | The `try` completes assigned, or a `finally` assigns.                                                                                 |
| `K21001` | `assigned-read-in-dead-code`                               | near-miss | Dead code reads a local assigned before the jump.                                                                                     |
| `K21001` | `destructuring-component`                                  | near-miss | A component of a destructuring declaration with no value.                                                                             |
| `K21001` | `lateinit-local`                                           | near-miss | A `lateinit` local is read with no assignment.                                                                                        |
| `K21001` | `captured-after-assignment`                                | near-miss | A lambda reads a local assigned before it; a local function calls itself.                                                             |
| `K21001` | `earlier-parameter-default`                                | near-miss | A default value reads an earlier parameter.                                                                                           |
| `K21001` | `property-hidden-by-local`                                 | near-miss | A property initializer in a local class reads the local of the same name.                                                             |
| `K21001` | `superclass-constructor-argument`                          | near-miss | A superclass argument reads a property, which is `K24005` alone.                                                                      |
| `K21001` | `type-cycle-read`                                          | near-miss | A property with a cyclic inferred type reports `K10001` alone.                                                                        |
| `K21001` | `exhaustive-when-assignment`                               | near-miss | An exhaustive `when` assigns in every branch.                                                                                         |
| `K21001` | -                                                          | unknown   | A call or type that does not resolve completes normally and covers nothing, so the read is still reported, as the recovery rows show. |
| `K21001` | -                                                          | gate      | No language version changes definite assignment.                                                                                      |
| `K21001` | `stdlib-in-place-lambda`                                   | binary    | The `callsInPlace` contracts of `also` and `run` come from the standard library.                                                      |
| `K21001` | `non-completing-in-place-lambda`                           | fires     | An assignment in a non-completing callback does not definitely assign the local after the call.                                       |
| `K21001` | `java-exhaustive-when`                                     | binary    | A Java sealed interface and enum from source and class files.                                                                         |
| `K21001` | `java-sealed-below-java-17`                                | binary    | A Java sealed class from a class file at release 11.                                                                                  |
| `K21001` | `unresolved-call-in-branch`                                | recovery  | A call that does not resolve is taken to complete.                                                                                    |
| `K21001` | `unresolved-when-subject`                                  | recovery  | A `when` over an unresolved type is not exhaustive.                                                                                   |
| `K21001` | `syntax-error-in-other-body`                               | recovery  | A syntax error in one body hides no read of another.                                                                                  |
| `K21001` | `syntax-error-in-same-body`                                | recovery  | A read after a syntax error in its own body is reported.                                                                              |
| `K21001` | `default-call-selected-factory`                            | near-miss | A parameter default calls a selected factory that shares the parameter name.                                                          |
| `K21001` | `definite-assignment-function-value-call`                  | fires     | A call selects an unassigned local callable value or a later callable parameter.                                                      |
| `K21001` | `definite-assignment-written-receiver-function-value-call` | fires     | A call with a written receiver selects an unassigned local extension function value.                                                  |
| `K21001` | `read`                                                     | fires     | A compiler before 2.2.0 reports an unassigned local that is read and not called.                                                      |
| `K21001` | `called`                                                   | fires     | A compiler from 2.2.0 on reports an unassigned local that is called.                                                                  |
| `K21002` | `val-local-reassigned`                                     | fires     | A `val` with a value is assigned again.                                                                                               |
| `K21002` | `parameter-reassigned`                                     | fires     | A parameter is assigned.                                                                                                              |
| `K21002` | `parameter-assigned-in-condition`                          | fires     | An assignment in a condition writes a parameter.                                                                                      |
| `K21002` | `compound-with-value-operator`                             | fires     | A compound assignment writes back to a `val`.                                                                                         |
| `K21002` | `compound-without-assign-operator`                         | fires     | No assignment operator applies, so the value operator writes back.                                                                    |
| `K21002` | `increment`                                                | fires     | `++` or `--` writes a `val` or parameter.                                                                                             |
| `K21002` | `assigned-in-loop`                                         | fires     | A loop assigns a `val` declared outside it.                                                                                           |
| `K21002` | `maybe-already-assigned`                                   | fires     | A path may have assigned the deferred `val`.                                                                                          |
| `K21002` | `in-place-write-before-catch`                              | fires     | A called-in-place callback may assign a `val` before an exception reaches its catch.                                                  |
| `K21002` | `in-place-possible-assignment`                             | fires     | A normally completing path of an invoked callback may already assign the local.                                                       |
| `K21002` | `in-place-write-before-dead-code`                          | fires     | A non-completing invocation leaves a possible assignment in the dead code after it.                                                   |
| `K21002` | `in-place-captured-reassignment`                           | fires     | A callback writes a captured local assigned on an earlier path of this or another in-place invocation.                                |
| `K21002` | `loop-variable`                                            | fires     | A `for` variable is assigned.                                                                                                         |
| `K21002` | `catch-parameter`                                          | fires     | A `catch` parameter is assigned.                                                                                                      |
| `K21002` | `destructured-component`                                   | fires     | A component of a destructuring declaration is assigned.                                                                               |
| `K21002` | `when-subject-variable`                                    | fires     | The variable of a `when` subject is assigned.                                                                                         |
| `K21002` | `implicit-it`                                              | fires     | The implicit `it` of a lambda is assigned.                                                                                            |
| `K21002` | `captured-val`                                             | fires     | A lambda or local function assigns an outer `val` or parameter.                                                                       |
| `K21002` | `local-of-nested-body`                                     | fires     | A lambda or local function reassigns its own local or parameter.                                                                      |
| `K21002` | `constructor-val-in-init`                                  | fires     | An `init` block assigns a `val` of the primary constructor.                                                                           |
| `K21002` | `init-block-val-reassigned`                                | fires     | An `init` block assigns its own `val` twice.                                                                                          |
| `K21002` | `member-val`                                               | fires     | A function writes a `val` property of a class or object.                                                                              |
| `K21002` | `top-level-val`                                            | fires     | A function writes a top-level `val`.                                                                                                  |
| `K21002` | `enum-entry`                                               | fires     | An enum entry is assigned.                                                                                                            |
| `K21002` | `backing-field-in-getter`                                  | fires     | The getter of a `val` writes `field`.                                                                                                 |
| `K21002` | `read-only-record-component`                               | fires     | A Java record component is assigned through its read-only Kotlin property.                                                            |
| `K21002` | `java-property-without-setter`                             | fires     | The property of a Java getter with no paired setter is written.                                                                       |
| `K21002` | `java-property-undecided-compound`                         | near-miss | A compound assignment with an undecided operator targets a read-only Java synthetic property.                                         |
| `K21002` | `dead-code-after-jump`                                     | fires     | Dead code assigns a `val` assigned before the jump.                                                                                   |
| `K21002` | `diverging-initializer`                                    | fires     | A `val` whose value never completes is assigned in dead code.                                                                         |
| `K21002` | `declaration-after-catch-header`                           | fires     | A declaration that ends an unclosed `catch` header keeps its checks.                                                                  |
| `K21002` | `declaration-after-argument-list`                          | fires     | A declaration that ends an unclosed argument list keeps its checks.                                                                   |
| `K21002` | `declaration-after-unclosed-list`                          | fires     | A declaration after an unclosed list keeps its checks.                                                                                |
| `K21002` | `var-reassigned`                                           | near-miss | A `var` is assigned again.                                                                                                            |
| `K21002` | `deferred-single-assignment`                               | near-miss | Each path assigns a deferred `val` once.                                                                                              |
| `K21002` | `val-assigned-in-for-range`                                | near-miss | A `for` range expression runs once.                                                                                                   |
| `K21002` | `labeled-this-initialization`                              | near-miss | `this@A.x` initializes a `val` in an initializer.                                                                                     |
| `K21002` | `member-var-or-initializer`                                | near-miss | A `var` property, an initialization and `+=` with `plusAssign`.                                                                       |
| `K21002` | `backing-field-of-var`                                     | near-miss | The accessors of a `var` write `field`.                                                                                               |
| `K21002` | `outer-val`                                                | fires     | A lambda writes the read-only property of an outer implicit receiver.                                                                 |
| `K21002` | `binary-sam-outer-val`                                     | fires     | A binary SAM receiver lambda writes a read-only property of an outer receiver.                                                        |
| `K21002` | `overloaded-assignment`                                    | near-miss | The assignment plugin takes `=` on a value of an annotated type.                                                                      |
| `K21002` | `assignment-plugin-not-configured`                         | fires     | A `val` of an annotated type is written in a module without the plugin.                                                               |
| `K21002` | `local-under-assignment-plugin`                            | fires     | The plugin takes no `=` on a local or a parameter.                                                                                    |
| `K21002` | `inapplicable-assign`                                      | near-miss | The plugin takes `=` and no `assign` applies.                                                                                         |
| `K21002` | `overloaded-binary-class`                                  | near-miss | The annotated class is read from a class file.                                                                                        |
| `K21002` | `unresolved-target`                                        | unknown   | The written name or receiver does not resolve.                                                                                        |
| `K21002` | -                                                          | gate      | No language version changes which targets are read-only.                                                                              |
| `K21002` | `binary-final-field`                                       | binary    | A `final` field of a class file is written.                                                                                           |
| `K21002` | `binary-val-property`                                      | binary    | A `val` of the standard library is written.                                                                                           |
| `K21002` | `syntax-error-in-other-body`                               | recovery  | A syntax error in one body hides no write of another.                                                                                 |
| `K21002` | `syntax-error-in-same-body`                                | recovery  | A write after a syntax error in its own body is reported.                                                                             |
| `K21003` | `literal-target`                                           | fires     | A literal is assigned.                                                                                                                |
| `K21003` | `call-result-target`                                       | fires     | A call result is assigned.                                                                                                            |
| `K21003` | `operator-expression-target`                               | fires     | A binary or unary expression is assigned.                                                                                             |
| `K21003` | `not-null-assertion-target`                                | fires     | `a!!` is assigned.                                                                                                                    |
| `K21003` | `this-target`                                              | fires     | `this` is assigned.                                                                                                                   |
| `K21003` | `increment-on-value`                                       | fires     | `++` or `--` applies to a call result or literal.                                                                                     |
| `K21003` | `compound-without-assign-operator`                         | fires     | `+=` applies to a value with no assignment operator.                                                                                  |
| `K21003` | `missing-operator`                                         | fires     | The `plusAssign` function lacks the `operator` modifier.                                                                              |
| `K21003` | `unrelated-receiver`                                       | fires     | The only `plusAssign` extends another type.                                                                                           |
| `K21003` | `incompatible-argument`                                    | fires     | The member `plusAssign` takes another type.                                                                                           |
| `K21003` | `incompatible-extension-argument`                          | fires     | The extension `minusAssign` takes another type.                                                                                       |
| `K21003` | `wrong-arity`                                              | fires     | `plusAssign` takes no parameter.                                                                                                      |
| `K21003` | `member-access`                                            | near-miss | A property through a receiver is assigned.                                                                                            |
| `K21003` | `index-access`                                             | near-miss | An indexed value is assigned and incremented.                                                                                         |
| `K21003` | `member-assign-operator`                                   | near-miss | A call result or `this` has a member `plusAssign`.                                                                                    |
| `K21003` | `extension-assign-operator`                                | near-miss | An extension or inherited `plusAssign` applies.                                                                                       |
| `K21003` | `unresolved-target`                                        | unknown   | The target of `+=` does not resolve.                                                                                                  |
| `K21003` | -                                                          | gate      | No language version changes which shapes are variables.                                                                               |
| `K21003` | `binary-assign-operator`                                   | binary    | `plusAssign` of standard library collections.                                                                                         |
| `K21003` | -                                                          | recovery  | The report is on one expression and the rest of the body keeps its own checks, which the `K21003` fixtures with several reports show. |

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
