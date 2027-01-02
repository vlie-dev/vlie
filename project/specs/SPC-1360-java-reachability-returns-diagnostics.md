---
id: SPC-1360
artifact: spec
status: live
revised: 2026-12-30
states:
  [
    REQ-5352,
    REQ-4950,
    REQ-4951,
    REQ-4952,
    REQ-4953,
    REQ-4954,
    REQ-6025,
    REQ-6026,
    REQ-4956,
    REQ-4957,
    REQ-4961,
    REQ-9781,
  ]
---

# Java reachability and return diagnostics (theme 20)

## Status

- **Implemented codes**: 8 (`J20001`–`J20008`) — 7 `Error` diagnostics
  (`J20001`–`J20007`) and 1 `Warning` diagnostic (`J20008`, lint
  `finally`, off by default).
- **Emitting crates**:
- `vlie-cfg-queries` (`flow_diagnostics.rs`): `J20001`, `J20003`,
  `J20006`, `J20007`, `J20008`.
- `vlie-cfg-queries` (`initializers.rs`): `J20002`, and `J20001` for an
  initializer that follows one that can't complete.
- `vlie-inference-bodies` (`expr.rs`): `J20004`, `J20005`.

## Scope

Theme `20` covers statement reachability, normal completion, and
value-return completeness across 8 implemented codes (`J20001` through
`J20008`): unreachable statements (`J20001`), initializer blocks that
cannot complete normally (`J20002`), value-returning methods that can
fall off the end (`J20003`), missing or unexpected return values
(`J20004`, `J20005`), switch expressions whose arms complete normally or
produce no value (`J20006`, `J20007`), and `finally` blocks that cannot
complete normally (`J20008`).

## Boundary

