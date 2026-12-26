---
name: vlie-cli
description:
  Check, fix, navigate, refactor and format Java and Kotlin projects
  with vlie. Use for semantic searches and renames, after editing .java,
  .kt or .kts files, when setting up a Gradle or Maven project, or when
  a vlie command fails.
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
    navigation,
    rename,
    refactor,
    fixes,
  ]
vlie-skill-version: 0.0.3-pre-alpha
---

# vlie command line

Run `vlie <command> --help` for flags. Vlie analyzes and formats Java
and Kotlin without compiling the project.

- After editing Java or Kotlin, use `vlie check` instead of a full
  build. Run builds and tests when you need class files or test results.

## Setup

Run commands from the project root, except when sharing a daemon across
worktrees.

**`vlie sync`** reads a Gradle or Maven build into `.vlie/project.json`.
`check` automatically syncs a trusted build when its model is missing or
stale. An untrusted build without a model gets an incomplete classpath;
if its model is stale, `check` exits `2`. `--no-sync` skips automatic
sync. Run sync if `fmt --organize-imports` needs a model. Sources
outside a build can be checked without one.

**Trust.** Builds and workspace extensions require trust. An untrusted
`sync` exits `2`. **Ask the user before granting trust.** After consent,
grant trust to each checkout without running a build:

```sh
vlie trust --grant
```

`vlie trust` lists trusted roots; `vlie trust --revoke [DIR]` revokes
trust. Skipped extensions make generated-member diagnostics unreliable.

**`vlie init`** creates a commented `.vlie.toml` configuration file. Use
it only to change a default when no such file exists. `check` and `fmt`
work without it.

**`vlie doctor`** reports setup and model health. Read its report even
when it exits `0`.

## Daemon and worktrees

Inspect with `vlie daemon status`. From one unchanged shell directory
and environment, use `vlie check --project "<worktree>"` for each
sibling. Grant trust per root, then let `check` reuse matching models.
Confirm attachment with `vlie daemon list`. See
[Worktrees](references/worktrees.md).

## Diagnostics

```sh
vlie check --format compact --limit 20
vlie check --fix --dry-run
```

Use `check` for Java and Kotlin compiler errors. Bare `check` checks
working-tree changes and dependents; use `--all` for the whole project
or name files or directories for a narrower check. Output is bounded by
default. Read the omission notice, narrow the scope, or increase the
limit. Use `--format json` to discover available fix IDs. `check --fix`
applies safe automatic fixes; preview with `--dry-run`. Use `vlie fix`
to preview a particular diagnostic or file-level action, then apply it
after reviewing the diff. See [Fixes](references/fixes.md).

## Navigation and symbols

Never use `grep` or `sed` for semantic Java or Kotlin renames or
reference searches when Vlie is available.

Use `vlie def` to locate a declaration, `type-def` to locate its type,
`impls` to find implementations, `refs` to find uses, and `hierarchy` to
explore calls or inheritance. Use `symbols` to find declarations by
name, `outline` to see a file's declarations, `hover` for documentation
and signatures, and `type-at` for the type of an expression or name.

```sh
vlie refs 'geometry.Circle#perimeter()'
vlie outline src/main/java/geometry/Circle.java
```

Use qualified targets or source positions; reuse canonical candidates
when ambiguous. See [Navigation](references/navigation.md).

`vlie eval` evaluates Starlark and prints JSON; `vlie run` executes a
packaged script or `.star` file. Explore the script API with `api()`.

```sh
vlie eval "api()"
vlie run deprecated-callers --arg "files=src/**"
```

## Formatting

Name changed files to avoid formatting the whole directory. Use
`vlie fmt --organize-imports` to organize imports as well as format.

```sh
vlie fmt --organize-imports "<changed file>"
```

## Refactors

Use `vlie rename` for cross-language semantic renames and
`vlie refactor` for range refactorings, such as extracting a local
variable. Both preview first; inspect the diff before repeating with
`--apply` on the user's request. Both refuse to write uncommitted files
unless `--allow-dirty` is given. Transforms run through `vlie run` also
preview before applying. See [Refactors](references/refactors.md).

```sh
vlie rename 'geometry.Circle#perimeter()' circumference
```

## Exit codes

`0` means success with no diagnostic at or above `--fail-on`; `1` means
that threshold was reached (or an edit check would change files); `2`
means the run failed; `3` means a target was missing or ambiguous.
Direct navigation reports ambiguity as `2` with candidate targets. See
[Exit codes](references/exit-codes.md) for recovery steps.
