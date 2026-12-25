---
name: vlie-mcp
description: >-
  Query Java and Kotlin workspaces through the vlie_eval MCP tool. Use
  for declaration lookup, callers, references, types, and diagnostics,
  or when exploring the Vlie script API.
vlie-skill-version: 1
---

# Read-only Vlie MCP queries

Use `vlie_eval` to answer semantic questions about the selected
workspace. In this release, `vlie_eval` does not write source files.

## Explore first

Start with `api()` in a `vlie_eval` call. Read its returned navigation
hints, then call `api("...")` one level deeper only for the functions or
values needed for the task. Use the live descriptions for arguments,
fields and return values.

## Batch the question

Send one Starlark script that finds declarations or files, filters their
answers and returns the relevant data. Use variables and comprehensions
to combine questions within the call. Return only the information the
task needs. Use the result of the last expression as the answer.

Name declarations by their qualified target, such as `p.Shape#area` for
a Java method or `q.use` for a Kotlin top-level function. Use a
parameter list (`p.Shape#area(int)`) for overloads, or a source position
(`path:line:column`) to disambiguate declarations. Copy the canonical
target returned by a previous query when available.

### Find callers of a declaration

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

## Recover from incomplete answers

- If the result has `truncated: true`, narrow the search to the relevant
  files, targets or results and retry. Check nested results as well.
- If the tool returns `isError: true`, read the message and correct the
  script. Follow any `api("...")` call named in the error to learn the
  actual binding before retrying.
- If a target is ambiguous, inspect its matches and choose the intended
  declaration before using its answer.
