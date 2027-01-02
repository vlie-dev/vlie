---
id: SPC-0780
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-0511,
    REQ-0512,
    REQ-0513,
    REQ-0514,
    REQ-0515,
    REQ-0520,
    REQ-3400,
    REQ-3402,
    REQ-3403,
    REQ-3405,
    REQ-3406,
    REQ-3407,
    REQ-3408,
    REQ-3409,
    REQ-3410,
    REQ-3411,
    REQ-3412,
    REQ-3413,
    REQ-3416,
    REQ-3425,
    REQ-3428,
    REQ-3431,
    REQ-0800,
    REQ-7700,
    REQ-7701,
    REQ-7703,
    REQ-7707,
    REQ-7708,
    REQ-7750,
    REQ-7751,
    REQ-7752,
    REQ-7753,
    REQ-7754,
    REQ-7756,
    REQ-7907,
    REQ-9200,
    REQ-9202,
    REQ-9205,
  ]
---

# Diagnostic code scheme and catalog contract

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                               |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Live**                                                                                                                                                                                                                                                                                            |
| Owning crates / modules | `vlie-diagnostics::diagnostics` (`mod.rs`, `category.rs`, `descriptor.rs`, `diagnostic.rs`, `kind.rs`, `meta/mod.rs`, `severity.rs`, `suppression.rs`), `vlie-analysis-symbols` (`suppression.rs`), `vlie-analysis` (`driver.rs`), `vlie-lsp::diagnostics`, `crates/app/vlied-output/src/output.rs` |

The `<Lang><MM><NNN>` code format, theme numbering (`Category` /
`ThemeKind`), single-source `diagnostics!` descriptor table, severity
and consumer mappings, inline suppression, and automated catalog
invariant tests are implemented and enforced in CI.

## Scope

This specification defines how Vlie identifies every built-in
diagnostic, groups diagnostics into subject themes, assigns default
severities and consumer mappings, defines each diagnostic once in code
and in the catalog, and preserves code stability across releases.
Per-theme code cards live in the Java (`SPC-1000`) and Kotlin
(`SPC-1500`) diagnostics catalogs; the runtime `Diagnostic` struct lives
in `SPC-0230`; stage composition and suppression mechanics live in
`SPC-0240`; lint configurability and `.vlie.toml` live in `SPC-0250` and
`SPC-0770`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Code format and theme bands

Every built-in diagnostic code has the format `<Lang><MM><NNN>` (for
example, `J13006` or `K12012`), carrying no severity letter (`REQ-3416`,
`REQ-3428`). Numeric Vlie codes stay decoupled from compiler keys (which
are internal, umbrella-shaped, and renamed across compiler versions) and
avoid kebab-case aliases that would double the stable identifier
surface:

- `<Lang>`: `J` for Java or `K` for Kotlin. Java and Kotlin catalogs are
  completely separate and never merged or cross-referenced (`REQ-3402`,
  `REQ-7703`), so each language evolves independently without one code
  straddling two type systems or differing compiler severities (for
  example, unreachable code is an `Error` in `javac` as `J20001` and a
  `Warning` in `kotlinc` as `K20003`, and `K03007` has no Java twin
  because duplicate Java top-level declarations are reported by
  `J05001`). Messages, examples, and recovery are authored per language
  even when analogous concepts share a theme `MM`; promoting a
  language-specific code to shared is safer than splitting a shared code
  after release. Re-evaluate separation only if the
  no-shared-semantic-codes constraint is lifted or if paired Java and
  Kotlin cards for analogous concepts persistently drift out of sync in
  message or recovery so duplication costs exceed independence.
- `<MM>` records the two-digit subject theme at assignment, independent
  of the detecting stage (`REQ-3413`). A theme number has the same
  meaning in both languages.
