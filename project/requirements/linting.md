---
artifact: requirements
topic: linting
revised: 2026-12-28
---

# Linting requirements

## REQ-1280

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

A lint MUST be emitted from the existing stage query that already has
the facts it needs, never from a dedicated lint pass or query.

## REQ-1282

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/severity.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/severity_by_file.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs]

Diagnostic configuration MUST resolve a code's severity from the
`[[lint.overrides]]` entries that match the file, then from
`[lint.rules]`, then `[lint.categories]`, then `[lint.groups]`
(language-scoped or `xlint:` group > tier group > broad group, with the
more severe level winning on same-tier overlap and `"off"` losing to any
level), then `[lint]`; a `[lint.rules]` entry, a level or `off`, decides
its code before any `[lint.categories]` or `[lint.groups]` entry.

## REQ-1283

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person
- tests: [tests/crates/vlie-testsuite/tests/it/single_emitter.rs]

A built-in lint MUST NOT detect a condition that a compiler-parity
diagnostic already detects.

## REQ-1285

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-project-tests/tests/it/project_rule_schema.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/rules.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

`[lint.rules]` entries MUST accept either a level string (`"error"`,
`"warning"`, `"information"`, `"hint"`, or `"off"`) or a table with an
optional `level` key (same five values) and typed per-rule parameters
(`Bool`, `Int`, `String`, or `List` of strings).

## REQ-1286

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

Release v0.0.1 MUST NOT ship a `--fix` option on `vlie check`.

This v0.0.1 restriction no longer applies to later releases, which ship
`vlie check --fix` (`REQ-8881`–`REQ-8883`).

## REQ-1287

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

A `quickfix` code action implementation MUST live in the code-action
layer keyed by diagnostic code, not on the check that detects the
condition.

## REQ-1289

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs,
  tests/crates/vlie-compiler-options-tests/tests/javac_options.rs]

Where `.vlie.toml` neither names a javac warning's code under
`[lint.rules]`, turns its category off under `[lint.categories]`, nor
sets a group containing it under `[lint.groups]`, the analysis MUST
report the warning in a file exactly where javac 25, compiling the
file's compilation with its own javac arguments, enables the warning's
lint category: every category under `-Xlint` or `-Xlint:all`, none under
`-Xlint:none` and javac's defaults for the compilation's release and
preview setting otherwise, then each category an `-Xlint:<category>`
names on and each one only an `-Xlint:-<category>` names off, and the
`options` and `path` categories on unless `-Xlint:none` or
`-Xlint:-<category>` is given, because a user expects the IDE to warn as
their build does, and javac builds its root `Lint` that way
(`Lint.initializeRootIfNeeded`, `Options.isLintDisabled`).

## REQ-1290

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-9720]
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

When `.vlie.toml` sets a javac warning's code to a level or `"off"`
under `[lint.rules]`, sets its category `"off"` under
`[lint.categories]`, or sets a group containing it to a level or `"off"`
under `[lint.groups]`, the analysis MUST report the warning as the
configuration says, at that level in every compilation or in none,
whatever the compilation's `-Xlint` options, release and preview setting
say, because the configuration is the user's own and more specific than
the build they share.

## REQ-1292

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-1289]
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_nowarn_negative.java,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

Where `.vlie.toml` names neither a javac warning's code nor turns it or
its category off, and the javac arguments of a file's compilation pass
`-nowarn`, the analysis MUST NOT report the warning in the file unless
javac reports it as a mandatory warning—a warning of the `deprecation`
category other than J15017 IneffectiveDeprecatedAnnotation, of the
`removal`, `unchecked`, or `preview` category, or `sun.proprietary`—in
which case the compilation's `-Xlint` options decide whether it is
reported.

In javac 25, `Log.DefaultDiagnosticHandler.report` emits a warning under
`-nowarn` only when `JCDiagnostic.isMandatory` holds, and only `Check`'s
and `Preview`'s `MandatoryWarningHandler`s and `Check.checkSunAPI`
produce mandatory warnings. `Check.checkDeprecatedAnnotation` logs
`compiler.warn.deprecated.annotation.has.no.effect` as a plain warning.

## REQ-1293

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-1289]
- tests:
  [tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_build_doclint_narrower_access_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_unicode_included.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_normalized_link_included.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_normalized_link_excluded_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_included.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_excluded_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_dollar_literal_excluded_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_dollar_descendant_included.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_dollar_descendant_excluded_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_package_dollar_anchor_included.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocBadEntity_build_doclint_options.java]

Where `.vlie.toml` names neither a doclint diagnostic's code nor turns
it or its category off, the analysis MUST report a doclint diagnostic of
the `syntax` group (J28001 to J28018), the `missing` group (J28019 to
J28022) or the `reference` group (J28023 to J28033) in a file exactly
where the javac arguments of the file's compilation enable that group
for declarations of every access level in the file's declared package,
and none elsewhere, because javac 25 runs doclint only under `-Xdoclint`
or an `-Xdoclint:` other than `none` alone (`Arguments.getDocLintOpts`),
and doclint's `Messages.Options.isEnabled` decides each group and access
level from `all`, a group, or a `-group`, each at `private` unless an
`/access` suffix or a leading `-` narrows it, while Vlie's doclint
checks read every declaration's comment whatever its access.

