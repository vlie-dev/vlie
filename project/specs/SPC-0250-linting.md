---
id: SPC-0250
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1280,
    REQ-1289,
    REQ-1290,
    REQ-1292,
    REQ-1293,
    REQ-1282,
    REQ-1283,
    REQ-1285,
    REQ-1286,
    REQ-1287,
    REQ-3429,
    REQ-3430,
    REQ-7204,
    REQ-7420,
    REQ-7422,
    REQ-7423,
    REQ-7803,
    REQ-8910,
    REQ-8911,
    REQ-8913,
    REQ-8915,
    REQ-8916,
    REQ-9204,
    REQ-6227,
  ]
---

# Linting: lints as configurable diagnostics

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| Owning crates / modules | `vlie-diagnostics::diagnostics` (`meta/mod.rs`, `kind.rs`, `groups.rs`, `severity.rs`), `vlie-sync-dispatch::config`, `vlie-workspace::config`, `vlie-salsa` (`lib.rs`, `inputs.rs`), `vlie-compiler-options` (`javac_options.rs`), `vlie-syntax` (`analysis/mod.rs`), `vlie-parse-queries` (`queries.rs`), `vlie-analysis` (`composition.rs`, `semantic.rs`), `vlie-analysis-annotations-java` (`unused_imports.rs`), `vlie-analysis-symbols` (`suppression.rs`), `vlie_ide_code_actions::code_actions`, `vlie-lsp-session` (`server.rs`), `vlie-lsp-protocol` (`diagnostics.rs`) |

Core lint configurability, `.vlie.toml` `[lint]` severity resolution,
structural check skipping (`REQ-7420`), Java `javac -Xlint` / `-nowarn`
/ `-Werror` / `-Xdoclint` / `-XD*` warning parity (`REQ-8910`), inline
suppression (`SPC-0240`), and code-keyed `quickfix` code actions
(`vlie_ide_code_actions::code_actions`) are implemented across the
crates listed above.

## Scope

This specification defines what makes a diagnostic configurable
(compiler-mirror warnings and built-in advisories), how `.vlie.toml` and
build-tool compiler options govern check execution and effective
severity, how configurable checks run inside existing analysis stages
without a separate lint pass, and how lints connect to suppression,
`quickfix` code actions, and extensions. The core `Diagnostic` and
`DiagnosticKind` descriptor model lives in `SPC-0230`, stage composition
and suppression mechanics live in `SPC-0240`, `.vlie.toml` loading lives
in `SPC-0770`, and code-action transactions live in `SPC-0370`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

```mermaid
flowchart TD
 TOML[".vlie.toml [lint] (vlie-sync-dispatch)"] --> DC["DiagnosticsConfig (Salsa input)"]
 CLI["CLI --min-severity (vlie check)"] --> DC
 BUILD["Build javac args (vlie-salsa::JavacOptions)"] --> GATE["vlie-salsa per-file check decision"]
 PACKAGE["Declared Java package (parse queries)"] --> GATE
 DC --> GATE
 GATE -->|"false: check skipped (0 executions)"| SKIP["No work / no diagnostic"]
 GATE -->|"true"| STAGE["Existing stage queries (parser, resolve, infer, cfg, analysis)"]
 STAGE --> SUPP["Suppression & composition (vlie-analysis::all_diagnostics)"]
 SUPP --> SEV["SeverityOverrides::decide_in at diagnostic_level (vlie-diagnostics, vlie-salsa)"]
 DC --> SEV
 SEV --> OUT["CLI / LSP output & code-keyed fixes (vlie_ide_code_actions::code_actions)"]
```

### Configurable diagnostics vs. compiler errors

Vlie represents compiler errors, compiler-mirror warnings, and built-in
advisories through the single `DiagnosticKind` descriptor table
(`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`). Codes use the
language-prefixed format `J<MM><NNN>` or `K<MM><NNN>` with no severity
letter; `DiagnosticKind::name` returns the Rust PascalCase variant
identifier (such as `"UnusedImport"` or `"KPlatformTypeCoercion"`), not
a kebab-case slug.

`DiagnosticKind::configurable_at(base)`
(`crates/base/vlie-diagnostics/src/diagnostics/meta/mod.rs`) determines
whether `.vlie.toml` can disable or re-level a diagnostic in a file
where its level before configuration is `base`, the level
`vlie_salsa::diagnostic_level` resolves from the descriptor's level rule
and the file's Kotlin language features (`REQ-3418`); `configurable` is
`configurable_at(default_severity)`:

| Diagnostic class                                                                | Level before configuration          | `counterpart`                                 | Configurable |
| ------------------------------------------------------------------------------- | ----------------------------------- | --------------------------------------------- | ------------ |
| Internal diagnostic (`Category::Internal`)                                      | Any                                 | Any                                           | `false`      |
| Hard compiler error                                                             | `Error`                             | `Javac` or `Kotlinc` (no `-`-prefixed option) | `false`      |
| Option-gated compiler error (e.g., `-Xdoclint` syntax errors `J28001`–`J28018`) | `Error`                             | `Javac` with `-`-prefixed `javac_lint`        | `true`       |
| Compiler-mirror warning (`javac -Xlint`, `kotlinc` warning)                     | `Warning`, `Information`, or `Hint` | `Javac` or `Kotlinc`                          | `true`       |
| Built-in advisory lint                                                          | `Warning`, `Information`, or `Hint` | `VlieOnly`                                    | `true`       |
| Stale-model notice `J33063` (`REQ-1132`)                                        | `Information`                       | `VlieOnly`                                    | `false`      |