- `<NNN>`: three-digit sequence number (`001`–`999`) assigned when a
  diagnostic is implemented and finalized (`REQ-3403`). Three digits
  accommodate compiler-rule themes that exceed 99 codes (for example,
  Java syntax theme `01` holds 101). Unimplemented catalog entries use
  the pending marker `<Lang><MM>NNN` (`REQ-0512`).

`Category` (`crates/base/vlie-diagnostics/src/diagnostics/category.rs`)
identifies the subject used for configuration. By default,
`DiagnosticKind::category` is the theme that the code’s original `MM`
names, which the descriptor table looks up at compile time, so a code of
another form or whose digits name no theme fails the build. A descriptor
can name a different current theme with `theme = ...` while preserving
the original identifier (`REQ-3416`, `REQ-9202`). The `themes!` table
defines the following bands. Whether a theme holds compiler rules or
advisories is internal to the crate, and its public form is the groups
of `DiagnosticGroup` (`all-advisories`, `compiler-warnings`).

| `MM` band                      | `ThemeKind`                          | Defined themes in `Category::ALL`                                        | Purpose                                                                                                                                        |
| ------------------------------ | ------------------------------------ | ------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `00`–`33` (`34`–`39` reserved) | `CompilerRule`                       | 34 themes (`00-lexical` through `33-compilation`)                        | Mirrors `javac` or `kotlinc` errors and warnings                                                                                               |
| `40`–`49`                      | `Advisory`                           | 10 themes (`40-equality-and-comparison` through `49-exception-handling`) | Probable bugs                                                                                                                                  |
| `50`–`54` (`55`–`59` reserved) | `Advisory`                           | 5 themes (`50-unused-code` through `54-simplifiable-library-calls`)      | Redundancy and simplification                                                                                                                  |
| `60`–`64` (`65`–`69` reserved) | `Advisory`                           | 5 themes (`60-naming-conventions` through `64-idiomatic-library-calls`)  | Style and idioms                                                                                                                               |
| `70`–`74` (`75`–`79` reserved) | `Advisory`                           | 5 themes (`70-performance` through `74-security`)                        | Performance, concurrency, resources, serialization, and security                                                                               |
| `80`–`83` (`84`–`89` reserved) | `Advisory`                           | 4 themes (`80-legacy-api-migration` through `83-design`)                 | API usage, migration, documentation comments, and design                                                                                       |
| `90`–`99`                      | `None` (`Category::Internal`)        | Not in `Category::ALL` (`J90001`, `K90001`, `J90002`, `K90002`)          | Internal Vlie failures surfaced on recovered stage or unit panics, unsettled constraint incorporation, and depth-limit truncation (`REQ-9888`) |
| —                              | `None` (`Category::Custom(SmolStr)`) | Not in `Category::ALL`                                                   | Placeholder for extension rule categories; unused by built-in diagnostics (`REQ-3411`)                                                         |

A numbered theme holds either compiler rules (`00`–`39`) or advisories
(`40`–`89`), with the compilation theme `33` also holding Vlie-only
codes `J33058` and `J33061`–`J33063`. Compiler-rule themes `28`
(`documentation-comment-syntax`), `29`
(`unused-and-redundant-code-warnings`), `30` (`deprecation-and-opt-in`),
`31` (`serialization-rules`), `32` (`suspicious-construct-warnings`),
and `33` (`compilation`) all carry active codes; in the advisory range
(`40`–`83`), themes `43` (`J43001`–`J43006`), `46` (`K46001`), `50`
(`J50001`–`J50003`, `K50001`) and `54` (`J54001`–`J54006`) carry active
codes. An advisory theme aims to hold at most ~60 codes per language
because larger groups mix rules a user wants to keep with rules a user
wants to silence, making the theme switch too coarse; growing past ~60
signals splitting the theme, and cross-cutting toggles across subjects
belong in a separate tag or preset grouping rather than coarsened
subject themes.

### Severity levels and consumer mappings

