---
name: vlie-cli
description:
  Check, query and format Java and Kotlin projects with the vlie command
  line. Use to find callers, references or types, after editing .java,
  .kt or .kts files instead of a full build, when setting up vlie in a
  Gradle or Maven project, or when a vlie command fails.
vlie-skill-version: 1
---

# vlie command line

`vlie` analyzes and formats Java and Kotlin without compiling the
project. Flags aren't listed here: run `vlie <command> --help`.

## When to use it

- After editing Java or Kotlin, use `vlie check` instead of a full
  build. Run builds and tests when you need class files or test results.
- Before handoff, run `vlie fmt` on the changed files.

## Setup

Run commands from the project root.

**`vlie sync`** reads a Gradle or Maven build into `.vlie/project.json`.
Run it when `check` or `fmt --organize-imports` needs the build's
dependencies and source roots. Sources outside a build can be checked
without a model.

`check` syncs a trusted build when the model is missing or build files
change. An untrusted build without a model is checked with an incomplete
classpath; if its model is stale, `check` exits `2`. `--no-sync` skips
automatic sync.

```sh
vlie sync
```

**Trust.** Syncing executes the project's build code; workspace
extensions, including processors, also require trust. An untrusted
`sync` exits `2`. **Ask the user before granting trust.** After consent,
trust and sync with:

```sh
vlie sync --trust
```

Use `vlie trust --grant [DIR]` to grant trust without a build, including
for projects without build tools. `vlie trust` lists trusted workspaces
and `vlie trust --revoke [DIR]` revokes trust. Skipped extensions make
diagnostics about generated members unreliable.

**`vlie init`** writes a commented `.vlie.toml`. Use it only to change a
default when no such file exists. `check` and `fmt` work without it.

**`vlie doctor`** reports the workspace's setup and model health. It
exits `0` even when a section reports a problem, so read the report.

## Diagnostics

```sh
vlie check --format compact
```

- The argument is the project directory, not a source file. `--file`
  limits the analysis to one file. A `--file` path that matches no
  source file also exits `0`, so verify the spelling.
- Choose the output with `--format`: `compact` to read one line per
  diagnostic, `json` or `agent` to process them with a program, `sarif`
  for tools that take SARIF, `text` for people. In JSON, handle a record
  with `skipped_extensions` as a workspace notice separate from
  diagnostics.
- Diagnostics go to standard output; progress and warnings go to
  standard error. Read the warnings: a failed automatic sync means the
  answer comes from the old model.

A `compact` line is
`path:line:column:end-line:end-column: severity: code: message`. Lines
and columns start at 1, and columns count UTF-16 code units:

```text
Bad.java:1:15:1:15: error: J01004: A closing brace '}' is required to close this block. Add '}'.
```

Open the file at that line and column and fix the reported cause. Codes
start with `J` for Java and `K` for Kotlin. Fix the first syntax error
before subsequent errors, then run `check` again.

## Questions about the code

`vlie eval` evaluates Starlark over the workspace and prints the value
as JSON: declarations, references, callers, types and diagnostics.
`vlie run` does so for a packaged script or a `.star` file. To learn
what a script can call, start with `api()` and go one level deeper.

```sh
vlie eval "api()"
vlie eval "workspace.find('p.Shape#area').items[0].callers()"
vlie run deprecated-callers --arg "files=src/**"
```

## Formatting

Name the files you changed. Without a path, `fmt` covers every Java and
Kotlin file under the current directory, except ignored ones, and
rewrites those whose formatting differs.

```sh
vlie fmt "<changed file>"
```

## Exit codes

| Code | Meaning                                                                                                      | What to do next                                                                                            |
| :--- | :----------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------- |
| `0`  | The command succeeded; `check` found nothing at or above `--fail-on` (default `error`).                      | Continue.                                                                                                  |
| `1`  | `check` found a diagnostic at or above `--fail-on`, or `fmt --check` found a file to reformat.               | Fix the source, or run `fmt` on the file, then run the command again.                                      |
| `2`  | The run failed: usage, configuration, untrusted workspace or internal error. It says nothing about the code. | Read standard error. Fix the command or the setup; for trust, ask the user. Don't edit source to clear it. |
| `3`  | A target matched no declaration, or several.                                                                 | If nothing matched, revise the target. If several matched, pick one of the listed candidates.              |

`sync` can exit `0` and still report failed builds or unresolved
dependencies. Then the model is incomplete: fix the failures and run the
sync again with `--resync`.

## Limits

No command fixes or refactors code: use your other tools for that.
