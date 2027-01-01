# Configuration

Vlie reads workspace settings from `.vlie.toml` and machine-wide
settings from your user `config.toml`. For the full schema and
validation rules, see the
[configuration specification](https://github.com/vlie-dev/vlie/blob/main/project/specs/SPC-0770-vlie-toml-configuration.md).

## Configuration files and precedence

1. **Explicit file:** pass `--config <PATH>` to `vlie check`,
   `vlie fmt`, `vlie fix`, or `vlie refactor` to use one configuration
   file for the entire run, including formatting of generated edits.
2. **Workspace `.vlie.toml`:** searched upward from the project root.
   Generate a commented starter file with `vlie init`. In a multi-folder
   editor workspace, each file uses the `.vlie.toml` of the deepest
   workspace folder containing it (or the first folder for files outside
   the workspace). Edits to `.vlie.toml` take effect in the language
   server without a restart.
3. **`.editorconfig`:** consulted for formatting when `.vlie.toml` does
   not override a setting; `.vlie.toml` wins.
4. **User `config.toml`:** `$XDG_CONFIG_HOME/vlie/config.toml` (or
   `~/.config/vlie/config.toml`; empty and relative roots are ignored).
   Supplies `[daemon]` settings, top-level `release_check`, and personal
   defaults when no project `.vlie.toml` is found. Workspace
   `.vlie.toml` files ignore `[daemon]` with a warning.

## Formatting

`vlie fmt` and the language server share `[format]`, `[format.java]`,
and `[format.kotlin]` (`.kts` scripts follow Kotlin):

```toml
[format]
line_width = 100

[format.java]
indent_width = 2
static_imports = "first"
on_demand_threshold = 5
static_on_demand_threshold = 3

[format.kotlin]
indent_width = 4
alias_imports = "last"
```

- `static_imports = "first"` (Java) and `alias_imports = "last"`
  (Kotlin) control import ordering for organize imports, add-import,
  completion imports, Fix all, and file moves.
- `on_demand_threshold` and `static_on_demand_threshold` (Java) collapse
  or expand `.*` imports during organize imports without changing name
  resolution.

## Diagnostics and lints

Configure diagnostic groups, categories, and individual rules under
`[lint]`:

```toml
[lint]
generated = false
baseline = "baseline.jsonl"

[lint.groups]
# group = "warning" | "error" | "information" | "hint" | "off"

[lint.categories]
# category = "warning" | "off"

[lint.rules]
# J12345 = "warning"
# custom_rule = { level = "warning", max_items = 10 }
```

- `generated = true` enables lints and compiler warnings on generated
  sources (off by default; compilation errors on generated sources are
  always reported).
- `baseline` sets a baseline file resolved relative to `.vlie.toml` for
  both `vlie check` and `vlie lsp`. CLI `--baseline <FILE>` overrides
  it.
- `[lint.rules]` accepts a severity string or a table with an optional
  `level` key and typed per-rule parameters (booleans, integers,
  strings, or string lists). Built-in rules accept only parameters
  declared on their descriptor (none currently declare any); extension
  rules receive typed parameters unchecked.
- Run `vlie check --list-groups` (or `--list-groups --format json`) to
  inspect every group, theme, code, effective state, and deciding
  setting. It shows the state of a file that no path glob matches.

### Settings by path

To treat some paths differently, list globs relative to the
`.vlie.toml`. `[lint].exclude` turns lints and compiler warnings off in
the matching files, which stay indexed and still report compilation
errors. `[[lint.overrides]]` entries set `rules`, `categories`, and
`groups` for the files they match. Across the matching entries, a rule
outranks a category, a category outranks a group, and a more specific
group such as `java/style` outranks `style`. Between settings of the
same rank, the later entry wins:

```toml
[lint]
exclude = ["third-party/**"]

[[lint.overrides]]
files = ["**/src/test/**", "**/*Test.java"]
[lint.overrides.groups]
style = "off"
javadoc = "off"
```

### Inline suppression

Configurable diagnostics can be suppressed inline in Java and Kotlin
source:

- **Java annotations:** `@SuppressWarnings(...)` and
  `@SuppressLint(...)`.
- **Kotlin annotations:** `@Suppress(...)` (including `@file:Suppress`
  and use-site targets) and `@SuppressLint(...)`.
- **Comments:** `// noinspection <names>` suppresses diagnostics
  matching Vlie codes and declared Vlie or Android Lint names. Same-line
  `// vlie:ignore` comments suppress configurable Vlie-only diagnostics
  (optionally narrowed to names or codes). Foreign markers (`// NOPMD`,
  `// NOSONAR`, `// nosemgrep`, `// skipcq`, and `// CHECKSTYLE:OFF` /
  `// CHECKSTYLE:ON`) suppress only configurable Vlie-only advisories
  that declare names for the corresponding tool; they do not silence
  compiler warnings or errors. A colon and rule list narrows a same-line
  foreign marker (for example `// nosemgrep: rule-id`), and Checkstyle
  markers cover the intervening range.

Annotations accept:

- Vlie diagnostic codes, `javac` lint categories, `kotlinc` warning
  names, and `"all"` (for configurable Vlie-only advisories).
- Preferred Vlie names such as `unused`, `nullness`, `optional`,
  `return-empty-collection`, `mutable-collection`, `unnecessary-boxing`,
  and `simplifiable-library-call`.
- Foreign-tool names from Error Prone, NullAway, Checker Framework
  (`checker`, `checker:key`), PMD (`PMD`, `PMD.<Rule>`), SpotBugs,
  SonarQube (`java:S…`, `kotlin:S…`, `squid:S…`, `javasecurity:S…`,
  `javabugs:S…`), detekt (`RuleName`, `detekt:RuleName`,
  `detekt.RuleName`, `detekt:<ruleset>:RuleName`), ktlint
  (`ktlint:standard:<rule>`), diktat (`<RULE_NAME>`, `diktat`), Eclipse
  warning tokens, Checkstyle check names, and Android Lint.

`// noinspection` accepts Vlie codes and declared Vlie or Android Lint
names; `@SuppressLint` accepts Vlie codes and Android Lint IDs.
Non-configurable compiler errors remain visible, except Kotlin
invisible-access errors, which `@Suppress("INVISIBLE_REFERENCE")` or
`@Suppress("INVISIBLE_SETTER")` silences as `kotlinc` does.

## Refactoring defaults

```toml
[refactor.rename]
rename_accessors = true
rename_in_strings_and_comments = false

[refactor.extract_local_variable]
replace_all_occurrences = false
declare_final = true
use_var = true
```

See [Code actions and refactoring](refactoring.md) for how each option
behaves.

## Sync, analysis, compiler, and scripts

- **`[sync]`:** build-tool timeouts, offline mode, environment variables
  passed to the build, Maven profiles, properties, `mvnd` daemon
  preference, Gradle init scripts, and Bazel targets. See
  [Build tools and sync](build-tools.md).
- **`[analysis]`:** worker count (`jobs`) and language-server memory
  limit in MiB (`memory_limit`, default `1907`; with documents open,
  idle index pages begin releasing at three quarters of the limit).
- **`[compiler.java]` and `[compiler.kotlin]`:** parsed and validated
  compiler analysis options (such as Java `lint = ["all"]` or Kotlin
  `extra_warnings = true`), normalized before raw `args`. Analysis
  currently uses the synced compiler arguments, including
  `-Xcontext-sensitive-resolution` for experimental Kotlin `when`
  shorthand resolution.
- **`[starlark]`:** script execution work, heap, and time budgets, plus
  `rule_dirs` (default `[".vlie/rules"]`) for repository `*.star` rule
  discovery. See [Scripts and rules](scripts-and-rules.md).
- **`[daemon]` (user `config.toml` only):** daemon lifecycle, memory
  budget, remote address, and log level. See
  [Daemon and worktrees](daemon.md).