Default severity is a descriptor field (`LevelRule`), never encoded in
the code string (`REQ-3416`), so correcting a level renames no code.
`the_level_of_a_diagnostic_is_no_part_of_its_code` and
`changing_a_theme_preserves_the_assigned_code` hold the table to it: two
codes of one theme differ in level, and changing a diagnostic's current
theme preserves its assigned code. `DiagnosticIdentity` derives the
original theme from the code and applies the descriptor's optional theme
override. A level may depend on a Kotlin language feature the file
enables (`LevelRule::Gated`, `REQ-3418`), resolved per file by
`vlie_salsa::diagnostic_level` (`SPC-0230`). A condition reported by
`javac` or `kotlinc` as a warning defaults to `Warning`, never `Error`
(`REQ-9200`): `K03006` (`OPERATOR_RENAMED_ON_IMPORT`) and `K11010`
(`TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED`) are warnings, and `K01066`
(`WRAPPED_LHS_IN_ASSIGNMENT`) is a warning until the file enables
`ForbidParenthesizedLhsInAssignments`. Every consumer maps the four
`Severity` variants consistently (`REQ-3410`):

| `Severity`    | LSP `DiagnosticSeverity` (`vlie-lsp::diagnostics`) | CLI `--fail-on` (`crates/app/vlied/src/command.rs`) | Plain / JSON label (`crates/app/vlied-output/src/output.rs`) | SARIF 2.1.0 level (`crates/app/vlied-output/src/output.rs`, `REQ-3228`) | GitHub Actions (`crates/app/vlied-output/src/output.rs`, `REQ-8857`) | GitLab Code Quality (`crates/app/vlied-output/src/output.rs`, `REQ-8857`) |
| ------------- | -------------------------------------------------- | --------------------------------------------------- | ------------------------------------------------------------ | ----------------------------------------------------------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| `Error`       | `Error` (1)                                        | Non-zero (default `--fail-on error`)                | `error`                                                      | `error`                                                                 | `error`                                                              | `major`                                                                   |
| `Warning`     | `Warning` (2)                                      | Zero by default                                     | `warning`                                                    | `warning`                                                               | `warning`                                                            | `minor`                                                                   |
| `Information` | `Information` (3)                                  | Zero by default                                     | `information`                                                | `note`                                                                  | `notice`                                                             | `info`                                                                    |
| `Hint`        | `Hint` (4)                                         | Zero by default                                     | `hint`                                                       | `note`                                                                  | `notice`                                                             | `info`                                                                    |

`DiagnosticKind::configurable_at`
(`crates/base/vlie-diagnostics/src/diagnostics/meta/mod.rs`) keeps hard
compiler errors and `Category::Internal` diagnostics fixed so users
cannot silence them (`REQ-3425`), judged at the file's level before
configuration, so a feature-gated diagnostic is configurable where it is
a warning and fixed where it is a compiler error. Compiler-mirror
warnings (`Counterpart::Javac` / `Counterpart::Kotlinc`), option-gated
compiler diagnostics (such as `-Xdoclint`), and `Counterpart::VlieOnly`
advisories are configurable; setting `[lint].enabled = false` turns off
`VlieOnly` advisories while leaving compiler-mirror warnings enabled
(`REQ-3431`).

### Single-source descriptor table and catalog cards

Every built-in diagnostic is defined once in the `diagnostics!` macro
table in `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`
(`REQ-3415`):