- **Stage split**:
- Flow analysis (`vlie-cfg-queries`, `flow_diagnostics` and
  `initializers`): `J20001`, `J20002`, `J20003`, `J20006`, `J20007`, and
  `J20008`. Vlie judges Java statement normal completion in one place
  (`vlie_resolve::completion`, also used by name resolution for pattern
  variable scope) for every completion-dependent diagnostic (`J19007`,
  `J20001`, `J20002`, `J20003`, `J20006`, `J20008`, `J22009`), with no
  syntactic completion estimator in `vlie-parse-queries` (`J22010` stays
  in `vlie-parse-queries`'s `SwitchLabelStructure` because it inspects
  only whether cases contain statements, never whether a block completes
  normally. `J20006` and `J20007` also read switch-arm and join-block
  facts from the CFG. `J20001`, `J20002`, `J20003`, `J20006`, and
  `J20007` are gated on `clean_parse` (no lowering `Expr::Missing` in
  the body), whereas `J20008` runs without a parse gate.
- Type inference (`vlie-inference-bodies`, `walk/expr.rs`): `J20004` and
  `J20005`, model by-products emitted while typing `return` statements.
- **Severities and tags**: `J20001`–`J20007` have `Error` severity
  (`J20001` also carries `tag = Unnecessary` and is an error in Java,
  unlike Kotlin's `K20003` warning). `J20008` has `Warning` severity in
  javac's lint category `finally`, off by default.
- **Adjacent themes**: `catch`-block reachability belongs to theme `23`
  (`J23003`, `J23004`); a `return` inside an initializer belongs to
  theme `19` (`J19006`); lambda body value compatibility and checked
  exceptions belong to typing (`J08009`) and exceptions (theme `23`).
- **Body coverage**: Reachability, return, and exception checks run on
  every method, constructor, initializer block, field initializer, enum
  constant argument, and lambda body—including member, local, and
  anonymous classes at any nesting depth (REQ-9781).
  `file_flow_diagnostics` visits `vlie_hir_queries::file_functions`
  chained with `vlie_hir_queries::file_field_initializers` plus
  `java_field_init_diagnostics`. An initializer block is an `ItemTree`
  member (`MemberItem::Initializer`) inferred and checked for exceptions
  as its own body, with reachability and definite assignment also
  checked in its class's field-initialization body. Local and anonymous
  class methods and local class constructors are addressed through their
  enclosing method (`FunctionLoc::inner_path` /
  `FunctionLoc::inner_step` in
  `crates/frontend/vlie-hir-queries/src/lib.rs`) and typed against their
  own parameters and `throws` clauses
  (`vlie_hir_queries::inner_member_item`).

## Behaviour

| Code     | Name                                  | Level     | Stage          | javac ref                                                                                   |
| -------- | ------------------------------------- | --------- | -------------- | ------------------------------------------------------------------------------------------- |
| `J20001` | `UnreachableStatement`                | `Error`   | flow analysis  | `compiler.err.unreachable.stmt`                                                             |
| `J20002` | `InitializerCannotCompleteNormally`   | `Error`   | flow analysis  | `compiler.err.initializer.must.be.able.to.complete.normally`                                |
| `J20003` | `MissingReturnStatement`              | `Error`   | flow analysis  | `compiler.err.missing.ret.stmt`                                                             |
| `J20004` | `MissingReturnValue`                  | `Error`   | type inference | `compiler.err.prob.found.req`                                                               |
| `J20005` | `UnexpectedReturnValue`               | `Error`   | type inference | `compiler.err.prob.found.req` (with `compiler.misc.unexpected.ret.val`)                     |
| `J20006` | `SwitchExpressionCompletesNormally`   | `Error`   | flow analysis  | `compiler.err.rule.completes.normally`, `compiler.err.switch.expression.completes.normally` |
| `J20007` | `SwitchExpressionNoResultExpressions` | `Error`   | flow analysis  | `compiler.err.switch.expression.no.result.expressions`                                      |
| `J20008` | `FinallyCannotComplete`               | `Warning` | flow analysis  | `compiler.warn.finally.cannot.complete`                                                     |

### J20001 UnreachableStatement

`completion::body_reachability` reads statement regions of the
structural HIR graph per JLS 14.22. A statement is reachable when the
preceding statement can complete normally, a loop's body is reachable
unless its condition is the constant `false`, and a statement beginning
a `case` group is reachable regardless of what precedes it. Java's
statement rules treat ordinary expression evaluation as normally
completing. `completion::body_walks` reads the whole body and every
lambda body and switch-expression arm from its own graph root
(`completion::statement_roots`). A `yield` in no switch expression can't
complete normally either: like a `break` outside every loop, it ends its
path, as in javac's `Flow`.

Each statement javac reports as unreachable is reported at its start
(REQ-4950). javac's liveness takes the code after a reported statement
as reachable again, so a dead region produces one diagnostic, and a jump
inside it makes the statement after that jump another. An empty
statement `;` is reported and revives nothing, so the statement after it
is reported too. `InferenceResult::java_exhaustive_switches` supplies
enhanced switch statements whose selector types require exhaustiveness.
An erroneous `break OUT;` inside a switch expression (`J19002`) still
exits the named loop, leaving statements after that loop reachable
(REQ-5352). The diagnostics runner in `vlie-testsuite` checks the
completion judgment against the CFG’s reachable blocks across Java gold
fixtures. Suppressed on bodies containing lowering `Expr::Missing` nodes
(`!clean_parse`).

Never reported (REQ-4957): a basic `for`'s `ForUpdate`, a loop
condition, a `catch` block, the body of `if (false)` and the `else` of
`if (true)` (JLS 14.22 conditional-compilation exemption; constant loop
conditions are not exempt, so a statement after `while (true) { ... }`
is unreachable), and a statement bearing a `case` label. `catch` blocks
are excluded because JLS 14.22 gives `catch` reachability its own
type-based rules—an `Exception`, supertype, or unchecked catch parameter
is reachable regardless of the `try` body—enforced by theme `23`
(`J23003`, `J23004`), and `javac` never emits
`compiler.err.unreachable.stmt` for a `catch` block. `J20001` still
judges statements inside a `catch` block relative to the handler's entry
and statements after a `try` statement per JLS 14.22; a `catch` block
dead for a reason outside `J23003`/`J23004` goes unreported by `J20001`.

- Level: `Error` | Tag: `Unnecessary` | Stage: flow analysis
  (`vlie-cfg-queries`)
- javac ref: `compiler.err.unreachable.stmt`
- Message:
  `"Unreachable statement. Remove the dead code, or fix the control flow that makes it unreachable."`

### J20002 InitializerCannotCompleteNormally

Fires at an instance or static initializer block that can't complete
normally (JLS 8.6, 8.7, 14.22; REQ-4951), judged by the same walk as
method bodies (`completion::body_ends_alive`).

javac judges this, and a `finally` (`J20008`), by its own liveness,
which differs from 14.22 completion after an unreachable statement: it
reports the statement once and analyzes on as if it were reachable. So
`{ throw e; x++; }` reports `J20001` alone, and
`{ throw e; x++; throw e; }` reports both codes. A `break` in revived
code leaves its loop. An empty statement `;` revives nothing.

`vlie-cfg-queries` (`initializers.rs`) walks each class's initializers,
those of local and anonymous classes included, as javac's
`Flow.AliveAnalyzer.visitClassDef` does: static field declarations and
`static` blocks in source order, then instance ones, carrying liveness
from each to the next. The initializer after a block that leaves it dead
reports `J20001`, at a block's start or at the first name of a field
declaration, and is taken as reachable. A block that both follows a dead
one and can't complete reports only `J20001`, as javac keeps one
diagnostic at a position. A block with a lowering `Expr::Missing` node
is taken to complete.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref:
  `compiler.err.initializer.must.be.able.to.complete.normally`
- Message:
  `"This initializer block cannot complete normally. Remove the always-throwing or infinite-loop path so control can reach its end."`

### J20003 MissingReturnStatement

Fires at the body's closing brace when a method returns a value
(`FunctionItem::return_type` is present; `void` methods and constructors
carry none) and `completion::body_reachability` determines that the body
can complete normally (REQ-4952, JLS 8.4.7, 14.22). A constant-`true`
loop completes normally only via a reachable `break` targeting it; a
labeled statement also completes via a `break` to its label; a `try`
completes only when its `finally` (if present) can complete. Past a
statement `J20001` reports, javac takes the end as reached only when a
later statement starts a path of its own, a loop other than `do`, an
`if` without `else` or a `switch`, and `BodyReachability::reaches_end`
answers that; `J20006` reads it too.

An exhaustive non-empty Java switch completes normally only through its
arms (REQ-9730): every switch expression, and any non-empty enhanced
switch statement (one with a pattern or `null` label, or a resolved
selector type other than `char`, `byte`, `short`, `int`, direct
`String`, direct enum types, and reference, type-variable, captured, or
intersection selectors convertible by unboxing conversion under JLS
5.1.8 to `char`, `byte`, `short`, or `int`, matching javac's
`patternSwitch`). Under JLS 14.22, an empty enhanced switch statement
(`switch (x) {}`) has no switch block statement groups or switch rules
and therefore completes normally (reporting `J22002` and, in a
value-returning method, `J20003` rather than `J20001`). An unresolved,
cyclic, or erroneous selector type does not make a switch enhanced, and
a legacy constant switch over an enum retains its normal-completion edge
so a method ending in one still reports `J20003`. Suppressed on bodies
containing `Expr::Missing` (`!clean_parse`).

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.missing.ret.stmt`
- Message:
  `"Missing return statement — not all paths return a value. Add a 'return' on every path, or an 'else' branch."`

### J20004 MissingReturnValue

Fires while typing a bare `return;` when the enclosing method's resolved
return type is non-`void` (REQ-4953, JLS 14.17). Suppressed inside
lambda bodies (where lambda return compatibility is checked by
`J08044`).

Only a `return` with no operand is bare. Where the parser can't read an
operand it leaves an `ERROR` node, which lowers to `Expr::Missing`, so
the `return` has a value and doesn't report `J20004`, as in javac. A
syntax error elsewhere in the file doesn't suppress `J20004`.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.prob.found.req` (with
  `compiler.misc.missing.ret.val`)
- Message:
  `"Missing return value — this method must return a '{0}'. Provide a value, e.g. 'return 0;'."`

### J20005 UnexpectedReturnValue

Fires while typing `return expr;` when the enclosing method returns
`void` or the enclosing member is a constructor (REQ-4954, JLS 14.17).
Suppressed inside lambda bodies (checked by `J08043`).

The range covers the statement, and `Diagnostic::reported_at` holds the
position of the value's own tree, read from
`JavaSites::return_value_position_in_body`: the `+` of `x + 1`, the `(`
of a call, and for an operand the parser can't read, the token it
stopped at. So an error elsewhere inside the value stays beside
`J20005`, and a syntax error at that position replaces it (REQ-1272).
javac makes the check before it attributes the value, which
`Diagnostic::with_before_attribution` records: an error attribution
finds at the same position, such as `J08006` for `return int;`, yields
to `J20005`.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.prob.found.req` (with
  `compiler.misc.unexpected.ret.val`)
- Message:
  `"Unexpected return value — a 'void' method cannot return a value. Use 'return;', or change the return type."`

### J20006 SwitchExpressionCompletesNormally

`Expr::Match` carries an `is_expression` flag set by lowering. The CFG
builder models `yield` as a terminator to a per-switch-expression join
block (`switch_join_stack`); every block-bodied arm from which control
can leave the switch is recorded in `Cfg::switch_arm_blocks`, and the
arm fires when its JLS 14.22 judgment
(`vlie_resolve::completion::BodyWalks::of_root`) determines that its
block can complete normally (REQ-6025, REQ-6026). This judgment reads
structural graph regions and their abrupt continuations. The diagnostic
CFG’s dataflow cleanup copies must not make `try (lock) { yield x; }`
appear to fall off the arm. Bare arrow-expression arms yield implicitly
and are not checked.

A rule block marks the block and reports at its closing brace
(`compiler.err.rule.completes.normally`). Colon-form groups fall into
subsequent groups as in a switch statement, so control can only fall off
past the last group: it reports once at the switch's closing brace
(`compiler.err.switch.expression.completes.normally`), and a group
falling into a later yielding group reports nothing. Suppressed on
bodies containing `Expr::Missing` (`!clean_parse`).

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.rule.completes.normally`,
  `compiler.err.switch.expression.completes.normally`
- Message:
  `"Control can reach the end of this switch-expression arm without providing a value. Every path of a switch-expression arm must 'yield' a value or throw."`

### J20007 SwitchExpressionNoResultExpressions

Fires when no `yield` targets a switch expression and every arm is a
block or a `throw`, so it has no result expression (REQ-4956, JLS
15.28.1). `Cfg::switch_no_result` records it. Whether an arm completes
normally doesn't matter: such a switch also reports `J20006`, as javac
does. Suppressed on bodies containing `Expr::Missing` (`!clean_parse`).

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.switch.expression.no.result.expressions`
- Message:
  `"This switch expression has no result value. Make at least one arm an expression or 'yield' a value."`

### J20008 FinallyCannotComplete

A `finally` block that cannot complete normally fires at its closing
brace (REQ-4961, JLS 14.20.2). Flow analysis reads
`completion::BodyReachability::abrupt_finallies` from the JLS 14.22
walk, evaluating constant loop conditions, binding each `break` to its
target, and walking lambda bodies from their own roots as well as
unreachable statements, matching javac's `Flow.AliveAnalyzer.visitTry`.
A `finally` counts as completing when javac's liveness outlives it (see
`J20002`), so `finally { return; x++; }` reports only `J20001`. Runs
across methods, constructors, initializer blocks, field initializers,
enum constant arguments, and lambdas inside them, and runs without a
`clean_parse` gate so it reports past parse errors as javac does.

- Level: `Warning` | Lint: `finally` (default off) | Stage: flow
  analysis (`vlie-cfg-queries`)
- javac ref: `compiler.warn.finally.cannot.complete`
- Message:
  `"This 'finally' block cannot complete normally, so it discards the exception or value of its 'try'. Let it complete."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                | What the fixture shows                                                                                                                                                                                                                                            |
| -------- | -------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J20001` | `for-update`                                             | near miss: the body always exits before its update                                                                                                                                                                                                                |
| `J20001` | `catch-block`                                            | near miss: a statement in a catch handler of a try with an empty body                                                                                                                                                                                             |
| `J20001` | `statement-after-return`                                 | a statement follows a `return` in the same block                                                                                                                                                                                                                  |
| `J20001` | `statement-after-if-else-both-return`                    | a statement follows an `if`/`else` whose branches both return                                                                                                                                                                                                     |
| `J20001` | `statement-after-infinite-loop`                          | a statement follows `while (true)` with no `break`                                                                                                                                                                                                                |
| `J20001` | `statement-after-constant-loop`                          | a statement follows `while (RUNNING)` with a `final boolean` constant, and `while (1 < 2)`                                                                                                                                                                        |
| `J20001` | `statement-after-constant-string-comparison`             | a statement follows `while (NAME + "b" == "ab")` and `while (NAME != "b")` on constant strings, which compare by their contents (JLS 15.29)                                                                                                                       |
| `J20001` | `non-constant-loop-condition`                            | near miss: a statement follows `while (x \|\| true)` and `while (x && false)`, not constant                                                                                                                                                                       |
| `J20001` | `constant-if-branch`                                     | near miss: the body of `if (false)` and the `else` of `if (true)` stay reachable                                                                                                                                                                                  |
| `J20001` | `do-while-condition`                                     | near miss: a `do` condition after a body that always exits is an expression, not a statement                                                                                                                                                                      |
| `J20001` | `case-label-after-abrupt-try`                            | near miss: a `case`-labeled statement after a group whose `try` and `catch` both return                                                                                                                                                                           |
| `J20001` | `case-label-after-nested-switch`                         | near miss: a `case`-labeled statement after a group ending in a switch whose arms all exit                                                                                                                                                                        |
| `J20001` | `statement-after-return-in-lambda`                       | a statement follows a `return` in a lambda body                                                                                                                                                                                                                   |
| `J20001` | `statement-after-loop-in-static-initializer`             | a statement follows `while (true) { }` in a static initializer                                                                                                                                                                                                    |
| `J20001` | `statement-after-return-in-local-class`                  | a statement follows a `return` in a local class's method                                                                                                                                                                                                          |
| `J20001` | `statement-after-return-in-local-class-constructor`      | a statement follows a `return` in a local class's constructor; near miss: its other constructor assigns a field                                                                                                                                                   |
| `J20001` | `statement-after-return-in-anonymous-class`              | a statement follows a `return` in an anonymous class's method                                                                                                                                                                                                     |
| `J20001` | `statement-after-return-in-member-class`                 | a statement follows a `return` in an inner class's method                                                                                                                                                                                                         |
| `J20001` | `statement-after-enhanced-switch`                        | a statement follows a sealed-type switch statement whose arms all return                                                                                                                                                                                          |
| `J20001` | `exhaustive-else-switch-introduces-nothing`              | a local follows an `if` whose branches return and end in an exhaustive switch whose arms all throw, so it is unreachable                                                                                                                                          |
| `J20001` | `finally-after-throwing-try-and-catch`                   | near miss: a `finally` block whose `try` and `catch` both throw runs on the way out, so it is reachable (JLS 14.20.2, 14.22)                                                                                                                                      |
| `J20001` | `qualified-constant-case-labels-before-an-empty-default` | near miss: `case Ids.START:` labels a constant, not a type pattern, so an empty trailing `default:` lets the switch complete normally (JLS 14.11.1, 14.22)                                                                                                        |
| `J20001` | `loop-left-by-erroneous-break`                           | near miss: `break OUT;` inside a switch expression is an error (`J19002`), but it still leaves the loop it names, so the statement after the loop is reachable, as javac 25 judges it under `--should-stop=ifError=FLOW` (REQ-5352)                               |
| `J20001` | `after-jump`                                             | a statement follows one that can't complete, and javac revives its liveness there                                                                                                                                                                                 |
| `J20001` | `after-dead-initializer`                                 | a field declaration or block follows an initializer block that can't complete                                                                                                                                                                                     |
| `J20001` | `empty-statement-after-jump`                             | an empty statement `;` follows a statement that can't complete                                                                                                                                                                                                    |
| `J20001` | `each-dead-region`                                       | two dead regions of one body, a jump inside a dead region, an empty statement that revives nothing, and a loop never entered                                                                                                                                      |
| `J20001` | `yield-outside-a-switch-expression`                      | a statement after a `yield` in no switch expression, in a method and in a lambda                                                                                                                                                                                  |
| `J20001` | `pattern-shadows-constant-after-exhaustive-switch`       | near miss: a `Boolean` pattern variable introduced after an enhanced switch over a sealed interface shadows a `static final boolean` constant field, so `while (flag) {}` can complete and the statement after it is reachable (JLS 6.3.2, 14.11.2, 14.22, 15.29) |
| `J20001` | `for-update-lambda-body`                                 | a statement after a `return` inside a lambda body in a `for`-update expression is unreachable, while the enclosing `for`-update call itself stays exempt from `for`-update reachability suppression                                                               |
| `J20002` | `infinite-loop`                                          | an initializer block is a loop that nothing leaves                                                                                                                                                                                                                |
| `J20002` | `return-in-initializer`                                  | an initializer block whose last statement is a `return`, which javac reports beside `ret.outside.meth`                                                                                                                                                            |
| `J20002` | `always-throws`                                          | an initializer block ends in a `throw` on every path                                                                                                                                                                                                              |
| `J20002` | `if-else-both-throw`                                     | an initializer's `if`/`else` throws on both branches                                                                                                                                                                                                              |
| `J20002` | `non-constant-loop-condition`                            | near miss: an initializer loop whose condition isn't constant can end                                                                                                                                                                                             |
| `J20002` | `if-without-else-throws`                                 | near miss: an initializer `if` with no `else` throws only on one path                                                                                                                                                                                             |
| `J20002` | `constant-variable-condition`                            | a loop's condition is a constant variable that is `true`                                                                                                                                                                                                          |
| `J20002` | `binary-constant-condition`                              | a `do` loop's condition is a binary expression that folds to `true`                                                                                                                                                                                               |
| `J20002` | `wrapping-constant-condition`                            | a condition is `true` only because `int` arithmetic wraps                                                                                                                                                                                                         |
| `J20002` | `wrapping-constant-condition-false`                      | near miss: a condition is `false` only because `int` arithmetic wraps                                                                                                                                                                                             |
| `J20002` | `library-constant-condition`                             | a condition reads a constant a class file declares                                                                                                                                                                                                                |
| `J20002` | `unresolved-constant-condition`                          | near miss: a condition names nothing, so it is no constant                                                                                                                                                                                                        |
| `J20002` | `false-constant-condition`                               | near miss: a loop's constant condition is `false`                                                                                                                                                                                                                 |
| `J20002` | `true-for-condition`                                     | a basic `for` whose condition is `true`                                                                                                                                                                                                                           |
| `J20002` | `try-finally-throws`                                     | a `try` block throws past a `finally` that completes                                                                                                                                                                                                              |
| `J20002` | `finally-throws`                                         | a `finally` block throws                                                                                                                                                                                                                                          |
| `J20002` | `switch-throws`                                          | every path through a `switch` statement throws                                                                                                                                                                                                                    |
| `J20002` | `inner-loop-break`                                       | the only `break` leaves an inner loop                                                                                                                                                                                                                             |
| `J20002` | `inner-switch-break`                                     | the only `break` leaves an inner `switch`                                                                                                                                                                                                                         |
| `J20002` | `outer-loop-break`                                       | near miss: a labeled `break` leaves the outer loop                                                                                                                                                                                                                |
| `J20002` | `constant-condition-with-break`                          | near miss: a `break` leaves a loop with a constant `true` condition                                                                                                                                                                                               |
| `J20002` | `caught-throw-leaves-loop`                               | near miss: a `catch` of the thrown error leaves the loop                                                                                                                                                                                                          |
| `J20002` | `finally-break-leaves-loop`                              | near miss: a `break` in a `finally` leaves the loop                                                                                                                                                                                                               |
| `J20002` | `revived-statement`                                      | near miss: a statement after a `throw` revives javac's liveness                                                                                                                                                                                                   |
| `J20002` | `revived-break-leaves-loop`                              | near miss: a `break` in revived code leaves its loop                                                                                                                                                                                                              |
| `J20002` | `initializer-after-failed-parse`                         | near miss: a block that didn't parse reports only its syntax error                                                                                                                                                                                                |
| `J20003` | `if-without-else`                                        | a value method returns only inside an `if` with no `else`                                                                                                                                                                                                         |
| `J20003` | `flow-after-attribution-error`                           | a body with a type error reports it and its missing return, as javac does past the type error                                                                                                                                                                     |
| `J20003` | `no-return`                                              | a value method has no `return` at all                                                                                                                                                                                                                             |
| `J20003` | `empty-else-branch`                                      | a value method's `else` branch returns nothing                                                                                                                                                                                                                    |
| `J20003` | `loop-exited-by-break`                                   | a value method ends in `while (true)` that a `break` leaves                                                                                                                                                                                                       |
| `J20003` | `ends-in-infinite-loop`                                  | near miss: a value method ends in `while (true)` with no `break`                                                                                                                                                                                                  |
| `J20003` | `ends-in-throw`                                          | near miss: a value method ends in a `throw`                                                                                                                                                                                                                       |
| `J20003` | `if-else-both-return`                                    | near miss: a value method ends in an `if`/`else` that returns on both branches                                                                                                                                                                                    |
| `J20003` | `anonymous-class-method-falls-off`                       | a value method of an anonymous class returns only inside an `if`                                                                                                                                                                                                  |
| `J20003` | `member-class-method-falls-off`                          | a value method of a static nested class returns only inside an `if`                                                                                                                                                                                               |
| `J20003` | `catch-completes-normally`                               | a value method's `try` returns and its `catch` falls through, with no call in the `try`                                                                                                                                                                           |
| `J20003` | `legacy-enum-switch`                                     | a value method ends in a constant switch over an enum whose arms all return                                                                                                                                                                                       |
| `J20003` | `empty-enhanced-switch-completes-normally`               | an empty enhanced switch statement (`switch (o) {}`) completes normally under JLS 14.22, leaving following statements reachable and reporting `J20003` alongside `J22002` in a value-returning method                                                             |
| `J20003` | `enhanced-switch-arms-only`                              | near miss: a value method ends in an enhanced switch whose arms all return: sealed and `Object` selectors, a `null` label, a sealed selector with qualified enum constants, and the colon form                                                                    |
| `J20003` | `annotated-value-result`                                 | a generic value method with an annotation between its type parameters and its result returns only inside an `if`                                                                                                                                                  |
| `J20003` | `annotated-void-result`                                  | near miss: generic `void` methods in a class and an interface with annotations targeting `METHOD`, `TYPE_USE` or both between their type parameters and `void`                                                                                                    |
| `J20003` | `after-dead-code`                                        | after an unreachable statement, a loop, an `if` without `else`, a `switch` or a `catch` reaches the end; a plain statement, a `do` and an `if` whose branch returns don't                                                                                         |
| `J20004` | `bare-return-in-non-void-method`                         | a `return;` in a method with a non-`void` return type                                                                                                                                                                                                             |
| `J20004` | `bare-return-in-void-lambda`                             | near miss: a `return;` in a `Runnable` lambda inside a value method                                                                                                                                                                                               |
| `J20004` | `malformed-return-operand`                               | near miss: a `return` in a value method whose operand is a stray character, a `)`, an operator without its left operand, or cut off by the end of the file                                                                                                        |
| `J20004` | `bare-return-after-failed-parse`                         | a `return;` in a value method, after syntax errors in other methods of the file                                                                                                                                                                                   |
| `J20005` | `value-return-in-void-method`                            | a `return` with a value in a `void` method                                                                                                                                                                                                                        |
| `J20005` | `value-return-in-constructor`                            | a `return` with a value in a constructor                                                                                                                                                                                                                          |
| `J20005` | `value-return-in-value-lambda`                           | near miss: a `return` with a value in a `Supplier` lambda inside a `void` method                                                                                                                                                                                  |
| `J20005` | `malformed-return-operand`                               | near miss: a `return` in a `void` method or a constructor whose operand the parser can't read; `return 1 + ;` and `return int;` still report                                                                                                                      |
| `J20005` | `value-return-after-failed-parse`                        | a `return` with a value in a `void` method of a file whose parse failed, below methods whose `return` operands the parser can't read                                                                                                                              |
| `J20005` | `value-with-its-own-error`                               | `x + 1`, `(x)` and `call(x)` with `x` undeclared report both errors, `return x;` only `J20005`, and a value on the next line is reported there                                                                                                                    |
| `J20005` | `checked-before-the-value`                               | `int`, `int[]`, `String[]` and an empty `switch` as the value report `J20005`; near miss: as an initializer or argument they report their own error                                                                                                               |
| `J20005` | `value-return-after-failed-parse`                        | a value returned from a void method after an earlier syntax error                                                                                                                                                                                                 |
| `J20006` | `rule-block-without-yield`                               | a switch-expression rule block has no `yield`                                                                                                                                                                                                                     |
| `J20006` | `yield-on-some-paths`                                    | a switch-expression rule block yields on some paths and falls off the end on another                                                                                                                                                                              |
| `J20006` | `yield-inside-try`                                       | near miss: a rule block yields from inside a `try` with resources and a `try` with a `finally`, which complete only as their bodies do                                                                                                                            |
| `J20006` | `every-rule-path-yields`                                 | near miss: every rule is an expression or a block that yields on every path                                                                                                                                                                                       |
| `J20006` | `colon-group-falls-off-the-end`                          | a colon-form switch expression whose last group, empty or a statement that completes, ends the switch without a `yield`                                                                                                                                           |
| `J20006` | `colon-group-falls-into-yield`                           | near miss: a colon-form group that completes falls into a later group that yields, and a label-only group shares the next group's statements                                                                                                                      |
| `J20006` | `arm-after-dead-code`                                    | after a `yield`, a loop reaches the end of a rule block and of a colon group; a plain statement doesn't                                                                                                                                                           |
| `J20007` | `every-arm-throws`                                       | every arm of a switch expression with a `default` throws                                                                                                                                                                                                          |
| `J20007` | `sealed-arms-all-throw`                                  | every arm of a switch expression over a sealed type, with no `default`, throws                                                                                                                                                                                    |
| `J20007` | `arms-complete-normally`                                 | rule blocks and a colon group complete without a `yield`, so the switch has no result beside `J20006`                                                                                                                                                             |
| `J20008` | `finally-ends-abruptly`                                  | with `-Xlint:finally`, a `finally` that throws and one that breaks out of its loop                                                                                                                                                                                |
| `J20008` | `finally-completes`                                      | near miss: a `finally` that only prints                                                                                                                                                                                                                           |
| `J20008` | `after-failed-parse`                                     | a `finally` that throws, in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                   |
| `J20008` | `loop-on-constant-true-condition`                        | a `finally` ending in `while (FOREVER)` over a constant, in `while (true)` that a nested loop's `break` doesn't leave, and a lambda body's `finally` that returns                                                                                                 |
| `J20008` | `loop-left-by-break-or-condition`                        | near miss: a `finally` ending in `while (true)` that a labeled `break` leaves, and in `while (i < n)`                                                                                                                                                             |
| `J20008` | `initializer-bodies`                                     | a `finally` that returns in a lambda of a field initializer and of an enum constant's argument, and one that throws in an instance initializer block, which javac's `Flow` analyzes as it does a method                                                           |
| `J20008` | `nested-abrupt-finally`                                  | `finally` blocks nested in one another each can't complete                                                                                                                                                                                                        |
| `J20008` | `revived-finally`                                        | near miss: a statement after a `return` revives a `finally`'s liveness                                                                                                                                                                                            |
| `J20008` | `initializer-bodies-complete`                            | near miss: the same bodies with a `finally` that completes                                                                                                                                                                                                        |

## Failure paths

| Code     | Recovery                                                                                                                                                                              |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J20001` | keep the node in the CFG and analyze unreachable blocks too, starting them from the vacuous state, so later diagnostics surface (`SPC-0620`); suppress on bodies with `Expr::Missing` |
| `J20002` | treat the block end as a join point and continue with the class                                                                                                                       |
| `J20003` | computed from the JLS 14.22 reachability walk; suppressed on bodies with `Expr::Missing`                                                                                              |
| `J20004` | type the return as `TypeKind::Error`                                                                                                                                                  |
| `J20005` | type the operand normally and drop its value                                                                                                                                          |
| `J20006` | treat the arm as yielding `TypeKind::Error` and type the switch best-effort                                                                                                           |
| `J20007` | type the switch as `TypeKind::Error`                                                                                                                                                  |
| `J20008` | report and keep the block                                                                                                                                                             |
