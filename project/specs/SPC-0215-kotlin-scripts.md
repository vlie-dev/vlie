---
id: SPC-0215
artifact: spec
status: live
revised: 2026-12-22
states: [REQ-9833, REQ-9908, REQ-9807, REQ-5627]
---

# Kotlin scripts: notebooks and Gradle build scripts

## Status

| Field                   | Value                                                                                                                                                                                                                                                                     |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | Script classification, parsing and syntax checks, on-demand statement inference, formatting, no-op LSP notebook notification handlers, and Gradle build-file classification                                                                                               |
| Owning crates / modules | `vlie-core` (`language.rs`), `vlie-parse-queries` (`queries.rs`), `vlie-formatter`, `vlie-sync-gradle` (`model.rs`), `vlie-lsp` (`notebooks.rs`), `vlie-lsp-session` (`workspace.rs`), `vlie-analysis`, `vlie-hir-queries`, `vlie-inference-bodies`, the IDE query crates |

## Scope

This specification defines how Vlie handles Kotlin script code outside
ordinary compilation units: Kotlin notebook code cells (`REQ-9833`) and
Gradle Kotlin DSL scripts such as `build.gradle.kts` and
`settings.gradle.kts` (`REQ-9908`). Gradle Groovy scripts and notebook
cell execution (owned by the notebook kernel) are out of scope. Kotlin
script grammar rules belong to the parser specification (`SPC-0190`),
core Kotlin semantic layers to `SPC-0210`, build-tool synchronization to
`SPC-0160`, and general LSP lifecycle and capabilities to `SPC-0260`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

Vlie classifies Kotlin scripts, parses them with the Kotlin parser, and
formats the declarations it recognizes.

- **Language recognition**: `vlie_core::Language::KotlinScript`
  (`crates/base/vlie-core/src/language.rs`) maps the `.kts` extension
  and participates in string-template lexing.
- **Parsing**: `vlie_parse_queries::parse_text`
  (`crates/syntax/vlie-parse-queries/src/queries.rs`) is the one place
  that picks a parser for a language. It routes `Language::KotlinScript`
  to `parse_kotlin_script`, whose `parse_script_file` accepts statements
  and expressions beside declarations at the top level. All of them are
  children of `KT_SOURCE_FILE`, so the item tree collects a script's
  declarations as it does a source file's, and linked label editing
  binds a top-level label as it does one in a function (`SPC-0282`). An
  unmatched `}` is reported as `K01021` and parsing resumes after it. A
  diet parse keeps the statements and skips the bodies of the
  declarations beside them. A `#!` line may open a script or a source
  file.
- `vlie fmt` includes `.kts` files in recursive discovery and formats a
  script's statements and declarations (`SPC-0340`).
- **`Language::KotlinScript` handling across crates**:
  `Language::is_kotlin` covers source files and scripts. The Kotlin
  syntax checks, HIR lowering, inference, name resolution, semantic
  checks and `quickfix` code actions apply to both. A script has no JVM file facade,
  so `source_facade` answers `None` for it and its own properties
  resolve to `ResolvedName::ScriptProperty` (`SPC-0600`). Service
  queries infer executable top-level statements on demand using a
  file-scope `FunctionLoc` with `BodyOwner::Script`. Declarations retain
  their own bodies and resolve in script file scope. The executable
  statement body is outside the diagnostic body enumeration, so editor
  lookup and range refactorings can use inferred statement types without
  reporting new diagnostic findings for missing script runtime
  declarations.
- **Notebook notifications**: `crates/app/vlie-lsp/src/notebooks.rs`
  registers no-op handlers for `notebookDocument/didOpen`, `didChange`,
  `didSave`, and `didClose`, and `vlie-lsp` does not advertise
  `notebookDocumentSync` in server capabilities.
- **Gradle build scripts**:
  `crates/app/vlie-lsp-disk-changes/src/lib.rs` classifies a file named
  `build.gradle`, `build.gradle.kts`, `settings.gradle`,
  `settings.gradle.kts` or `pom.xml` as a build file (`is_build_file`),
  by file name alone, and `workspace::files_changed` checks it before
  any other rule, so a change to `build.gradle.kts` or
  `settings.gradle.kts` is a sync trigger, a prompt or an automatic sync
  as `vlie.sync` says (`SPC-0264`), and is never synced as a source
  file. Any other `.kts` file is a source (`vlie_lsp_watch::is_source`). In
  `crates/workspace/vlie-sync-gradle/src/model.rs`,
  `drop_kotlin_dsl_roots` explicitly drops
  `generated-sources/kotlin-dsl` accessor roots during Gradle sync to
  avoid false positives while Gradle's Kotlin DSL runtime classpath is
  absent.

## Failure paths

Malformed inputs, unresolved symbols, and missing classpath entries
degrade gracefully via error sentinel values and targeted diagnostics
without panicking. Salsa cancellation unwinds cleanly across query
boundaries, and isolated unit panics are caught at the analysis driver
boundary.
