---
id: SPC-1380
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-5723,
    REQ-5000,
    REQ-5001,
    REQ-5002,
    REQ-5003,
    REQ-5004,
    REQ-6027,
    REQ-6028,
    REQ-5006,
    REQ-5007,
    REQ-9733,
    REQ-9748,
    REQ-9754,
    REQ-5394,
    REQ-5395,
    REQ-5396,
  ]
---

# Java definite-assignment and finality diagnostics (theme 21)

## Status

- **Implemented codes**: 10 (`J21001`–`J21010`) — all 10 are `Error`
  diagnostics.
- **Emitting crates**:
- `vlie-cfg-queries` (`flow_diagnostics.rs`, `field_init.rs`):
  `J21001`–`J21007`, `J21010`.
- `vlie-inference-diagnostics` (`final_fields.rs`, `guard_assign.rs`):
  `J21006` (for `final` fields), `J21008` (`stage = Flow`), `J21009`.

## Scope

Theme `21` covers Java definite-assignment, definite-unassignment, and
single-assignment rules across 10 implemented codes (`J21001` through
`J21010`): unassigned local variables and blank `final` fields read
before assignment or left unset by constructors (`J21001`, `J21004`),
blank `final` variables assigned more than once or inside loops
(`J21002`, `J21003`), reassignment of `final` parameters, initialized
`final` locals, multi-catch parameters, and `final` fields (`J21005`,
`J21006`), non-effectively-final captures by lambdas, inner/local
classes, and switch guards (`J21007`), outer-variable assignment inside
switch guards (`J21008`), and try-with-resources finality rules
(`J21009`, `J21010`).

## Boundary

- **Stage split**:
- Flow analysis (`vlie-cfg-queries`): `flow_diagnostics` checks locals,
  parameters, captures, and try-with-resources variable references
  (`J21001`–`J21003`, `J21005`–`J21007`, `J21010`); `field_init` checks
  blank `final` instance and `static` fields over each class's
  field-initialization bodies (`J21001`–`J21004`).
- Type inference (`vlie-inference-bodies`): `walk/final_fields.rs`
  reports `J21006` for `final` field assignments that the assigning body
  may not initialize and `J21009` for assignments to try-with-resources
  resource declarations; `walk/guard_assign.rs` reports `J21008` for
  simple assignments to outer variables or fields in switch guards
  (`stage = Flow`).
- **Severity**: All 10 codes (`J21001`–`J21010`) have `Error` severity.
- **Dataflow lattice**: Flow analysis tracks per-variable definite
  assignment (intersection merge) and possible assignment (union merge)
  over the per-function CFG; on unknown or error branches it
  conservatively treats values as initialized to avoid false positives.
  Per-binding definite-assignment and single-assignment checks run even
  on bodies with `Expr::Missing` nodes because lowering keeps binding
  read/write ops sound.
- **Attribution-error suppression**: Blank `final` field flow
  diagnostics are checked across the whole class and dropped when an
  attribution `Error` stands anywhere in that class (where javac does
  not run class-level flow analysis). Flow diagnostics inside a method,
  constructor, initializer, or initialized field are dropped only by an
  attribution `Error` in that body.
- **Adjacent themes**: Assigning to `this` is `J07009`
  (`AssignmentToThis`, theme `07`); reading an instance field in an
  early construction context before `super(...)` / `this(...)` is
  `J24002` (theme `24`, `SPC-1440`).

## Behaviour

| Code     | Name                                           | Level   | Stage                           | javac ref                                                                                      |
| -------- | ---------------------------------------------- | ------- | ------------------------------- | ---------------------------------------------------------------------------------------------- |
| `J21001` | `VariableMightNotBeInitialized`                | `Error` | flow analysis                   | `compiler.err.var.might.not.have.been.initialized`                                             |
| `J21002` | `FinalVariableMightAlreadyBeAssigned`          | `Error` | flow analysis                   | `compiler.err.var.might.already.be.assigned`                                                   |
| `J21003` | `FinalVariableAssignedInLoop`                  | `Error` | flow analysis                   | `compiler.err.var.might.be.assigned.in.loop`                                                   |
| `J21004` | `FinalFieldNotInitializedInDefaultConstructor` | `Error` | flow analysis                   | `compiler.err.var.not.initialized.in.default.constructor`                                      |
| `J21005` | `FinalParameterAssignment`                     | `Error` | flow analysis                   | `compiler.err.final.parameter.may.not.be.assigned`                                             |
| `J21006` | `AssignmentToFinal`                            | `Error` | flow analysis / type inference  | `compiler.err.cant.assign.val.to.var`, `compiler.err.multicatch.parameter.may.not.be.assigned` |
| `J21007` | `NonEffectivelyFinalCapture`                   | `Error` | flow analysis                   | `compiler.err.cant.ref.non.effectively.final.var`                                              |
| `J21008` | `GuardAssignsOuterVariable`                    | `Error` | type inference (`stage = Flow`) | `compiler.err.cannot.assign.not.declared.guard`                                                |
| `J21009` | `TryResourceAssignment`                        | `Error` | type inference                  | `compiler.err.try.resource.may.not.be.assigned`                                                |
| `J21010` | `TryResourceNotEffectivelyFinal`               | `Error` | flow analysis                   | `compiler.err.try.with.resources.expr.effectively.final.var`                                   |

