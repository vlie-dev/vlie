---
id: SPC-1929
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-3427,
    REQ-6596,
    REQ-6597,
    REQ-6598,
    REQ-6599,
    REQ-7100,
    REQ-7101,
    REQ-9721,
  ]
---

# Kotlin unused and redundant code warning diagnostics (theme 29)

## Status

| Field             | Value                                                                                                                                                                                                                                                                            |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `29` (`unused-and-redundant-code-warnings`), `ThemeKind::CompilerRule`                                                                                                                                                                                                           |
| Implemented codes | `6` (`0 Error`, `6 Warning`: `K29001` `KUnusedVariable`, `K29002` `KVariableNeverRead`, `K29003` `KAssignedValueIsNeverRead`, `K29004` `KVariableInitializerIsRedundant`, `K29005` `KRedundantReturnUnitType`, `K29006` `KRedundantSetterParameterType`; `33` theme-29 fixtures) |
| Emitting crates   | `vlie-cfg-model` (`liveness.rs`), `vlie-cfg-queries` (`unused_locals.rs`), `vlie-analysis-annotations-java` (`redundant.rs`)                                                                                                                                                                     |

## Scope

Theme `29` holds the Kotlin compiler-parity warnings about locals whose
values nothing reads and about declarations that write a type the
language already gives them, numbered `K29NNN`, each mirroring a kotlinc
warning that kotlinc reports only under `-Wextra`. The Java codes of the
same theme are in `SPC-1829`, and Java's unread-local and dead-store
advice is in theme `50` (`SPC-1850`). The whole-catalog contract is
`SPC-1500`.

## Boundary

- A user turns each code on, off or to another level under
  `[lint.rules]` in `.vlie.toml` (`SPC-0770`); naming a default-off code
  there with a level turns it on (`SPC-0250`). Setting
  `unused-and-redundant-code-warnings` to `"off"` under
  `[lint.categories]` turns off every code of the theme that
  `[lint.rules]` gives no level, while a category level alone turns no
  code on, and a code turned on keeps its own level.