A feature-gated compiler mirror such as `K01066` falls in the
compiler-mirror warning row in a file without its feature and in the
hard compiler error row in a file with it, so the configuration and
source suppressions silence it only where kotlinc reports a warning. Any
non-configurable diagnostic ignores `.vlie.toml` overrides and always
resolves to its level before configuration (`REQ-7204`, `REQ-7803`). For
advisory suppression names, neutral existing names such as `unused` stay
Vlie's own name, while non-neutral or vendor-prefixed names receive a
Vlie synonym while accepting both as data. Revisit advisory default-off
policy if users enable most off-by-default advisories in reported
`.vlie.toml` configurations.

### Configuration and precedence (`.vlie.toml`)

`vlie-sync-dispatch::config::parse`
(`crates/workspace/vlie-project-model/src/config.rs`) parses the
`[lint]` section and `vlie-workspace::config::diagnostics_config`
translates it into the `DiagnosticsConfig` Salsa input:

```toml
[lint]
enabled = true
severity = "warning"

[lint.groups]
style = "off"
"java/performance" = "warning"

[lint.categories]
nullability = "off"

[lint.rules]
"K46001" = "off"
"K12012" = "error"

[[lint.overrides]]
files = ["**/src/test/**"]
[lint.overrides.groups]
javadoc = "off"
```

- `[lint.rules]` keys each entry by diagnostic code
  (`DiagnosticKind::code`), never by `name` (`REQ-3306`), and accepts
  either a level string (`"error"`, `"warning"`, `"information"`,
  `"hint"`, or `"off"`, `REQ-1285`, `REQ-7204`) or a table containing an
  optional `level` key (same five values) and typed rule-specific
  parameters (`RuleParamValue`: `Bool`, `Int(i64)`, `String(SmolStr)`,
  or `List(Box<[SmolStr]>)`). Built-in descriptors declare their
  accepted parameter names and types in `diagnostics!`
  (`DiagnosticKind::params`), and a built-in rule accepts only the
  parameters its descriptor declares (no built-in descriptor declares
  any parameters). `vlie_sync_dispatch::config::parse` validates
  built-in rule parameters against that schema
  (`InvalidSetting::InvalidRuleParam`) while passing extension-rule
  parameters through unchecked.
  `vlie-workspace::config::diagnostics_config` copies rule parameters
  into `DiagnosticsConfig::rule_params`
  (`BTreeMap<SmolStr, BTreeMap<SmolStr, RuleParamValue>>`). On live
  reload in `vlie-lsp`, a parameter-only edit updates
  `DiagnosticsConfig::rule_params` in place via `set_rule_params`
  without replacing the handle. Checks read their parameters through
  `vlie_salsa::rule_params(db, file, kind)` (or
  `vlie_salsa::rule_params_for_code(db, file, code)` for extension
  rules), which projects one rule's `RuleParams` through a tracked Salsa
  query so changing another rule's parameters does not re-execute checks
  that read this rule's parameters or checks that read no parameters.
  `DiagnosticsConfig.severity_overrides` and `disabled_rules` key off
  codes because `DiagnosticKind::name` returns raw PascalCase Rust
  variant identifiers with no reverse registry; a hand-maintained
  friendly-name table drifts, and mechanical PascalCase-to-kebab-case
  derivation requires collision checking across hundreds of codes.
  Hand-authored `.vlie.toml` files use inline comments for readability.
- `[lint.categories]` keys each entry by the kebab-case `MM` subject
  category slug (`Category::from_slug`, `REQ-3307`) and accepts the same
  five values. Bulk toggling uses `MM` subject categories rather than
  analysis stages because users reason about problem domains such as
  `nullability`, not internal pipeline stages; stage-based toggling is
  excluded. Disabling or re-leveling a category affects only
  configurable codes in that category; hard compiler errors keep their
  fixed `Error` level (`REQ-7803`). A category level turns no
  default-off code on: only a `[lint.rules]` level or a `[lint.groups]`
  level does (`DiagnosticsConfig::runs`), and a code turned on via
  `[lint.rules]` keeps its own level over its category's and group's.
- `[lint.groups]` keys each entry by a built-in `DiagnosticGroup`
  spelling (`REQ-6227`) and accepts `"error"`, `"warning"`,
  `"information"`, `"hint"`, or `"off"`. Setting a group to a severity
  enables its configurable members (including default-off codes) at that
  level; setting it to `"off"` disables them so their checks do not run.
  An unknown group name produces a configuration warning naming the
  closest valid group, while the file still loads and the unknown
  setting is ignored; an invalid level is a parse error.
- `[lint].exclude` globs turn every configurable diagnostic of the
  matching files off, and each `[[lint.overrides]]` entry gives rules,
  categories, and groups a setting in the files its `files` globs match
  (`REQ-6227`; glob rules and precedence in `SPC-0770`).
  `vlie_salsa::diagnostics_config_for_file` returns a file's
  `FileDiagnosticsConfig`: the `DiagnosticsConfig` of its folder and its
  bucket, the `PathSettings` of the entries that match it. One tracked
  query per file matches the globs, so their cost does not grow with the
  number of checks. Buckets compare by the settings they hold, so an
  edit to an entry re-executes checks only in the files whose settings
  change. On live reload `vlie-lsp` sets `DiagnosticsConfig::path_lints`
  in place when no project-wide level changed.
- `[lint].enabled = false` disables diagnostics with
  `Counterpart::VlieOnly` while leaving compiler-mirror warnings
  (`Counterpart::Javac` / `Counterpart::Kotlinc`) enabled (`REQ-3431`).
- `[lint].severity` sets the fallback severity for configurable
  diagnostics not matched by a rule, category, or group override, and
  accepts `"error"`, `"warning"`, `"information"`, or `"hint"`.
