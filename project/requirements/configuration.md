---
artifact: requirements
topic: configuration
revised: 2026-12-19
---

# Configuration requirements

## REQ-3300

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-common/src/counters.rs]

`vlie check` MUST use the first `.vlie.toml` found walking upward from the checked project directory.

## REQ-3301

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-common/src/counters.rs]

When no `.vlie.toml` is found, `vlie check` MUST run with permissive built-in defaults (nothing disabled, no overrides, latest language versions) and report no error.

## REQ-3302

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-common/src/counters.rs]

When `.vlie.toml` has malformed TOML syntax or a `[lint.categories]` or `[lint.rules]` value other than `"error"`, `"warning"`, `"suggestion"`, `"hint"`, or `"off"`, configuration loading MUST fail with a message naming the offending key, and the caller halts rather than running with a partial configuration.

## REQ-3303

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-common/src/counters.rs]

When `.vlie.toml` contains an unknown table or key, configuration loading MUST accept the file and ignore that key.

## REQ-3304

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

For a configurable diagnostic, severity resolution MUST apply the most specific configured level: a `[lint.rules]` entry for its code, else a `[lint.categories]` entry for its category, else `[lint].severity` and `[lint].enabled`, else the code's own default.

## REQ-3306

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ArrayDimensionMissing.java, tests/diagnostics/java/01-syntax/ExpectedLambdaParam_003.java, tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

`[lint.rules]` MUST key each override by diagnostic code, such as `"J08001"`, as `DiagnosticKind::code()` returns it.

## REQ-3307

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-common/src/counters.rs]

`[lint.categories]` MUST key each override by the kebab-case form of a category name from the diagnostics category table, such as `nullability` or `smart-casts`.

## REQ-3308

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When `.vlie.toml` and `.editorconfig` both set a formatting property, the `.vlie.toml` value MUST win.

## REQ-3309

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-common/src/counters.rs]

At the default `[analysis] memo_scale = 1`, analysis MUST leave every query's declared memoization capacity as compiled and set no capacity.

## REQ-3310

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-common/src/counters.rs]

The `.vlie.toml` parser MUST NOT depend on Salsa or on the `vlie` binary crate, so the LSP server can reuse it.

## REQ-3311

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-workspace/src/bootstrap.rs, crates/vlie-workspace/src/config.rs]

When `[project]` sets `java_version` or `kotlin_version`, that value MUST become the default language version while per-module versions detected from Gradle or Maven keep precedence.

## REQ-3312

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-common/src/counters.rs]

A diagnostic that configuration disables MUST NOT reach an output formatter, and a diagnostic whose severity configuration overrides is displayed at its resolved severity.
