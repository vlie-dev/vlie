---
artifact: requirements
topic: configuration
revised: 2027-01-02
---

# Configuration requirements

## REQ-3300

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/commands/smoke/configuration_discovery_check_precedence.json,
  tests/commands/smoke/check_config_flag_loads_an_explicit_vlie_toml_path.json]

`vlie check` MUST use the first `.vlie.toml` found walking upward from
the checked project directory. Unless an explicit configuration is
selected, formatting MUST select the nearest configuration per target.
The cache MUST publish a parsed section only for the current file
generation. Shared cache locks MUST NOT cover file loading, parsing, or
observer callbacks.

## REQ-3301

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/compiler.rs,
  tests/commands/smoke/configuration_discovery_check_precedence.json]

When neither an ancestor `.vlie.toml` nor a user configuration file is
found, `vlie check` MUST run with permissive built-in defaults (nothing
disabled, no overrides, latest language versions) and report no error.

## REQ-3302

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-config-tests/tests/it/configuration.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/compiler.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/lint.rs,
  tests/crates/vlie-project-tests/tests/it/project_rule_schema.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/rules.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/sync.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/commands/smoke/check_halts_with_exit_2_on_malformed_vlie_toml.json,
  tests/commands/smoke/configuration_discovery_check_precedence.json]

When `.vlie.toml` has malformed TOML syntax, a `[lint.groups]` or
`[lint.categories]` value other than `"error"`, `"warning"`,
`"information"`, `"hint"`, or `"off"`, a `[lint.rules]` entry that is
neither one of those level strings nor a valid rule table (with an
optional `level` key of those five values and typed parameters), or an
unknown or mistyped parameter for a built-in rule, a mistyped or
unsupported compiler analysis option, an invalid glob in
`[lint].exclude`, or an invalid `[[lint.overrides]]` entry (named by its
position), configuration loading MUST fail with a message naming the
file and the offending key, and the caller halts rather than running
with a partial configuration.

## REQ-3303

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/compiler.rs,
  tests/crates/vlie-project-tests/tests/it/project_rule_schema.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/rules.rs]

When `.vlie.toml` contains an unrecognized top-level table or an
unrecognized structural field inside a fixed-schema section,
configuration loading MUST accept the file and ignore it (warning on
unrecognized `[starlark]` keys and on the user-only `[daemon]` table).
Dynamic map sections apply their own entry rules: `[lint.categories]`
rejects unknown category slugs (`InvalidSetting::UnknownCategory`),
built-in `[lint.rules."<code>"]` tables reject unknown parameter keys
(`InvalidSetting::InvalidRuleParam`), and extension
`[lint.rules."<code>"]` tables retain arbitrary parameter keys whose
values map to `RuleParamValue` while rejecting unsupported value types
(`InvalidSetting::InvalidRuleParam`).

## REQ-3304

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/diagnostics/kotlin/50-unused-code/PathOverridesSetGroupAndRule.kt,
  tests/diagnostics/kotlin/50-unused-code/ExcludedPathKeepsErrorsDropsLints.kt,
  tests/diagnostics/java/50-unused-code/PathOverridesSetGroupAndRule.java,
  tests/diagnostics/java/50-unused-code/ExcludedPathKeepsErrorsDropsLints.java,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs]

A configurable diagnostic MUST be off in a file `[lint].exclude`
selects, whatever any other setting says. In any other file, severity
resolution MUST apply the most specific configured level: a setting of a
matching `[[lint.overrides]]` entry (rule, then category, then the most
specific group, by the order of group specificity below, the later entry
winning between settings of equal rank), else a `[lint.rules]` entry for
its code, else a `[lint.categories]` entry for its category, else a
`[lint.groups]` entry for a group containing its code (language-scoped
or `xlint:` group > tier group > broad group, with the more severe level
winning on same-tier overlap and `"off"` losing to any level), else
`[lint].severity` and `[lint].enabled`, else the code's own default.

## REQ-3306

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

`[lint.rules]` MUST key each override by diagnostic code, such as
`"J08001"`, as `DiagnosticKind::code()` returns it.

## REQ-3307

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs]

`[lint.categories]` MUST key each override by the kebab-case form of a
category name from the diagnostics category table, such as `nullability`
or `smart-casts`.

## REQ-3308

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/commands/smoke/fmt_applies_language_tables_and_editorconfig_per_file.json]

When `.vlie.toml` and `.editorconfig` both set a formatting property,
the `.vlie.toml` value MUST win.

