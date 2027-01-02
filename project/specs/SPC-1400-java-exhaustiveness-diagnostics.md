---
id: SPC-1400
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-5050,
    REQ-5051,
    REQ-5052,
    REQ-5053,
    REQ-5381,
    REQ-5382,
    REQ-5383,
    REQ-5384,
    REQ-6848,
    REQ-5386,
    REQ-5387,
    REQ-5388,
    REQ-5389,
    REQ-5390,
    REQ-6817,
    REQ-6831,
    REQ-5391,
    REQ-5392,
    REQ-5393,
    REQ-9780,
    REQ-5483,
    REQ-5484,
    REQ-5540,
    REQ-9753,
  ]
---

# Java exhaustiveness diagnostics (theme 22)

## Status

- **Implemented codes**: 19 (`J22001`–`J22019`) — all 19 are `Error`
  diagnostics.
- **Emitting crates**:
- `vlie-cfg-queries` (`exhaustiveness.rs`, `exhaustiveness/java.rs`,
  `exhaustiveness/java_types.rs`, `flow_diagnostics.rs`): `J22001`,
  `J22002`, `J22009`.
- `vlie-inference-diagnostics` (`switch_labels.rs`): `J22003`, `J22004`,
  `J22006`–`J22008`, `J22012`–`J22015`, `J22017`–`J22019`.
- `vlie-syntax-check-java` (`switch.rs`): `J22005`, `J22010`, `J22011`,
  `J22016`.

## Scope

Theme `22` covers switch exhaustiveness and case-label validity across
19 implemented codes (`J22001` through `J22019`): domain coverage for
enum constants, sealed `permits` closures, and open types (`J22001`,
`J22002`), pattern dominance (`J22003`), duplicate labels and
unconditional patterns (`J22004`–`J22007`), false constant guards
(`J22008`), pattern fall-through (`J22009`, `J22010`), label
combinations and constant/enum compatibility (`J22011`–`J22015`,
`J22017`), empty switch expressions (`J22016`), and redundant
`default`/unconditional patterns after both `boolean` values (`J22018`,
`J22019`).

## Boundary

- **Stage split**:
- Syntax analysis (`vlie-syntax-check-java`, `SwitchLabelStructure` in
  `switch.rs`): type-free label structure checks `J22005`, `J22010`,
  `J22011`, and `J22016`.
- Type inference (`vlie-inference-bodies`, `walk/switch_labels.rs`):
  type-dependent attribution checks—per label as it is typed
  (`J22012`–`J22015`, `J22017`) and across all labels of one switch once
  the body is typed (`J22003`, `J22004`, `J22006`–`J22008`, `J22018`,
  `J22019`). Because javac checks these during attribution, a label
  error in a body suppresses that body's flow errors.
- Flow analysis (`vlie-cfg-queries`): switch coverage checks `J22001`
  and `J22002` (`exhaustiveness::collect_exhaustiveness`), and
  normal-completion-dependent pattern fall-through `J22009`
  (`flow_diagnostics.rs`).
- **Severity**: All 19 codes (`J22001`–`J22019`) have `Error` severity.
- **Lowering contract**: Every label is preserved in the lowered body: a
  trailing colon-form case with no statements lowers to an arm with an
  empty body, and a label-only group of a switch expression shares the
  next group's statements just as in a switch statement.
- **Adjacent themes**: `default` in a label list other than
  `case null, default` is a syntax error `J01081` (theme `01`), and
  mixed `:`/`->` switch styles are `J01065` (theme `01`).
- **Conservative fallback**: When the selector, a necessary pattern or
  record component type, or a necessary hierarchy is unresolved, Vlie
  skips coverage checks (REQ-5053). Sealed expansion reads completeness
  flags for permitted names from source and class files. Partial
  hierarchies cannot prove that a switch lacks a case. The Java coverage
  pass also suppresses the diagnostic if its per-switch work budget is
  exhausted (REQ-5053). Kotlin `when` exhaustiveness has its own
  coverage rules.

## Behaviour

| Code     | Name                                       | Level   | Stage           | javac ref                                                      |
| -------- | ------------------------------------------ | ------- | --------------- | -------------------------------------------------------------- |
| `J22001` | `NonExhaustiveSwitchExpression`            | `Error` | flow analysis   | `compiler.err.not.exhaustive.details`                          |
| `J22002` | `NonExhaustiveSwitchStatement`             | `Error` | flow analysis   | `compiler.err.not.exhaustive.statement.details`                |
| `J22003` | `PatternDominated`                         | `Error` | type inference  | `compiler.err.pattern.dominated`                               |
| `J22004` | `DuplicateCaseLabel`                       | `Error` | type inference  | `compiler.err.duplicate.case.label`                            |
| `J22005` | `DuplicateDefaultLabel`                    | `Error` | syntax analysis | `compiler.err.duplicate.default.label`                         |
| `J22006` | `DuplicateUnconditionalPattern`            | `Error` | type inference  | `compiler.err.duplicate.unconditional.pattern`                 |
| `J22007` | `UnconditionalPatternAndDefault`           | `Error` | type inference  | `compiler.err.unconditional.pattern.and.default`               |
| `J22008` | `FalseConstantGuard`                       | `Error` | type inference  | `compiler.err.guard.has.constant.expression.false`             |
| `J22009` | `FallthroughToPattern`                     | `Error` | flow analysis   | `compiler.err.flows.through.to.pattern`                        |
| `J22010` | `FallthroughFromPattern`                   | `Error` | syntax analysis | `compiler.err.flows.through.from.pattern`                      |
| `J22011` | `InvalidCaseLabelCombination`              | `Error` | syntax analysis | `compiler.err.invalid.case.label.combination`                  |
| `J22012` | `PatternOrEnumConstantRequired`            | `Error` | type inference  | `compiler.err.pattern.or.enum.req`                             |
| `J22013` | `CaseConstantIncompatibleWithSelector`     | `Error` | type inference  | `compiler.err.constant.label.not.compatible`                   |
| `J22014` | `QualifiedEnumCaseLabel`                   | `Error` | type inference  | `compiler.err.enum.label.must.be.unqualified.enum`             |
| `J22015` | `EnumCaseLabelNotConstant`                 | `Error` | type inference  | `compiler.err.enum.label.must.be.enum.constant`                |
| `J22016` | `EmptySwitchExpression`                    | `Error` | syntax analysis | `compiler.err.switch.expression.empty`                         |
| `J22017` | `NonConstantCaseLabel`                     | `Error` | type inference  | `compiler.err.const.expr.req`, `compiler.err.string.const.req` |
| `J22018` | `DefaultAndBothBooleanValues`              | `Error` | type inference  | `compiler.err.default.and.both.boolean.values`                 |
| `J22019` | `UnconditionalPatternAndBothBooleanValues` | `Error` | type inference  | `compiler.err.unconditional.pattern.and.both.boolean.values`   |

