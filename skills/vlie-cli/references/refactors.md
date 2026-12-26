# Refactors

## Cross-language rename

Resolve the declaration and inspect its references before renaming. For
example, rename a Java method used from Kotlin by targeting its
qualified declaration and parameter list.

```sh
vlie def 'geometry.Circle#perimeter()'
vlie refs 'geometry.Circle#perimeter()'
vlie rename 'geometry.Circle#perimeter()' circumference
```

Read the unified diff for declaration and use changes in both languages.
If the target is ambiguous, select a canonical candidate and preview
again. Once the diff implements the requested rename, apply it:

```sh
vlie rename 'geometry.Circle#perimeter()' circumference --apply
vlie check
```

Rename refuses dirty files unless `--allow-dirty` is explicitly supplied
with `--apply`. Review existing edits before permitting dirty writes.
Each invocation computes its own transaction against saved sources, so
preview again if the workspace changes before applying.

## Range refactoring

Select an expression using a path and one-based Unicode scalar line and
column positions. List the available actions, then copy the offered
command for the intended action. For example, extract a local variable:

```sh
vlie refactor --list 'src/main/java/geometry/Circle.java:12:5-12:15'
vlie refactor extract-local-variable 'src/main/java/geometry/Circle.java:12:5-12:15'
vlie refactor extract-local-variable 'src/main/java/geometry/Circle.java:12:5-12:15' --apply
vlie check
```

Preview and review the diff before applying. Use the provider identifier
when a broad kind matches several actions, and consult
`vlie refactor --help` for options. A missing or ambiguous action exits
`3` and lists the available commands.

As with rename, `--apply` refuses dirty files, an untrusted workspace
and a folder without Git unless `--allow-dirty` is also supplied. Review
existing edits before permitting dirty writes. Unsaved editor buffers
are refused even with `--allow-dirty`.
