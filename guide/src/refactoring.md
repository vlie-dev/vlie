# Code actions and refactoring

Vlie provides semantic refactorings and batch `quickfix` code actions across Java
and Kotlin from both the CLI and editors. Code actions respect the
source language level of each file's compilation.

## Safe workspace writes

Mutating CLI commands (`vlie rename`, `vlie refactor`, `vlie fix`,
`vlie check --fix`) preview a unified diff by default (or use
`--dry-run` for `vlie check --fix`).

When writing changes (`--apply`, or `vlie check --fix` without
`--dry-run`):

- Writes are atomic and require a trusted Git workspace with no
  uncommitted changes in touched files, unless you pass `--allow-dirty`.
- Vlie never overwrites unsaved editor buffers.

## Rename

Preview or apply a cross-language semantic rename:

```sh
vlie rename 'p.Shape#area' size
vlie rename 'p.Shape#area' size --apply
```

Rename behavior across Java and Kotlin:

- Follows Kotlin property overrides and related Java getters and
  setters.
- Renames trivial Java getters and setters and their callers when
  renaming a Java field (configurable via `rename_accessors`).
- Updates Kotlin named-argument labels when renaming a Kotlin parameter,
  wraps identifiers that need backticks, and preserves import aliases.
- Preserves module-suffixed JVM names on Java callers of Kotlin
  `internal` members.

Configure `rename_accessors` and `rename_in_strings_and_comments` (to
also update whole-word matches in strings and comments within files
participating in the rename) under `[refactor.rename]` in `.vlie.toml`;
see [Refactoring defaults](configuration.md#refactoring-defaults).

## Range refactorings

List or invoke registered range refactorings from the CLI:

```sh
vlie refactor --list src/A.java:10:9-10:25
vlie refactor extract-local-variable src/A.java:10:9-10:25 --option name=total --apply
```

### Extract to local variable

Available for eligible expressions in Java, Kotlin, and Kotlin scripts
(`.kts`). Inserts a local binding before its statement and can replace
safe repeated occurrences in dominated blocks. Configure
`replace_all_occurrences`, `declare_final`, and `use_var` under
`[refactor.extract_local_variable]` in `.vlie.toml`; see
[Refactoring defaults](configuration.md#refactoring-defaults).

### Parameter refactorings

**Remove unused parameter** and **Move parameter left** / **right**
update a Java method or Kotlin function together with every Java and
Kotlin call site:

- A removed argument with side effects becomes a statement before its
  call.
- Vlie refuses the action when it cannot preserve program behavior (for
  example on a method reference or an overridden method).
- Kotlin moves and removals preserve named arguments and retained
  default values, and update Java callers of `@JvmOverloads` functions.
- Inserting defaulted Kotlin parameters preserves Kotlin argument
  bindings and supplies constant defaults to Java callers when needed.

### Change signature (Java)

Edit a Java method or constructor's name, return type, access modifier,
parameters, and `throws` clause across its override family and all Java
and Kotlin callers:

```sh
vlie refactor change-signature src/A.java:12:17 \
  --option name=compute \
  --option parameters="#1 int b, #0 int a, int bonus = 0"
```

In editors, Change signature is offered to clients that support the
`vlie/inputRequest` option prompt.

## Imports and file moves

- `vlie fmt --organize-imports` removes duplicate and unused imports and
  orders the rest (works with `--check` and `--diff`).
- In Java, organize imports adds a missing import when a single type can
  supply the name, and collapses or expands `.*` imports according to
  `on_demand_threshold` and `static_on_demand_threshold` without
  changing name resolution. Java code actions can also expand on-demand
  imports to single imports and qualify uses of a static import.
- Kotlin scripts (`.kts`) support the add-import `quickfix` code action, organize
  imports, and Fix all using Kotlin import ordering.
- When an editor moves a Kotlin file across packages, Vlie updates
  imports and package-qualified references to top-level functions and
  properties.

## Batch and single `quickfix` code actions

Apply safe `quickfix` code actions across a workspace to a fixpoint:

```sh
vlie check --fix --dry-run
vlie check --fix --include 'src/main/**' --exclude '**/generated/**'
```

`vlie check --fix` applies each enabled, non-suppressed diagnostic's
sole safe `quickfix` code action over in-memory overlays, skips generated-source
roots and files with error-level syntax diagnostics, drops any pass that
would introduce a new error-level diagnostic, and writes changed files
atomically (`--dry-run` exits `1` when any fix would apply).

To preview or apply one specific fix by ID, use `vlie fix`:

```sh
vlie fix src/A.java:12:5 --fix <ID>
vlie fix src/A.java:12:5 --fix <ID> --apply
```

If a `vlie fix --apply` run is interrupted, recover or clean up with
`vlie fix --restore <RUN>` or `vlie fix --discard <RUN>`.