- `vlie_diagnostics::SeverityOverrides::decide_in` and
  `vlie_salsa::check_enabled` evaluate rules in order: the
  generated-source rule (a configurable diagnostic in a generated file
  is off unless `[lint].generated` is on), the `[lint].exclude` rule,
  the matching `[[lint.overrides]]` settings (a rule, then a category,
  then a group by specificity, the later entry winning within each),
  per-code disable, per-code override, per-category disable,
  per-category override, `[lint.groups]` (language-scoped or `xlint:`
  group first, then tier group, then broad group; when two groups of the
  same tier both contain a code and disagree, the more severe level wins
  and `"off"` loses to any level), `[lint].enabled = false` (for
  `Counterpart::VlieOnly` only), `[lint].severity`, then the level
  before configuration. `SeverityOverrides::decide_in` delegates
  default-enabled, hidden `-XD*`, and `-Xdoclint` gating to the per-file
  check decision in `vlie-salsa`, assuming every diagnostic reaching it
  passed that gate. A descriptor's default state is its `default = off`
  field in `kind.rs`, which a unit test holds to `javac` 25's default
  lint categories.

### Built-in diagnostic groups

`vlie_diagnostics::DiagnosticGroup`
(`crates/base/vlie-diagnostics/src/diagnostics/groups.rs`) is the closed
set of named groups. `members()` derives each group's codes from
descriptor metadata alone: the theme (`DiagnosticKind::category`), the
theme's kind, the code's language letter, the default severity,
`javac_lint` and configurability. No descriptor names a group.

| Group                                         | Members                                                               |
| --------------------------------------------- | --------------------------------------------------------------------- |
| A tier, such as `style`                       | The codes of the tier's advisory themes                               |
| `java/<tier>`, `kotlin/<tier>`                | The tier's codes of that language                                     |
| `all-advisories`                              | The codes of every advisory theme                                     |
| `java/advisories`, `kotlin/advisories`        | The advisory-theme codes of that language                             |
| `compiler-warnings`                           | The codes of compiler-rule themes whose default severity is a warning |
| `xlint:<category>`, such as `xlint:unchecked` | The codes whose `javac_lint` is that `javac -Xlint` category          |

One table gives each tier its themes, so no theme is in two tiers:

| Tier            | Themes             | Subject                                               |
| --------------- | ------------------ | ----------------------------------------------------- |
| `correctness`   | `40`–`43` and `45` | The code most likely computes a wrong result or fails |
| `suspicious`    | `44` and `47`–`49` | Can be intended, but misleads a reader or hides a bug |
| `nullness`      | `46`               | Advisory nullness checks                              |
| `unused`        | `50`–`54`          | Unused, redundant and simplifiable code               |
| `style`         | `60`–`64`          | Naming, layout and idiom                              |
| `performance`   | `70`               | Runtime cost                                          |
| `concurrency`   | `71`               | Threads and shared state                              |
| `resources`     | `72`               | Resources to close or release                         |
| `serialization` | `73`               | Serialization hazards                                 |
| `security`      | `74`               | Security hazards                                      |
| `migration`     | `80`–`81`          | Legacy APIs and platform usage                        |
| `javadoc`       | `82`               | Documentation comments                                |
| `design`        | `83`               | Design of types and members                           |

A group holds only codes that are `configurable` at their default level,
so no group holds a compiler error without an option of its own, the
stale-model notice or a `Category::Internal` code. An `xlint:` group
exists for each category that such a code names. `always`, which marks a
warning javac prints with no category, and the values that start with
`-`, which name options of their own, form no group. A group is part of
the configuration, which compilations with different javac versions
share, so a code belongs to the category it has in the newest javac that
Vlie supports, whatever javac a compilation uses. A theme is switched
under `[lint.categories]` and has no group spelling.

`DiagnosticGroup::parse` reads a group's exact spelling, the one
`Display` writes. It rejects any other name with `UnknownGroup`, which
carries the valid name with the fewest edits from it, ignoring case.
`.vlie.toml` reads group names under `[lint.groups]` (`SPC-0770`).

### Listing groups and themes (`--list-groups`)

`vlie check --list-groups` prints what the effective configuration
(`--config`, else the nearest `.vlie.toml` from `--project`, else the
user configuration, if present) makes of every built-in group, under
`[lint.groups]`, and every theme with a slug, under `[lint.categories]`,
and checks no source. Each set shows its name, `= "<level>"` or
`= "off"` where its own table entry gives one, and one line per member:
the code, `off` or its level, and the deciding setting. A theme's
members are its configurable codes; a set with no member still prints.
The deciding setting is the `[lint.rules]`, `[lint.categories]`,
`[lint.groups]` or `[lint]` entry whose tier gave the level (of two
groups of one specificity that agree, the first), `default` where no
setting decides or where a code off by default is turned on by none, or
`compile error` for a code whose level at the configured Kotlin version
is fixed.

The state is that of a written file of a build that passes no compiler
option, at the `[project]` language versions: the build model is not
loaded, so build options and generated sources are not reflected. It is
also that of a file no path glob selects, so `[lint].exclude` and
`[[lint.overrides]]` are not reflected either. `--format text` and
`compact` print the lines above. `--format json` prints one document:
`{"groups": [set], "categories": [set]}`, where a set is
`{"name", "configured", "members"}` (`configured` is `null` without an
entry) and a member is `{"code", "level", "setting"}`. Other formats,
scope options, and options that shape or fix a report are refused, and a
failed run exits `2`; a listing exits `0`. Unknown group names are
warned about on stderr. `vlie_diagnostics::SeverityOverrides::decide_in`
gives the level and its tier, `vlie_salsa::configured_state` adds
default enablement through `FileDiagnosticsConfig::runs`, and
`vlie_workspace::lint_listing` builds the listing that `vlied` renders.