### J22001 NonExhaustiveSwitchExpression

Reads the selector's inferred type and checks domain coverage
(REQ-5050):

- A multi-label `case` contributes each of its patterns individually.
  Only unguarded labels and those with a constant-`true` guard
  contribute coverage. `default` covers the non-null selector domain,
  and `case null` contributes no non-null coverage.
- For an enum, the set of matched constants is compared with the enum's
  declaration, including enums made implicitly sealed by a constant
  class body (REQ-5540). A complete constant set reduces to a type
  pattern of the enum, including when that enum is a permitted subtype.
  Enum constant keys, record types, and permitted subtype identities use
  the switching compilation's class view.
- For a sealed abstract class or interface, the complete `permits`
  closure expands to its applicable leaf subtypes. Sealed expansion runs
  only when `JavaFeature::SealedClasses.parsed_in` holds for the
  switching file's target release; below it, no type is treated as
  sealed. For each source-declared sealed type in the closure, the
  declaring file's release decides whether its written `permits` clause
  is read (`JavaFeature::SealedClasses.parsed_in`): where it is not
  parsed, `item_tree` supplies the compilation unit's implied direct
  subtypes instead. Parameterized selectors exclude subtypes whose type
  arguments cannot match, including conflicting constraints on a
  repeated type parameter. A concrete sealed class itself requires
  coverage.
- For record patterns, coverage follows JLS 14.11.1.1 componentwise.
  Pattern types come from body-scoped inference and component types from
  `InferenceResult::record_component_type`, including the record's
  substituted type arguments. A generic record matched through a
  non-generic supertype supplies its declared wildcard bounds for
  unconstrained parameters. For each sealed alternative, a record
  pattern over that record type expands into its component patterns. A
  total type or unnamed pattern covers its column. The worklist retains
  each row's other components, so different partial patterns cannot
  cover a combination of values that no row matches. Every remaining
  component combination must be covered, including nested record
  patterns. The worklist stops when a total row covers a state. The
  100,000-unit work budget charges for each matrix's columns, rows,
  cells, and sealed hierarchy visits before queuing or expanding states,
  bounding both the pending work and the memoized matrix set.
- For a `boolean` or `Boolean` selector with preview enabled (JEP 507,
  REQ-9753), unguarded `true` and `false` constant labels together cover
  the domain, as does a total type pattern.
- Other open domains require a total type pattern or a complete record
  pattern set for a record selector, including local classes, local
  enums, local records, and anonymous classes (`DeclOrigin::Local`,
  `DeclOrigin::Anonymous`). Reference patterns compare the selector and
  pattern erasures. Under preview, primitive patterns cover primitive or
  boxed-primitive selectors when the conversion is unconditionally exact
  (identity, `byte`/`short`/`char` to wider numeric, `int` to
  `long`/`double`, `float` to `double`), and reference patterns cover a
  primitive selector when its box is a subtype of the pattern. Captured
  wildcards, flexible wrappers, single- and multi-bound type parameters,
  and intersection types expand iteratively (rejecting active-path
  cycles and erroneous bounds) into their leaf components for both
  top-level selectors and record columns: a type pattern covers an
  intersection when it covers any component, sealed leaf expansion
  filters permitted subtypes against the full intersection via
  companion-bound castability (`pattern_subtype_applicable`), and
  covering any sealed component of a multi-sealed intersection covers
  the column. Unresolved, cyclic, erroneous, or non-Java selector types
  whose coverage cannot be proved leave the diagnostic suppressed.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.not.exhaustive.details`
- Message:
  `"This switch expression does not cover all possible values. Add the missing cases, or a 'default'."`

### J22002 NonExhaustiveSwitchStatement

Applies the same coverage computation as `J22001` to an enhanced switch
statement lacking a `default` or total pattern (REQ-5051): any switch
statement with a pattern or `null` label, or a selector type outside
legacy constant switches (the
`InferenceResult::java_exhaustive_switches` set computed by
`vlie-inference-branch-coverage/src/flow_match.rs` via
`vlie_inference_context::resolution_facts::selector_type_is_enhanced`,
JLS 14.11.2, JLS 5.1.8). Legacy constant switches accept `char`, `byte`,
`short`, `int`, direct `String`, direct enum types (top-level, nested,
or local), and reference, type-variable, captured, or intersection
selectors convertible by unboxing conversion to `char`, `byte`, `short`,
or `int`. Every other resolved selector type — including unbounded type
variables, type variables or captured wildcards bounded by `String` or
an enum, non-unboxable intersections, arrays, `boolean`, `long`,
`float`, `double`, and local or anonymous classes — makes the statement
enhanced, whereas unresolved, cyclic (detected via active-path DFS
across source, bytecode, local, and capture origins), or erroneous
selector bounds leave it non-enhanced. An empty enhanced switch
statement still completes normally under JLS 14.22 while reporting
`J22002`. A legacy constant enum switch statement is exempt, whereas
adding `case null` makes it enhanced and requires every constant or
`default`. Open selector types follow `J22001` (so
`switch (o) { case String s -> ... }` over `Object` fires). Enum
constants are read from the enum's declaration in source, bytecode, or
local scope, nested or top-level.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.not.exhaustive.statement.details`
- Message:
  `"This switch statement does not cover all possible values. Add the missing cases, or a 'default'."`

