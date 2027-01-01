---
id: SPC-1932
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-3427, REQ-8911, REQ-9721]
---

# Kotlin suspicious construct warning diagnostics (theme 32)

## Status

| Field             | Value                                                                                                                                                                  |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `32` (`suspicious-construct-warnings`), `ThemeKind::CompilerRule`                                                                                                      |
| Implemented codes | `3` (`0 Error`, `3 Warning`: `K32001` `KDivisionByZero`, `K32002` `KEmptyRange`, `K32003` `KTrimMarginBlankPrefix`; `13` theme-32 fixtures, `7` flagged and `6` clean) |
| Emitting crates   | `vlie-analysis` (`crates/analysis/vlie-analysis-hir-kotlin/src/hir/literal_misuse.rs`), reading the body `vlie-hir-queries` lowers                                                 |

## Scope

Theme `32` holds the Kotlin compiler-parity warnings about constructs
that are valid but almost certainly wrong, numbered `K32NNN`, each
mirroring a kotlinc warning as the
[reference kotlinc](SPC-0790-gold-test-harness.md#reference-compilers)
reports it. The Java codes of the same theme are in `SPC-1832`. The
whole-catalog contract is `SPC-1500`.

## Boundary

- A user turns each code on, off or to another level under
  `[lint.rules]` in `.vlie.toml` (`SPC-0770`); naming a default-off code
  there with a level turns it on (`SPC-0250`).
- `K32001` and `K32003` are on by default, as kotlinc reports them with
  no flag. `K32002` is off by default, because kotlinc reports it only
  through its experimental checkers: a file whose module's kotlinc
  arguments (`kotlin_compiler_args`) carry
  `-Xuse-fir-experimental-checkers` runs it at its default `Warning`
  level, `-Wextra` alone does not turn it on, and `-nowarn` silences it
  as it does every kotlinc warning (`REQ-9721`). A gold fixture turns it
  on with `//! options: -Xuse-fir-experimental-checkers` (`SPC-0790`).
- `@Suppress` by the kotlinc name (`DIVISION_BY_ZERO`, `EMPTY_RANGE`,
  `TRIM_MARGIN_BLANK_PREFIX`) suppresses the code within the annotated
  declaration, and `@file:Suppress` in the whole file; sibling
  declarations stay eligible (`REQ-3427`, `SPC-0240`).
- Each code reports the whole expression, as kotlinc does, without the
  parentheses around it. A safe call reports from its receiver to the
  end of the call.

## Behaviour

### Kind

Compiler rule (`ThemeKind::CompilerRule`). Each code names its kotlinc
counterpart (`Counterpart::Kotlinc`) and is a configurable `Warning`
(`LevelRule::Fixed(Severity::Warning)`).

### Bodies and literal operands

The checks run on every body the file has: each function and constructor
at any nesting depth of named classes and companions, each class's
initialization and each top-level property's initializer, and the
default values and accessors a declaration writes, and the members of
local classes, local objects and object literals.

kotlinc reports these warnings only for literal operands, so each check
reads the literal values the HIR keeps (`Expr::Literal`), with an
integer literal under a unary `-` or `+` counted as one literal. An
unsigned literal (`0u`, `1uL`) is an integer, and an integer literal
past its range saturates, so it never reads as zero. A constant held in
a `val` or `const val`, or built by an operator (`1 - 1`, `" " + " "`),
is no literal and reports nothing. An `Int` and a `Long` literal compare
as the same kind of integer. A `Float` or `Double` literal under a unary
sign is no literal.

`a..b` lowers to a `rangeTo` call and `a..<b` to a `rangeUntil` call, as
an infix `a until b` and `a downTo b` are calls to `until` and `downTo`,
so a call written out reads the same as its operator. The names `div`,
`rangeTo` and `rangeUntil` are read through `ConventionName`.

### K32001 KDivisionByZero

- **Rule** (`REQ-8911`, `REQ-9721`): A `/` or `/=`, or a call to `div`
  with one argument, whose divisor is a zero literal of any numeric kind
  (`0`, `0L`, `0u`, `0x0`, `+0`, `-0`, `0.0`, `0.0f`), fires when the
  left operand, the assignment's target or the call's receiver has a
  `kotlin` number type: `Byte`, `Short`, `Int`, `Long`, `Float`,
  `Double` or an unsigned type. A call without a receiver counts when it
  resolves to a member of such a class. The result type does not matter,
  so `1.0 / 0` fires as it does in the reference kotlinc. `%`, `%=`,
  `rem`, `mod` and `floorDiv` report nothing, as in that release, and
  neither does a `div` a program declares on its own class.
- **Counterpart**: kotlinc `DIVISION_BY_ZERO`.
- **Message**:
  `"This integer division by a constant zero throws ArithmeticException whenever it runs. Check the divisor."`

### K32002 KEmptyRange

- **Rule** (`REQ-8911`, `REQ-9721`): A call named `rangeTo` (`..`),
  `rangeUntil` (`..<`), `until`, or `downTo` (the callee's declaration
  does not matter, matching kotlinc's name-based check), whose receiver
  and argument are literals of one kind (an integer of any width or
  signedness, a `Char`, a `Float` or a `Double`), fires when the range
  has no element: `rangeTo` when the left bound exceeds the right,
  `downTo` when the left bound is below the right, and `until` and
  `rangeUntil` when the left bound is not below the right. Bounds of two
  kinds, and a bound that is not a literal, report nothing.
- **Counterpart**: kotlinc `EMPTY_RANGE`, reported by the reference
  kotlinc only through its experimental checkers.
- **Message**:
  `"This range is empty, so a loop over it never runs and no value is in it. Check its bounds."`

### K32003 KTrimMarginBlankPrefix

- **Rule** (`REQ-8911`, `REQ-9721`): A call to `kotlin.text.trimMargin`
  (the call must resolve to that package, so a `trimMargin` a program
  declares reports nothing) whose single argument is a string literal
  that is empty or holds only Kotlin whitespace, a raw string included,
  fires. Kotlin whitespace is a Java whitespace character or a space
  separator, so U+001C and U+00A0 are blank and U+0085 is not. A prefix
  with a template part, a prefix held in a variable and a call without
  an argument report nothing.
- **Counterpart**: kotlinc `TRIM_MARGIN_BLANK_PREFIX`.
- **Message**:
  `"The prefix of trimMargin must not be blank. Pass a non-blank prefix."`

### Conditions

Each condition the codes' rules have, and so each fixture the theme
needs (`REQ-9433`). A near miss is a condition the rule accepts, tested
by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                               | What the fixture shows                                                                                                                                                                                     |
| -------- | --------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K32001` | `integral-literal-zero`                 | `Int`, `Long`, `Byte` and `UInt` operands of `/`, a division nested in a product, and the divisors `+0`, `-0` and `0x0`                                                                                    |
| `K32001` | `floating-point-operand`                | a `Double` or `Float` operand and a `0.0` or `0.0f` divisor, which kotlinc reports                                                                                                                         |
| `K32001` | `explicit-call`                         | `div` written as a call                                                                                                                                                                                    |
| `K32001` | `safe-call`                             | `nx?.div(0)`, reported over the whole safe call                                                                                                                                                            |
| `K32001` | `compound-assignment`                   | `/=` on a `var`                                                                                                                                                                                            |
| `K32001` | `declaration-body`                      | a top-level property, a class property, a getter, a default value, and the methods of a nested class, a companion, a local class and an object literal                                                     |
| `K32001` | `non-kotlin-callee-or-non-zero-divisor` | near miss: `%`, `rem`, `mod` and `floorDiv`, a `div`, `rem` and `mod` a class declares, a `val` or `const val` zero, a non-zero divisor and a divisor that is an expression                                |
| `K32001` | `unsuppressed-sibling`                  | Suppressing `DIVISION_BY_ZERO` on one declaration leaves a warning on the next division                                                                                                                    |
| `K32001` | `beside-suppression-annotation`         | A division beside or under an annotation that suppresses nothing there, such as another `Suppress` class or an alias of none; near miss: names given as constants, through aliases and by `kotlin.arrayOf` |
| `K32002` | `range-runs-backward`                   | `..` over `Int`, `Long`, `Char`, `Float`, `Double` and unsigned literals, `+1` as a bound, a membership test, an explicit `rangeTo` call, a range under `step` and one in an implicit-receiver lambda      |
| `K32002` | `down-to-runs-upward`                   | `downTo` over `Int`, a negated `Int` and `Char` literals                                                                                                                                                   |
| `K32002` | `until-has-no-elements`                 | `until` with equal bounds and with a left bound above the right, over `Int`, `Char` and unsigned literals                                                                                                  |
| `K32002` | `range-until-has-no-elements`           | `..<` with equal bounds and with a left bound above the right, over `Int` and `Double`                                                                                                                     |
| `K32002` | `non-empty-or-non-literal-bounds`       | near miss: non-empty ranges of each operator, a bound that is a variable, a `const val` or a conversion, and negated floating-point bounds                                                                 |
| `K32002` | `off-without-experimental-checkers`     | near miss: the empty ranges of each operator in a file compiled without the flag, and with `-Wextra` alone                                                                                                 |
| `K32002` | `unsuppressed-sibling`                  | Suppressing `EMPTY_RANGE` on one declaration leaves a warning on the next range                                                                                                                            |
| `K32003` | `blank-literal-prefix`                  | an empty prefix, a space, an escaped tab and newline, U+001C, U+00A0, and a raw string of whitespace                                                                                                       |
| `K32003` | `safe-call`                             | `maybe?.trimMargin(" ")`, reported over the whole safe call                                                                                                                                                |
| `K32003` | `implicit-receiver-call`                | `trimMargin(" ")` inside `with(text) { }`                                                                                                                                                                  |
| `K32003` | `non-blank-or-non-literal-prefix`       | near miss: a call with no argument, a `\|` or `>>` prefix, U+0085, a prefix in a parameter, a `val`, a `const val` or a template, and a concatenation of two literals                                      |
| `K32003` | `user-defined-callee`                   | near miss: a `trimMargin` extension a program declares                                                                                                                                                     |
| `K32003` | `unsuppressed-sibling`                  | Suppressing `TRIM_MARGIN_BLANK_PREFIX` on one declaration leaves a warning on the next call                                                                                                                |

## Failure paths

- An expression whose type or callee inference cannot resolve reports
  nothing for `K32001` and `K32003`, because a user-defined `div` or
  `trimMargin` is no kotlinc division or margin call. `K32002` matches
  by callee name alone, as the reference kotlinc does.
- A call to `div` without a receiver reports only when it resolves to a
  `kotlin` number class's member.
- kotlinc also reports `K32001` and `K32003` on a constant held in a
  `const val` or an annotation argument through its own checkers; Vlie
  reports only the literal forms above, which kotlinc reports as well.
