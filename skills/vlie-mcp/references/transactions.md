# Preview and verify a transaction

Run each script with `mode: "dry_run"` and `verify: "no_new_errors"`.
Review the script result together with `structuredContent.tx.diff` and
`structuredContent.tx.diagnostics_delta`. Once the preview is accepted,
run the same script with `mode: "commit"` in a trusted workspace.

## Rename a Java declaration and its callers

Find the exact target and its callers, then stage the rename and check
its effects in the same round trip. A rename may affect Kotlin callers
as well as Java callers. Check the returned pages for truncation before
using their contents. Read `api("tx")` and `api("Declaration.callers")`
for the live API.

```starlark
matches = ws.find("p.Shape#area()")
method = (matches.items[0]
          if not matches.truncated and len(matches.items) == 1
          else fail("Select a unique target before renaming"))
callers = method.callers()
before = ([c.declaration.target for c in callers.items]
          if not callers.truncated
          else fail("Inspect a narrower caller query before renaming"))
tx.rename_symbol(method.target, "size")
after = ws.find("p.Shape#size()")
checked = tx.check()
{"callers": before, "renamed": [d.target for d in after.items],
 "diagnostics": checked.items, "truncated": after.truncated or checked.truncated}
```

## Rename a Kotlin top-level function

Use its package-qualified target. Collect plain values from declarations
before staging, then get fresh handles from the staged workspace.

```starlark
matches = ws.find("q.use")
target = (matches.items[0].target
          if not matches.truncated and len(matches.items) == 1
          else fail("Select a unique target before renaming"))
tx.rename_symbol(target, "measure")
renamed = ws.find("q.measure")
checked = tx.check(["src/q/Use.kt"])
{"targets": [d.target for d in renamed.items],
 "diagnostics": checked.items, "truncated": renamed.truncated or checked.truncated}
```

## Apply an offered `quickfix` code action

Read the current diagnostic and its offered fixes. Select a unique fix
that matches the intended repair. After staging it, check the affected
file and use the final verification delta to review the transaction.
Read `api("file.code_actions")` and `api("tx")` for details.

```starlark
file = ws.file("src/q/NeedsImport.java")
fixes = [f for d in file.diagnostics() for f in file.code_actions(d)
         if f.id == "add-import:p.Shape"]
fix = fixes[0] if len(fixes) == 1 else fail("Select a unique offered import fix")
tx.apply_code_action(fix.id)
checked = tx.check(["src/q/NeedsImport.java"])
{"diagnostics": checked.items, "truncated": checked.truncated}
```

## Change a Java API

To change a Java method, use `tx.change_signature`, not text edits: one
transaction updates overrides, calls and references in Java and Kotlin.
Read `api("tx.change_signature")` for the options. In `parameters`, `#0`
keeps the old parameter at that index, `#0 :name` renames it, and
`Type name = value` adds one that every call passes. For a Kotlin
function whose callers may omit the new argument, use
`tx.add_parameter`. Pass these arguments to `vlie_eval`:

```json
{
  "script": "tx.change_signature('p.Shape#area', name='surface', parameters=['boolean exact = true'])",
  "mode": "dry_run",
  "verify": "no_new_errors"
}
```

Status `committed` means every file was written; `refused` or
`rolled_back` means none was. A parameter change is refused while a
method or callable reference needs the old parameters; pass
`keep_delegating_overload=True` to keep the old signature for them.