### Stage ownership and structural check skipping

Configurable diagnostics are emitted from the existing analysis stage
that already computes their facts, never from a separate lint pass
(`REQ-1280`, `REQ-9204`), and no lint duplicates a condition already
reported by a compiler-parity diagnostic (`REQ-1283`). Vlie has no
built-in `LintRule` trait or separate `syntax_lint` / `semantic_lint`
Salsa queries; built-in lints share the stage lifecycle and availability
gating of their owning stage. Introduce a dedicated multi-stage lint
pass only if built-in lints emerge that require combining facts owned by
no single existing stage, or if profiling shows disabled checks inside
shared stage walks cannot be skipped cheaply enough via
`vlie_salsa::check_enabled`.

Lints that depend on test-source membership use
`vlie_analysis::is_test_source`, which reads the compilation marking
described in SPC-0160 (REQ-9204).

The semantic stage exposes the same memoized per-file reference index
that editor reference search uses (`SPC-0290`). A cross-file lint reads
the index through `SemanticContext::reference_index`, including resolved
Kotlin documentation links and JVM-projected uses, without requesting
diagnostics for the referenced file (`REQ-9204`).

The analysis crate has a JDK method table (`JdkMethod`) and a lookup
(`find_resolved`) that match a call by the method it resolved to, not by
a spelled type name. An entry names the declaring class's binary name,
the method name, the erasures of its parameter types (a primitive by its
Java keyword, a type variable by its bound), an `Availability` and a
receiver rule. The lookup reads the callee in the call's file's class
view, a Kotlin type the JVM maps under its JVM name, and matches an
entry when the name and parameter erasures are equal and the declaring
class is the entry's owner. Under the `AnySubtype` rule the declaring
class may also be a subtype of the owner, and an override of the method,
whose parameters as the subtype reads them have the erasures of the
overridden method's, matches, including an override in a local or
anonymous class. A user class that shares a JDK class's simple name
never matches. `Availability` holds the first Java release and the first
Kotlin API version at which the entry's replacement applies. A Java call
is gated by the file's Java release and a Kotlin call by the configured
`-api-version`, or the language version when none is set; a call below
its bound matches nothing. The table holds identity and release only:
purity and collection roles stay in the domain tables that own them.

| Facts required                           | Owning stage query                                                 | Examples                                                                                                                                                                   |
| ---------------------------------------- | ------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| CST only                                 | `vlie_parse_queries::syntax_check_diagnostics`                     | `J29001 EmptyIfBody`, `J15016 JMissingDeprecatedAnnotation`, `J15017`, `J15018`, `J24009`–`J24010`, `J28001`–`J28022`, `K01066`, `K09018`, `K19008`                        |
| Import map / resolution                  | `vlie_resolve::file_import_map`                                    | `K03006 KOperatorRenamedOnImport`                                                                                                                                          |
| Types and expressions                    | `vlie_inference_bodies::infer_body`                                | `J09011`–`J09017` (`unchecked`/`rawtypes`), `J29002 RedundantCast`, `J29003`–`J29006`, `K12012`, `K46001 KPlatformTypeCoercion`                                            |
| Control and dataflow                     | `vlie_cfg_queries::flow_diagnostics`                               | `J19007 CaseFallThrough`, `J20008 FinallyCannotComplete`, `K11010 KTailRecursionInTry`, `K20003 KUnreachableCode`, `J50002`, `J50003`, `K29001`–`K29004`                   |
| Cross-declaration / whole-file semantics | `vlie_analysis::semantic_diagnostics`                              | `J50001 UnusedImport`, `J24002`–`J24011` (`serial`, `this-escape`, `exports`), `J30001`–`J30006` (`deprecation`/`removal`/`preview`), `J33058`–`J33060`, `J28023`–`J28033` |
| Resolved initialization references       | `vlie_analysis::hir_diagnostics`                                   | `J24001 IllegalFieldReference`                                                                                                                                             |
| Compilation options / class files        | `vlie_analysis::compilation_diagnostics`, `class_file_diagnostics` | `J33002` (`-Werror`), `J33006`–`J33040` (`options`/`path`/`processing`), `J33041`–`J33046` (`classfile`), `J33061`–`J33062` (configuration advisories, on by default)      |

Disabled checks are skipped structurally before running (`REQ-7420`,
`REQ-3915`):

- `vlie_salsa::check_enabled(db, file_id, kind)`,
  `check_enabled_in_package(db, file_id, kind, package)` and
  `compilation_level(db, files, kind, javac, versions)` (which applies
  no generated-source rule and returns the level the check's findings
  are reported at, or `None` where it is off) combine
  `DiagnosticsConfig` (including CLI `--min-severity`) with the
  compilation's `JavacOptions`, its `KotlincOptions` (`-Wextra`,
  `-Xuse-fir-experimental-checkers`) and `TargetVersions` inside each
  stage query. Both file-stage gates and diagnostic delivery select the
  configuration of the deepest workspace folder containing the file
  (REQ-9944, SPC-0266). Built-in configurable checks—including
  generated-source gating—share this single gate rather than adding
  separate post-filters. `check_enabled` decides configurability from
  `vlie_salsa::diagnostic_level(db, file_id, kind)`, which reads the
  file's `LanguageVersions` only for a `LevelRule::Gated` descriptor, so
  the fixed-level descriptors record no extra dependency.