Variable names quoted in diagnostic messages are interpolated from the
offending identifier.

### Blank final fields in every constructor

A blank `final` instance field that is not definitely assigned at the
end of a constructor that does not invoke `this(...)` is an `Error`,
whether the class declares that constructor or relies on the default
constructor (REQ-9754, JLS 8.3.1.2, 16.9). Field initialization is
checked for every class: top-level, member, local, and anonymous
(REQ-9781), folding constant conditions with the constant evaluator just
as method bodies do.

One `vlie_hir_queries::JavaFieldInitLowering` context indexes the file's
declarations for every initialization path in the field-initialization
pass, including local and anonymous classes. Each path is lowered as a
flow body: blank `final` fields are declared first without values,
followed by the constructor's parameters in an inner scope so parameters
shadow fields while `this.x` always names the field. Field initializers
and initializer blocks execute in source order where the superclass
constructor returns (JLS 12.5): at an explicit `super(...)` after any
prologue statements, or before the body otherwise, lowered in the
fields' scope so constructor parameters and locals do not shadow them.
The same flow engine checks reads before assignment (`J21001`) and
duplicate assignments (`J21002`, or `J21003` across a loop back edge):

- A class with no declared constructor reports `J21004` at the field's
  declarator.
- A declared constructor that can complete normally with a field
  unassigned reports `J21001` at the constructor body's closing brace
  (paths ending in `throw` require no assignment).
- A record's fields are its components', blank and `final` (JLS 8.10.3),
  so a constructor the record declares is checked for each of them. A
  compact constructor assigns the ones its body leaves alone (JLS
  8.10.4.2), so its end reports only a field assigned on some paths.
- A plugin-added constructor carrying `assigns`
  (`FieldInit::PluginConstructor`, `REQ-1509`) is checked alongside
  source constructors: instance field initializers and instance
  initializer blocks run in source order, then each named field is
  assigned once, reporting unassigned blank `final` fields (`J21001`)
  and already-assigned fields (`J21002`) at the constructor's `origin`
  annotation (or its cause declaration when `origin` is omitted). The
  same flow body is constructed for a wholly synthetic nested class
  whose constructor carries `assigns`. Its blank final instance fields
  come from the augmented declaration tree, and their source sites come
  from the generated fields' recorded causes.
- Fields made `final` by a processor plugin (`modify(final = True)`,
  such as `@Value` and `@FieldDefaults(makeFinal = true)`) count as
  blank `final` fields in `field_init`, reporting `J21004` at the field
  declarator when no constructor exists and `J21001` at a constructor
  that leaves them unassigned.
- A constructor delegating via `this(...)` (first or after a prologue,
  JLS 8.8.7) runs no initializers and treats every blank `final` field
  as assigned at the `this(...)` call (JLS 16.9); a field the prologue
  may have assigned reports `J21002` at the `this(...)` invocation, any
  assignment after `this(...)` reports `J21002`, and the constructor's
  end is not checked.
- Reading an instance field in an early construction context (prologue
  or explicit constructor invocation arguments) is `J24002`
  (`SPC-1440`), not `J21001`.
- Blank `static final` fields are checked identically over the class's
  static initializers; one left unassigned reports `J21001` at its
  declarator.

### Effective finality

A local variable or parameter is effectively final exactly when JLS
4.12.4 makes it so: a declarator with an initializer is never assigned
again, and a declarator without an initializer is definitely unassigned
and not definitely assigned before each assignment to it, determined
from the possibly-assigned dataflow state rather than a per-binding
write count (REQ-9733).

In a record's compact constructor, the simple name of a component is a
parameter (JLS 8.10.4.2), not the component's `final` field. An
assignment to it makes that parameter not effectively final.

### J21001 VariableMightNotBeInitialized

