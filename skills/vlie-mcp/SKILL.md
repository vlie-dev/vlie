---
name: vlie-mcp
description: >-
  Query Java and Kotlin workspaces through the vlie_eval MCP tool. Use
  for declaration lookup, callers, references, types, diagnostics,
  transactional renames, API changes, `quickfix` code actions, and Vlie script API
  discovery.
keywords:
  [
    semantic query,
    find usages,
    references,
    rename,
    change signature,
    add parameter,
    transaction,
    '`quickfix` code action',
    dry run,
    verification,
    callers,
    vlie_eval,
    Starlark,
    binding,
    API discovery,
    target,
    declarations,
  ]
vlie-skill-version: 0.0.5-pre-alpha
---

# Vlie MCP queries and transactions

Use `vlie_eval` to compose semantic reads, filtering and edits in one
Starlark script over the selected workspace. Use `ws` (also named
`workspace`) for reads and `tx` for staging edits.

## Choose the transaction mode

1. Explore in `mode: "read_only"` (default). Staging is refused.
2. Preview the intended script with `mode: "dry_run"` and
   `verify: "no_new_errors"`. Review `structuredContent.result`,
   `structuredContent.tx.diff` and
   `structuredContent.tx.diagnostics_delta`.
3. Once the preview is accepted, run the same script with
   `mode: "commit"` and the same verification in a trusted workspace.
   Dirty files require explicit `allow_dirty: true`. Open files in
   version-capable attached editors change in their buffers and remain
   unsaved until the user saves them; disk reads and builds can still
   see the saved text.

The default `verify: "parse_ok"` checks syntax. Use `no_new_errors` to
roll back on introduced error-level diagnostics. Check
`structuredContent.tx.status` and `truncated` before relying on results.
See [transaction recipes](references/transactions.md) for Java and
Kotlin renames, an offered `quickfix` code action, `tx.change_signature`
and `tx.add_parameter`.

Run a packaged transform with `name` and `args`, such as
`replace-deprecated-call`. Preview it with `mode: "dry_run"`, then apply
it with `mode: "commit"`; `read_only` refuses it. A transform that adds
error-level diagnostics is refused.

## Explore first

Inspect available bindings and live API descriptions before querying.
Start with `api()` in a `vlie_eval` call and follow its navigation hints
with `api("...")` one level at a time. Read the live descriptions for
accepted arguments, fields and return values.

## Batch the question

Combine semantic queries in one Starlark script. Find declarations or
files, filter answers with variables and comprehensions, and stage
intended edits. Return only the needed information in the final
expression.

Name declarations by their qualified target, such as `p.Shape#area` for
a Java method or `q.use` for a Kotlin top-level function. Use a
parameter list (`p.Shape#area(int)`) to disambiguate overloaded methods,
or a source position (`path:line:column`) to disambiguate declarations.
Copy the canonical target returned by a previous query when available.

### Find callers of a declaration

Find usages of a Java method or Kotlin declaration, including callers
across languages, before planning a rename. Read
`api("Declaration.callers")` for the live call description.

Replace the target with the declaration of interest. Keep the matches
and their callers together so an ambiguous target remains visible.

```starlark
matches = workspace.find("p.Shape#area")
{
    "truncated": matches.truncated,
    "callers": [(d.target, d.callers()) for d in matches.items],
}
```

### Get diagnostics of a file

Use a workspace-relative path. Return the diagnostics relevant to the
question, for example errors in the file.

```starlark
file = workspace.file("src/q/Use.kt")
[d for d in file.diagnostics() if d.severity == "error"]
```

To check proposed edits in memory without writing them to disk (checking
the proposed files and their dependents in the working set, or the files
matching `paths`), pass `overlays`:

```starlark
workspace.diagnostics(
    overlays = [{
        "path": "src/p/Shape.java",
        "text": "package p;\npublic class Shape { public int side; }\n",
    }],
).items
```

## Read your own writes

After `tx.rename_symbol`, `tx.apply_code_action` or `tx.refactor` (when
the running API exposes it), use `tx.check()` and further `ws` reads in
the same script to inspect staged text and diagnostics. Discover
available staging operations with `api("tx")`. Keep plain values such as
target strings before staging and reacquire handles afterward. Final
`verify: "no_new_errors"` also checks affected dependents and reports a
diagnostics delta; use it for the preview and commit.

## Recover from incomplete answers

- On `conflict`, disk files remain unchanged. Heed warnings about an
  uncertain editor response, then rerun the full script on a fresh
  snapshot in dry-run mode and review the new preview before committing.
- On `rolled_back`, the edits were restored. Read
  `structuredContent.tx.diagnostics_delta.introduced` when present,
  correct the edit or narrow its scope, and preview again.
- On `restore_incomplete`, some edits may remain. Inspect the affected
  workspace and editor buffers before retrying.
- If the result has `truncated: true`, narrow the search to the relevant
  files, targets or results and retry. Check nested results as well.
- If the tool returns `isError: true`, read the message and correct the
  script. Follow any `api("...")` call named in the error to learn the
  actual binding before retrying.
- If a target is ambiguous, inspect its matches and choose the intended
  declaration before using its answer.
