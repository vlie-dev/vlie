---
id: SPC-0770
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1130,
    REQ-1140,
    REQ-3300,
    REQ-3301,
    REQ-3302,
    REQ-3303,
    REQ-3304,
    REQ-3306,
    REQ-3307,
    REQ-3308,
    REQ-3309,
    REQ-3310,
    REQ-3311,
    REQ-3312,
    REQ-3313,
    REQ-3314,
    REQ-3315,
    REQ-3316,
    REQ-6227,
    REQ-7423,
    REQ-8853,
    REQ-8872,
    REQ-1446,
    REQ-1457,
    REQ-1458,
    REQ-0784,
    REQ-1269,
    REQ-8894,
    REQ-0797,
  ]
---

# The `.vlie.toml` configuration file

## Status

| Field          | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State          | **Live** — top-level `schema_version`, `[project]` (language versions), `[sync]` (build settings), `[lint]` (`enabled`, `generated`, `exclude`, `severity`, `baseline`, `groups`, `categories`, `rules`, `overrides`), `[analysis]` (`jobs`, `memo_scale`, `diet_trees`, `memory_limit`), `[extensions]` (`enable`, `disable`), `[starlark]` (`rule_dirs`, `script_ticks`, `script_heap_mb`, `script_deadline_seconds`), `[refactor.rename]` (`rename_accessors`, `rename_in_strings_and_comments`), `[refactor.extract_local_variable]` (`replace_all_occurrences`, `declare_final`, `use_var`), and `[format]` with `[format.java]` and `[format.kotlin]` are parsed and applied. The `[compiler.java]` and `[compiler.kotlin]` tables are parsed and validated, exposing normalized compiler arguments. The user file supplies the shared daemon configuration.                                                                                                                                                                                                                                                                                            |
| Owning modules | `crates/base/vlie-config/src/lib.rs` (user configuration) and `crates/base/vlie-config/src/sync.rs` (shared CLI and sync validation), `crates/workspace/vlie-project-model/src/config.rs`, `config/compiler.rs`, `config/lint.rs`, `config/refactor.rs`, `config/rules.rs`, `config/starlark.rs`, and `config/sync.rs` (Salsa-free parser and lookup), `crates/workspace/vlie-project-model/src/format.rs` (`[format]` schema and per-file resolver) and `crates/workspace/vlie-project-model/src/format/editorconfig.rs` with `editorconfig/parser.rs` and `editorconfig/glob.rs` (`.editorconfig` core), `crates/workspace/vlie-workspace/src/config.rs` & `extensions.rs` (Salsa application), `crates/base/vlie-diagnostics/src/diagnostics/severity.rs` (resolution rules) and `path_lints.rs` (path globs), `crates/base/vlie-salsa/src/lint_scope.rs` (configuration per file and per compilation), `crates/app/vlied-check/src/load/config.rs` and `crates/app/vlied-check/src/check.rs` (CLI consumer), and `crates/app/vlie-lsp-session/src/server/project_config.rs`, `workspace.rs`, `delivery.rs`, and `idle.rs` (LSP consumer and live reload). |

## Scope

This specification defines the user configuration and `.vlie.toml`
schema, discovery order, validation rules, and severity resolution
semantics. CLI flags live in `SPC-0750`, diagnostic metadata and
compiler-error configurability in `SPC-0230`, target language versions
in `SPC-0180`, and editor-only LSP settings (`vlie.*`) in `SPC-0266`.
Which keys may change between releases is set by `SPC-0785`.

## User configuration

`config.toml` in Vlie's user configuration directory
(`$XDG_CONFIG_HOME/vlie`, or `$HOME/.config/vlie`, with
`%USERPROFILE%/.config/vlie` as the Windows home fallback) says how Vlie
runs on this machine, for every project. Empty and relative
configuration roots count as unset; if no absolute root is available,
the user file is absent. It also holds personal defaults using the
workspace configuration schema. The shared Salsa-free `vlie-config`
crate reads daemon settings independently of the workspace tables;
`vlie_sync_dispatch::config` validates the workspace tables when
selected. The file is optional, and unknown top-level keys or daemon
keys are errors in the daemon configuration reader.

| Key in `[daemon]`   | Type                                 | Default                | Environment override            |
| ------------------- | ------------------------------------ | ---------------------- | ------------------------------- |
| `enabled`           | boolean                              | true                   | `VLIE_DAEMON_ENABLED`           |
| `idle_timeout_secs` | unsigned seconds                     | 600                    | `VLIE_DAEMON_IDLE_TIMEOUT_SECS` |
| `max_memory_mb`     | unsigned MiB                         | automatic (unset)      | `VLIE_DAEMON_MAX_MEMORY_MB`     |
| `address`           | string                               | local (unset)          | `VLIE_DAEMON_ADDRESS`           |
| `log_level`         | trace, debug, info, warn, error, off | default filter (unset) | `VLIE_DAEMON_LOG_LEVEL`         |

The memory budget is half of physical memory by default, with no budget
at `0` (`SPC-0755`). Environment values override file values
independently. The enabled variable accepts true, false, 1, and 0. The
aliases `VLIE_DAEMON_IDLE_SECS` and `VLIE_DAEMON_ADDR` apply when their
full key spelling is absent. Any nonempty value other than 0 in
`VLIE_NO_DAEMON` disables automatic daemon use regardless of the other
settings. Empty numeric variables leave the file value in force. An
invalid environment value warns and retains the file value or default,
including a non-Unicode value of either address variable. An unreadable
or malformed user file warns and supplies defaults. A configured address
suppresses local daemon startup: the client sends its commands there,
and `--daemon-addr` overrides it (`REQ-6222`, `SPC-0755`). An explicit
log level selects the daemon's filter; otherwise the standard
`VLIE_LOG`, `RUST_LOG`, and daemon default filter apply. The daemon
reads startup settings when it starts. Doctor reports the effective
configuration, including unset automatic settings and the resolved
tracing filter in its log_level finding. Workspace `.vlie.toml` files
ignore `[daemon]` entirely, even if its values have incorrect types, and
check, fmt, doctor, and the language server report a warning
(`REQ-3316`). The language server shares the notice across root
configuration loading, per-document formatting and import layout lookup,
once per configuration file while the table is present. Reading the file
without the table or observing its removal clears the notice. Removal
checks preserve a fresh notice installed concurrently for a replacement
file (SPC-0266).

## Boundary