Forward definite-assignment dataflow (assigned-variable bitsets with
intersection merge over predecessors, parameters and pattern bindings
seeded assigned) is solved to a fixed point over the per-function CFG
(including nested lambdas) and over class field-initialization bodies.
Any read of a local variable or blank `final` field whose bit is clear
in the in-state fires `J21001` (REQ-5000, REQ-9754), in unreachable code
too, as javac reports: code after a `return` starts with every variable
definitely assigned (JLS 16), so a read there fires only for a local
declared in that code, and a method reference `local::m` reads its
receiver (JLS 15.13.3). After a switch expression whose colon-form
groups miss a value of the selector, the path out of the last group
counts as dead too (SPC-0620). Also fires at a declared constructor's
closing brace, at a plugin-added constructor's `origin` annotation (or
cause declaration), or at a blank `static final` field's declarator when
normal completion leaves a blank `final` field—including one made
`final` by a processor plugin—unassigned (`REQ-1509`). Each constructor
return incorporates the effects of the `finally` blocks it leaves. A
return inside an inner `finally` still runs an enclosing `finally`, so a
blank `final` field assigned there is initialized on the resulting
return path (JLS 14.20.2, SPC-0620).

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.var.might.not.have.been.initialized`
- Message:
  `"Variable 'x' might not have been initialized. Ensure it is assigned on every path before it is read."`

### J21002 FinalVariableMightAlreadyBeAssigned

A `PossiblyAssigned` union analysis (union merge, with declarations
resetting their local) runs beside definite assignment. Unreachable code
starts with every variable definitely unassigned, so a blank `final`
declared there and assigned twice fires as javac reports, while a live
join reads only its live predecessors. At a write to a blank `final`
local or field, `final_write_violations` classifies the write as javac's
flow analysis does: if the variable is possibly assigned before the
write along forward edges on the first pass of every loop, it fires
`J21002` (REQ-5001)—covering sequential double assignments
(`x = 1; x = 2;`), loop-local `final`s assigned twice in one iteration,
constructor prologues assigning a field before `this(...)` or before an
initializer block, and plugin-added constructors
(`FieldInit::PluginConstructor`, `REQ-1509`) assigning a field an
initializer already assigned (reported at the constructor's `origin`
annotation or cause declaration). If it is possibly assigned only
through a loop back edge, `J21003` fires instead. A `break` or
`continue` in a `finally` uses that block’s enclosing targets, so an
assignment on the path into the copy does not flow back into a loop or
switch inside the protected region (SPC-0620).

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.var.might.already.be.assigned`
- Message:
  `"Variable 'x' might already have been assigned. A 'final' variable can be assigned only once."`

### J21003 FinalVariableAssignedInLoop

An assignment or increment inside a loop to a blank `final` local or
field that is not definitely unassigned before the write solely because
of a loop back edge fires `J21003` (REQ-5002, `SPC-0620`). Because a
declaration resets its variable, a loop-local `final` starts unassigned
on each iteration (firing only if assigned twice in one iteration), and
`while (true) { x = 1; break; }` is valid.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.var.might.be.assigned.in.loop`
- Message:
  `"Variable 'x' might be assigned more than once — its assignment is inside a loop. A 'final' variable can be assigned only once."`

### J21004 FinalFieldNotInitializedInDefaultConstructor

A class with no declared constructor receives a default constructor that
runs only instance field initializers and instance initializer blocks;
any blank `final` instance field (non-`static`, no `=` initializer,
including a field made `final` by a processor plugin) not definitely
assigned by those initializers fires `J21004` at its declarator
(REQ-5003, REQ-1509).

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.var.not.initialized.in.default.constructor`
- Message:
  `"Final field 'x' is not initialized by the default constructor. Add a field initializer, or declare a constructor that assigns it."`

### J21005 FinalParameterAssignment

A write (`CfgOp::Write`) to a `final` parameter (`is_mutable == false`,
seeded assigned in definite assignment) fires `J21005` (REQ-5004).

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.final.parameter.may.not.be.assigned`
- Message:
  `"Final parameter 'p' cannot be assigned. Remove 'final', or copy it into a local variable."`

A single-type `catch` parameter declared `final` fires `J21005` too, as
javac reports it. A multi-`catch` parameter is implicitly final and
fires `J21006`, declared `final` or not.

### J21006 AssignmentToFinal

Fires for assignments to `final` variables and fields that cannot be
assigned regardless of control flow (REQ-6027, REQ-6028).

For locals and parameters (`vlie-cfg-queries`), a `CfgOp::Write` to a
`final` local (`is_mutable == false`, including plugin-finalized locals
such as Lombok `val`) whose declaration supplied an initializer, to an
implicitly final multi-catch parameter (JLS 11.2.3, typed as the least
upper bound of its alternatives), or to a `final` pattern variable fires
`J21006`. Blank `final` locals are handled by flow analysis (`J21002`,
`J21003`). Single-type catch parameters and pattern variables without
explicit `final` are mutable (JEP 394, Java 16) and are never flagged
(REQ-5007).

For `final` fields (`vlie-inference-bodies`, `walk/final_fields.rs`),
assignments to a `final` field that the assigning body may not
initialize—in a method, to another class's field, through a receiver
other than simple name or `this.name`, to a `static` field from an
instance body or vice versa, to a component's field in a record's
compact constructor, or to any compile-time constant—fire `J21006`.
Assignments to blank `final` fields in their own class's constructors or
initializers are left to flow analysis.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`) and type
  inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.cant.assign.val.to.var`,
  `compiler.err.multicatch.parameter.may.not.be.assigned`
- Message:
  `"Cannot assign to final variable 'x'. Remove 'final', or assign only once at initialization."`

### J21007 NonEffectivelyFinalCapture

A reference inside a lambda body, local or anonymous class body
(including qualified anonymous class creations such as
`outer.new Nested {}`, REQ-5723), or switch guard to a local variable or
parameter declared outside it that is neither `final` nor effectively
final (per JLS 4.12.4) fires `J21007` once per captured binding
(REQ-5006, REQ-9748, JLS 6.3.2, 8.1.3, 15.27.2). Each nested body is
analyzed as a nested graph seeded with the enclosing state (`SPC-0620`);
bindings declared inside the nested body and fields shadowing outer
locals are not captures. An assignment inside a lambda or inner class to
an outer local fires at the assigned name and renders the local
non-effectively-final for every capture.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.cant.ref.non.effectively.final.var`
- Message:
  `"Local variable 'n' referenced from a lambda expression must be final or effectively final. Avoid reassigning it, or copy it into a final local."`
  (context is `a lambda expression`, `a guard`, or `an inner class`,
  matching javac's `compiler.misc.lambda`, `compiler.misc.guard`, and
  `compiler.misc.inner.cls`)

