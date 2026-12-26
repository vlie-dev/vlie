---
name: vlie-cli
description:
  Check, query and format Java and Kotlin projects with the vlie command
  line. Use to find callers, references or types, after editing .java,
  .kt or .kts files instead of a full build, when setting up vlie in a
  Gradle or Maven project, or when a vlie command fails.
keywords:
  [
    terminal,
    command line,
    sync,
    check,
    fmt,
    build model,
    trust,
    doctor,
    exit status,
    compiler errors,
    format,
  ]
vlie-skill-version: 0.0.3-pre-alpha
---

# vlie command line

`vlie` analyzes and formats Java and Kotlin without compiling the
project. Flags aren't listed here: run `vlie <command> --help`.

## When to use it

- After editing Java or Kotlin, use `vlie check` instead of a full
  build. Run builds and tests when you need class files or test results.
- Before handoff, run `vlie fmt` on the changed files.

## Setup

Build the project model using sync before relying on its classpath.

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

**`vlie init`** creates a commented `.vlie.toml` configuration file. Use
it only to change a default when no such file exists. `check` and `fmt`
work without it.

**`vlie doctor`** reports the workspace's setup and model health. It
exits `0` even when a section reports a problem, so read the report.

## Diagnostics

```sh
vlie check --format compact
```

- Bare `check` checks working-tree changes and their dependents; pass
  `--all` or `.` for the whole workspace, `[PATHS...]` for files or
  dirs, `--project <DIR>` for another root, or `--file` for one file.
- Choose the output with `--format`: `compact` to read one line per
  diagnostic, `json` or `agent` to process them with a program, `sarif`
  for tools that take SARIF, `github` for GitHub Actions workflow
  commands, `gitlab` for GitLab Code Quality reports, `text` for people.
  In JSON, handle a record with `skipped_extensions` as a workspace
  notice separate from diagnostics.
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

Use `vlie def`, `type-def`, `impls`, `refs`, `hierarchy`, `hover` and
`type-at` with a target like `p.Shape#area` or a workspace-relative
source position. `vlie symbols <name>` finds declarations
(`--scope deps` adds libraries), and `vlie outline <file>` lists a
file's. Reuse canonical targets in output to refine queries, including
ambiguous ones.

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

To format a single source file, name its path. By default, `fmt` will
rewrite every Java and Kotlin file under the current directory whose
formatting differs, except ignored files.

```sh
vlie fmt "<changed file>"
```

See [Exit codes](references/exit-codes.md) for interpreting command
results.

## Transforms

Transforms preview diffs. Use `--apply` on the user's request.
