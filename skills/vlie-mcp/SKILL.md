---
name: vlie-mcp
description: >-
  Query Java and Kotlin workspaces through the vlie_eval MCP tool. Use
  for declaration lookup, callers, references, types, and diagnostics,
  or when exploring the Vlie script API.
keywords:
  [
    semantic query,
    find usages,
    references,
    rename,
    change signature,
    add parameter,
    callers,
    vlie_eval,
    Starlark,
    binding,
    API discovery,
    target,
    declarations,
  ]
vlie-skill-version: 0.0.3-pre-alpha
---

# Vlie MCP queries and transactions

Use `vlie_eval` to answer semantic questions about the selected
workspace. The default `read_only` mode refuses transaction calls. Use
`api("tx")` to discover available staging calls, then `mode: "dry_run"`
to validate and preview a unified diff. An explicit `mode: "commit"`
applies the edit in a trusted workspace. Open files in version-capable
attached editors change in their buffers and remain unsaved until the
user saves them; disk reads and builds can still see the saved text. It
refuses dirty files unless `allow_dirty: true` is explicit. Read
`structuredContent.tx.status` and `tx.diff` and check `truncated` before
using the result. A successful rollback restores the edits. A conflict
leaves disk files unchanged; heed any warning about an uncertain editor
response. `restore_incomplete` means some edits may remain. Use
`verify: "parse_ok"` (the default) for syntax verification, or
`verify: "no_new_errors"` to roll back on any introduced error-level
diagnostic and inspect `tx.diagnostics_delta`. After staging edits,
subsequent workspace reads and `tx.check` in the same script inspect the
staged state without touching disk.

Run a packaged transform with `name` and `args`, such as
`replace-deprecated-call`. Preview it with `mode: "dry_run"`, then apply
it with `mode: "commit"`; `read_only` refuses it. A transform that adds
error-level diagnostics is refused.

## Explore first

Inspect available bindings and their live descriptions before querying.

Start with `api()` in a `vlie_eval` call. Read its returned navigation
hints, then call `api("...")` one level deeper only for the functions or
values needed for the task. To learn which arguments a script function
accepts, read its live description, including fields and return values.

## Batch the question

Send one Starlark script that finds declarations or files, filters their
answers and returns the relevant data. Use variables and comprehensions
to combine questions within the call. Return only the information the
task needs. Use the result of the last expression as the answer.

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

## Change a Java API

To change a Java method, use `tx.change_signature` in place of text
edits. It updates the overrides, calls and references in Java and Kotlin
in one transaction. Read `api("tx.change_signature")` for the options.
In `parameters`, `#0` keeps an old parameter by its index, `#0 :name`
renames it, and `Type name = value` adds one with the argument that
every call passes. Use `tx.add_parameter` for a Kotlin function whose
callers may leave the new argument out. Pass these arguments to
`vlie_eval`:

```json
{
  "script": "tx.change_signature('p.Shape#area', name='surface', parameters=['#0', 'boolean exact = true'])",
  "mode": "commit",
  "verify": "no_new_errors"
}
```

The status `committed` means that every file was written. After
`refused` or `rolled_back` no file was. A change of the parameters is
refused while a method or callable reference needs the old ones; pass
`keep_delegating_overload=True` to keep the old signature for them.

## Recover from incomplete answers

- If the result has `truncated: true`, narrow the search to the relevant
  files, targets or results and retry. Check nested results as well.
- If the tool returns `isError: true`, read the message and correct the
  script. Follow any `api("...")` call named in the error to learn the
  actual binding before retrying.
- If a target is ambiguous, inspect its matches and choose the intended
  declaration before using its answer.
