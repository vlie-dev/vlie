---
id: SPC-1950
artifact: spec
status: live
revised: 2026-12-28
states: [REQ-9966]
---

# Kotlin unused code diagnostics (theme 50)

## Status

| Field                         | Value                                                                                                                              |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| Theme metadata                | Theme `50` (`Category::UnusedCode`), slug `unused-code`, directory `50-unused-code`, kind `ThemeKind::Advisory`                    |
| Implemented codes (`kind.rs`) | `1` (`K50001 KUnusedImport`: `REQ-9966`, fixtures in `tests/diagnostics/kotlin/50-unused-code/`)                                   |
| Emitting crates               | `vlie-analysis-annotations-java` (`unused_imports.rs`); `quickfix` code action and source-action consumers `vlie-ide-code-actions` |

## Scope

Theme `50` holds advisory diagnostics about unused code. Its Kotlin code
is `K50001 KUnusedImport`, an unused named import. The Java codes of the
theme are in `SPC-1850`, the whole Kotlin catalog contract in
`SPC-1500`, and the lint configuration in `SPC-0250`.

## Boundary

- `K50001` is `Counterpart::VlieOnly`: kotlinc reports no such
  diagnostic. It is `Information`, tagged `DiagnosticTag::Unnecessary`,
  enabled by default and configurable.
- A user turns it off or re-levels it under `[lint.rules]` by code, or
  under `[lint.categories]` by `unused-code` (`SPC-0770`), and
  suppresses one occurrence with `@file:Suppress("K50001")` or
  `// noinspection K50001` (`SPC-0240`), or with same-line
  `// vlie:ignore` and `// NOSONAR` markers.
- It runs on Kotlin source and script files, in the HIR tier, because it
  reads inference.

## Behaviour

### K50001 KUnusedImport

- **Rule**: A named import (`import a.b.C`, `import a.b.f`,
  `import a.b.C as D`) fires when it resolves in the file's import map
  and nothing in the file uses it: no place that writes the name it
  brings into scope (the alias, or else the last segment) may denote
  what it imports, no comment holds that name, and, for a name a
  construct can call without writing it, no construct calls it by
  convention (`REQ-9966`).
- **Written names**: An identifier or `$name` template entry outside the
  import and package directives is judged by what it denotes. It is no
  use when it is the name a declaration or binding gives itself; a later
  segment of a qualified type name; a type name that a type parameter of
  the nearest declarations, a classifier of an enclosing class body or
  an earlier local classifier shadows; or an expression that inference
  resolved to a local, or to another function, property, field or
  classifier of that name. Every other place, an unresolved one
  included, keeps the import, and so does every expression but a local
  in a file that reports a body error or holds a syntax error node.
- **Comments**: A word of a comment, KDoc links included, keeps the
  import of that name.
- **Convention names**: The names of `ConventionName` (operator
  functions, `invoke`, `iterator`, `hasNext`, `next`, `getValue`,
  `setValue`, `provideDelegate`) and `componentN`. An import of one that
  no written name uses is used when an operator or call of any body of
  the file resolves to a function the import names: the top-level
  function of the imported package, the member of the imported class or
  object, or, for an import from an object, a member of that name its
  supertype declares. The compound `!in` operator calls `contains`; its
  exclamation mark does not call `not`.
- **Undecided constructs**: The import is kept when the file leaves the
  call open. That is so when a body reports an error or the tree holds a
  syntax error node; when an operand of an operator that could call the
  name, a `when` subject included, has no type; when a `for` loop,
  destructuring entry or `by` delegate that could call it resolves to no
  function; and when, for `invoke`, a call has no type. A construct in a
  place no body is lowered from counts as open.
- **Exclusions**: On-demand imports never fire. An unresolved import
  never fires, because `K03001` reports it. A name for which any import
  of the file reports a diagnostic, such as two conflicting imports
  (`K03005`), keeps every import of that name.
- **Cost**: Inference is read only when an import's name is written in
  an expression or is a convention name.
- **Range**: The import directive from `import` to its last token.
- **Message**: `"Import '{0}' is never used. Remove it."`, where `{0}`
  is the import's dotted path as written, without the alias.
- **`quickfix` code action**: `Remove unused import '<path>'` deletes
  the declaration, and organize imports and Fix all remove it too
  (`SPC-0370`).

### Conditions

| Code     | Condition                     | What the fixture shows                                                                                                                                                                                                                                                                                         |
| -------- | ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K50001` | `not-beside-a-negated-in`     | The `!` of `!in` does not use a `not` import.                                                                                                                                                                                                                                                                  |
| `K50001` | `named-import-unused`         | a class, property, aliased function and operator function nothing uses                                                                                                                                                                                                                                         |
| `K50001` | `name-spelled`                | near miss: names used as a type, a call, a template entry, an extension call and a backticked name                                                                                                                                                                                                             |
| `K50001` | `shadowed-name`               | imports whose name only locals, parameters, type parameters, nested classifiers and other members write                                                                                                                                                                                                        |
| `K50001` | `shadowed-in-one-scope`       | near miss: imports shadowed in one scope and used in another                                                                                                                                                                                                                                                   |
| `K50001` | `use-positions`               | near miss: imports used only as types, supertypes, receivers, values, references, writes and infix calls                                                                                                                                                                                                       |
| `K50001` | `import-used-in-comment`      | near miss: a name only a KDoc link spells                                                                                                                                                                                                                                                                      |
| `K50001` | `on-demand-import`            | near miss: a star import that brings nothing used                                                                                                                                                                                                                                                              |
| `K50001` | `operator-convention`         | each operator a construct calls keeps its import, and an operator import nothing calls is reported                                                                                                                                                                                                             |
| `K50001` | `delegate-and-construct`      | delegate accessors, destructuring and iteration keep their imports, and an unused `component3` is reported                                                                                                                                                                                                     |
| `K50001` | `undecided-construct`         | near miss: an operator on a value of unknown type                                                                                                                                                                                                                                                              |
| `K50001` | `unresolved-import`           | near miss: an unresolved import, which reports `K03001` alone                                                                                                                                                                                                                                                  |
| `K50001` | `conflicting-import`          | near miss: two imports of one name, which report `K03005` alone                                                                                                                                                                                                                                                |
| `K50001` | `suppressed-by-foreign-names` | `@file:Suppress` with `kotlin:S1128`, `UnusedImports`, `detekt:style:UnusedImport`, `ktlint:standard:no-unused-imports`, `UNUSED_IMPORT`, and `diktat` silences `K50001` while leaving unrelated `K32001`, invented detekt rulesets (`detekt:invented:UnusedImport`), and wrong case (`unused_import`) visible |
| `K50001` | `line-markers`                | Same-line named and unnamed Vlie markers and a SonarQube marker silence imports on their line while adjacent imports and compiler errors remain visible                                                                                                                                                        |
| `K50001` | `off-in-excluded-file`        | near miss: an unused import in a file `[lint].exclude` selects, whose hard error is still reported                                                                                                                                                                                                             |
| `K50001` | `off-by-path-override`        | near miss: an unused import in a file where a `[[lint.overrides]]` entry sets `kotlin/unused` to `"off"`                                                                                                                                                                                                       |

## Failure paths

- **Unresolved names and unknown types**: A name or construct inference
  cannot decide keeps the imports it could use, and unused imports of
  other names are still reported.
- **Parse errors**: The check reads the recovered tree, whose tokens
  keep every written name. A tree with an error node keeps every import
  of a convention name and every import an expression other than a local
  may use.