In a confined daemon worker, `.vlie.toml` discovery and formatter
configuration lookup stop at the attached workspace root. User-file
fallback requires the file to be within the authorized workspace scope.
`.vlie.toml` and `.editorconfig` are opened through authorized workspace
handles (`SPC-0140`), which refuse symbolic links and decide the type
and the authority on the opened file. A link or a FIFO that replaces a
file after its lookup is refused, and lookup passes over a link. The
formatter's configuration cache obtains each newly read file through the
same boundary, including refreshes after a replacement.

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

Configuration loading follows a strict two-layer split (`REQ-3310`):

1. **Salsa-free parsing
   (`crates/workspace/vlie-project-model/src/config.rs`)**:
   `find_config_file` makes the starting directory absolute using the
   working directory of its `WorkspaceSource` and walks upward through
   directories admitted by that source, returning the nearest accessible
   regular `.vlie.toml` (`REQ-3300`). Relative directory names therefore
   search ancestors above the invocation directory as well.
   `vlie check`, `vlie rename` and the navigation queries start at the
   workspace as the caller names it, so a file above a symbolic link to
   the workspace applies. `vlie mcp` and `vlie doctor` start at the
   canonical path of the workspace. If no ancestor file exists, it
   selects the user `config.toml` if present and admitted by the same
   source (`REQ-8853`). Inherited configuration watch candidates follow
   the same admission rules. Files are selected as a whole; their
   settings are never merged. `load_from` parses that file into a plain
   `Config` struct, or returns `Config::default` (fully permissive, no
   overrides) when no file is found (`REQ-3301`).
   `vlie check --config <PATH>` calls `load(path)` directly. Sync-only
   loading uses the same bounded workspace read and validates the
   `[sync]` table without requiring analysis-specific values to be
   valid.
2. **Salsa application (`crates/workspace/vlie-workspace/src/config.rs`
   & `extensions.rs`)**:

- `apply_language_versions` updates `LanguageVersions::default` from
  `[project]` while preserving per-module overrides recorded from Gradle
  or Maven (`REQ-3311`, `SPC-0180`). Unset fields revert to built-in
  defaults so reloading a changed config drops removed overrides
  (`REQ-9950`). Reapplying equal defaults leaves the Salsa revision
  unchanged. The default compiler is the greater of the detected JDK
  version and the resolved Java target. The original detected compiler
  remains available when the target is lowered or reset.
- `apply_refactor_options` resolves `[refactor.rename]` and
  `[refactor.extract_local_variable]` into workspace-wide
  `RenameOptions` and `ExtractLocalOptions` in the Salsa database.
  Removed settings revert to their built-in defaults. Reapplying equal
  options leaves the Salsa revision unchanged.
- `diagnostics_config` translates `[lint]` (including `generated`, as
  `DiagnosticsConfig::lint_generated`, per-rule parameters from
  `[lint.rules]` table entries, as `DiagnosticsConfig::rule_params`, and
  the loaded baseline matcher, as `DiagnosticsConfig::baseline`) plus an
  optional CLI `min_severity` into a `DiagnosticsConfig` Salsa input.
  `[lint].exclude` and `[[lint.overrides]]` become
  `DiagnosticsConfig::path_lints`, a `PathLints` that holds the globs
  the parser compiled and the canonical folder they are relative to
  (`path_lints`).
- `apply_extensions` merges bundled and trusted `.vlie/extensions/`
  plugins with `[extensions].enable` and `[extensions].disable` into an
  installed composite extension host and structural `ActiveExtensions`
  input (`REQ-1446`, `REQ-1457`).

`vlie-sync-dispatch` stays Salsa-free and independent of the root `vlie`
binary crate so `.vlie.toml` parsing remains unit-testable in isolation
and reusable across `vlie check`, `vlie-lsp`, and other CLI or protocol
consumers without depending on the binary crate or duplicating the
parser. Each applied `.vlie.toml` key therefore crosses two crates (a
typed field in `vlie_sync_dispatch::Config` plus separate Salsa
application in `vlie-workspace` and consumer wiring), and validation
against Salsa-side types happens at the apply step. Each new key also
lands in `crates/app/vlied-output/src/init_template.toml`, commented out
at its default, and a default shared with its consumer lives in
`vlie_core::config_defaults`; the template test in
`crates/app/vlied-output/src/init.rs` fails until both agree. The
workspace template omits the user-only `[daemon]` table, and the test
checks that its parsing reports no ignored daemon settings.

### Consumers (`vlie check` vs. `vlie lsp`)

| Aspect                 | `vlie check` (`crates/app/vlied-check/src/load/config.rs`, `crates/app/vlied-check/src/check.rs`)                    | `vlie lsp` (`crates/app/vlie-lsp-session/src/server.rs`, `workspace.rs`)                                                                                                                                                                           |
| ---------------------- | -------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Lookup                 | `--config <PATH>`, else upward from `--project <DIR>`, then user configuration                                       | Upward from each workspace folder for diagnostics; from the first for language versions, extensions, rename and analysis settings; user configuration is the fallback                                                                              |
| Live reload            | Single-pass (or initial load in `--watch`)                                                                           | Reloaded automatically for affected folders on watched configuration changes (including ancestor and selected user files) and configured `[lint].baseline` file changes                                                                            |
| Parse/validation error | Prints error to stderr and exits `2` (`REQ-3302`, `REQ-3227`), including a missing or malformed `[lint].baseline`    | Shows a one-time window warning per malformed file or missing/malformed `[lint].baseline` and uses defaults (or no baseline) for affected folders until fixed                                                                                      |
| `DiagnosticsConfig`    | Set on `db` (`db.set_diagnostics_config`) so stages skip disabled checks, and applied during collection              | Set on `db` (`set_diagnostics_configs`) in workspace order. Stages and delivery select the deepest containing folder, with the first folder as fallback for outside files (REQ-9944).                                                              |
| `[analysis]` tuning    | Applies `jobs`, `memo_scale`, and `diet_trees`. In the daemon, `jobs` caps the call's batch-lane share (`SPC-0755`). | Uses `jobs` as the most workers a push batch or workspace pull runs, which run only the workers the background budget has free (`SPC-0260`). `idle.rs` applies `memo_scale` to memo capacities and `diet_trees` to the closed-file diet CST cache. |

A directory event affecting configured baseline files visits the folder
configuration list once and applies the changed baseline handles under
one database-change admission.

The `vlie check` column describes a run that analyzes source.
`vlie check --list-groups` uses the same lookup and error handling, but
reads only the configuration: it sets a `DiagnosticsConfig` on a
database with no workspace, resolves each code through the resolver
checks use (SPC-0250), and applies no `[analysis]` tuning or extension.