## REQ-3309

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs]

At the default `[analysis] memo_scale = 1`, analysis MUST leave every
query's declared memoization capacity as compiled and set no capacity.

## REQ-3310

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/compiler.rs]

The `.vlie.toml` parser MUST NOT depend on Salsa or on the `vlie` binary
crate, so the LSP server can reuse it.

## REQ-3311

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_detected_versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs]

When `[project]` sets `java_version` or `kotlin_version`, that value
MUST become the default language version while per-module versions
detected from Gradle or Maven keep precedence.

## REQ-3312

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs]

A diagnostic that configuration disables MUST NOT reach an output
formatter, and a diagnostic whose severity configuration overrides is
displayed at its resolved severity.

## REQ-3313

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_formatting.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_imports.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_file_moves.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_layout.rs,
  tests/crates/vlie-formatter-tests/tests/it/import_layout_contract.rs,
  tests/crates/vlie-ide-tests/tests/core/imports_rewrite_tests.rs,
  tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs,
  tests/commands/smoke/check_json_fixes_follow_the_projects_format_settings.json,
  tests/commands/smoke/check_json_import_fix_follows_the_static_import_placement.json,
  tests/commands/smoke/check_stops_on_an_invalid_format_setting.json,
  tests/commands/smoke/fmt_organize_imports_applies_the_on_demand_thresholds.json]

`.vlie.toml` MUST accept a shared `[format]` table and `[format.java]`
and `[format.kotlin]` language tables with `indent_style`,
`indent_width`, `line_width`, `trim_trailing_whitespace`,
`insert_final_newline`, and `trim_final_newlines`, and import-ordering
keys `static_imports` (`"last"` or `"first"`, Java) and `alias_imports`
(`"sorted"` or `"last"`, Kotlin), and the integer thresholds
`on_demand_threshold` and `static_on_demand_threshold` (`1` to `999`,
Java), where the other language's table MUST reject each. The formatter
MUST resolve each file's settings, per property, from the built-in
defaults, the editor's request options, `.editorconfig`, `[format]`, and
the file's language table, each layer overriding the previous one, with
`.kts` scripts using `[format.kotlin]`. A project without the tables
MUST keep the default layout. Text that code actions generate
(`quickfix` code actions, add-import, organize imports, Fix All, and
completion imports) MUST be laid out with the same resolved settings of
the file it edits, and organize imports, add-import, Fix all, completion
imports, and file-move import rewrites MUST order a file's imports by
its resolved import-ordering keys, so that organizing a block after any
of them changes no order. With no on-demand threshold set, organizing
after any of them MUST change nothing; a configured threshold MAY
collapse or expand imports when organize imports runs, and running it
again MUST change nothing.

## REQ-3314

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/commands/smoke/check_stops_on_an_invalid_format_setting.json]

A `[format]` value that is not of the documented type or range, and
`use_editorconfig` inside a language table, MUST be a configuration
error that names the table and key; `vlie fmt` MUST exit `2` and the
language server MUST log a warning and format that file as if
`.vlie.toml` set nothing until the file is fixed.

## REQ-3315

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/commands/smoke/check_halts_with_exit_2_on_a_newer_schema_version.json,
  tests/commands/smoke/configuration_discovery_check_precedence.json]

When `.vlie.toml` sets a top-level `schema_version` greater than the
highest version Vlie supports, configuration loading MUST fail with an
error naming the found and supported versions; a missing
`schema_version` MUST mean version `1`, and `vlie check` MUST exit `2`
on a newer version.

## REQ-3316

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-config-tests/tests/it/configuration.rs,
  crates/base/vlie-core/src/user_config_path.rs,
  crates/app/vlie-lsp/src/formatting.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-tests/tests/it/doctor_cli.rs,
  tests/commands/doctor/effective_daemon_settings.json,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_freshness_inputs.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/freshness.rs,
  tests/commands/smoke/fmt_warns_on_workspace_daemon_settings.json]

The user configuration file MUST provide a single daemon table with
enabled, idle_timeout_secs, max_memory_mb, address, and log_level keys.
User configuration roots MUST be absolute. The corresponding
VLIE_DAEMON_* environment variables MUST override file values when
valid; invalid values MUST warn and retain the lower-layer value.
VLIE_NO_DAEMON MUST continue to disable automatic daemon use. Workspace
configuration MUST ignore daemon settings and report a warning when they
appear. Doctor MUST report the effective daemon configuration.
