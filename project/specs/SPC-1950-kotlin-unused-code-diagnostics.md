---
id: SPC-1950
artifact: spec
status: live
revised: 2026-12-24
states: [REQ-9966]
---

# Kotlin unused code diagnostics (theme 50)

## Status

| Field                         | Value                                                                                                                         |
| ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| Theme metadata                | Theme `50` (`Category::UnusedCode`), slug `unused-code`, directory `50-unused-code`, kind `ThemeKind::Advisory`               |
| Implemented codes (`kind.rs`) | `1` (`K50001 KUnusedImport`: `REQ-9966`, fixtures in `tests/diagnostics/kotlin/50-unused-code/`)                              |
| Emitting crates               | `vlie-analysis` (`crates/vlie-analysis/src/hir/kotlin/unused_imports.rs`); quick-fix and source-action consumers `vlie-service` |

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
  under `[lint.categories]` by `unused-code` (`SPC-0770`), and suppresses
  one occurrence with `@file:Suppress("K50001")` or
  `// noinspection K50001` (`SPC-0240`).
- It runs on Kotlin source and script files, in the HIR tier, because it
  reads inference.

## Behaviour

### K50001 KUnusedImport

- **Rule**: A named import (`import a.b.C`, `import a.b.f`,
  `import a.b.C as D`) fires when it resolves in the file's import map
  and the file uses it in neither of two ways: by the name it brings
  into scope (the alias, or else the last segment), and, for a name a
  construct can call without writing it, by convention (`REQ-9966`).
- **Spelled names**: A name is spelled by an identifier outside the
  import and package directives (backticks removed), by a `$name` string
  template entry, or by a word of a comment, KDoc links included. A name
  spelled by an unrelated declaration or local keeps the import.
- **Convention names**: The names of `ConventionName` (operator
  functions, `invoke`, `iterator`, `hasNext`, `next`, `getValue`,
  `setValue`, `provideDelegate`) and `componentN`. An unspelled import of
  one is used when an operator or call of any body of the file resolves
  to a function the import names: the top-level function of the imported
  package, the member of the imported class or object, or, for an import
  from an object, a member of that name its supertype declares.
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
- **Cost**: Inference is read only when the file has an unspelled import
  of a convention name.
- **Range**: The import directive from `import` to its last token.
- **Message**: `"Import '{0}' is never used. Remove it."`, where `{0}`
  is the import's dotted path as written, without the alias.
- **Fixes**: `Remove unused import '<path>'` deletes the declaration, and
  organize imports and Fix all remove it too (`SPC-0370`).

### Conditions

| Code     | Condition                | What the fixture shows                                                                                    |
| -------- | ------------------------ | --------------------------------------------------------------------------------------------------------- |
| `K50001` | `named-import-unused`    | a class, property, aliased function and operator function nothing uses                                    |
| `K50001` | `name-spelled`           | near miss: names used as a type, a call, a template entry, an extension call and a backticked name        |
| `K50001` | `import-used-in-comment` | near miss: a name only a KDoc link spells                                                                 |
| `K50001` | `on-demand-import`       | near miss: a star import that brings nothing used                                                         |
| `K50001` | `operator-convention`    | each operator a construct calls keeps its import, and an operator import nothing calls is reported        |
| `K50001` | `delegate-and-construct` | delegate accessors, destructuring and iteration keep their imports, and an unused `component3` is reported |
| `K50001` | `undecided-construct`    | near miss: an operator on a value of unknown type                                                         |
| `K50001` | `unresolved-import`      | near miss: an unresolved import, which reports `K03001` alone                                             |
| `K50001` | `conflicting-import`     | near miss: two imports of one name, which report `K03005` alone                                           |

## Failure paths

- **Unresolved names and unknown types**: A file whose inference cannot
  decide a construct keeps every import that construct could use, and
  still reports unused imports of other names.
- **Parse errors**: The check reads the recovered tree, whose tokens keep
  every written name. A tree with an error node keeps every import of a
  convention name.
