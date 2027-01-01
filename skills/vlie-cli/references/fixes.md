# Diagnostics

Run from the workspace root. After editing Java or Kotlin, check the
changed files and their dependents before running a build for test
results.

```sh
vlie check --format compact --limit 20
vlie check --format json --file src/main/java/geometry/Circle.java
```

Text, compact, JSON and agent reports default to 50 diagnostics. Use a
narrower scope, a higher limit, or `--limit 0` for all diagnostics. The
failure threshold defaults to `error`; use `--fail-on warning` to
require a warning-free check. Read stderr for progress, sync failures
and omission notices. Diagnostics go to stdout. A compact line looks
like:

```text
Bad.java:1:15:1:15: error: J01004: A closing brace '}' is required to close this block. Add '}'.
```

The range uses one-based lines and UTF-16 columns. Codes start with J
for Java and K for Kotlin. Fix the first syntax error before later
errors and rerun the check. JSON includes validated `quickfix` code actions with
stable identifiers and can report skipped extensions as a workspace
notice separate from diagnostics. A missing file selected with `--file`
can succeed without diagnostics; verify the file is in the workspace.

## Batch fixes

Preview safe automatic fixes, inspect the unified diff, then apply:

```sh
vlie check --fix --dry-run --include 'src/**'
vlie check --fix --include 'src/**'
vlie check
```

Dry run exits `1` if edits would apply or remaining diagnostics reach
the failure threshold. The batch repeats safe, unambiguous fixes to a
fixpoint. Writes refuse dirty files by default; grant `--allow-dirty`
only when editing those files is intended and their existing changes are
understood.

## Individual fixes and imports

Use the diagnostic's location and the fix ID from JSON. Preview the
edit, review it, and apply the same command with `--apply`.

```sh
vlie fix 'src/main/java/geometry/Circle.java:12:5' --fix '<id>'
vlie fix 'src/main/java/geometry/Circle.java:12:5' --fix '<id>' --apply
```

`fix` does not automatically sync the model. If the ID is unavailable,
read the offered fixes on stderr and refine the location or ID.

## Formatting

Format a single source file by naming its path. By default, `fmt`
rewrites every Java and Kotlin file under the current directory whose
formatting differs, except ignored files. Before handoff, format changed
files. Organize imports and formatting can be previewed together:

```sh
vlie fmt --organize-imports --diff src/main/java/geometry/Circle.java
vlie fmt --organize-imports src/main/java/geometry/Circle.java
```