- Every code in the theme is off by default, because kotlinc reports
  none of them without `-Wextra` (`REQ-9721`). A file whose module's
  synced kotlinc arguments (`kotlin_compiler_args`, from Gradle's
  `freeCompilerArgs` and Maven's Kotlin plugin configuration) carry
  `-Wextra` runs all six codes at their default `Warning` level with no
  `.vlie.toml` entry, as javac's `-Xlint:<category>` turns on a
  default-off javac warning; a module without `-Wextra`, or one whose
  arguments also carry `-nowarn`, which silences every kotlinc warning,
  leaves them off. A `[lint.rules]` entry still decides a code's level,
  and `"off"` turns it off, whatever the build passes.
- A gold fixture turns the codes on with `//! options: -Wextra`, as a
  module's build does (`SPC-0790`).
- `@Suppress("REDUNDANT_RETURN_UNIT_TYPE")` and
  `@Suppress("REDUNDANT_SETTER_PARAMETER_TYPE")` suppress `K29005` and
  `K29006` the same way.
- `@Suppress("UNUSED_VARIABLE")` suppresses `K29001` within the
  annotated declaration. Sibling declarations remain eligible.
  `@file:Suppress("UNUSED_VARIABLE")` covers every declaration in the
  file (`REQ-3427`, `SPC-0240`).

## Behaviour

### Kind

Compiler rule (`ThemeKind::CompilerRule`). Each code names its kotlinc
counterpart (`Counterpart::Kotlinc`), is a configurable `Warning`
(`LevelRule::Fixed(Severity::Warning)`) off by default
(`default = off`), and is tagged `DiagnosticTag::Unnecessary` so editors
fade the marked code.

### Liveness and candidates

`flow_diagnostics` runs the backward liveness analysis over a body's CFG
(`vlie_cfg_queries::liveness`, `SPC-0620`) only when at least one theme-29 code
is enabled for the file and the body parses cleanly, and records one
check execution per enabled code (`REQ-3915`). A local is a candidate
when all of these hold:

- A `Stmt::Let` binding a plain name, from a `KT_PROPERTY_DECL` or a
  `KT_DESTRUCTURING_COMPONENT`, without a property delegate, declares it
  in a block reachable from the body's entry or the entry of a lambda
  reachable from it. A destructuring component is a candidate in a `for`
  loop's header as in a declaration. A `for` loop's single variable, a
  catch parameter, a parameter and a local function are never
  candidates.
- Its name isn't `_`.
- A name in an object literal, a local class body or a local function
  parameter default, as an identifier or a string template reference,
  can refer to a captured local. Flow excludes those names using
  `BodySourceMap::unlowered_capture_names` because the graph omits those
  expressions.

A call without a receiver whose name resolves to a local in scope, `f()`
for a local `f`, reads that local, because it calls the local's
`invoke`. A call before the local's declaration, or one no local of its
name is in scope for, calls a function and reads nothing. A `for` loop's
iterator is a synthetic binding no name resolves to, so a source local
named `` `$iter` `` is a local like any other.

A read anywhere counts, in unreachable code and in lambdas too. A local
that a read in unreachable code, or a read or write in a lambda, touches
is never reported by `K29003` or `K29004` as read, because such an
access may see any of its values; a local no expression reads reports
each reachable assignment, a lambda's included, with `K29003`, as
kotlinc does.

A compound assignment `x op= e` writes `x` when inference selects the
value operator (`plus` for `+=`, and so on) for it, and only reads `x`
when it selects the assignment operator (`plusAssign`), which mutates
the receiver. Inference selects the assignment operator when it alone
applies to the operand, or when both apply and the value operator's
result isn't assignable to `x`; the value operator when it alone applies
and its result is assignable. Members and extension functions both
count. When inference records no selection, a `var` is written and a
`val` isn't.

### K29001 UnusedVariable

- **Rule** (`REQ-6596`): A candidate that is neither read nor assigned
  after its declaration fires on its name.
- **Counterpart**: kotlinc `UNUSED_VARIABLE`.
- **Message**: `"Variable '{0}' is never used. Remove it."`

### K29002 VariableNeverRead

- **Rule** (`REQ-6597`): A candidate that is never read but assigned
  after its declaration fires on its name, and each reachable assignment
  of it reports `K29003` when that code is enabled. Its initializer
  reports nothing.
- **Counterpart**: kotlinc `VARIABLE_NEVER_READ`.
- **Message**:
  `"Variable '{0}' is assigned but never read. Remove it and its assignments."`

### K29003 AssignedValueIsNeverRead

- **Rule** (`REQ-6598`): A reachable assignment, compound assignment or
  increment of a candidate some expression reads fires when the local is
  dead right after it in every reachable copy of its block, so every
  path overwrites the value or leaves the local's scope before reading
  it. A write in a block with an exception handler kills only the values
  that handler doesn't read, so a value a `catch` or `finally` may read
  after a later operation throws stays live, while one only the normal
  path could read is overwritten as anywhere else.
- **Counterpart**: kotlinc `ASSIGNED_VALUE_IS_NEVER_READ`.
- **Range**: The assigned local.
- **Message**:
  `"The value assigned to '{0}' here is never read. Remove the assignment."`

### K29004 VariableInitializerIsRedundant

- **Rule** (`REQ-6599`): The initializer of a candidate some expression
  reads fires under the same rule as `K29003`.
- **Counterpart**: kotlinc `VARIABLE_INITIALIZER_IS_REDUNDANT`.
- **Range**: The initializer expression.
- **Message**:
  `"The initializer of '{0}' is never read: '{0}' is assigned again before any read. Remove the initializer."`

### K29005 RedundantReturnUnitType

- **Rule** (`REQ-7100`): A named `KT_FUN_DECL` whose written return type
  expands to `kotlin.Unit` fires on that type unless the function has an
  expression body (`= expr`), the written type carries an annotation, or
  a type parameter of that name is in lexical scope (also through a
  definitely-non-null wrapper such as `Unit & Any`). A bodiless member
  (an interface or abstract function) fires too, as kotlinc reports it,
  and so do a parenthesized type and a package-qualified `kotlin.Unit`.
  The expansion (`vlie_def::expand_kotlin_type`) resolves the name in
  its scope: the enclosing classes outward (a nested class or alias of
  that name wins over an outer one), the file's declarations, explicit
  imports (renamed ones included), the package's other files, star
  imports, and last the default imports. It follows typealiases of
  source and classpath, with or without type parameters (whose arguments
  are substituted), through other aliases and through an annotated or
  parenthesized target. A nullable type or alias target, and a name that
  resolves to no declaration, are not `Unit`. The semantic analysis runs
  the check only when the code is enabled for the file.
- **Counterpart**: kotlinc `REDUNDANT_RETURN_UNIT_TYPE`.
- **Range**: The written return type.
- **Message**: `"Redundant return 'Unit' type. Remove ': Unit'."`

A block-body function whose return type expands to `Unit` or `Nothing`
through the same expansion reports no `K20001`, because falling off its
end is no missing `return`; a nullable alias target or a nested class
that shadows the alias keeps the `K20001` report (`SPC-1710`).

### K29006 RedundantSetterParameterType

- **Rule** (`REQ-7101`): A `KT_SETTER` whose parameter writes a type
  fires on that type, whether the property writes its own type or infers
  it, because the setter parameter's type is the property's. A parameter
  with no type and an accessor with no parameter list report nothing.
- **Counterpart**: kotlinc `REDUNDANT_SETTER_PARAMETER_TYPE`.
- **Range**: The written parameter type.
- **Message**:
  `"Redundant setter parameter type. Remove the type of '{0}'."`

### Conditions

The table lists the implemented rule conditions and their fixture
targets (`REQ-3435`, `REQ-9433`). A dash records why a kind is
inapplicable. The warnings in the compiler-verdict fixtures match
kotlinc `-Wextra` except for Vlie's documented recovery and source
suppression rules: a body with a syntax error reports no theme-29
warnings, and Detekt suppression names also silence their matching Vlie
warning. Generated files use their configured lint policy.

| Code     | Condition                        | Kind         | What the fixture shows                                                                                                                                                                                                                                                                 |
| -------- | -------------------------------- | ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K29001` | -                                | `binary`     | The candidate local or written setter parameter is necessarily declared in source.                                                                                                                                                                                                     |
| `K29001` | -                                | `gate`       | The warning has no language-level gate; compiler warning options determine whether it runs.                                                                                                                                                                                            |
| `K29001` | -                                | `unknown`    | The rule examines a source binding and its recorded reads or writes, or the written setter syntax.                                                                                                                                                                                     |
| `K29001` | `call-before-declaration`        | `fires`      | A local initialized by a call to the function its name shadows from the next statement on, and nothing reads after.                                                                                                                                                                    |
| `K29001` | `captured-or-ignored`            | `near-miss`  | near miss: locals a lambda reads or writes, an object literal captures, a call invokes, `_`, a catch parameter, a for-loop variable and a local function                                                                                                                               |
| `K29001` | `destructuring-component-unused` | `fires`      | one component of `val (first, second) = pair`, and one of `for ((key, weight) in pairs)`, that nothing reads                                                                                                                                                                           |
| `K29001` | `file-suppression`               | `suppressed` | A file annotation suppresses `UNUSED_VARIABLE` in two different functions.                                                                                                                                                                                                             |
| `K29001` | `generated-source`               | `configured` | Generated source preserves errors while dropping lints.                                                                                                                                                                                                                                |
| `K29001` | `local-function-default`         | `near-miss`  | A local used only in a local function parameter default, as a name or a string template reference, counts as a possible capture.                                                                                                                                                       |
| `K29001` | `needs-extra`                    | `configured` | Without -Wextra unused locals and dead stores are silent.                                                                                                                                                                                                                              |
| `K29001` | `on-by-path-override`            | `configured` | The rule setting of a `[[lint.overrides]]` entry turns the code on, over the entry's group setting.                                                                                                                                                                                    |
| `K29001` | `never-used`                     | `fires`      | a `val` with an initializer, a `var` with none, a lambda's own local, and a local a nested lambda's local of its name shadows                                                                                                                                                          |
| `K29001` | `read-by-loop-or-nested-code`    | `near-miss`  | near miss: locals read by a `do`-`while` condition, after a `for` loop, by a `while` condition, a local function, an anonymous function, a callable reference, a string template, a `when` subject's branches, an indexed assignment, a `finally` and a backticked `` `$iter` `` local |
| `K29001` | `recovery-in-body`               | `recovery`   | A syntax error in one function silences that function alone. A sibling function reports.                                                                                                                                                                                               |
| `K29001` | `source-iterator-name`           | `near-miss`  | A backticked source iterator name is a real local and is read normally.                                                                                                                                                                                                                |
| `K29001` | `suppressed-by-detekt`           | `suppressed` | `@Suppress` with `UnusedVariable`, `unused`, `detekt:UnusedVariable`, `detekt.UnusedVariable`, and `detekt:style:UnusedVariable` silences `K29001` while leaving unrelated `K32001` and invented rulesets (`detekt:invented:UnusedVariable`) visible                                   |
| `K29001` | `unicode-name-range`             | `fires`      | The name of a local after a supplementary character, and a non-ASCII name, each mark their name's range.                                                                                                                                                                               |
| `K29001` | `unsuppressed-sibling`           | `suppressed` | A declaration suppression leaves the sibling diagnostic visible.                                                                                                                                                                                                                       |
| `K29001` | `when-condition-read`            | `near-miss`  | A subject comparison, a range membership test, a comma-separated alternative and a subjectless condition each keep the local they read live.                                                                                                                                           |
| `K29002` | -                                | `binary`     | The candidate local or written setter parameter is necessarily declared in source.                                                                                                                                                                                                     |
| `K29002` | -                                | `gate`       | The warning has no language-level gate; compiler warning options determine whether it runs.                                                                                                                                                                                            |
| `K29002` | -                                | `unknown`    | The rule examines a source binding and its recorded reads or writes, or the written setter syntax.                                                                                                                                                                                     |
| `K29002` | `assigned-never-read`            | `fires`      | a `var` with an initializer assigned once, and a `val` assigned on both branches of an `if`, neither read                                                                                                                                                                              |
| `K29002` | `needs-extra`                    | `configured` | The never-read warning is off without -Wextra.                                                                                                                                                                                                                                         |
| `K29002` | `read-after-write`               | `near-miss`  | A local is read after assignment, and its values are live.                                                                                                                                                                                                                             |
| `K29002` | `recovery-in-body`               | `recovery`   | The never-read `var` of a body with a syntax error reports nothing. The same `var` in a sibling function reports.                                                                                                                                                                      |
| `K29002` | `suppressed`                     | `suppressed` | Source suppression silences never-read locals and dead stores.                                                                                                                                                                                                                         |
| `K29003` | -                                | `gate`       | The warning has no language-level gate; compiler warning options determine whether it runs.                                                                                                                                                                                            |
| `K29003` | `assignment-operator`            | `near-miss`  | A mutable collection, a member `plusAssign` or an extension `plusAssign` mutates the receiver without writing the local, whether `val` or `var`.                                                                                                                                       |
| `K29003` | `binary-assignment-operator`     | `binary`     | The mutable collection assignment operator comes from a Kotlin library.                                                                                                                                                                                                                |
| `K29003` | `lambda-write-of-unread-local`   | `fires`      | A lambda's assignment of a local no expression reads, which also reports `K29002` on the local.                                                                                                                                                                                        |
| `K29003` | `needs-extra`                    | `configured` | The dead-store warning is off without -Wextra.                                                                                                                                                                                                                                         |
| `K29003` | `overwritten-or-unread`          | `fires`      | assignments a later assignment overwrites, a compound assignment and an increment nothing reads after, and the assignments of a never-read local                                                                                                                                       |
| `K29003` | `read-after-write`               | `near-miss`  | The value of a compound assignment is subsequently read.                                                                                                                                                                                                                               |
| `K29003` | `recovery-in-body`               | `recovery`   | The overwritten assignment of a body with a syntax error reports nothing. The same assignment in a sibling function reports.                                                                                                                                                           |
| `K29003` | `suppressed`                     | `suppressed` | The assignment diagnostic is silenced by its compiler suppression name.                                                                                                                                                                                                                |
| `K29003` | `unknown-assignment-operator`    | `unknown`    | An unknown operand prevents selecting an assignment or value operator on a val, so the receiver is read without a recorded write.                                                                                                                                                      |
| `K29003` | `value-operator`                 | `fires`      | A `var` whose `plusAssign` takes no operand of the right type, so `+=` assigns the result of `plus`, and nothing reads it after.                                                                                                                                                       |
| `K29004` | -                                | `binary`     | The candidate local or written setter parameter is necessarily declared in source.                                                                                                                                                                                                     |
| `K29004` | -                                | `gate`       | The warning has no language-level gate; compiler warning options determine whether it runs.                                                                                                                                                                                            |
| `K29004` | -                                | `unknown`    | The rule examines a source binding and its recorded reads or writes, or the written setter syntax.                                                                                                                                                                                     |
| `K29004` | `function-value-reassigned`      | `fires`      | A function value reassigned before the call that invokes it.                                                                                                                                                                                                                           |
| `K29004` | `initializer-read`               | `near-miss`  | The initializer is read by the compound assignment.                                                                                                                                                                                                                                    |
| `K29004` | `needs-extra`                    | `configured` | The overwritten initializer warning is off without -Wextra.                                                                                                                                                                                                                            |
| `K29004` | `overwritten-before-read`        | `fires`      | an initializer both branches of an `if` overwrite, and one a plain assignment overwrites before an increment reads it                                                                                                                                                                  |
| `K29004` | `recovery-in-body`               | `recovery`   | The overwritten initializer of a body with a syntax error reports nothing. The same initializer in a sibling function reports.                                                                                                                                                         |
| `K29004` | `suppressed`                     | `suppressed` | The initializer diagnostic is silenced by its compiler suppression name.                                                                                                                                                                                                               |
| `K29004` | `try-body-overwrite`             | `fires`      | An initializer overwritten in a `try` whose `finally` reads nothing.                                                                                                                                                                                                                   |
| `K29005` | -                                | `gate`       | The warning has no language-level gate; compiler warning options determine whether it runs.                                                                                                                                                                                            |
| `K29005` | `alias-scope`                    | `fires`      | a nested alias of `Unit` that its own class's function uses, beside another class's alias of the same name for `Int`, in both declaration orders                                                                                                                                       |
| `K29005` | `alias-unit`                     | `fires`      | A direct, chained, generic or annotated alias expands to Unit.                                                                                                                                                                                                                         |
| `K29005` | `binary-non-unit`                | `binary`     | A classpath type resolves to a non-Unit return type.                                                                                                                                                                                                                                   |
| `K29005` | `binary-unit`                    | `binary`     | The kotlin.Unit declaration is resolved from the Kotlin standard library.                                                                                                                                                                                                              |
| `K29005` | `direct-unit`                    | `fires`      | A named function writes Unit, including a bodiless interface member.                                                                                                                                                                                                                   |
| `K29005` | `expression-nullable-or-other`   | `near-miss`  | near miss: an expression body, `Unit?`, an alias of `Unit?`, `Int` and an alias of it, an annotated type, an anonymous function, a type parameter named `Unit`, a nested class that shadows an alias, and a function with no return type                                               |
| `K29005` | `shadowed-unit`                  | `near-miss`  | A class or function type parameter, including a backtick-escaped parameter, shadows the builtin type.                                                                                                                                                                                  |
| `K29005` | `local-function`                 | `fires`      | A named local function writes Unit.                                                                                                                                                                                                                                                    |
| `K29005` | `needs-extra`                    | `configured` | near miss: without `-Wextra`, a function declaring `: Unit` and a typed setter parameter report nothing                                                                                                                                                                                |
| `K29005` | `parenthesized-unit`             | `fires`      | The written type is parenthesized.                                                                                                                                                                                                                                                     |
| `K29005` | `qualified-unit`                 | `fires`      | The written type is qualified kotlin.Unit.                                                                                                                                                                                                                                             |
| `K29005` | `redundant-unit-return`          | `fires`      | a bodiless interface member, block-bodied members, a returning member, aliases of `Unit` (direct, chained, generic, annotated target, parenthesized), a parenthesized type, `kotlin.Unit`, a local function, and `@Suppress` on a function                                             |
| `K29005` | `suppressed`                     | `suppressed` | A declaration suppression silences only its own redundant Unit type.                                                                                                                                                                                                                   |
| `K29005` | `unresolved-return-type`         | `unknown`    | An unresolved written type is not known to expand to Unit.                                                                                                                                                                                                                             |
| `K29006` | -                                | `binary`     | The candidate local or written setter parameter is necessarily declared in source.                                                                                                                                                                                                     |
| `K29006` | -                                | `gate`       | The warning has no language-level gate; compiler warning options determine whether it runs.                                                                                                                                                                                            |
| `K29006` | -                                | `unknown`    | The rule examines a source binding and its recorded reads or writes, or the written setter syntax.                                                                                                                                                                                     |
| `K29006` | `explicit-property-type`         | `fires`      | The property declares its type.                                                                                                                                                                                                                                                        |
| `K29006` | `inferred-property-type`         | `fires`      | The property infers its type from its initializer.                                                                                                                                                                                                                                     |
| `K29006` | `needs-extra`                    | `configured` | Without -Wextra the setter parameter type warning is disabled.                                                                                                                                                                                                                         |
| `K29006` | `parenthesized-parameter-type`   | `fires`      | The setter writes a parenthesized type.                                                                                                                                                                                                                                                |
| `K29006` | `suppressed`                     | `suppressed` | A property suppression silences its own redundant setter type.                                                                                                                                                                                                                         |
| `K29006` | `typed-setter-parameter`         | `fires`      | a setter parameter that writes the property's type, whether the property writes its own type or infers it, a parenthesized one, and a suppressed one                                                                                                                                   |
| `K29006` | `untyped-setter-parameter`       | `near-miss`  | near miss: a setter parameter with no type and a `private set` with no parameter list                                                                                                                                                                                                  |

## Failure paths

- A body holding an `Expr::Missing` reports no theme-29 code, because
  recovery can drop the read that keeps a value live (`REQ-2723`). The
  other bodies of the file keep their findings (`SPC-0200`), as Java's
  do (`SPC-1850`).
- A declaration in a dead block is never a candidate, including locals
  in dead `when` arms. Kotlinc can report `UNUSED_VARIABLE` there.
- Captured values are kept live for dead-store analysis. A captured
  local with writes and no reads can still report `K29002` and `K29003`.