- Syntax, semantic and HIR dispatch and final diagnostic delivery use
  `vlie_parse_queries::queries::check_enabled(db, file, kind)`. This
  source gate supplies the declared Java package lazily from a tracked
  projection of the diet CST. Salsa resolves configuration before the
  compiler's `-Xdoclint` group and package selectors. It reads the
  package only if an enabled group has effective package selectors and
  the compiler decides inclusion. The lower-level `check_enabled` serves
  package-independent checks. If effective selectors need a package and
  package context is unavailable, those selectors cannot establish
  inclusion. An unnamed Java package has the known empty name. A
  semantic visitor whose codes are all off in that package is neither
  constructed nor dispatched. The same decision controls each code's
  delivery, including a code emitted by a visitor with several codes.
  `doclint_package_gate.rs` asserts actual semantic visit counts,
  per-code executions and delivery; `diagnostic_policy_contract.rs`
  verifies package, compiler and configuration precedence through
  Salsa's public gate.
- A check of a whole compilation runs when its code is on in the bucket
  of any file it speaks for, so it is off when every file is excluded or
  overridden to `"off"`. `CheckedFiles` names those files:

  - the compilations of an option group, and the one compilation for a
    finding that reads its class path or its class files;
  - a build module where the project model lists no compilation, and for
    a diagnostic captured from the build, which names no compilation;
  - the files that compile with the default options, those whose
    `CompilerOptions::owner_of` is `OptionsOwner::Default`;
  - the workspace for `J33062`;
  - the files themselves for class files that no named compilation
    reads, and for `J33061`, which only the files with an incomplete
    class path report.

  A bucket is a workspace folder's configuration with the settings its
  path globs give, so a scope with files in several folders reads the
  configuration of each. A module or compilation with no file has the
  project settings of the folder of its build descriptor, and any other
  scope with none those of the first folder.

- `CompilationDiagnostic::severity` is the level of the finding: the
  most severe one that a bucket the check runs in gives it. A bucket
  where the code is off, by a setting or by the compiler's options, adds
  no level. Merging equal findings of a module keeps the most severe
  level of the compilations that found them, and reporting reads no
  configuration.
- The enum-constant analysis of class files serves both `J33056` and
  `J33057`, because which of them a constant gets follows from the
  constants before it. It runs when either code is on, and reads no
  annotation constant when both are off.
- Dropping disabled diagnostics after production wastes work
  constructing, cloning, and discarding high-volume configurable
  diagnostics (such as `K46001 KPlatformTypeCoercion`). Reading
  `DiagnosticsConfig` as a tracked Salsa input participates cleanly in
  incremental invalidation, while non-configurable compiler errors
  return `true` without reading it, leaving `diet_cst`, `full_cst`,
  `lexer_diagnostics`, and `item_tree` independent of lint configuration
  (matching the accepted tradeoff with `REQ-1005` in `SPC-0100`).
- Because hard compiler errors are unconfigurable, stages whose
  intermediate representation feeds compiler errors (such as
  `vlie-cfg-queries` building CFGs for non-configurable flow errors
  alongside configurable warnings `J19007`, `J20008`, `J50002`,
  `J50003`, `K20003`, and `K29001`–`K29004`) skip only the disabled
  configurable checks rather than skipping CFG construction wholesale.