- Each entry declares its `DiagnosticKind` variant, code string,
  mandatory compiler counterpart (`javac[...]`, `kotlinc[...]`, or
  `vlie_only`; an entry without one doesn't compile), message template
  with `{0}`/`{1}` positional placeholders rendered once by
  `Diagnostic::message` (`REQ-0514`, `REQ-3423`), optional `level`
  (defaults to `LevelRule::Fixed(Severity::Error)`;
  `level = Warning => Error @ "Feature"` declares a `LevelRule::Gated`
  level), optional `tag` (`Unnecessary` or `Deprecated`), optional
  `lint` category with an optional `mandatory` marker, optional
  `default = off`, optional `doclint` group, optional `stage`
  (`JavacStage`), and optional `suppress = [Tool: "name", ...]`
  (`SuppressionTool`, `SuppressionName`), and optional `params`
  (`RuleParamSpec`).
- `diagnostics!` generates `DiagnosticKind::ALL`, `code`, `name` (the
  Rust variant identifier), `message`, `level_rule`, `counterpart`,
  `enabled_by_default`, `mandatory_javac_warning`, `doclint_group`,
  `tag`, `javac_lint`, `javac_stage`, `suppression_names`, `params`,
  `category`, and `from_code`.
- `crates/base/vlie-diagnostics/src/diagnostics/suppression.rs` holds
  `SuppressionName`, a declared name with the tool that owns it, and
  decides which spellings in an annotation (`matches_annotation`) or a
  comment marker (`matches_marker`) stand for it. A diagnostic asks only
  the few names its own descriptor declares.
- `crates/base/vlie-diagnostics/src/diagnostics/meta/mod.rs` provides
  derived methods (`language`, `default_severity`, `level`,
  `kotlinc_extra_warning`, `kotlinc_experimental_checker`,
  `configurable`, `configurable_at`, `suppressed_by_lint_or_code`,
  `suppressed_by_kotlinc_or_code`, `suppressed_by_comment`,
  `suppressed_by_android_lint`, `suppressed_by_marker`).
- Unit tests in
  `tests/crates/vlie-diagnostics-tests/tests/it/catalog.rs`,
  `defaults.rs` and `suppression.rs` beside it enforce that every
  descriptor states every field with a non-empty, language-appropriate
  counterpart, code uniqueness, theme/language agreement,
  counterpart/theme-kind agreement (with `J33058`, `J33061`, `J33062`,
  and `J33063`, Vlie-only compilation advisories and notices in theme
  `33`, as exceptions), advisory-theme isolation from compiler mirrors,
  Java warning lint-category requirements, default state, mandatory and
  doclint agreement with `javac`, that no Kotlin counterpart names a
  retired K1 diagnostic (`REQ-7710`), that every gated level names a
  known Kotlin feature, that every declared suppression name is
  non-empty ASCII without whitespace or commas, does not collide with a
  Vlie code, javac lint category, or kotlinc name of a different kind,
  and silences its own kind, that no descriptor names a compiler key
  twice, and the 999-code-per-theme ceiling.

Catalog cards in the Java and Kotlin theme specifications follow a
uniform contract:

- An implemented, finalized card uses `## <Code> <Name>` with no
  separator (`REQ-0511`) and states its trigger condition, message,
  detection (Vlie's own stage, model, and predicate, with any compiler
  key in a trailing `Compiler ref:` clause), emitting stage, and
  recovery (poison value, sibling isolation, and fix metadata)
  (`REQ-7750`, `REQ-7751`, `REQ-7756`). Theme specifications in the
  Wave-7 format record concrete recovery (poison values and sibling
  isolation) in a theme-level `## Failure paths` section rather than
  repeating a per-card `Recovery:` field.
- A reserved card uses the pending marker `<Lang><MM>NNN` with a
  `> **Reserved.**` note naming its blocker (`REQ-0512`, `REQ-7907`).
  Diagnostics that the current infrastructure cannot detect soundly stay
  reserved with a named blocker rather than shipping
  false-positive-prone approximations, and type-dependent checks do not
  ship as structural text approximations across typealiases and imports.
  The gold harness wires both the detected JDK runtime image and the
  Kotlin standard library (`tests/crates/vlie-gold/src/lib.rs`), making
  stdlib types available in gold tests (`REQ-0520`).
- Duplicate same-language cards are collapsed to one canonical card with
  a cross-reference (`REQ-7754`); Java and Kotlin cards are never merged
  across languages (`REQ-7703`).

### Emission, recovery, and range rules

Each diagnostic condition has one owning stage (`REQ-0515`, `REQ-3407`,
`REQ-7752`, `REQ-7753`), either as a model by-product
(`lexer_diagnostics`, `parse`, `file_import_map`, `infer_body`) or from
an analysis pass (`syntax_check_diagnostics` in `vlie-parse-queries`,
`flow_diagnostics` in `vlie-cfg-queries`, `semantic_diagnostics` /
`compilation_diagnostics` / `class_file_diagnostics` in
`vlie-analysis`). A small set of codes emit from two stages, and
`all_diagnostics` keeps the first report of each: `J06010` and the Java
version-gate codes. `J90002` and `K90002` come from the parser and from
body lowering, each for the nesting it stops at, and every report is
kept. Two more codes have two emitters that check different constructs,
so they never report the same one: `K04002` comes from inference for a
use and from the import map for an import (`SPC-1550`), and `K21002`
comes from flow analysis for a local or a parameter and from inference
for a property, a Java field, an enum entry and the implicit `it`
(`SPC-1720`).

- Resolution and type failures produce absorbing `ResolvedName::Error`
  and `TypeKind::Error` values so one root cause emits one diagnostic
  while sibling nodes continue to be analyzed (`REQ-3408`). When two
  checks could fire on one root cause, the less precise check defers to
  the more precise diagnostic (for example, `SuperIsNotAnExpression`
  accepts `super?.` for `K12003`; `K16001` precedes the supertype-kind
  and final-class codes of the supertype list (`K13002`,
  `K13013`–`K13018`); `K13012` defers abstract `super` calls to
  `K07005`; `K04003` defers unreadable properties to `K04002`, the
  property of a hidden Java getter included). Deferral couples the less
  precise check to the precise check's coverage, so regression fixtures
  pin each deferred pair to single-reporting; stop deferring if the
  reference compiler (`javac` or `kotlinc`) itself reports both
  diagnostics for that root cause.
- `Diagnostic::new` and `Diagnostic::with_args` enforce
  `!range.is_empty` via `debug_assert!` only (not in release builds,
  `REQ-3405`). `InferenceContext::expr_range`
  (`crates/infer/vlie-inference-context/src/lib.rs`) intentionally
  returns an empty `TextRange::default` for synthetic or desugared
  expressions because callers rely on emptiness as a
  synthetic-expression detection signal. Every diagnostic emitter on
  expressions therefore resolves ranges through
  `InferenceContext::expr_diagnostic_range`, which checks in order: (1)
  non-empty `expr_range`, (2) `BodySourceMap::report_site`
  (`crates/frontend/vlie-hir-model/src/source_map.rs`, for precise
  per-construct overrides such as enhanced-`for` `next`,
  try-with-resources `close`, and the call or access inside a Kotlin
  safe call), and (3) a receiver/`LocalRef` walk (`Call.receiver`,
  `FieldAccess.receiver`, and `LocalRef` -> `binding_range`). This
  eliminates zero-width diagnostics that editors and CLI users cannot
  see or act on; ancestor fallback ranges can be wider than the
  synthesized call, so constructs needing a tighter anchor register an
  entry in `BodySourceMap::report_site`.
- Two explicit constructors produce empty ranges where a condition
  genuinely has no source span: `Diagnostic::at_point(kind, offset)` for
  missing tokens and EOF (`REQ-5354`), and
  `Diagnostic::of_compilation(kind, args)` at offset `0` for
  compilation-level diagnostics (`REQ-9996`, `REQ-9997`).

### Stability, granularity, and suppression

- Finalized codes never change meaning, and a retired code is never
  reused (`REQ-3400`, `REQ-0800`; `SPC-0785`); splits or merges retain
  the old code as deprecated alongside the new ones (`REQ-3406`).
- Structurally distinct conditions receive distinct codes with static
  message templates rather than umbrella codes differentiated by
  free-text arguments, while a condition the reference compiler reports
  under the same rule as an existing code extends that code instead of
  minting a redundant code (for example, primary- and
  secondary-constructor violations share
  `K14005 KConstructorInObjectOrInterface`) (`REQ-7707`, `REQ-7708`,
  `REQ-9205`). Each distinct condition has its own code and a static
  message template. A catalog test rejects a template that carries its
  condition in a placeholder after a colon, and a source test rejects an
  emitter that passes a string literal as a diagnostic argument unless a
  review lists it as a displayed name, type, modifier or connective;
  only the failure-detail templates of `J06009`, `J33010`, `J33047`,
  `J33053`, `J33058`, `J90001`, and `K90001` forward free text
  (`REQ-9205`). Because Vlie serves as an IDE and AI context provider,
  codes are split per actionable `quickfix` code action and
  machine-readable context payload rather than collapsed to `javac` or
  `kotlinc` compiler-key groupings: beyond splitting `javac`'s
  `prob.found.req` and `cant.apply.symbol` by `compiler.misc.*` reason
  fragment, Vlie splits `kotlinc`'s string-payload
  `INFERENCE_ERROR`/`NEW_INFERENCE_ERROR` into structured theme-10
  sub-codes (`K10001`–`K10009`), places nullability-caused mismatches in
  theme `12` (`K12001`, `REQ-7709`), and splits `SMARTCAST_IMPOSSIBLE`
  (theme `17`), `UNRESOLVED_REFERENCE` (theme `06`), and
  `INVISIBLE_REFERENCE` (theme `04`) by cause. Split codes may share a
  compiler key narrowed by `key(fragment)`/`key[kind]` or carry no
  single compiler key (`vlie_only` or omitted `Compiler ref:`).
  Re-evaluate a split if split codes under one compiler key yield no
  distinct `quickfix` code action or context payload, if
  cross-validation against `javac`/`kotlinc` shows per-fragment codes
  misattribute causes more often than the umbrella code, if catalog
  navigation cost outweighs independent toggling, or if compilers merge
  two conditions into one rule.
- Inline suppression (`SPC-0240`) matches Vlie codes exactly in Java
  `@SuppressWarnings`, Kotlin `@Suppress`, `@SuppressLint`, and
  `// noinspection` (`REQ-3412`). Java annotations also match the
  descriptor's javac lint category subject to the category exceptions
  (`REQ-3434`), `"all"` for configurable `vlie_only` diagnostics, and
  declared suppression names and tool forms case-sensitively
  (`REQ-7140`). Kotlin annotations also match `Counterpart::Kotlinc`
  names ignoring ASCII case (`REQ-3427`), `"warnings"` and `"infos"` for
  the diagnostics with a kotlinc counterpart at that per-file level,
  `"all"` for configurable `vlie_only` diagnostics, and declared
  suppression names and tool forms case-sensitively. `@SuppressLint`
  matches Vlie codes and declared `AndroidLint` names, and
  `// noinspection` matches Vlie codes and declared `Vlie` or
  `AndroidLint` names. These matches require a configurable per-file
  base level (`REQ-3425`), except that Kotlin `@Suppress` silences
  invisible-access errors (`K04002`–`K04004`), `K13005` and `K15001` by
  their kotlinc names (`SPC-0240`). Same-line and range markers match
  only configurable `vlie_only` diagnostics, using the owning tool of
  declared names for foreign markers and the comment vocabulary for
  `// vlie:ignore` (`SPC-0240`).

### Corpus coverage tracking

`DiagnosticKind::ALL` serves as the catalog denominator for
`cargo xtask check-corpus`, which reports which implemented codes were
observed vs. unexercised across corpus projects without hardcoding
catalog totals.

## Failure paths

Invalid CLI arguments, unreadable configuration files, missing
toolchains, or unavailable external tools return structured non-zero
exit statuses and actionable error messages rather than panicking.
Partial workspace or per-file failures isolate the failing unit and
report diagnostics cleanly.