### J21008 GuardAssignsOuterVariable

A switch `case` guard may assign only variables it declares itself (such
as a pattern variable of its own `instanceof` or a local inside a lambda
in the guard): a simple assignment `=` in a guard to an outer local
variable or a field fires `J21008` at the assignment target (REQ-5394,
JLS 14.11.1). Compound assignments, `++`, and `--` also read the
variable and are reported first by `J21007`, matching javac. Because
javac checks this rule in flow analysis, `J21008` carries `stage = Flow`
and is dropped when the body has an attribution `Error`.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`,
  `stage = Flow`)
- javac ref: `compiler.err.cannot.assign.not.declared.guard`
- Message:
  `"This guard assigns '{0}', which it doesn't declare. A guard may assign only its own variables; move the assignment into the case body."`

### J21009 TryResourceAssignment

An assignment, compound assignment, increment, or decrement targeting a
resource variable declared in a try-with-resources header fires `J21009`
at the target in place of `J21006` (REQ-5395, JLS 14.20.3). Type
inference emits `J21009`, and flow analysis excludes try-with-resources
resource declarations from its single-assignment checks.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.try.resource.may.not.be.assigned`
- Message:
  `"Resource '{0}' of a try-with-resources statement is implicitly final and can't be assigned. Declare another variable for the new value."`

### J21010 TryResourceNotEffectivelyFinal

A try-with-resources resource naming an existing variable (Java 9+)
fires `J21010` at the resource when that variable is a local that is
neither `final` nor effectively final, or a field that is not `final`
(REQ-5396, JLS 14.20.3). A field access is reported at its `.`. Flow
analysis locates such resources via the expression statement lowering
preserves with a pointer to the resource.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref:
  `compiler.err.try.with.resources.expr.effectively.final.var`