`vlie fmt` (`crates/app/vlied-format/src/lib.rs`) is a third consumer of
the `[format]` tables only and reads no `PROJECT_DIR`. `--config <PATH>`
selects one file for the entire run, including standard input. Otherwise
each source file takes the nearest `.vlie.toml` found upward from its
own directory, then the user configuration if no ancestor file exists.
Files in nested or different projects can therefore get their own
settings. A malformed selected configuration or missing explicit file
ends the run with exit `2` (`REQ-3314`). `vlie lsp` resolves the
`[format]` tables of each document the same way, independent of the
workspace-folder configuration above and of whether indexing has
finished (`FormatConfigs`).

`vlie doctor` uses the CLI lookup order and validates the selected
configuration. It reports the path, defaults, or load error inside its
workspace report without applying analysis settings.

### Tables and keys

All keys use snake\_case (`serde` field names). The deserialization
structs for top-level tables and fixed-schema sections in
`crates/workspace/vlie-project-model/src/config.rs` (`RawConfig`,
`RawProjectSection`, `RawAnalysisSection`, `RawExtensionsSection`),
`crates/workspace/vlie-project-model/src/config/lint.rs`
(`RawLintSection`), and
`crates/workspace/vlie-project-model/src/config/starlark.rs`
(`RawStarlarkSection`) intentionally omit
`#[serde(deny_unknown_fields)]`, and `[format]` parsing in
`crates/workspace/vlie-project-model/src/format.rs` (`parse_section`)
likewise ignores unrecognized keys so unrecognized top-level tables and
unrecognized structural fields (including hyphenated spellings such as
`memo-scale`) load without error (`REQ-3303`). Unrecognized keys inside
`[starlark]` are likewise accepted and ignored during loading while
collected in `StarlarkSection::unknown_keys` so `vlie check` and
`vlie lsp` warn about them. Dynamic map sections apply their own entry
rules rather than ignoring keys: `[lint.categories]` validates slugs
against `Category::from_slug` (`InvalidSetting::UnknownCategory`),
built-in `[lint.rules."<code>"]` tables validate parameter keys against
`DiagnosticKind::params` (`InvalidSetting::InvalidRuleParam`), and
extension `[lint.rules."<code>"]` tables retain arbitrary parameter keys
whose values map to `RuleParamValue` while rejecting unsupported TOML
value types (`InvalidSetting::InvalidRuleParam`).

#### Top level

| Key              | Type  | Default (when unset) | Behavior                                                                                                                                                                                                |
| ---------------- | ----- | -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `schema_version` | `u32` | `1`                  | The schema version the file is written for. A value above `1` is a configuration error naming the found and supported versions (`REQ-3315`); unknown keys stay ignored within version `1` (`REQ-3303`). |

#### `[project]`

| Key              | Type     | Default (when unset) | Behavior                                                                                              |
| ---------------- | -------- | -------------------- | ----------------------------------------------------------------------------------------------------- |
| `java_version`   | `u8`     | `27` (`LATEST`)      | Default Java target release (`0`–`255`); per-module build-tool versions keep precedence (`REQ-3311`). |
| `kotlin_version` | `string` | `"2.5"` (`LATEST`)   | Default Kotlin target `"major.minor"`; per-module build-tool versions keep precedence (`REQ-3311`).   |

#### `[compiler.java]` and `[compiler.kotlin]`

The Salsa-free configuration model validates and stores compiler
analysis options. Each table is optional, and absent tables yield empty
effective argument lists.

| Java key  | Type            | Flag                 |
| --------- | --------------- | -------------------- |
| `preview` | boolean         | `--enable-preview`   |
| `nowarn`  | boolean         | `-nowarn`            |
| `werror`  | boolean         | `-Werror`            |
| `lint`    | list of strings | `-Xlint:<groups>`    |
| `doclint` | list of strings | `-Xdoclint:<groups>` |
| `args`    | list of strings | raw flags            |

| Kotlin key       | Type            | Flag           |
| ---------------- | --------------- | -------------- |
| `extra_warnings` | boolean         | `-Wextra`      |
| `progressive`    | boolean         | `-progressive` |
| `nowarn`         | boolean         | `-nowarn`      |
| `werror`         | boolean         | `-Werror`      |
| `args`           | list of strings | raw flags      |

Each `effective_args()` emits typed fields in the table order above,
joining nonempty group lists with commas, then appends `args` in their
original order. Unset or false booleans and unset or empty group lists
emit no flags and leave synced flags intact. The merge contract is
synced compilation arguments first, then this normalized list,
preserving compiler argument order. The current schema exposes those
lists for consumers. Compiler analyses continue to use the arguments
from sync.

Allowed Java raw flags are `--enable-preview`, `-nowarn`, `-Werror`,
`-Xlint`, `-Xlint:<groups>`, `-Xdoclint`, `-Xdoclint:<groups>`,
`-XDforcePreview`, `-XDuseBeforeDeclarationWarning`,
`-XDwarnOnAccessToMembers`, and `-XDfind=<modes>` (all, diamond, lambda,
method, local, with optional negative prefixes). Group and feature names
start with an ASCII letter and contain only ASCII letters, digits,
underscores or hyphens. Doclint groups may have a public, protected,
package or private access suffix separated by a slash. Allowed Kotlin
raw flags are `-Wextra`, `-progressive`, `-nowarn`, `-Werror`, and
`-XXLanguage:+<feature>` or `-XXLanguage:-<feature>`. Each raw array
entry is one flag. Other flags, including classpath, module path,
processor path, release, source, output directory and compiler plugin
settings, are rejected because sync owns those (`SPC-0160`). Invalid
options yield `InvalidSetting::InvalidCompilerOption` naming the full
key and value. The compiler section reads raw TOML values and validates
the recognized tables and fields, ignoring unknown keys. Incorrect
types, including an element of a multiline array or a non-table compiler
section, yield `ConfigError::Invalid` with
`InvalidSetting::InvalidCompilerType`, naming the full dotted key, the
supplied TOML value, and the expected type (`REQ-3302`).

#### `[sync]`

Explicit sync, automatic check sync, and language-server sync read the
same workspace settings. The command-line flags override the
corresponding settings for one invocation.