- In `vlie-parse-queries`, `syntax_check_diagnostics` skips any
  `SyntaxCheck` whose `codes` are all disabled before entering the CST
  walk; a configurable check raises its own execution counter in `visit`
  (such as `K01066`'s `WrappedLhsInAssignment`).
- In `vlie-name-resolution`, `vlie-inference-bodies`,
  `vlie-cfg-queries`, and `vlie-analysis`, configurable checks gate
  themselves on `check_enabled` and increment their execution counter
  only when enabled (`K03006` once per named Kotlin import, `K11010` and
  `K20003` once per Kotlin body, and each enabled liveness code
  `J50002`, `J50003` and `K29001`–`K29004` once per body that parses
  cleanly; `semantic_diagnostics` runs its `SemanticCheck` walk and
  filters disabled codes in `all_diagnostics`'s `finish` pass).
  `vlie_runtime::counters::record_stage` counts only the stage codes
  that are not configurable at their default level.
- `tests/crates/vlie-testsuite/tests/disabled_checks.rs` iterates over
  every configurable `DiagnosticKind` in `DiagnosticKind::ALL` and
  verifies that off-by-default codes, `[lint.rules] "<code>" = "off"`,
  and `--min-severity error` record `0` check executions and `0`
  reported diagnostics, and verifies that enabling `all-advisories` runs
  every member of `unused` (including default-off codes) while setting
  `unused = "off"` drives their executions and reports to `0`. The test
  turns the first Java and the first Kotlin code of every group off
  through a `[[lint.overrides]]` entry, and requires the same zeros. The
  isolated `folder_diagnostics.rs` binary also verifies folder-specific
  execution gates (including a disabled group), compilation fallback
  selection, and warm-database updates and rebuilds.
- **Revisit conditions**: Reverse structural stage gating only if
  profiling shows disabled-diagnostic construction and cloning overhead
  is negligible and shared intermediates prevent skipping meaningful
  work, or where runtime-discovered external rule codes from Starlark or
  WASM packs cannot declare static `DiagnosticKind` slices.

### Kotlin standard-library function table

A check that recognizes a Kotlin standard-library call matches the
call's resolved callee, never its spelling, so a user's own `first` or
`let` never matches (`REQ-9204`). `vlie_analysis::kotlin_stdlib` is the
one table every such check reads:

- `callee_of(db, def)` describes a resolved `DefId` as a `StdlibCallee`:
  its kind (function, property or constructor), its fully qualified name
  (the package for a top-level function, the class for a member), its
  extension receiver's class and its value parameters' classes, read
  from the library's Kotlin metadata. A type parameter stands for its
  first upper bound, or `kotlin.Any` without one. A declaration from
  source, or one without Kotlin metadata, has no callee.
- `lookup(&StdlibCallee)` returns the `StdlibFn` entry whose kind, name,
  receiver and parameters all equal the callee's, or `None`.
- An entry records a stable `id` (`Iterable.first`,
  `CharSequence.substring(Int, Int)`, `let`; an overload that differs
  only in parameters appends them) and its `Facts`: `pure`,
  `returns_receiver`, `calls_in_place` and `must_use`.
- Every entry is in the standard library of every supported API version,
  2.0 and later, so a check may suggest any of them as a replacement.
- Inference records a resolved callee for a call, a property read, and a
  Kotlin construction. A construction of a library class records its
  constructor when exactly one constructor of the class takes the call's
  number of arguments. A member the receiver's class overrides resolves
  to the most derived declaration, so the table lists `List`, `Set`,
  `Map` and `String` members (`List.size`, `Map.isEmpty`,
  `String.length`) beside the `Collection` and `CharSequence` ones, and
  the `List` and `Collection` extension overloads beside the `Iterable`
  ones.

The table is static data. Its tests hold that no two entries share a key
or an id, that every entry resolves against the Kotlin standard
library's declarations, and that a user-defined function with a
standard-library name finds no entry. A check that needs another
standard-library call adds an entry to this table instead of keeping a
list of names of its own.

### Build compiler options (`-Xlint`, `-nowarn`, `-Werror`, `-Xdoclint`, `-XD*`)

For Java compilations, `vlie_salsa::javac_options` parses each
compilation's recorded javac arguments into `JavacOptions`
(`LintOptions`, `DoclintOptions`, `HiddenOptions`, `nowarn`, `werror`),
and `check_enabled` and `compilation_level` evaluate them beneath
`.vlie.toml`. Build `-Xlint` options are stored per compilation in
`JavacOptions` rather than written into `.vlie.toml` at sync because
`.vlie.toml` is workspace-wide while `-Xlint` flags vary per
compilation, and separating them preserves `.vlie.toml` override
precedence:

1. **Configuration overrides build options (`REQ-1290`)**: A code set to
   `"off"` in `.vlie.toml`, a category set to `"off"` for its codes that
   `[lint.rules]` gives no level, or a `[lint.groups]` entry whose
   winning group setting is `"off"` for its codes that `[lint.rules]`
   and `[lint.categories]` do not override, stays off regardless of
   build flags; a code explicitly given a level in `[lint.rules]`, or
   whose winning `[lint.groups]` setting is a level, is enabled in every
   compilation at its resolved level. `[lint.categories]` and
   `[lint].severity` change only the level of warnings that are
   otherwise enabled.
2. **`-Xlint` (`REQ-1289`)**: Without a `[lint.rules]` or
   `[lint.groups]` override, a javac warning runs when javac 25's root
   `Lint` enables its category for that compilation's release and
   preview setting (`vlie_diagnostics::javac_default_lint`, including
   release-gated defaults such as `dep-ann` from release 9 and
   `strictfp` from release 17, `preview` when `--enable-preview` is off,
   and `options` unless disabled by `-Xlint:none` or `-Xlint:-options`).
   `path` follows `javac`'s `Options.isLintSet("path")`, staying off by
   default and enabling only on `-Xlint:path` or `-Xlint` / `-Xlint:all`
   without `-Xlint:-path`
   (`crates/base/vlie-compiler-options/src/javac_options/lint.rs`).
   Multiple `-Xlint:` flags accumulate order-independently as a set
   (`-Xlint:all -Xlint:-serial` equals `-Xlint:-serial,all`; an explicit
   `<category>` overrides `-<category>`), and `synchronization` is
   accepted as an alias for `identity` (`LINT_ALIASES`).
3. **Hidden `-XD*` options**: `HiddenOptions` parses only the `-XD`
   flags that change what `javac` 25 reports (`-XDforcePreview`,
   `-XDfind=mode(,mode)*` supporting `all` and `-mode`, whose last
   occurrence counts, `-XDuseBeforeDeclarationWarning`,
   `-XDwarnOnAccessToMembers`, `-XDrawDiagnostics` and
   `-XDprocess.packages`) and ignores every other `-XD` flag, as most do
   not affect diagnostics and `javac` rejects none. `-XD` options follow
   two paths: lint-gating options
   (`-XDfind=diamond|local|lambda|method`,
   `-XDuseBeforeDeclarationWarning`, `-XDwarnOnAccessToMembers`) flow
   through `check_enabled` beneath `.vlie.toml` overrides, whereas
   behavior-changing options (`-XDforcePreview` via
   `TargetVersions::java_force_preview`, `-XDrawDiagnostics` via
   `javac_options_of`) are read directly by the checks whose rule they
   change.
4. **`-nowarn` (`REQ-1292`)**: Drops every javac warning except
   mandatory warnings (`deprecation` except `J15017`, `removal`,
   `unchecked`, `preview`, and `sun.proprietary`), which `-Xlint`
   controls.
5. **`-Werror`**: Emits one compilation-level `J33002` error when a
   compilation reports at least one javac warning and no error
   (`SPC-1833`), leaving individual warnings at `Warning` severity to
   match `javac` rather than promoting every warning to `Error`.
6. **`-Xdoclint` (`REQ-1293`)**: Enables the doclint `syntax` group
   (`J28001`–`J28018`), `missing` group (`J28019`–`J28022`) and
   `reference` group (`J28023`–`J28033`) only where the compilation's
   `-Xdoclint` options enable that group for all access levels in the
   declared package (`SPC-1828`). In
   `DoclintOptions::enables_at_all_access_levels`
   (`crates/base/vlie-compiler-options/src/javac_options/lint.rs`),
   entries are evaluated in order matching `javac`'s
   `Arguments.getDocLintOpts` / `Messages.Options.isEnabled`, where a
   later entry for the same name replaces an earlier one, and bare
   `-Xdoclint` alongside `-Xdoclint:none` enables doclint. Groups
   enabled only for a subset of access levels stay off because doclint
   checks inspect every declaration's comment regardless of visibility.
   `-Xdoclint/package:` selects packages like javac's `MatchingUtils`
   whole-package regexes: dots are literal, a descendant wildcard
   requires a nonempty suffix, `*` includes the unnamed package, and `$`
   is an end anchor. Thus `p$` selects `p` and `p$.*` selects none.
   Exclusions take precedence. With only exclusions, all other packages
   are included. The shared package-aware check uses the semantic Java
   package name after Unicode escape translation and removal of
   identifier-ignorable characters.
7. **Revisit conditions**: If users report that build `-Xlint` or
   `-nowarn` options hide warnings they expect Vlie to report in the IDE
   and require widespread `[lint.rules]` overrides, revert those build
   options to advisory.

| Build `-Xlint` options         | Warnings on with no `.vlie.toml` override                                                                                                          |
| ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| None                           | javac defaults for the compilation's release (`dep-ann` from 9, `strictfp` from 17, `removal`, `options`, `preview` when preview is off, `always`) |
| `-Xlint:unchecked`             | javac defaults plus `unchecked`                                                                                                                    |
| `-Xlint:path`                  | javac defaults plus `path`                                                                                                                         |
| `-Xlint` or `-Xlint:all`       | Every `-Xlint` category                                                                                                                            |
| `-Xlint:all,-serial`           | Every `-Xlint` category except `serial`                                                                                                            |
| `-Xlint:none -Xlint:removal`   | `removal` only                                                                                                                                     |
| `-Xlint:-options` at release 8 | javac defaults without obsolete-level warnings                                                                                                     |

| Build `-Xdoclint` options          | Doclint groups on with no `.vlie.toml` override |
| ---------------------------------- | ----------------------------------------------- |
| `-Xdoclint` or `-Xdoclint:all`     | `syntax`, `missing` and `reference`             |
| `-Xdoclint:all -Xdoclint:-missing` | `syntax` and `reference`                        |
| `-Xdoclint:syntax`                 | `syntax`                                        |
| `-Xdoclint:all/protected`          | None (partial access levels stay off)           |
| `-Xdoclint:none` or absent         | None                                            |

### Implemented warning and advisory coverage

- **Java compiler warnings (`REQ-8910`)**: Implemented across the
  `javac -Xlint` categories (`deprecation`, `removal`, `unchecked`,
  `rawtypes`, `cast`, `divzero`, `empty`, `fallthrough`, `finally`,
  `overrides`, `overloads`, `serial`, `static`, `this-escape`, `try`,
  `varargs`, `dangling-doc-comments`, `dep-ann`, `strictfp`, `exports`,
  `module`, `opens`, `options`, `path`, `preview`, `processing`,
  `requires-automatic`, `requires-transitive-automatic`, `restricted`,
  `text-blocks`, `identity`, `classfile`, `auxiliaryclass`,
  `missing-explicit-ctor`, `always`), `-Xdoclint` (`syntax`, `missing`
  and `reference`), and `-XD*` options.
- **Kotlin compiler warnings**: Twenty-one configurable
  `Counterpart::Kotlinc` warnings are implemented:
  `K03006 KOperatorRenamedOnImport`, `K09018 KRedundantProjection`,
  `K11010 KTailRecursionInTry`, `K12012 KNullableTypeMultiple`,
  `K12013 KTypeMismatchBasedOnJavaAnnotations`,
  `K12014 KReceiverNullabilityMismatchBasedOnJavaAnnotations`,
  `K12015 KReceiverMutabilityMismatchBasedOnJavaAnnotations`,
  `K12016 KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava`,
  `K12017 KTypeMismatchWhenFlexibilityChanges` (`SPC-1630`, governed by
  per-compilation Java annotation modes from `-Xjsr305`,
  `-Xjspecify-annotations`, `-Xnullability-annotations`, and Kotlin
  language version), `K19008 KDuplicateLabel`,
  `K01066 KWrappedLhsInAssignment`, which is a warning only in a file
  that doesn't enable `ForbidParenthesizedLhsInAssignments`,
  `K32001 KDivisionByZero` and `K32003 KTrimMarginBlankPrefix`
  (`SPC-1932`), which are on by default, `K20003 KUnreachableCode`
  (`SPC-1710`) and the six theme-29 warnings `K29001 KUnusedVariable`,
  `K29002 KVariableNeverRead`, `K29003 KAssignedValueIsNeverRead`,
  `K29004 KVariableInitializerIsRedundant`,
  `K29005 KRedundantReturnUnitType` and
  `K29006 KRedundantSetterParameterType` (`SPC-1929`), all seven of
  which kotlinc reports only under `-Wextra` and so are off by default
  and run for a file whose module's `kotlin_compiler_args` carry
  `-Wextra` (`DiagnosticKind::kotlinc_extra_warning`,
  `KotlincOptions::extra_warnings`), and `K32002 KEmptyRange`
  (`SPC-1932`), which kotlinc reports only through its experimental
  checkers and so is off by default and runs for a file whose module's
  arguments carry `-Xuse-fir-experimental-checkers`
  (`DiagnosticKind::kotlinc_experimental_checker`,
  `KotlincOptions::experimental_checkers`; `check_enabled` reads the
  file's kotlinc options inside the calling query, so changing the
  arguments re-runs exactly those checks, and `-nowarn` silences every
  `Counterpart::Kotlinc` warning when no explicit `[lint.rules]` or
  `[lint.groups]` level enables it).
- **Built-in advisory diagnostics (`Counterpart::VlieOnly`, themes
  `40`–`83`)**: Seventeen advisory codes are implemented:
- `J50001 UnusedImport` (`50-unused-code`, `Information`, tagged
  `Unnecessary`, in
  `crates/analysis/vlie-analysis-declarations-java/src/unused_imports.rs`,
  `REQ-9918`), enabled by default.
- `K50001 KUnusedImport` (`50-unused-code`, `Information`, tagged
  `Unnecessary`, in
  `crates/analysis/vlie-analysis-hir-kotlin/src/hir/unused_imports.rs`,
  `REQ-9966`), enabled by default (`SPC-1950`).
- `J50002 UnusedLocalVariable` and `J50003 DeadStore` (`50-unused-code`,
  `Warning`, tagged `Unnecessary`, in
  `crates/analysis/vlie-cfg-queries/src/unused_locals.rs`, `REQ-6594`,
  `REQ-6595`), off by default (`SPC-1850`).
- `J43001 OptionalAsFieldOrParameterType`,
  `J43002 ReturnsNullInsteadOfEmpty`, `J43003 OptionalOfCollection`,
  `J43004 NestedOptionalType`, `J43005 OptionalAsCollectionElement`
  (`Warning`) and `J43006 MutableStaticFinalCollection` (`Hint`)
  (`43-collections-arrays-and-optionals`, in
  `crates/analysis/vlie-analysis-types-java/src/declared_types.rs`,
  `REQ-8962` to `REQ-8967`), all off by default (`SPC-1843`).
- `J54001 TemporaryObjectOnStringParse`,
  `J54002 TemporaryObjectOnToString`, `J54003 ManualPrimitiveHashCode`,
  `J54004 HashOfHashCode`, `J54005 DoubleDateComparison` (`Warning`) and
  `J54006 ManualHashCombination` (`Hint`)
  (`54-simplifiable-library-calls`, in
  `crates/analysis/vlie-analysis-hir-java/src/java/library_calls/mod.rs`,
  `REQ-8975` to `REQ-8980`), all off by default, each with a `quickfix`
  code action that applies the rewrite the diagnostic carries
  (`SPC-1854`).
- `K46001 KPlatformTypeCoercion` (`46-nullness`, `Warning`, in
  `vlie-inference-bodies`), enabled by default.

### Suppression, `quickfix` code actions, and generated sources

- **Suppression** uses the file's base level before overrides
  (`SPC-0240`). Java `@SuppressWarnings` accepts Vlie codes, javac lint
  categories (subject to the category exceptions), `"all"` for
  configurable `vlie_only` diagnostics, `doclint` and `doclint:...` for
  the warnings of the groups they name (`SPC-1828`), and any declared
  `suppress` name or tool form. Java `@Deprecated` and Javadoc
  `@deprecated` suppress `deprecation` warnings within the declaration.
  Kotlin `@Suppress` matches Vlie codes exactly, kotlinc counterpart
  names ignoring ASCII case, `"warnings"` and `"infos"` for kotlinc's
  diagnostics of that level, `"all"` for configurable `vlie_only`
  diagnostics, and declared `suppress` names case-sensitively.
  `@SuppressLint` accepts Vlie codes and declared `AndroidLint` issue
  IDs. `// noinspection` accepts Vlie codes and declared `Vlie` or
  `AndroidLint` names. Same-line markers (`// vlie:ignore`, `// NOPMD`,
  `// NOSONAR`, `// nosemgrep`, `// skipcq`) and Checkstyle ranges
  (`// CHECKSTYLE:OFF` / `// CHECKSTYLE:ON`) suppress configurable
  Vlie-only diagnostics, with foreign markers restricted to the declared
  names of their respective tools (`SPC-0240`).
- Detection stages emit only diagnostics. The service registry in
  `vlie_ide_code_actions::code_actions` offers import or qualification
  actions and unused-import removal by diagnostic kind, plus organize
  imports and Fix All for the file. The Java `AddOverride` rewrite uses
  the selection independently of lint settings (`REQ-1287`, `SPC-0370`).
  The CLI has no `--fix` option (`REQ-1286`).
- **Generated sources**: Generated source files are indexed and analyzed
  like ordinary source files, so compilation errors in them are always
  reported regardless of configuration (`REQ-7422`). A configurable
  diagnostic, a lint or a compiler warning, is off in a generated file
  (`vlie_salsa::is_generated`, `SPC-0150`) unless `.vlie.toml` sets
  `[lint].generated = true` (`REQ-7423`, `SPC-0770`).
  `SeverityOverrides::decide_in` applies the rule, `check_enabled`
  through it, and `vlie_core::SourceOrigin::unconfigured_level` applies
  it where no configuration is installed; both come before the per-code,
  per-category and compiler-option tiers, so the check does not execute
  and nothing is emitted; with the setting on, a generated file resolves
  as a written one does. Configurability is decided from
  `kind.configurable_at(base)` with the file's own feature-dependent
  level, so a diagnostic that is an error in a Kotlin file stays
  reported there. The setting is off when no configuration is installed.

## Failure paths

Malformed inputs, unresolved symbols, and missing classpath entries
degrade gracefully via error sentinel values and targeted diagnostics
without panicking. Salsa cancellation unwinds cleanly across query
boundaries, and the analysis driver isolates panics at diagnostic stage
and unit boundaries (`SPC-0240`).