- Message:
  `"Variable '{0}' is used as a try-with-resources resource, so it must be final or effectively final. Stop reassigning it, or declare the resource in the 'try'."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                     | What the fixture shows                                                                                                                                                                                                                 |
| -------- | ------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J21001` | `assigned-on-one-branch`                                      | a local assigned only inside an `if` with no `else` is read after it                                                                                                                                                                   |
| `J21001` | `outer-instance-of-super-call`                                | `outer.super()` and `outer.<String>super("x")` read a local `outer` that isn't definitely assigned as the outer instance                                                                                                               |
| `J21001` | `never-assigned`                                              | a local with no initializer and no assignment is read                                                                                                                                                                                  |
| `J21001` | `increment-reads-unassigned`                                  | `x++` reads a local that was never assigned                                                                                                                                                                                            |
| `J21001` | `assigned-when-condition-true`                                | near miss: a local assigned in the right operand of `&&` is read where the condition held                                                                                                                                              |
| `J21001` | `assigned-under-constant-condition`                           | near miss: a local assigned under `if (true)`, the `else` of `if (DEBUG)` and of `if (false && c)` is read                                                                                                                             |
| `J21001` | `assigned-past-constant-branch-of-conditional`                | near miss: `if (b ? false : (x = 1) > 0)` reads `x` in its body, as `false` is vacuously assigned when true (JLS 16.1.1, 16.1.5) though the whole condition isn't constant                                                             |
| `J21001` | `read-in-catch-after-try`                                     | a local assigned only in a `try` with no call is read in its `catch`                                                                                                                                                                   |
| `J21001` | `read-in-finally-after-try`                                   | a local assigned only in a `try` with no call is read in its `finally`                                                                                                                                                                 |
| `J21001` | `try-handler-states`                                          | near miss: a local assigned in the `try` and the `catch` is read after them, one assigned before the `try` is read in its handlers, and a blank `final` is assigned in the `finally` of a `try` that returns                           |
| `J21001` | `field-unassigned-at-constructor-end`                         | a constructor assigns a blank `final` field on one branch only, beside a `this(...)` constructor and one assigning `this.x`                                                                                                            |
| `J21001` | `field-read-before-assignment`                                | a constructor reads a blank `final` field before assigning it                                                                                                                                                                          |
| `J21001` | `static-field-unassigned`                                     | the static initializers leave a blank `static final` field unassigned                                                                                                                                                                  |
| `J21001` | `field-initialization-paths`                                  | near miss: an initializer block assigns the field, a parameter shadows it, a constructor delegates or always throws, a static block assigns, and a return follows an assignment                                                        |
| `J21001` | `field-assigned-by-this-call-after-prologue`                  | near miss: a constructor runs a prologue before `this()`, whose constructor assigns the blank `final` field, and another assigns it after a prologue and `super()`                                                                     |
| `J21001` | `field-assigned-by-this-call-after-prologue-below-release-25` | near miss: the same prologue before `this()` at release 21 is only `J27014`'s report                                                                                                                                                   |
| `J21001` | `lambda-reads-unassigned-outer-local`                         | a lambda reads an enclosing local not yet assigned where the lambda appears                                                                                                                                                            |
| `J21001` | `lambda-reads-own-unassigned-local`                           | a lambda body reads a local it declares without assigning                                                                                                                                                                              |
| `J21001` | `nested-lambda-reads-unassigned-local`                        | a lambda inside a lambda reads an outer local that is never assigned                                                                                                                                                                   |
| `J21001` | `lambda-states`                                               | near miss: a lambda assigns its own local and its parameter, reads a local assigned before it, and an anonymous class's field shadows a reassigned local                                                                               |
| `J21001` | `inner-class-reads-unassigned-local`                          | an anonymous class's method reads a local not assigned where the class is created                                                                                                                                                      |
| `J21001` | `member-class-local-read-unassigned`                          | an inner class's method reads a local it never assigned                                                                                                                                                                                |
| `J21001` | `member-class-field-unassigned-at-constructor-end`            | a static nested class's constructor assigns its blank `final` field on one branch only                                                                                                                                                 |
| `J21001` | `field-named-before-switch-block-local`                       | near miss: a `case` group reads a field before a later statement, or a later group's statement, declares a local of its name, whose scope starts at its declaration                                                                    |
| `J21001` | `declared-after-switch-block-local`                           | near miss: a local declared after a `switch` whose block declares one of the same name, and one assigned on both branches of an `if`                                                                                                   |
| `J21001` | `declared-in-fallthrough-group`                               | near miss: a local declared in a `case` group an earlier group falls into is read in that group                                                                                                                                        |
| `J21001` | `switch-local-read-under-constant-false`                      | inside `if (false)`, a `case` reads a local an earlier `case` declares and breaks out of, because every local of a switch block starts unassigned on each entry (JLS 16.2.9)                                                           |
| `J21001` | `pattern-names-reused-in-else-if-chain`                       | near miss: every branch of an `else if` chain binds `ea` and `aa` and reads its own (JLS 6.3.2.2)                                                                                                                                      |
| `J21001` | `read-in-unreachable-code`                                    | after a `return`, a local the dead code declares is read before it is assigned there, beside the `J20001` the `return` causes                                                                                                          |
| `J21001` | `outer-local-read-in-unreachable-code`                        | near miss: after a `return`, a local declared before it and never assigned is read, vacuously assigned there (JLS 16)                                                                                                                  |
| `J21001` | `method-reference-receiver-unassigned`                        | `target::hashCode` names a local never assigned as its receiver                                                                                                                                                                        |
| `J21001` | `read-after-switch-expression-that-completes`                 | a local is read after a switch expression whose last arm ends without a value: groups that cover the selector and a rule keep the state at their end, groups that miss a value leave the local assigned (JLS 16)                       |
| `J21002` | `assigned-after-conditional-assignment`                       | a blank `final` assigned on one branch is assigned again after the branch                                                                                                                                                              |
| `J21002` | `assigned-in-try-and-catch`                                   | a blank `final` assigned in a `try` with no call is assigned again in its `catch`                                                                                                                                                      |
| `J21002` | `assigned-twice-in-unreachable-code`                          | after a `return`, a blank `final` the dead code declares is assigned twice there                                                                                                                                                       |
| `J21002` | `assigned-twice-in-sequence`                                  | a blank `final` is assigned and then assigned again on the same path                                                                                                                                                                   |
| `J21002` | `loop-local-assigned-twice`                                   | a `final` declared in a loop body is assigned twice in one iteration                                                                                                                                                                   |
| `J21002` | `switch-local-assigned-after-fallthrough-in-loop`             | in a `switch` in a loop, a `case` assigns a blank `final` local an earlier `case` declares, assigns and falls into it from                                                                                                             |
| `J21002` | `assigned-after-switch-expression-that-completes`             | the last arm of a switch expression assigns a blank `final` and ends without a value, and the local is assigned again after the switch, unless the groups miss a value                                                                 |
| `J21002` | `possibly-assigned-before-loop`                               | a blank `final` assigned on one branch before a loop is assigned in the loop                                                                                                                                                           |
| `J21002` | `field-assigned-after-this-call`                              | a constructor that starts with `this(...)` assigns a blank `final` field                                                                                                                                                               |
| `J21002` | `field-assigned-twice`                                        | a constructor assigns a blank `final` field and then `this.q` again                                                                                                                                                                    |
| `J21002` | `field-assigned-in-prologue-before-this-call`                 | a prologue assigns a blank `final` field, on every path or on one, before `this()`, reported at the invocation                                                                                                                         |
| `J21002` | `field-assigned-after-prologue-and-this-call`                 | a constructor runs a prologue and `this()`, then assigns a blank `final` field                                                                                                                                                         |
| `J21002` | `lombok-val-loop-variable-is-final`                           | an enhanced `for` variable declared `val` is assigned in the loop body (REQ-1496)                                                                                                                                                      |
| `J21002` | `initializer-assigns-field-assigned-in-prologue`              | a prologue assigns a blank `final` field before `super()`, and an initializer block assigns it again                                                                                                                                   |
| `J21002` | `blank-final-assigned-in-lambda`                              | a lambda assigns an enclosing blank `final` local                                                                                                                                                                                      |
| `J21002` | `assigned-on-each-constant-branch`                            | near miss: a blank `final` assigned on both branches of `if (true)`                                                                                                                                                                    |
| `J21002` | `assigned-once-per-branch`                                    | near miss: a blank `final` assigned once on each branch of an `if`/`else`                                                                                                                                                              |
| `J21003` | `assigned-in-for-loop`                                        | a blank `final` declared before a `for` loop is assigned in its body                                                                                                                                                                   |
| `J21003` | `assigned-in-while-loop`                                      | a blank `final` declared before a `while` loop is assigned in its body                                                                                                                                                                 |
| `J21003` | `assigned-in-do-loop`                                         | a blank `final` declared before a `do` loop is assigned in its body                                                                                                                                                                    |
| `J21003` | `assigned-under-condition-in-loop`                            | a blank `final` declared before a `for` loop is assigned under an `if` in its body                                                                                                                                                     |
| `J21003` | `assigned-in-loop-in-switch-expression-that-completes`        | the last group of a switch expression in a `while` body assigns a blank `final` and ends without a value, unless the groups miss a value                                                                                               |
| `J21003` | `declaration-resets-each-iteration`                           | near miss: a `final` assigned before a `break`, loop-local locals assigned once and captured, a for-each variable captured, and a local assigned on both branches captured                                                             |
| `J21003` | `loop-local-final`                                            | near miss: a `final` declared inside the loop body is initialized once per iteration                                                                                                                                                   |
| `J21004` | `blank-final-field`                                           | a class with no constructor and no initializer declares a blank `final` instance field                                                                                                                                                 |
| `J21004` | `initializer-block-assigns-on-one-path`                       | a class with no constructor assigns a blank `final` field in an initializer block on one path                                                                                                                                          |
| `J21004` | `constructor-assigns-field`                                   | near miss: a declared constructor assigns the blank `final` field                                                                                                                                                                      |
| `J21004` | `constant-loop-condition`                                     | near miss: initializer blocks assign blank `final` fields inside `while (1 > 0)` and `while (ON)` before `break`, the conditions folding as constants (JLS 15.29, 16.2.10)                                                             |
| `J21004` | `local-class-field`                                           | a local class's blank `final` field that nothing assigns                                                                                                                                                                               |
| `J21004` | `anonymous-class-field`                                       | an anonymous class's blank `final` field that nothing assigns                                                                                                                                                                          |
| `J21004` | `local-and-anonymous-class-fields-assigned`                   | near miss: a local class's constructor and an anonymous class's initializer block assign their blank `final` fields                                                                                                                    |
| `J21004` | `lombok-constructor-replaces-the-default-one`                 | near miss: a class and a nested class with blank `final` fields get their only constructors from `@RequiredArgsConstructor` and `@AllArgsConstructor` (REQ-1491)                                                                       |
| `J21004` | `lombok-field-defaults-final-field-unassigned`                | a class with no constructor declares a field `@FieldDefaults(makeFinal = true)` makes a blank `final`                                                                                                                                  |
| `J21004` | `switch-local-class`                                          | a blank `final` field in a local class declared inside a `switch` group that nothing assigns                                                                                                                                           |
| `J21004` | `nested-local-class`                                          | a blank `final` field in a member class nested inside a local class that nothing assigns                                                                                                                                               |
| `J21004` | `nested-anonymous-class`                                      | a blank `final` field in a member class nested inside an anonymous class that nothing assigns                                                                                                                                          |
| `J21004` | `enum-constant-body`                                          | a blank `final` field in an enum constant body that nothing assigns                                                                                                                                                                    |
| `J21001` | `lombok-no-args-constructor-leaves-final-unassigned`          | `@NoArgsConstructor` without `force` on a class with blank `final` fields, one made final by `@Value`, reported once at the annotation (REQ-1509)                                                                                      |
| `J21001` | `lombok-constructor-assigns-its-fields`                       | near miss: `@NoArgsConstructor(force = true)`, `@RequiredArgsConstructor`, `@AllArgsConstructor` and a no-argument constructor after an initializer block that assigns the field (REQ-1509)                                            |
| `J21002` | `lombok-constructor-assigns-a-field-an-initializer-assigned`  | an initializer block assigns a blank `final` field that `@AllArgsConstructor`'s constructor assigns again, reported at the annotation (REQ-1509)                                                                                       |
| `J21001` | `local-class-constructor-leaves-field`                        | a local class's constructor assigns its blank `final` field on one branch only, reported at the constructor's closing brace                                                                                                            |
| `J21001` | `constructor-leaves-second-field`                             | the second top-level class's constructor leaves one variable of a multi-name blank `final` field declaration unassigned (REQ-9754)                                                                                                     |
| `J21001` | `record-component-left-unassigned`                            | a record's canonical, non-canonical and compact constructors and a local record's leave a component's field unassigned, and a compact one reads one                                                                                    |
| `J21001` | `record-component-assigned`                                   | near miss: a canonical constructor assigns every component, another delegates, and a compact one reassigns its parameter                                                                                                               |
| `J21001` | `blank-field-in-class-with-attribution-error`                 | near miss for `J21001`: a never-assigned blank `static final` field in a class one of whose methods has a case label error                                                                                                             |
| `J21001` | `boolean-ternary-definite-assignment`                         | near miss: an `if` whose condition is a `boolean` conditional that assigns `ns` in both arms returns `ns`, because it is definitely assigned when the condition is true (JLS 16.1.5)                                                   |
| `J21001` | `pattern-after-exhaustive-switch-in-field-init`               | near miss: in a constructor, an enhanced switch over a sealed interface introduces a pattern variable shadowing a blank `final` field of the same name and assigns another blank `final` field on every arm (JLS 6.3.2, 14.11.2, 16.9) |
| `J21005` | `assign-final-parameter`                                      | a `final` parameter is assigned                                                                                                                                                                                                        |
| `J21005` | `assign-final-catch-parameter`                                | a single-type `catch` parameter declared `final` is assigned                                                                                                                                                                           |
| `J21005` | `increment-final-parameter`                                   | a `final` parameter is incremented                                                                                                                                                                                                     |
| `J21005` | `assign-final-lambda-parameter`                               | typed and `var` `final` lambda parameters are assigned or incremented                                                                                                                                                                  |
| `J21005` | `mutable-lambda-parameter`                                    | near miss: mutable typed, `var`, and untyped lambda parameters are assigned and incremented                                                                                                                                            |
| `J21006` | `assign-initialized-final`                                    | a `final` local with an initializer is assigned                                                                                                                                                                                        |
| `J21006` | `initialized-final-assigned-in-lambda`                        | a lambda assigns an enclosing `final` local that has an initializer                                                                                                                                                                    |
| `J21006` | `blank-final-assigned-once`                                   | near miss: a blank `final` local is assigned exactly once                                                                                                                                                                              |
| `J21006` | `single-catch-parameter`                                      | near miss: a single-type catch parameter is assigned                                                                                                                                                                                   |
| `J21006` | `pattern-variable-without-final`                              | near miss: a pattern variable without `final` is assigned                                                                                                                                                                              |
| `J21007` | `reassigned-after-capture`                                    | a lambda reads a local the method assigns again after the lambda                                                                                                                                                                       |
| `J21007` | `parameter-reassigned-before-capture`                         | a lambda reads a parameter the method assigns before the lambda                                                                                                                                                                        |
| `J21007` | `compact-constructor-parameter-reassigned-before-capture`     | a lambda and an anonymous class in a record's compact constructor, and a lambda in a local record's, read a component's parameter the constructor assigns                                                                              |
| `J21007` | `assigned-where-possibly-assigned`                            | a lambda reads a local assigned on one branch and then again after it                                                                                                                                                                  |
| `J21007` | `assigned-in-loop`                                            | a lambda in a loop body reads a local declared before the loop and assigned in it                                                                                                                                                      |
| `J21007` | `lambda-assigns-outer-local`                                  | a lambda assigns an enclosing local                                                                                                                                                                                                    |
| `J21007` | `inner-class-reads-reassigned-local`                          | an anonymous class's method reads a local the creating method assigns twice                                                                                                                                                            |
| `J21007` | `inner-class-assigns-outer-local`                             | an anonymous class's method assigns a local of the creating method                                                                                                                                                                     |
| `J21007` | `inner-class-captures`                                        | near miss: an anonymous class reads effectively final locals, and its own field, an inherited field and its own local shadow or replace reassigned ones                                                                                |
| `J21007` | `local-class-reads-reassigned-local`                          | a local class's method reads a local the declaring method assigns twice                                                                                                                                                                |
| `J21007` | `local-class-captures`                                        | near miss: a local class reads an effectively final local, its own field shadows a reassigned one, and its methods call each other                                                                                                     |
| `J21007` | `guard-reads-reassigned-local`                                | a switch guard reads a local the method assigns twice                                                                                                                                                                                  |
| `J21007` | `initialized-local-never-reassigned`                          | near miss: a lambda reads a local with an initializer that is never assigned again                                                                                                                                                     |
| `J21007` | `blank-local-assigned-once`                                   | near miss: a lambda reads a local with no initializer that is assigned exactly once                                                                                                                                                    |
| `J21007` | `qualified-anonymous-class-assigns-outer-local`               | a method of `outer.new Nested() {}` assigns a local of the creating method that `Nested` doesn't shadow (REQ-5723)                                                                                                                     |
| `J21007` | `qualified-anonymous-class-inherited-field`                   | near miss: methods of `new Generic<Integer>().new Nested() {}`, of a creation qualified twice and of `outer.new Nested() {}` assign fields the member class declares, named like locals of the creating method (REQ-5723)              |
| `J21007` | `field-named-as-out-of-scope-pattern`                         | near miss: after an `if` that introduces nothing, a lambda reads and the method assigns a field named like the `if`'s pattern variable (JLS 6.3.2.2)                                                                                   |
| `J21007` | `pattern-after-exhaustive-switch-reassigned`                  | after an `if` whose abrupt branch ends in an enhanced switch over a sealed interface, a lambda reads the introduced pattern variable that the method reassigns (shadowing a field of the same name, JLS 4.12.4, 6.3.2, 14.11.2)        |
| `J21007` | `switch-local-in-loop-effectively-final`                      | near miss: a lambda captures a local that one case of a `switch` in a loop declares with an initializer, and a later case assigns it where it is definitely unassigned, which javac accepts                                            |
| `J21007` | `switch-local-assigned-in-unreached-case`                     | near miss: a lambda captures a local one `case` declares with an initializer and breaks out of, and a later `case` assigns once before the lambda, where it is definitely unassigned                                                   |
| `J21007` | `switch-local-assigned-after-fallthrough`                     | a lambda captures a local one `case` declares with an initializer and falls into a later `case` that assigns it again                                                                                                                  |
| `J21006` | `final-pattern-variable-assigned`                             | a `final` pattern variable, top level, annotated in a record pattern and in a case label, is assigned                                                                                                                                  |
| `J21006` | `final-field-assigned-in-method`                              | a method assigns an initialized `final` field by its simple name and a blank one as `this.blank`                                                                                                                                       |
| `J21006` | `constant-field-assigned-in-constructor`                      | a constructor assigns a `static final` constant                                                                                                                                                                                        |
| `J21006` | `component-field-assigned-in-compact-constructor`             | a record's compact constructor assigns `this.value`                                                                                                                                                                                    |
| `J21006` | `blank-final-field-in-constructor`                            | near miss: a constructor assigns blank `final` fields by simple name and as `this.b`, and a static initializer a blank `static final` one                                                                                              |
| `J21006` | `multi-catch-parameter-assigned`                              | a `final` multi-catch parameter is assigned a value of the alternatives' least upper bound                                                                                                                                             |
| `J21006` | `lombok-field-defaults-make-a-field-final`                    | a method assigns a field `@FieldDefaults(makeFinal = true)` makes final, and a `@NonFinal` one it leaves alone (REQ-1470)                                                                                                              |
| `J21006` | `lombok-val-is-final`                                         | a `val` local is assigned after its declaration, and an `int` one beside it is not reported (REQ-1496)                                                                                                                                 |
| `J21008` | `guard-assigns-outer-local`                                   | a guard assigns a local declared before the switch                                                                                                                                                                                     |
| `J21008` | `guard-assigns-field`                                         | a guard assigns a field                                                                                                                                                                                                                |
| `J21008` | `guard-assigns-own-lambda-local`                              | near miss: a lambda in a guard assigns its own local                                                                                                                                                                                   |
| `J21009` | `resource-assigned-in-body`                                   | a try-with-resources body assigns its resource                                                                                                                                                                                         |
| `J21010` | `reassigned-resource-variable`                                | `try (ac)` names a local the body reassigns                                                                                                                                                                                            |
| `J21010` | `compact-constructor-parameter-reassigned`                    | `try (resource)` in a record's compact constructor names the component's parameter, which the constructor assigns                                                                                                                      |
| `J21010` | `effectively-final-resource-variable`                         | near miss: `try (ac)` names a local nothing reassigns                                                                                                                                                                                  |
| `J21010` | `field-resource`                                              | `try (field)`, `try (this.field)` and `try (other.field)` name a field that is not `final`                                                                                                                                             |
| `J21010` | `final-field-resource`                                        | near miss: the field is `final`, an interface constant, or a record component                                                                                                                                                          |
| `J21010` | `binary-field-resource`                                       | the field comes from a class file and is not `final` (`FilterOutputStream.out`)                                                                                                                                                        |
| `J21010` | `binary-final-field-resource`                                 | near miss: the field comes from a class file and is `final` (`System.out`)                                                                                                                                                             |
| `J21010` | `unresolved-resource`                                         | unknown: the resource names no known variable or field, so only the name is reported (`J06004`, `J06006`)                                                                                                                              |
| `J21010` | `after-the-report`                                            | recovery: a type error in the body of the same `try` is still reported                                                                                                                                                                 |

## Failure paths

| Code     | Recovery                                                                                           |
| -------- | -------------------------------------------------------------------------------------------------- |
| `J21001` | continue with the variable typed normally; on an unknown or error branch the bit is treated as set |
| `J21002` | allow the write logically and keep the binding                                                     |
| `J21003` | continue analyzing the loop body                                                                   |
| `J21004` | treat the field as `TypeKind::Error`-initialized for flow                                          |
| `J21005` | keep the binding; `quickfix` code action drops `final` or introduces a local copy                  |
| `J21006` | keep the binding and mark the write node erroneous                                                 |
| `J21007` | allow the capture for resolution and hover                                                         |
| `J21008` | keep the guard expression typed and continue analyzing the switch arm                              |
| `J21009` | keep the resource binding and continue analyzing the `try` body                                    |
| `J21010` | keep the resource reference and continue analyzing the `try` body                                  |
