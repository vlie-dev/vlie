---
name: vlie-cli
description:
  Check and format Java and Kotlin projects with the vlie command line.
  Use after editing .java, .kt or .kts files instead of a full build,
  when setting up vlie in a Gradle or Maven project, or when a vlie
  command fails.
vlie-skill-version: 1
---

# vlie command line

`vlie` analyzes and formats Java and Kotlin without compiling the
project. Flags aren't listed here: run `vlie <command> --help`.

## When to use it

- After an edit to Java or Kotlin source, run `vlie check` instead of a
  full build. Still run the build and the tests when you need class
  files or test results.
- Before you hand over the change, run `vlie fmt` on the files you
  changed.

## Setup

Run commands from the project root.

**`vlie sync`** reads a Gradle or Maven build into `.vlie/project.json`.
Run it when `check` or `fmt --organize-imports` needs the build's
dependencies and source roots and there is no `.vlie/project.json`.
Sources outside a build are checked without it, and `check` never makes
the first sync itself.

Once synced, `check` syncs again when build files change, in a trusted
workspace only. In an untrusted one, changed build files make `check`
exit `2`; `--no-sync` answers from the old model instead.

```sh
vlie sync
```

**Trust.** Syncing runs the project's build, which executes code from
the repository. In an untrusted workspace, `sync` exits `2` and names
the option that grants trust. **Ask the user before you trust a
workspace.** Only after they agree:

```sh
vlie sync --trust
```

**`vlie trust`** lists the trusted workspaces; it doesn't grant trust.

```sh
vlie trust
```

**`vlie init`** writes a commented `.vlie.toml`. Run it only when the
project needs to change a default and has no such file. `check` and
`fmt` work without it.

```sh
vlie init
```

**`vlie doctor`** reports the workspace's setup and model health. Run it
when a setup problem isn't clear from the error message. It exits `0`
even when a section reports a problem, so read the report.

```sh
vlie doctor
```

## Diagnostics

```sh
vlie check --format compact
```

- The argument is the project directory, not a source file. `--file`
  limits the analysis to one file. A `--file` path that matches no
  source file also exits `0`, so verify the spelling.
- Choose the output with `--format`: `compact` to read one line per
  diagnostic, `json` or `agent` to process them with a program, `sarif`
  for tools that take SARIF, `text` for people.
- Diagnostics go to standard output; progress and warnings go to
  standard error. Read the warnings: a failed automatic sync means the
  answer comes from the old model.

A `compact` line is
`path:line:column:end-line:end-column: severity: code: message`. Lines
and columns start at 1, and columns count UTF-16 code units:

```text
Bad.java:1:15:1:15: error: J01004: A closing brace '}' is required to close this block. Add '}'.
```

Open the file at that line and column, and fix the cause the message
states. Codes that start with `J` are Java diagnostics and codes that
start with `K` are Kotlin ones. Fix the first syntax error before the
errors that follow it, then run `check` again.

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
| `3`  | A target matched no declaration, or several. Reserved: no command returns it yet.                            | If nothing matched, revise the target. If several matched, pick one of the listed candidates.              |

`sync` can exit `0` and still report failed builds or unresolved
dependencies. Then the model is incomplete: fix the failures and run the
sync again with `--resync`.

## Limits

The commands are `sync`, `init`, `trust`, `doctor`, `check`, `fmt`,
`lsp` and `version`. There is no command to search, navigate, fix or
refactor: use your other tools for those.