| Key                   | Type             | Default | Behavior                                                        |
| --------------------- | ---------------- | ------- | --------------------------------------------------------------- |
| `timeout_secs`        | positive integer | 3600    | Timeout per build-tool invocation in seconds (1–4,294,967,295). |
| `offline`             | boolean          | false   | Pass Maven `-o` or Gradle `--offline`.                          |
| `maven.daemon`        | boolean          | false   | Prefer `mvnd` on PATH, overriding the wrapper when available.   |
| `environment`         | list of strings  | empty   | Variables that also pass to the build tool (`SPC-0160`).        |
| `maven.profiles`      | list of strings  | empty   | Activate Maven profiles using `-P`.                             |
| `maven.properties`    | table of strings | empty   | Pass Maven user properties using `-Dname=value`.                |
| `gradle.properties`   | table of strings | empty   | Pass Gradle project properties using `-Pname=value`.            |
| `gradle.init_scripts` | list of paths    | empty   | Pass each workspace-relative path using `--init-script`.        |
| `bazel.targets`       | list of strings  | empty   | Limit Bazel sync to targets matching these Bazel patterns.      |

Profile names are nonempty individual names without whitespace, control
characters, or commas. Environment variable names are nonempty and
contain no whitespace, control characters, or equals signs. Property
names are nonempty and contain no whitespace, control characters, or
equals signs. Property values are strings without NUL characters. Init
script paths are relative to the workspace and contain no parent
traversal. Invalid known keys are configuration errors naming the key.
Sync validates the schema and its table independently of analysis and
formatting settings; the full configuration consumer validates every
known key. The nondefault parsed `[sync]` settings and named init
scripts are hashed as build inputs (`SPC-0160`). Unrelated tables and
comments do not change the sync settings digest. Init script paths must
name files without a trailing directory separator or final `.` component
using either `/` or `\` as the separator. Bazel target patterns are
validated by `vlie_config::sync::validate_bazel_target_pattern`, and an
invalid entry fails configuration loading naming the rejected pattern.

#### `[lint]`

| Key         | Type                                              | Default | Behavior                                                                                                                                                                                                                                                                                                                                                                                                   |
| ----------- | ------------------------------------------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `enabled`   | `bool`                                            | `true`  | When `false`, disables `VlieOnly` diagnostics (no compiler counterpart) with no more specific rule, category, or group match; compiler-warning diagnostics stay enabled.                                                                                                                                                                                                                                   |
| `generated` | `bool`                                            | `false` | When `false`, configurable diagnostics (lints and compiler warnings) are off in generated source files (`vlie_salsa::is_generated`, `SPC-0150`) and their checks do not run; compilation errors are always reported. When `true`, a generated file resolves as a written one does. A non-boolean value is a parse error (`REQ-7423`).                                                                      |
| `exclude`   | `[string]`                                        | `[]`    | Globs of files whose configurable diagnostics are off and whose checks for them do not run. The files stay indexed, their declarations resolve, and their compilation errors are always reported.                                                                                                                                                                                                          |
| `severity`  | `"error"`, `"warning"`, `"information"`, `"hint"` | unset   | Global fallback severity for configurable diagnostics with no more specific match; `"off"` is rejected here.                                                                                                                                                                                                                                                                                               |
| `baseline`  | `string` (path)                                   | unset   | Path to a JSON-lines baseline report (`SPC-0760`), resolved relative to the `.vlie.toml` directory (`REQ-1269`). Filters delivered diagnostics in `vlie check`, `vlie check --watch`, and `vlie lsp`; `--baseline <FILE>` overrides it in `vlie check`. Empty strings and NUL bytes fail parsing; a missing or malformed file exits `2` in `vlie check` and shows a one-time window warning in `vlie lsp`. |

- **`exclude`** globs and the `files` globs of `[[lint.overrides]]` are
  relative to the folder of the `.vlie.toml` that holds them, also when
  `--config` names a file elsewhere, and match a source file's
  `/`-separated path below that folder. Globs in the user configuration
  are relative to the project folder. `*` and `?` stay in one directory,
  `**` crosses directories, `{a,b}` and `[a-z]` are accepted, and
  matching is case-sensitive on every platform. A pattern selects files,
  so a directory needs `/**`. A file outside the folder matches no glob.
  Where an editor or a command names a workspace through a symlink and
  the `.vlie.toml` lies above it, the globs match the path from that
  folder to the workspace as it is named. `path_lints` takes the nearest
  ancestor in that name that is the folder of the `.vlie.toml`, so the
  path `--config` names the file by changes nothing.
- **`[lint.groups]`** maps a built-in diagnostic group name
  (`DiagnosticGroup::parse`, `SPC-0250`, `REQ-6227`) to `"error"`,
  `"warning"`, `"information"`, `"hint"`, or `"off"`. Setting a group to
  a severity enables its configurable members (including default-off
  codes) at that level; setting it to `"off"` disables its members so
  their checks do not run. An unknown group name is recorded in
  `LintSection::unknown_groups` as a non-fatal configuration warning
  naming the closest valid group; the configuration still loads and the
  unknown setting is ignored. `vlie check` and `vlie lsp` surface these
  warnings alongside `[starlark]` unknown-key warnings.
- **`[lint.categories]`** maps a kebab-case category slug
  (`Category::from_slug`, `REQ-3307`) to `"error"`, `"warning"`,
  `"information"`, `"hint"` or `"off"`. A category setting applies to
  configurable diagnostics in that current subject theme, including
  codes originally assigned to another theme.
- **`[lint.rules]`**: Maps a diagnostic code string (e.g., `"J50001"`,
  `"K12012"`, `REQ-3306`) to either a level string (`"error"`,
  `"warning"`, `"information"`, `"hint"`, or `"off"`) or a table with an
  optional `level` key (same five values) and typed rule-specific
  parameters:

  ```toml
  [lint.rules]
  "J50001" = "warning"

  [lint.rules."my-ext/R001"]
  level = "warning"
  pattern = "^[A-Z][a-zA-Z0-9]*$"
  ```

  Parameter values have the closed `vlie_core::RuleParamValue` types:
  boolean (`Bool`), 64-bit signed integer (`Int`), string (`String`),
  and list of strings (`List`). For built-in rules
  (`DiagnosticKind::from_code`), `vlie_sync_dispatch::config::parse`
  validates every parameter key and value type against the descriptor's
  `DiagnosticKind::params` schema and rejects unknown keys or mismatched
  types with `InvalidSetting::InvalidRuleParam`. For extension rules
  (codes not in `DiagnosticKind::from_code`), parameter names and types
  pass through unchecked as long as each value maps to `RuleParamValue`
  (unsupported TOML types such as floats, datetimes, nested tables, or
  non-string array elements fail with
  `InvalidSetting::InvalidRuleParam`). Omitting `level` in a table entry
  leaves the rule's severity and enabled state at its inherited or
  default level while still applying its parameters. Keys use
  `DiagnosticKind::code` rather than friendly kebab-case names because
  `DiagnosticsConfig.severity_overrides` and `disabled_rules` are keyed
  by code while `DiagnosticKind::name` returns the raw PascalCase Rust
  variant identifier with no reverse registry; a hand-maintained
  friendly-name table would drift, and mechanical
  PascalCase-to-kebab-case derivation would require collision checking
  across hundreds of codes. Hand-authored `.vlie.toml` files therefore
  rely on inline comments for readability; revisit friendly kebab-case
  rule names only when hand-authored `.vlie.toml` usage justifies
  maintaining a derived, collision-checked name registry.

- **`[[lint.overrides]]`** entries set levels for the files their globs
  match (`REQ-6227`). `files` is a non-empty list of globs. The optional
  `rules`, `categories`, and `groups` tables accept the keys and levels
  of the `[lint]` tables of the same name, with the same effect on a
  default-off code; a `rules` entry may be a table that holds only
  `level`, because rule parameters apply to the whole project. A setting
  in a matching entry outranks every project setting. When several
  entries match a file, a rule setting outranks a category setting,
  which outranks a group setting by the group's specificity, whichever
  entries hold them; among settings of one kind (for groups, of one
  specificity) the later entry wins. An unknown group name warns as in
  `[lint.groups]`, naming the entry.

  ```toml
  [[lint.overrides]]
  files = ["**/src/test/**", "**/*Test.java", "**/*Test.kt"]
  [lint.overrides.groups]
  style = "off"
  javadoc = "off"
  ```

The four severity words match LSP's `DiagnosticSeverity` levels
(`SPC-0230`). `"suggestion"` is rejected.

#### `[analysis]`

| Key            | Type    | Default | Behavior                                                                                                                                                                                                                                                                                                                                                                                  |
| -------------- | ------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `jobs`         | `usize` | `0`     | Analysis worker count (`0` auto-detects); overridden by `--jobs` and `VLIE_JOBS` (`SPC-0750`).                                                                                                                                                                                                                                                                                            |
| `memo_scale`   | `usize` | `1`     | Multiplier on query LRU memo capacities (`vlie_runtime::memo_capacity`, `REQ-3309`). `0` is clamped to `1` (`scale.max(1)`, unlike `diet_trees = 0`, which disables eviction). At `memo_scale = 1` up to 16 workers, skipping `set_lru_capacity` avoids ~9.8M Salsa allocations from re-asserting declared caps; above 16 workers, the pool-derived term raises capacities automatically. |
| `diet_trees`   | `usize` | `1024`  | LRU cap on retained diet CSTs for closed files (`0` keeps all); overrides the pool-derived diet-tree capacity (`REQ-9897`).                                                                                                                                                                                                                                                               |
| `memory_limit` | `usize` | `1907`  | Resident memory limit in MiB. The server releases idle index pages at three quarters of the limit with documents open. With documents closed, it can also rebuild above the limit. Zero disables both RSS checks (`SPC-0260`).                                                                                                                                                            |

#### `[extensions]`

| Key       | Type       | Default | Behavior                                                                                                                     |
| --------- | ---------- | ------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `enable`  | `[string]` | `[]`    | Extension IDs to run on every Java file (e.g., `["lombok"]`) even when no matching processor path was detected (`REQ-1446`). |
| `disable` | `[string]` | `[]`    | Extension IDs never to run; takes precedence over `enable` (`REQ-1446`).                                                     |

Each ID in `enable` and `disable` must be 1–64 ASCII characters
consisting only of lowercase letters, digits, `-`, and `_`, or loading
fails with `InvalidSetting::InvalidExtensionId`.

#### `[starlark]`

Repository rule directories and the budgets of one script run
(`SPC-0330`), which `vlie run`, `vlie eval` and `vlie mcp` apply. Plugin
budgets are fixed.

| Key                       | Type       | Default           | Maximum         | Behavior                                                                                           |
| ------------------------- | ---------- | ----------------- | --------------- | -------------------------------------------------------------------------------------------------- |
| `rule_dirs`               | `[string]` | `[".vlie/rules"]` | —               | Directories relative to the project root searched for repository `*.star` rule files (`REQ-8894`). |
| `script_ticks`            | `u64`      | `10,000,000`      | `1,000,000,000` | Work: calls, loop iterations, host calls, and the items they return (`REQ-0784`).                  |
| `script_heap_mb`          | `u64`      | `64`              | `1,024`         | The script's own memory in MiB.                                                                    |
| `script_deadline_seconds` | `u64`      | `60`              | `600`           | Wall-clock time.                                                                                   |

Each entry in `rule_dirs` must be a non-empty relative path inside the
project root (no leading `/`, `\`, Windows drive prefix, NUL byte, or
`..` segment), or loading fails with `InvalidSetting::InvalidRuleDir`.
An explicit empty list (`rule_dirs = []`) disables repository rule
directory discovery. Unknown keys in `[starlark]` are accepted and
ignored (`REQ-3303`) and recorded in `StarlarkSection::unknown_keys` so
`vlie check` and `vlie lsp` warn about them. Each script budget value is
at least `1`. The maximum applies because an untrusted repository's
`.vlie.toml` is read too.

Every load of a configuration file, discovered or named explicitly,
reads it only if it is a regular file (`SPC-0160`). A FIFO, pipe or
device fails to load with `ConfigError::Io` without blocking.

#### `[refactor.rename]`

The first workspace folder supplies the rename settings for the whole
workspace. Both CLI workspace loading and LSP configuration reload apply
these options (`SPC-0360`).

| Key                              | Type   | Default | Behavior                                                                                                         |
| -------------------------------- | ------ | ------- | ---------------------------------------------------------------------------------------------------------------- |
| `rename_accessors`               | `bool` | `true`  | A Java field rename also renames its trivial getter and setter, including override families.                     |
| `rename_in_strings_and_comments` | `bool` | `false` | Rename whole-word occurrences in string literals and comments of the files participating in the semantic rename. |

#### `[refactor.extract_local_variable]`

The first workspace folder supplies the options for extracting a local
variable in Java, Kotlin, and Kotlin scripts (`SPC-0370`).

| Key                       | Type   | Default | Behavior                                                                             |
| ------------------------- | ------ | ------- | ------------------------------------------------------------------------------------ |
| `replace_all_occurrences` | `bool` | `false` | Replace equivalent safe expressions in the block by default.                         |
| `declare_final`           | `bool` | `true`  | Declare the generated Java local final.                                              |
| `use_var`                 | `bool` | `true`  | Permit Java var when an explicit type cannot be written and the release supports it. |

#### `[format]`

`[format]` holds settings shared by Java and Kotlin. `[format.java]` and
`[format.kotlin]` override them for one language, and `.kts` scripts use
`[format.kotlin]`. Each key is optional and an omitted key leaves the
lower layer's value in force (`REQ-3313`).

| Key                          | Type                 | Default    | Behavior                                                                                                                                                                                                                                                                                                                         |
| ---------------------------- | -------------------- | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `indent_style`               | `"space"`, `"tab"`   | `"space"`  | Indentation character. Allowed in all three tables.                                                                                                                                                                                                                                                                              |
| `indent_width`               | integer `1`–`16`     | `4`        | Columns per indentation level; with tabs, the width that measures a tab. Allowed in all three tables.                                                                                                                                                                                                                            |
| `line_width`                 | integer `40`–`400`   | `120`      | Target maximum line width in columns. Allowed in all three tables.                                                                                                                                                                                                                                                               |
| `static_imports`             | `"last"`, `"first"`  | `"last"`   | Where Java `import static` declarations sit: after the type imports (`"last"`) or before them (`"first"`), in a section of their own. Allowed in `[format]` and `[format.java]`; `[format.kotlin]` rejects it. Applies to organize imports, add-import, completion imports, Fix all, and file-move import rewrites (`SPC-0370`). |
| `alias_imports`              | `"sorted"`, `"last"` | `"sorted"` | Where Kotlin aliased imports (`import a.B as C`) sit: among the other imports in path order (`"sorted"`) or after them, in a section of their own (`"last"`). Allowed in `[format]` and `[format.kotlin]`; `[format.java]` rejects it. Applies to the same import edits.                                                         |
| `on_demand_threshold`        | integer `1`–`999`    | unset      | Organize imports collapses this many used Java single-type imports of one package or type into `.*`, and expands an on-demand import that supplies fewer (`SPC-0370`). Allowed in `[format]` and `[format.java]`; `[format.kotlin]` rejects it.                                                                                  |
| `static_on_demand_threshold` | integer `1`–`999`    | unset      | The same for static imports of one type. Allowed in `[format]` and `[format.java]`; `[format.kotlin]` rejects it.                                                                                                                                                                                                                |
| `trim_trailing_whitespace`   | bool                 | `true`     | Trim trailing layout trivia in whole-document formatting.                                                                                                                                                                                                                                                                        |
| `insert_final_newline`       | bool                 | `true`     | Insert a final newline in a nonempty complete document.                                                                                                                                                                                                                                                                          |
| `trim_final_newlines`        | bool                 | `true`     | Trim extra final newlines in whole-document formatting.                                                                                                                                                                                                                                                                          |
| `use_editorconfig`           | `bool`               | `true`     | `false` ignores every `.editorconfig`. Allowed only in `[format]`; a language table that holds it is rejected.                                                                                                                                                                                                                   |

Settings matrix: every layout key is shared, with a per-language
override, and none is limited to one language; the import keys each
apply to one language's imports, so a value in `[format]` reaches only
that language. An import key with a value outside its type or range, or
that sits in the other language's table, fails loading with
`InvalidSetting::Format`. Brace placement, continuation indentation,
wrapping style, annotation placement, call-chain wrapping, and lambda
layout are fixed by the canonical layout (`SPC-0340`). The three
whitespace keys are booleans available in all format tables. Star-import
thresholds, custom import groups, and Kotlin trailing commas are not
configurable. Collapsing imports into a star import, and grouping
imports by whether a package belongs to the project, need semantic
information (the names a package exports, the packages the project
declares) that the formatter does not have, so no formatter option can
offer them. Import order belongs to organize imports and the other
import edits (`SPC-0370`), which follow `static_imports` and
`alias_imports`; the formatter never reorders imports, and it has no
trailing-comma rule.

**Resolution (`vlie_sync_dispatch::FormatConfigs::resolve`, `REQ-3313`,
`REQ-3308`, `REQ-8872`).** The effective settings of a file come from
these layers, each property taken from the highest layer that sets it:

1. Built-in defaults (four spaces, 120 columns, and true for all three
   whitespace properties).
2. Editor-supplied options: `tabSize`, `insertSpaces`,
   `trimTrailingWhitespace`, `insertFinalNewline`, and
   `trimFinalNewlines` of an LSP formatting request. Absent optional
   fields leave the lower layer in effect. `vlie fmt` and
   `textDocument/willSaveWaitUntil` supply none.
3. `.editorconfig` properties `indent_style`, `indent_size`,
   `tab_width`, `max_line_length`, `trim_trailing_whitespace`, and
   `insert_final_newline`, unless `use_editorconfig = false`, as
   resolved under [EditorConfig](#editorconfig). `indent_size = tab` and
   tab indentation without `indent_size` use `tab_width`. A value the
   formatter cannot use (out of range, `off`, `unset`, unrecognized) is
   ignored.
4. `[format]`.
5. The file's language table.

`.vlie.toml` therefore wins over `.editorconfig`, and a project that
sets a property gets the same effective settings from `vlie fmt`,
`textDocument/formatting`, range and on-type formatting, and
format-on-save, for every file. The whitespace settings apply to
whole-document formatting (`SPC-0340`). The nearest `.vlie.toml` is
found per file after removing `.` and `..` components from its path,
falling back to the user configuration, in any workspace folder and
before indexing ends. `FormatConfigs` keeps each parsed configuration in
a per-path publication slot. The shared map lock only locates slots.
Loading and parsing run outside both locks. A settled `FileStamp`
verifies the generation using Unix file identity and status-change time,
size and modification time. For a recent change or a platform without a
reliable stamp, the resolver reads the bounded contents again and
verifies the slot revision before publishing. The content hash allows
reuse of parsed sections even without a settled stamp. A changed file or
ancestry causes resolution of the current selection. Concurrent readers
can reuse a publication of the same generation without advancing the
slot revision. Malformed results invalidate the section and retain the
content generation for revision checks. They are reported to the caller.
Observers receive the accepted snapshot after all locks are released,
with an order assigned while accepting the snapshot. The LSP warning
registry ignores earlier observations delivered after a later
observation of the same path. Workspace-root notices reserve an order
before loading and missing file checks share that order; filesystem
checks and notification delivery run outside the registry lock. An edit
applies to the next request without a restart. Where a project sets no
property, `vlie fmt` uses the default and an editor request uses its own
`tabSize`, `insertSpaces`, and optional whitespace fields;
format-on-save carries no editor options. Text that code actions and
completion imports generate, and the `quickfix` code actions in the
`codeActions` of `vlie check --format json`, is normalized with the
resolved settings of the file it edits, from the selected configuration
and `.editorconfig` with no editor options. `vlie check --config`,
including `--fix` and JSON `quickfix` code actions, `vlie fix --config`,
and `vlie refactor --config` use the named file for every edit in the
run. A malformed selected configuration stops `vlie fmt` or a
`vlie check` that reads it for analysis (exit `2`). A malformed per-file
configuration for a check fix or LSP formatting request logs a warning
and uses the remaining format settings.

When the selected configuration has no format tables or no configuration
exists, the format defaults and `.editorconfig` apply.

```toml
# Mixed Java/Kotlin project: 2 spaces for Java, 4 for Kotlin and .kts scripts,
# one shared line width.
[format]
line_width = 100

[format.java]
indent_width = 2

[format.kotlin]
indent_width = 4
```

### EditorConfig

`vlie_sync_dispatch::editorconfig_properties(path)` is an
[EditorConfig 0.17.2](https://spec.editorconfig.org/) core. It returns
`EditorConfigProperties`, every property that applies to the file, keyed
by lowercase name and ordered by it. `editorconfig_overrides` is the
formatter's typed view of that map. The reader is Salsa-free
(`REQ-3310`), and Java and Kotlin files resolve through it alike.

**Lookup.** Every `.editorconfig` from the file's directory upward
applies until one whose preamble sets `root = true`. A nearer file, or a
later section of one file, wins. The file and its directories need not
exist. A confined daemon worker stops the search at its workspace root.
A file that is not a regular file, is over 1 MiB, or cannot be read as
UTF-8 is skipped. The file name is opened as `.editorconfig`, so a
differently capitalized file is read only where the file system treats
the names as one. `EditorConfigLookup` resolves paths and document
precedence against `EditorConfigSource`, whose workspace adapter
supplies the boundary and regular-file reads. The same matching and
indentation rules apply to any source implementing that contract.

**Lines.** A leading byte order mark is skipped, lines end in LF or
CRLF, and each line is trimmed. A line starting with `#` or `;` is a
comment; there are no inline comments. A line starting with `[` and
ending with `]` is a section header, whose name is everything between,
spaces and brackets included. Any other line with `=` is a pair, split
at the first `=`, with key and value trimmed. Any other line is invalid
and ignored, as is a pair with an empty key. Property names are
lowercased, non-ASCII letters included. `root` is read from the
preamble, where no other pair takes effect.

**Limits.** `.editorconfig` files larger than 1 MiB are skipped. Section
names and keys of up to 1024 characters and values of up to 4096 are
accepted. A longer pair is skipped, and so is a longer section with all
its pairs.

**Values.** Every syntactically valid pair is reported, known or not.
The values of `charset`, `end_of_line`, `indent_size`, `indent_style`,
`insert_final_newline`, `tab_width`, and `trim_trailing_whitespace` are
lowercased; others keep their spelling. `unset` is reported as the
value, and a consumer treats the property as not set, which removes what
an earlier section or farther file set. After the files are applied,
`indent_style = tab` without `indent_size` gives `indent_size = tab`,
`indent_size = tab` takes `tab_width` when there is one, and a missing
`tab_width` takes `indent_size` when it is not `tab` (including
`unset`).

**Globs.** `*` and `?` stop at `/`, `**` matches any characters,
newlines included, and `/**/` also matches a single `/`, as does a run
such as `/**/**/`. `[seq]` and `[!seq]` match one character other than
`/`; their members are literal apart from ranges such as `d-g`, and a
bracket that holds a `/` is literal text. `{a,b}` gives alternatives,
which may nest, and `{n1..n2}` the integers from `n1` to `n2` without
leading zeros, where `n1 < n2`, of any size. `{a}`, a range that does
not ascend or has an escape between its braces, and an unpaired brace
are literal. A backslash escapes the next character; an escaped `/` is
still a separator. A name with a `/` outside brackets is relative to the
directory of its `.editorconfig`; one without matches at any depth below
it. On Windows `\` separates the components of the target path;
elsewhere it is part of a name.

**Conformance.** The official core test suite
(`editorconfig/editorconfig-core-test`, pinned to commit
`895b3a65d0d823dbd0acf2bc402376381995d1b1`) runs in the `EditorConfig`
job of `code-checks.yml`. It drives the `editorconfig` example of
`vlie-sync-dispatch`
(`crates/workspace/vlie-sync-dispatch/examples/editorconfig.rs`), which
implements the core command line: `-f <name>`, `-b <version>` (before
0.9.0, `indent_style = tab` implies no `indent_size`), `-v` and
`--version`, and several file arguments, each reported under a
`[<file>]` header. `EditorConfigLookup` holds the file name and version
the adapter changes. The adapter is not part of a release.

### Severity resolution

`vlie_diagnostics::SeverityOverrides::resolve_in(kind, base, origin)`
(`crates/base/vlie-diagnostics/src/diagnostics/severity.rs`; `resolve`
is the written-file case), invoked through
`vlie_salsa::FileDiagnosticsConfig::resolve(db, kind, base, origin)`
with the file's configuration from
`vlie_salsa::diagnostics_config_for_file`, `base` from
`vlie_salsa::diagnostic_level` and `origin` from
`vlie_salsa::source_origin`, resolves each diagnostic's effective
severity in the following evaluation order:

1. **Non-configurable compiler errors**: If
   `!kind.configurable_at(base)`, returns `Some(base)` immediately,
   ignoring all configuration.
2. **Generated source**: If the file is generated and `[lint].generated`
   is off, returns `None` (`SeverityOverrides::resolve_in`), whatever a
   more specific tier says.
3. **Excluded path**: If `[lint].exclude` selects the file, returns
   `None`, whatever a more specific tier says.
4. **Path overrides**: The settings of the matching `[[lint.overrides]]`
   entries, in order: a rule, then a category, then the most specific
   group. The later entry wins among settings of one kind and, for
   groups, of one specificity.
5. **Per-code disable**: If `code` is in `disabled_rules`, returns
   `None`.
6. **Per-code severity override**: `severity_overrides.get(code)`. A
   `[lint.rules]` entry decides its code before any `[lint.categories]`
   entry, so a level re-enables one code in a disabled category.
7. **Per-category disable**: If `category` is in `disabled_categories`,
   returns `None`.
8. **Per-category severity override**:
   `category_overrides.get(&category)`.
9. **Diagnostic groups (`[lint.groups]`)**: Checked by specificity tier:
   a language-scoped (`java/<tier>`, `kotlin/<tier>`, `java/advisories`,
   `kotlin/advisories`) or `xlint:<category>` group outranks a tier
   group (`<tier>`), which outranks a broad group (`all-advisories`,
   `compiler-warnings`). When two groups of the same tier both contain
   the code and disagree, the more severe level wins (`error` >
   `warning` > `information` > `hint`), and `"off"` loses to any level.
10. **Global `[lint].enabled = false`**: If `!lint_enabled` and
    `kind.counterpart == Counterpart::VlieOnly`, returns `None`.
11. **Global `[lint].severity`**: `lint_default_severity`, if set.
12. **Default**: `base`.

A diagnostic resolved to `None` is dropped before formatting
(`REQ-3312`), and every surviving diagnostic is formatted at its
resolved severity. In `vlie check` and `vlie lsp`,
`vlie_salsa::check_enabled` also consults `DiagnosticsConfig` before
running configurable checks alongside the compilation's `-Xlint`,
`-Xdoclint`, `-nowarn`, and `-XD` options and, for Kotlin, its kotlinc
`-Wextra`.

### Release check setting

The top-level user configuration key `release_check` is a boolean with
default true (`REQ-0797`). Setting it to false or setting
`VLIE_NO_RELEASE_CHECK` disables release checks. The project
configuration cannot enable checks. A project with
`[sync] offline = true` suppresses them; so does an explicit offline
sync.

## Failure paths

`vlie_sync_dispatch::config::parse` rejects the following with a
`ConfigError` that names the file (`REQ-3302`). `ConfigError::Io` and
`ConfigError::Toml` report a file that can't be read or parsed. The
latter gives the line, the column and what is wrong there, and never
quotes the line or the value of a build property, which may be a secret.
A user configuration with malformed TOML reports the same position and
message. Type and value errors in the user-only settings report the full
configured key and the expected type or value, without quoting a source
line. Every rejected project setting value is a `ConfigError::Invalid`,
whose message is the file's path followed by the `InvalidSetting` naming
the key or value; the sync-only loader reports it the same way. Invalid
sync settings given on the command line come from no file, so sync
reports them as `SyncError::InvalidSettings`.

- Unreadable explicit config path (`ConfigError::Io`) or malformed TOML
  syntax (`ConfigError::Toml`).
- A top-level `schema_version` above the supported version `1`
  (`InvalidSetting::UnsupportedSchemaVersion`). The version is read
  before any other key is deserialized, so a newer file whose known keys
  changed shape still reports its version instead of a type error.
- Malformed `[project].kotlin_version` (must parse as `"major.minor"`,
  `InvalidSetting::InvalidKotlinVersion`).
- Unsupported or malformed compiler analysis flags in `[compiler.java]`
  or `[compiler.kotlin]` (`InvalidSetting::InvalidCompilerOption`) or
  wrong TOML types (`InvalidSetting::InvalidCompilerType`). Both name
  the full key.
- Invalid `[sync]` timeout, profile, property, or init script path
  (`InvalidSetting::InvalidSync`).
- Invalid `[lint].severity` (anything other than `"error"`, `"warning"`,
  `"information"`, `"hint"`; `"off"` is rejected,
  `InvalidSetting::InvalidGlobalSeverity`).
- A glob in `[lint].exclude` with malformed syntax, or one that can
  match no path below the folder: an empty one, one that starts with
  `/`, or one with a `.` or `..` component
  (`InvalidSetting::InvalidLintExclude`).
- An invalid `[[lint.overrides]]` entry
  (`InvalidSetting::InvalidLintOverride`), whose message names the entry
  by its position in the file, counted from one, and the reason: a
  missing or empty `files`, an invalid glob, an invalid level, an
  unknown category, or a rule parameter.
- Invalid value in `[lint.groups]`
  (`InvalidSetting::InvalidGroupSetting`). Unknown group names in
  `[lint.groups]` are not errors: they produce a configuration warning
  with the closest valid group suggestion and are ignored.
- Unknown category slug in `[lint.categories]`
  (`InvalidSetting::UnknownCategory`) or invalid category setting
  (`InvalidSetting::InvalidCategorySetting`).
- Invalid value in `[lint.rules]`
  (`InvalidSetting::InvalidRuleSetting`), invalid `level` key inside a
  `[lint.rules."<code>"]` table (`InvalidSetting::InvalidRuleLevel`), or
  an unknown parameter name, wrong parameter type for a built-in rule's
  `DiagnosticKind::params` schema, or unsupported TOML parameter value
  type (`InvalidSetting::InvalidRuleParam`).
- Invalid extension ID in `[extensions].enable` or
  `[extensions].disable` (`InvalidSetting::InvalidExtensionId`).
- A `[starlark]` budget of zero or above its maximum
  (`InvalidSetting::InvalidScriptBudget`).
- Invalid `[format]`, `[format.java]`, or `[format.kotlin]` value (an
  `indent_style` other than `"space"` or `"tab"`, or an integer outside
  its range, `FormatConfigError::InvalidValue`) and `use_editorconfig`
  inside a language table (`FormatConfigError::SharedOnlyKey`), each
  naming the table and key.

Invalid values on known keys fail loading because running with a
partially understood configuration is worse than halting (`vlie check`
exits `2`; `vlie lsp` warns once and falls back to `Config::default`).
For top-level tables and fixed-schema sections (other than the user-only
`[daemon]` warning and `[starlark]` unknown-key warnings), unrecognized
tables and unrecognized structural fields are silently ignored
(`REQ-3303`) rather than rejected as errors, so a typo in a top-level
table or fixed-schema key (such as `[formt]` or `memo-scale`) is
silently ignored. Dynamic map sections apply their own entry rules:
`[lint.categories]` rejects unknown category slugs
(`InvalidSetting::UnknownCategory`), built-in `[lint.rules."<code>"]`
tables validate parameter keys and types against
`DiagnosticKind::params` through `toml::Value` and reject unknown or
mistyped keys (`InvalidSetting::InvalidRuleParam`), and extension
`[lint.rules."<code>"]` tables retain arbitrary parameter keys as typed
`RuleParamValue` entries while rejecting unsupported TOML value types
(`InvalidSetting::InvalidRuleParam`). Separately, a top-level
`schema_version` above the supported version `1` fails loading with
`InvalidSetting::UnsupportedSchemaVersion` before any other key is read,
so an older Vlie reports a newer file instead of misreading it.