### J22003 PatternDominated

Pairwise across ordered switch arms, each later non-unconditional case
pattern or compatible constant label is tested against every earlier
unguarded type pattern; when an earlier pattern is unconditional for the
later pattern's or constant's type (using
`is_unconditional_pattern_match` — reference erasure subtyping,
unconditionally exact primitive conversions, and boxing plus widening
reference conversions under preview, REQ-9753), `J22003` fires
(REQ-5052). Type-pattern names resolve in the body's scope
(`resolve_type_ref_in_body_scope` in
`crates/infer/vlie-inference-diagnostics/src/switch_labels.rs`), not
only the file's import scope; unresolved labels are skipped.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.pattern.dominated`
- Message:
  `"This case label is dominated by an earlier case and can never match. Reorder the cases, most specific first."`

### J22004 DuplicateCaseLabel

Across all ordered labels of a switch (including each entry in
multi-label lists), any label whose value matches an earlier label fires
`J22004` at the later label (REQ-9780, REQ-9753, JLS 14.11.1). Constant
values come from the constant evaluator (so `case 1:` and
`case (byte) 1:`, or `case 'a':` and `case 97:`, collide); `boolean`
labels compare by truth value; `float` and `double` labels compare by
representation bits with signed zeros (`+0.0` vs `-0.0`) distinct and
all `NaN` bit patterns canonicalized to one value; string labels compare
by text. Enum labels compare by resolved `(enum, constant name)`, so
`case RED:` and `case Color.RED:` collide while `Color.RED` and
`Shade.RED` over a sealed interface do not. A second `null` label
(including inside `case null, default`) also fires. Pattern labels,
`default`, and non-constant labels are skipped.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.duplicate.case.label`
- Message:
  `"Duplicate case label: an earlier case of this switch already has this value. Remove one of the labels, or give it a different value."`

### J22005 DuplicateDefaultLabel

A `default` label—alone or inside `case null, default`—following an
earlier `default` in the same switch fires `J22005` at the later
`default` (REQ-5381, JLS 14.11.1). A `default` written inside a case
label list contributes no label when pattern switch is unavailable at
the target release; the feature gate reports that syntax instead.

- Level: `Error` | Stage: syntax analysis (`vlie-syntax-check-java`)
- javac ref: `compiler.err.duplicate.default.label`
- Message:
  `"This switch already has a 'default' label. Remove one of them."`

### J22006 DuplicateUnconditionalPattern

A type pattern is unconditional for the selector when its case has no
guard and `is_unconditional_pattern_match(selector, pattern)` holds (JLS
14.30.3, JEP 507, REQ-9753): erasure subtyping for reference selectors
and patterns, unconditionally exact primitive conversion or
boxing-plus-widening for primitive selectors with preview enabled, and
never unconditional for a primitive pattern over a nullable reference
selector. A second unconditional pattern in the same switch fires
`J22006` at the later pattern (REQ-5382). Record patterns and guarded
cases are not treated as unconditional.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.duplicate.unconditional.pattern`
- Message:
  `"An earlier pattern of this switch already matches every value of the selector, so this one never matches. Remove one of them."`

### J22007 UnconditionalPatternAndDefault

A switch containing both a `default` and an unconditional pattern (as
defined in `J22006`) fires `J22007` at whichever appears second: at
`default` (alone or in `case null, default`) after the pattern, or at
the pattern after `default` (REQ-5383, JLS 14.11.1).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.unconditional.pattern.and.default`
- Message:
  `"This switch has both a 'default' and a pattern that matches every value of the selector, so one of them never matches. Remove one of them."`

### J22008 FalseConstantGuard

A `when` guard that evaluates to the compile-time constant `false` (a
literal, constant variable, or folded constant expression) fires
`J22008` at the guard because its case can never match (REQ-5384, JLS
14.11.1).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.guard.has.constant.expression.false`
- Message:
  `"This guard is the constant 'false', so the case never matches. Remove the case, or fix the guard."`

### J22009 FallthroughToPattern

In a colon-form switch (statement or expression), a case that has
statements and starts with a pattern fires `J22009` at that pattern when
the pattern or the case's guard declares a variable and the preceding
case can complete normally (REQ-6848, JLS 14.11.1). A preceding case
with no statements always completes normally (so `case null:` before
`case String s: break;` fires). Flow analysis determines completion from
the structural graph’s JLS 14.22 completion judgment. It reads
`completion::BodyReachability::completing_groups` for switch statements
and `BodyWalks::of_root` for switch-expression arms. Lowering records
the candidate heads and empty-predecessor flag in
`BodySourceMap::binding_pattern_heads`.

- Level: `Error` | Stage: flow analysis (`vlie-cfg-queries`)
- javac ref: `compiler.err.flows.through.to.pattern`
- Message:
  `"Control can fall into this pattern from the group before it, where its pattern variables have no value. End that group with 'break', or remove the variables."`

### J22010 FallthroughFromPattern

Fires in two cases where control falls out of a variable-declaring
pattern into another label (REQ-5386, JLS 14.11.1):

- A multi-label case starting with a pattern where any pattern declares
  a variable fires at the second label (such as
  `case Integer x, null ->` at `null`).