## REQ-6227

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/severity.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/severity_by_file.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_project_config.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/lint.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-salsa-tests/tests/it/lint_scope.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostics_contract.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs,
  tests/crates/vlied-tests/tests/it/output_list_groups_contract.rs,
  tests/crates/vlie-tests/tests/it/list_groups.rs]

Project configuration in `.vlie.toml` MUST support enabling, disabling,
and setting severities for diagnostics by named groups (including broad
subject/tier groups, language-scoped groups, theme slugs, library packs,
and plugin IDs, both globally and per path glob), and every analysis
stage, check visitor, and extension hook whose emitted diagnostics are
disabled for a file MUST be skipped before execution with zero analysis
work performed.

## REQ-7112

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: evaluation
- tests: [tests/crates/vlied-tests/tests/it/body_edit.rs,
  crates/tools/vlie-bench/src/bench/edit.rs]

When a file changes, the engine MUST recompute the changed file's engine
diagnostics incrementally in under 50 ms.

## REQ-7116

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural

When a Starlark rule exceeds its time budget, the engine MUST stop the
rule and discard the rule's partial results.

## REQ-7117

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural

When a Starlark rule exceeds its time budget, the language server MUST
show the user a dimmed diagnostic stating that the rule timed out.

## REQ-7140

- class: functional
- status: approved
- revised: 2026-12-28
- verification: judgement
- verifier: person
- tests: [tests/crates/vlie-analysis-tests/tests/split_regression.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/suppression.rs,
  tests/crates/vlie-analysis-tests/tests/it/source_comment_suppressions.rs,
  crates/analysis/vlie-analysis-suppression/src/suppression/xml.rs,
  tests/diagnostics/java/50-unused-code/LineMarkers.java,
  tests/diagnostics/kotlin/50-unused-code/LineMarkers.kt]

Each bug pattern MUST have exactly one implementation in Vlie, in either
the engine or a Starlark rule.

## REQ-7147

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural

When a project contains a `.spotbugs-exclude.xml` or `pmd-ruleset.xml`
file, Vlie SHOULD offer to migrate that configuration to `.vlie.toml`.

## REQ-7200

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural

The analyzer MUST report the errors and warnings that javac reports for
the same Java source, because users expect compilation diagnostics as
table stakes.

## REQ-7204

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

A user SHOULD be able to map any configurable diagnostic rule to any
severity level so a project can match the configuration of its existing
CI tools, while any diagnostic whose reference-compiler counterpart is
an error MUST remain fixed at error severity and cannot be downgraded or
disabled.

## REQ-7205

- class: non-functional
- status: approved
- revised: 2026-09-27
- verification: evaluation

The analyzer SHOULD report inspection results on source as it is edited,
without a compiled bytecode step or a whole-project batch run.

## REQ-7250

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural

The first tier of Java library inspections MUST cover JUnit 5, SLF4J,
Lombok, and JPA/Hibernate entity mapping, because these libraries are
universal in Java projects and their checks need only annotation,
signature, and class-structure analysis.

## REQ-7251

- class: non-functional
- status: approved
- revised: 2026-09-27
- verification: judgement
- verifier: person

Library inspections SHOULD load as plugins separate from the analyzer
core, so a user pays only for the inspections relevant to the project's
dependencies.

## REQ-7253

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural

A user SHOULD be able to configure the severity of every library
inspection in a project configuration file.

## REQ-7254

- class: functional
- status: approved
- revised: 2026-09-27
- verification: static

Each library inspection SHOULD reference the source of its rule, whether
a JLS section or the library's documentation, for user education.

## REQ-7255

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural

Library inspections SHOULD offer `quickfix` code actions that add an
annotation, change visibility, or fix a placeholder count wherever the
inspection's finding admits one.

## REQ-7256

- class: non-functional
- status: approved
- revised: 2026-09-27
- verification: evaluation

Library inspections SHOULD report at keystroke latency in the editor
without running a JVM.

## REQ-8910

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

The Java analyzer SHOULD report, at Warning severity, every
`javac -Xlint` warning category (such as deprecation, unchecked,
rawtypes, cast, divzero, empty, fallthrough, finally, overrides, serial,
static, and this-escape), so no class of javac-warning-eligible code is
reported clean.

## REQ-8911

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

The Kotlin analyzer SHOULD report, at Warning severity, every warning
category of the Kotlin compiler's `WARNING` catalog, so no class of
warning-eligible Kotlin code in the Kotlin compiler's diagnostics test
data is reported clean.

## REQ-8913

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Kotlin deprecation-tier warnings that become errors under `-progressive`
or a newer language feature SHOULD escalate per feature rather than
being hard-coded as warnings.

## REQ-8915

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The analyzer SHOULD report the IDE-only warnings with no compiler
equivalent: unused imports, redundant imports (same package,
`java.lang`, or duplicate), and a package that does not match the source
directory.

## REQ-8916

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Every built-in Lint-category check MUST be a configurable diagnostic
emitted from an existing stage, with at least three gold fixtures: a
positive case, a near miss, and a config-disabled case.