- In a colon-form switch, a statementless case starting with a pattern
  where the pattern or its guard declares a variable fires at that
  pattern when a later case has statements. The validator locates the
  last case that has statements once and checks the preceding groups. A
  switch with no statement-bearing group has no such fallthrough.

Unnamed patterns (`String _`) declare no variable and do not fire.

Vlie judges Java statement normal completion in one place
(`vlie_resolve::completion`) for every completion-dependent diagnostic
(`J19007`, `J20001`, `J20003`, `J20006`, `J20008`, `J22009`), with no
syntactic completion estimator in `vlie-syntax-check-java`. `J22010`
stays in `vlie-syntax-check-java` (`SwitchLabelStructure`) because it
inspects only whether cases contain statements, never whether a block
completes normally.

- Level: `Error` | Stage: syntax analysis (`vlie-syntax-check-java`)
- javac ref: `compiler.err.flows.through.from.pattern`
- Message:
  `"This pattern declares variables, but control falls from it into the next label, where they have no value. Give the case its own statements, or remove the variables."`

### J22011 InvalidCaseLabelCombination

A case label list fires `J22011` at the first label violating the
combination rules of its leading label (REQ-5387, JLS 14.11.1): after
`null`, only `default` may follow (and nothing after `default`); after a
constant, only constants; after a pattern, neither constants nor `null`.
When a pattern case's second label already reports `J22010`, `J22011` is
not also reported there. A case label list containing `default` is not
attributed by this check when pattern switch is unavailable at the
target release.

- Level: `Error` | Stage: syntax analysis (`vlie-syntax-check-java`)
- javac ref: `compiler.err.invalid.case.label.combination`
- Message:
  `"This label can't share a case with the labels before it. A case may combine constants, patterns, or 'null' with 'default', but not mix them."`

### J22012 PatternOrEnumConstantRequired

In a pattern switch (whose selector is a reference type other than an
enum, `String`, or a wrapper of `char`, `byte`, `short`, or `int`, or
with preview enabled a `boolean`, `long`, `float`, or `double`
selector), a case label naming a non-constant variable that is not an
enum constant fires `J22012` when the variable's type converts to the
selector's type (REQ-5388, REQ-9753, JLS 14.11.1); incompatible types
are reported as type errors.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.pattern.or.enum.req`
- Message:
  `"This case label is no constant, enum constant or pattern. Use a constant, an enum constant, or a type pattern."`

### J22013 CaseConstantIncompatibleWithSelector

In a pattern switch (as defined in `J22012`), a constant label whose
type converts to the selector's type by boxing and widening (for
reference selectors) or by widening primitive conversion (for `boolean`,
`long`, `float`, or `double` selectors under preview, such as `case 1`
on `long`, `case 1L` on `float`, or `case 1.0f` on `double`) fires
`J22013` unless its type matches the selector's exact type (ignoring
nullability)—so `case true:` over `Boolean` and `case 1L:` over `Long`
are accepted, while `case 0:` over `Object` and `case "x":` over
`CharSequence` fire (REQ-5389, REQ-9753, JLS 14.11.1).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.constant.label.not.compatible`
- Message:
  `"A constant label of type '{0}' can't match a selector of type '{1}'. Use a type pattern, or switch over a primitive, its box, 'String' or an enum."`

### J22014 QualifiedEnumCaseLabel

Below Java 21, a switch label over an enum selector naming one of its
constants with a qualifier (`case E.A:`) fires `J22014` at the label
(REQ-5390, JLS 14.11.1). Also fires at any release under
`-XDforcePreview` with preview disabled, where javac's `Attr` disallows
pattern switches (REQ-6817).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.enum.label.must.be.unqualified.enum`
- Message:
  `"Before Java 21, an enum case label must be the constant's simple name. Drop the qualifier, or compile for Java 21 or later."`

### J22015 EnumCaseLabelNotConstant

A case label in a switch over an enum that names a variable of the
enum's type other than one of its enum constants (such as a
`static final` field) fires `J22015` at the label (REQ-5391, JLS
14.11.1).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.enum.label.must.be.enum.constant`
- Message:
  `"A case label of a switch over an enum must name one of its constants. Use the constant's name."`

### J22016 EmptySwitchExpression

A switch expression with no cases fires `J22016` at its `switch` keyword
(REQ-5392, JLS 15.28.1), which also suppresses `J20007` because the
body's flow errors stop.

- Level: `Error` | Stage: syntax analysis (`vlie-syntax-check-java`)
- javac ref: `compiler.err.switch.expression.empty`
- Message:
  `"This switch expression has no cases, so it has no value. Add the cases it needs."`

### J22017 NonConstantCaseLabel

A case label in a switch over `char`, `byte`, `short`, `int`, their
wrapper classes, or `String` naming a non-constant variable fires
`J22017` when the variable's type matches the selector (integral for an
integral selector, `String` for a `String` selector) (REQ-5393, JLS
14.11.1). A constant referenced via a qualified type name (`A.B.F`),
lowered as field accesses over path `A`, is folded as
`TypeName.Identifier` (JLS 15.29) and accepted as constant. javac
reports `compiler.err.const.expr.req` for integral selectors and
`compiler.err.string.const.req` for `String` selectors.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.const.expr.req`,
  `compiler.err.string.const.req`
- Message:
  `"A case label of a switch over '{0}' must be a constant expression. Use a literal or a 'static final' constant."`

### J22018 DefaultAndBothBooleanValues

In a switch over a `boolean` or `Boolean` selector, a `default` label
following both unguarded `true` and `false` labels fires `J22018` at the
`default` (REQ-5483, JLS 14.11.1).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.default.and.both.boolean.values`
- Message:
  `"The 'true' and 'false' labels before this 'default' cover every value of the 'boolean' selector, so it never matches. Remove the 'default'."`

### J22019 UnconditionalPatternAndBothBooleanValues

In a switch over a `boolean` or `Boolean` selector with preview features
enabled, an unguarded unconditional type pattern (`boolean`, `Boolean`,
or `Object` over `boolean`; `Boolean` or `Object` over `Boolean`)
following both unguarded `true` and `false` labels fires `J22019` at the
pattern (REQ-5484, REQ-9753, JLS 14.11.1).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref:
  `compiler.err.unconditional.pattern.and.both.boolean.values`
- Message:
  `"The 'true' and 'false' labels before this pattern cover every value of the 'boolean' selector, so it never matches. Remove the pattern."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects no
report at that case.

| Code     | Condition                                                            | What the fixture shows                                                                                                                                                        |
| -------- | -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J22001` | `unresolved-permitted-subtype`                                       | near miss: a direct or nested permits list is incomplete and a known leaf is uncovered; Vlie skips coverage, while javac reports non-exhaustiveness for the direct case       |
| `J22001` | `unresolved-selector`                                                | near miss: a switch expression has an unresolved selector type                                                                                                                |
| `J22001` | `enum-constant-missing`                                              | a switch expression over a source enum leaves a constant out                                                                                                                  |
| `J22001` | `nested-enum-constant-missing`                                       | a switch expression over an enum nested in a class leaves a constant out                                                                                                      |
| `J22001` | `sealed-subtype-missing`                                             | a switch expression over a sealed interface leaves a permitted subtype out                                                                                                    |
| `J22001` | `nested-sealed-subtype-missing`                                      | a switch expression leaves out a leaf of a sealed subinterface in the permits closure                                                                                         |
| `J22001` | `all-enum-constants`                                                 | near miss: every enum constant has a case                                                                                                                                     |
| `J22001` | `sealed-enum-constant-missing`                                       | a switch expression over an enum one of whose constants has a class body leaves a constant out                                                                                |
| `J22001` | `all-constants-of-sealed-enum`                                       | near miss: every constant of an enum one of whose constants has a class body has a case                                                                                       |
| `J22001` | `default-arm`                                                        | near miss: a `default` arm covers the constants no case lists                                                                                                                 |
| `J22001` | `all-sealed-subtypes`                                                | near miss: every permitted subtype has a type pattern                                                                                                                         |
| `J22001` | `sealed-subinterface-pattern`                                        | near miss: one pattern of a sealed subinterface covers all its leaves                                                                                                         |
| `J22001` | `implicit-permits-subtype-missing`                                   | a switch expression over a sealed interface with no `permits` clause leaves out a subtype of its compilation unit                                                             |
| `J22001` | `jdk-sealed-subtype-missing`                                         | a switch expression over the JDK's sealed `ConstantDesc` leaves a permitted subtype out                                                                                       |
| `J22001` | `all-jdk-sealed-subtypes`                                            | near miss: every permitted subtype of the JDK's `ConstantDesc` has a type pattern                                                                                             |
| `J22001` | `nested-record-patterns-missing-subtype`                             | nested record patterns cover one permitted record subtype but omit another subtype                                                                                            |
| `J22001` | `exhaustive-nested-record-patterns`                                  | near miss: nested patterns and a type pattern cover every permitted subtype                                                                                                   |
| `J22001` | `generic-record-pattern-missing-component-subtype`                   | a generic record pattern omits a subtype of the substituted component type                                                                                                    |
| `J22001` | `exhaustive-generic-record-patterns`                                 | near miss: patterns cover every subtype of the substituted record component                                                                                                   |
| `J22001` | `multi-label-patterns-missing-subtype`                               | a comma-separated case list omits a permitted subtype                                                                                                                         |
| `J22001` | `exhaustive-multi-label-patterns`                                    | near miss: one case list names all permitted subtypes                                                                                                                         |
| `J22001` | `record-product-missing-combinations`                                | each component subtype has a pattern, but combinations across components are uncovered                                                                                        |
| `J22001` | `exhaustive-record-product`                                          | near miss: overlapping record patterns cover every component combination                                                                                                      |
| `J22001` | `exhaustive-unnamed-record-components`                               | near miss: unnamed patterns cover each record component                                                                                                                       |
| `J22001` | `open-selector-multi-label-patterns`                                 | a list of subtype patterns cannot cover an open `Object` selector                                                                                                             |
| `J22001` | `guarded-record-pattern-missing-coverage`                            | a restricting guard leaves a record pattern's coverage incomplete                                                                                                             |
| `J22001` | `guarded-record-pattern-with-total-case`                             | near miss: an unguarded total record pattern follows a guarded pattern                                                                                                        |
| `J22001` | `applicable-sealed-record-pattern-missing-subtype`                   | a parameterized sealed selector lacks a pattern for an applicable subtype                                                                                                     |
| `J22001` | `exhaustive-applicable-sealed-record-patterns`                       | near miss: record patterns cover all applicable subtypes of a parameterized sealed selector                                                                                   |
| `J22001` | `sealed-generic-record-pattern-missing-component-subtype`            | a raw record pattern inferred through a generic sealed supertype leaves a component subtype uncovered                                                                         |
| `J22001` | `exhaustive-sealed-generic-record-components`                        | near miss: all component subtypes of a generic permitted record are covered                                                                                                   |
| `J22001` | `exhaustiveness-excludes-incompatible-repeated-type-arguments`       | near miss: repeated subtype type arguments cannot satisfy the selector's distinct arguments                                                                                   |
| `J22001` | `record-and-enum-constant-missing-coverage`                          | an enum permitted subtype has a missing constant beside a covered record subtype                                                                                              |
| `J22001` | `exhaustive-record-and-enum-constant-patterns`                       | near miss: a complete enum label list and record pattern exhaust the selector                                                                                                 |
| `J22001` | `generic-record-over-nongeneric-supertype-missing-coverage`          | a generic record over a non-generic sealed supertype has a partial component pattern                                                                                          |
| `J22001` | `exhaustive-generic-record-over-nongeneric-supertype`                | near miss: a total component pattern covers the inferred generic record subtype                                                                                               |
| `J22001` | `mixed-enum-labels-missing-constant`                                 | a qualified and an unqualified enum label omit a constant                                                                                                                     |
| `J22001` | `exhaustive-mixed-enum-labels`                                       | near miss: mixed qualified and unqualified labels cover all enum constants                                                                                                    |
| `J22002` | `bounded-record-over-nongeneric-supertype-missing-component-subtype` | a statement omits a subtype of a record component's declared generic bound                                                                                                    |
| `J22002` | `exhaustive-bounded-record-over-nongeneric-supertype`                | near miss: a statement covers every subtype of the record component's bound                                                                                                   |
| `J22002` | `nested-record-patterns-missing-component-subtype`                   | an enhanced statement omits a permitted subtype of a record component                                                                                                         |
| `J22002` | `unresolved-selector`                                                | near miss: a pattern switch statement has an unresolved selector type                                                                                                         |
| `J22002` | `unresolved-permitted-subtype`                                       | near miss: a direct or nested permits list is incomplete and a known leaf is uncovered; Vlie skips coverage, while javac reports non-exhaustiveness for the direct case       |
| `J22002` | `sealed-subtype-missing`                                             | a pattern switch statement over a sealed interface leaves a permitted subtype out                                                                                             |
| `J22002` | `colon-form-subtype-missing`                                         | a colon-form pattern switch statement leaves a permitted subtype out                                                                                                          |
| `J22002` | `all-sealed-subtypes`                                                | near miss: a pattern switch statement has a pattern for every permitted subtype                                                                                               |
| `J22002` | `default-arm`                                                        | near miss: a pattern switch statement has a `default` arm                                                                                                                     |
| `J22002` | `null-label-enum-statement`                                          | an enum switch statement made enhanced by `case null` leaves a constant out                                                                                                   |
| `J22002` | `legacy-enum-statement`                                              | near miss: an enum switch statement without patterns needn't cover every constant                                                                                             |
| `J22002` | `generic-selector-missing`                                           | an enhanced switch statement over an unbounded or `String`-bounded type variable leaves values uncovered                                                                      |
| `J22002` | `captured-selector-missing`                                          | an enhanced switch statement over a captured wildcard (`List<? extends String>`) leaves values uncovered                                                                      |
| `J22002` | `intersection-selector-missing`                                      | an enhanced switch statement over a multi-bound type parameter or cast intersection leaves values uncovered                                                                   |
| `J22002` | `local-selector-missing`                                             | an enhanced switch statement over a local class, local enum with `case null`, or local record leaves values uncovered                                                         |
| `J22002` | `anonymous-selector-missing`                                         | an enhanced switch statement over an anonymous class leaves values uncovered                                                                                                  |
| `J22002` | `generic-and-local-selectors-clean`                                  | near miss: legacy unboxable type-variable/captured/intersection and local enum switches, exhaustive local/anonymous/filtered-intersection switches, and JLS 6.3.2 completion  |
| `J22002` | `raw-generic-record-compound-selector`                               | a raw generic record pattern over a type-variable, captured-wildcard, or local-generic-record selector leaves a component subtype uncovered                                   |
| `J22002` | `raw-generic-record-compound-selector-covered`                       | near miss: raw generic record patterns cover every component subtype of type-variable, captured-wildcard, and local-generic-record selectors                                  |
| `J22002` | `multi-param-generic-record-missing`                                 | a raw multi-parameter generic record pattern over a sealed generic or captured wildcard selector leaves a component combination uncovered                                     |
| `J22002` | `multi-param-generic-record-covered`                                 | near miss: raw multi-parameter generic record patterns cover every component combination of sealed generic and captured wildcard selectors                                    |
| `J22002` | `empty-enhanced-switch-completes-normally`                           | an empty enhanced switch statement (`switch (o) {}`) reports `J22002` while completing normally under JLS 14.22                                                               |
| `J22003` | `supertype-pattern-first`                                            | a type pattern follows an unguarded pattern of one of its supertypes                                                                                                          |
| `J22003` | `compound-selector-dominated-pattern`                                | on an intersection selector (`Runnable & Serializable`), a later pattern matching a non-erasure bound after `Object` is dominated rather than duplicate unconditional         |
| `J22003` | `compound-selector-dominated-constant`                               | on an unboxable boxed intersection selector (`Integer & Serializable`), an unguarded `Integer` pattern dominates a later integral constant label                              |
| `J22003` | `compound-selector-guarded-constant-clean`                           | near miss: on `Integer & Serializable`, a guarded `Integer` pattern does not dominate a later integral constant label                                                         |
| `J22003` | `subtype-pattern-first`                                              | near miss: the subtype pattern comes before its supertype's                                                                                                                   |
| `J22003` | `guarded-earlier-pattern`                                            | near miss: a guarded supertype pattern doesn't dominate a later subtype pattern                                                                                               |
| `J22004` | `equal-constant-values`                                              | `case 1:` after `case K:` with `K` a constant `1`, `case 97` after `case 'a'` in a `char` switch, and a repeated string                                                       |
| `J22004` | `escaped-string-value`                                               | `case "A":` after `case "A":` and `case "\011":` after `case "\t":`, string labels whose escapes spell an earlier label's value                                               |
| `J22004` | `constant-expression-labels`                                         | `case (byte) 3` and `case K + 1` repeat one value in a `byte` switch, beside `case -1`                                                                                        |
| `J22004` | `conditional-local-concatenation`                                    | A label from a final local initialized with a conditional string concatenation repeats a string literal label                                                                 |
| `J22004` | `repeated-enum-constant`                                             | an enum constant labels two arms, once in a `case A, B ->` list                                                                                                               |
| `J22004` | `distinct-values`                                                    | near miss: labels whose folded values differ, `1 + 1` beside `1`                                                                                                              |
| `J22004` | `distinct-escape-values`                                             | near miss: character labels written as distinct escapes, octal (`'\013'`), `'\f'`, `'\b'`, `'\s'` and lone surrogates among them                                              |
| `J22004` | `hexadecimal-literal-bits`                                           | `case 0xFFFF_FFFF` after `case -1` in an `int` switch, the hexadecimal literal denoting its bits                                                                              |
| `J22004` | `repeated-null-label`                                                | `case null, default` after `case null`                                                                                                                                        |
| `J22004` | `qualified-and-simple-enum-label`                                    | `case Color.RED` after `case RED` in a switch over `Color`                                                                                                                    |
| `J22004` | `plugin-constant-value`                                              | a string label equal to an upper-case `@FieldNameConstants` constant, which holds the field's name, beside two fields with one upper-case name                                |
| `J22004` | `compound-selector-duplicate-constant`                               | repeated integral constant labels on an unboxable boxed intersection selector (`Integer & Serializable`)                                                                      |
| `J22004` | `compound-selector-guarded-constant-clean`                           | near miss: distinct integral constant labels on `Integer & Serializable`                                                                                                      |
| `J22001` | `integral-selector-without-default`                                  | a switch expression over `int` with no `default`                                                                                                                              |
| `J22001` | `string-selector-without-default`                                    | a switch expression over `String` with no `default`                                                                                                                           |
| `J22001` | `object-selector-without-unconditional-pattern`                      | a switch expression over `Object` whose one pattern is `String t`                                                                                                             |
| `J22001` | `unconditional-type-pattern`                                         | near miss: `Object t` over `Object`, `Integer t` over `Integer`, and a guarded pattern before an unconditional one                                                            |
| `J22002` | `object-selector-pattern-statement`                                  | a switch statement over `Object` whose one pattern is `String s`                                                                                                              |
| `J22002` | `null-label-string-statement`                                        | a switch statement over `String` that `case null` makes enhanced and that has no `default`                                                                                    |
| `J22005` | `second-default`                                                     | a second bare `default` in a colon-form switch                                                                                                                                |
| `J22005` | `default-after-case-null-default`                                    | `default` after `case null, default`                                                                                                                                          |
| `J22006` | `second-unconditional-pattern`                                       | `case Object other` after `case Object obj` over `Object`                                                                                                                     |
| `J22006` | `compound-selector-duplicate-unconditional`                          | a second unconditional pattern on a type-variable or intersection selector (`Runnable` / `Object`)                                                                            |
| `J22006` | `compound-selector-non-erasure-bound-clean`                          | near miss: a pattern matching only a non-erasure intersection bound or a guarded unconditional pattern does not trigger `J22006`                                              |
| `J22007` | `default-after-unconditional-pattern`                                | `default:` and `case null, default` after an unconditional pattern, over `Object` and over `String`                                                                           |
| `J22007` | `compound-selector-unconditional-and-default`                        | an unconditional pattern paired with `default` on a type-variable, intersection, captured-wildcard, or boxed-type-variable selector                                           |
| `J22007` | `compound-selector-non-erasure-bound-clean`                          | near miss: a pattern matching only a non-erasure intersection bound or a guarded pattern paired with `default` does not trigger `J22007`                                      |
| `J22007` | `unconditional-pattern-after-default`                                | an unconditional pattern after `default:`                                                                                                                                     |
| `J22007` | `guarded-pattern-with-default`                                       | near miss: a guarded `Object obj` and a `CharSequence cs` over `Object`, each with a `default`                                                                                |
| `J22008` | `false-literal-guard`                                                | `when false`                                                                                                                                                                  |
| `J22008` | `false-constant-expression-guard`                                    | `when 1 > 2` and `when OFF` with `OFF` a `false` constant                                                                                                                     |
| `J22008` | `non-constant-guard`                                                 | near miss: a guard reading a field that isn't constant, and `when true`                                                                                                       |
| `J22009` | `group-falls-into-binding-pattern`                                   | a group ending in a statement that completes falls into `case Integer x:` with statements                                                                                     |
| `J22009` | `null-label-falls-into-binding-pattern`                              | an empty `case null:` falls into `case String s:` with statements                                                                                                             |
| `J22009` | `unnamed-patterns-fall-through`                                      | near miss: empty groups of unnamed patterns fall through, and a binding pattern follows a group ending in `break`                                                             |
| `J22009` | `group-completing-after-loop-falls-into-binding-pattern`             | a group ending in `while (n > 0)`, which completes, falls into `case Integer x:` with statements                                                                              |
| `J22009` | `switch-expression-group-falls-into-binding-pattern`                 | a switch expression's group that prints falls into `case Integer x: yield 1;`                                                                                                 |
| `J22009` | `guard-declares-variable`                                            | `case Integer _ when o instanceof Number num:` with statements, after a group that completes                                                                                  |
| `J22009` | `group-that-cannot-complete`                                         | near miss: a group ending in `while (FOREVER)` over a constant `true`, and switch expression groups that yield                                                                |
| `J22010` | `empty-binding-group-falls-into-next`                                | an empty `case String str:` group falls into `default: break;`                                                                                                                |
| `J22010` | `guard-declares-variable`                                            | an empty `case Integer _ when o instanceof Number num:` falls into `case String _:` with statements                                                                           |
| `J22010` | `binding-pattern-with-other-labels`                                  | `case Integer x, null ->`                                                                                                                                                     |
| `J22011` | `null-with-constant`                                                 | `case null, 1:`                                                                                                                                                               |
| `J22011` | `constant-with-null`                                                 | `case 2, null:`                                                                                                                                                               |
| `J22011` | `constant-with-pattern`                                              | `case 1, Integer x ->`                                                                                                                                                        |
| `J22011` | `null-default`                                                       | near miss: `case 1, 2:` and `case null, default:`                                                                                                                             |
| `J22012` | `variable-label-in-pattern-switch`                                   | `case EA ->` over `Object` with `EA` a `static final` field of an enum type                                                                                                   |
| `J22012` | `compound-selector-variable-label`                                   | a non-constant variable of type `T` used as a case label on a type-variable selector `<T extends Runnable>`                                                                   |
| `J22013` | `int-constant-on-object`                                             | `case 0:` as the trailing label-only case and `case K ->` with `K` an `int` constant, over `Object`                                                                           |
| `J22013` | `string-constant-on-charsequence`                                    | `case "x":` over `CharSequence`                                                                                                                                               |
| `J22013` | `compound-selector-incompatible-constant`                            | a `String` constant on `String & Serializable` and an `int` constant on `Number & Serializable`                                                                               |
| `J22013` | `compound-selector-guarded-constant-clean`                           | near miss: integral constants on `Integer & Serializable` are accepted by unboxing                                                                                            |
| `J22013` | `qualified-enum-constant-on-object`                                  | near miss: `case E.A ->` over `Object`                                                                                                                                        |
| `J22014` | `qualified-enum-label-below-21`                                      | `case E.A:` over an enum at release 20                                                                                                                                        |
| `J22014` | `qualified-enum-label-at-21`                                         | near miss: the same label at release 21                                                                                                                                       |
| `J22014` | `qualified-enum-label-force-preview`                                 | `case E.A:` at release 25 under `-XDforcePreview` with preview off; near miss: the same with `--enable-preview`                                                               |
| `J22015` | `field-label-in-enum-switch`                                         | `case EA ->` over the enum `E`, `EA` a `static final E` field                                                                                                                 |
| `J22016` | `empty-switch-expression`                                            | `switch (e) { }` as an expression over an enum with no constants                                                                                                              |
| `J22017` | `non-constant-int-label`                                             | `case i:` over an `int`, `i` an instance field                                                                                                                                |
| `J22017` | `non-constant-string-label`                                          | `case s:` over a `String`, `s` an instance field                                                                                                                              |
| `J22017` | `compound-selector-non-constant-label`                               | a non-constant `int` parameter label on an unboxable boxed intersection selector (`Integer & Serializable`)                                                                   |
| `J22017` | `captured-constant-local`                                            | near miss: `case host ->` in an anonymous or a local class's method, `host` a `final` local of the enclosing method with a constant initializer                               |
| `J22017` | `qualified-nested-constant`                                          | near miss: `case Renderer.ForMethodName.SYMBOL:` and `case Origin.Renderer.Plain.OTHER:`, constants named through a qualified type name                                       |
| `J22018` | `default-after-both-values`                                          | a `default` after `case true` and `case false` over a `boolean` and a `Boolean`                                                                                               |
| `J22018` | `default-before-both-values`                                         | near miss: a `default` after `case true` alone, and one before both labels                                                                                                    |
| `J22019` | `pattern-after-both-values`                                          | with preview features on, `case boolean b` after `case true` and `case false`                                                                                                 |
| `J22001` | `primitive-preview-not-exhaustive`                                   | with preview on, `boolean`/`Boolean` missing a value or guarded, and lossy widenings `int -> float`, `long -> double`, `Integer -> float`                                     |
| `J22001` | `primitive-preview-exhaustive`                                       | near miss: with preview on, `boolean`/`Boolean` with both values or `case boolean`, exact widenings `int -> long/double/Number`, `float -> double`, and `Integer -> int/long` |
| `J22003` | `primitive-pattern-dominated`                                        | with preview on, repeated narrowing patterns and dominance across types (`int` before `byte`, `Number` before `int`, `long` before `5`, `byte` before `(byte) 5`)             |
| `J22003` | `primitive-pattern-not-dominated`                                    | near miss: with preview on, non-exact ordering (`float` before `int` on `long`), `case int` before `default`/`Integer` on `Integer`, `byte` before `5`, and `+0.0` vs `-0.0`  |
| `J22004` | `primitive-duplicate-case`                                           | with preview on, repeated `boolean` constants, `long` overflow yielding a duplicate, and canonical `NaN` duplicates for `float` and `double`                                  |
| `J22006` | `primitive-duplicate-unconditional`                                  | with preview on, two unconditional patterns over primitive selectors (`long` then `int` over `int`; `Boolean` then `boolean` over `boolean`)                                  |
| `J22007` | `primitive-unconditional-and-default`                                | with preview on, `case double d` followed by `default` over a `float` selector                                                                                                |
| `J22012` | `primitive-variable-label`                                           | with preview on, a non-constant `long` variable label in a `switch (long)`                                                                                                    |
| `J22013` | `primitive-widening-constant`                                        | with preview on, widening constant labels (`int` on `long`, `long` on `float`, `float` on `double`)                                                                           |

## Failure paths

| Code                                 | Recovery                                            |
| ------------------------------------ | --------------------------------------------------- |
| `J22001`                             | type the switch best-effort                         |
| `J22002`                             | continue past the switch                            |
| `J22003`                             | keep the dead arm in the CFG                        |
| `J22004`                             | keep the later label's arm in the CFG               |
| `J22005`–`J22008`, `J22010`–`J22019` | keep every arm and suppress flow errors in the body |
| `J22009`                             | keep the pattern arm and continue flow analysis     |
