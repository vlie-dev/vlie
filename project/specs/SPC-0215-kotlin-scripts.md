---
id: SPC-0215
artifact: spec
status: live
revised: 2026-12-20
states: [REQ-9833, REQ-9908, REQ-9807]
---

# Kotlin scripts: notebooks and Gradle build scripts

## Status

| Field                   | Value                                                                                                                                                                                        |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | Script classification, declaration formatting, no-op LSP notebook notification handlers, and Gradle build-file classification                                                                |
| Owning crates / modules | `vlie-common` (`language.rs`), `vlie-parser` (`queries.rs`), `vlie-formatter`, `vlie-project` (`sync/gradle.rs`), `vlie-lsp` (`notebooks.rs`, `workspace.rs`), `vlie-analysis`, `vlie-infer` |

## Scope

This specification defines how Vlie handles Kotlin script code outside ordinary compilation units: Kotlin notebook code cells (`REQ-9833`) and Gradle Kotlin DSL scripts such as `build.gradle.kts` and `settings.gradle.kts` (`REQ-9908`). Gradle Groovy scripts and notebook cell execution (owned by the notebook kernel) are out of scope. Kotlin script grammar rules belong to the parser specification (`SPC-0190`), core Kotlin semantic layers to `SPC-0210`, build-tool synchronization to `SPC-0160`, and general LSP lifecycle and capabilities to `SPC-0260`.

## Boundary

This specification governs the owning workspace crate(s) listed in `## Status`. Callers interact exclusively through the public traits, Salsa queries, and data structures documented in `## Behaviour`; cross-layer dependencies follow the workspace layer hierarchy enforced by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

Vlie classifies Kotlin scripts, parses them with the Kotlin parser, and formats the declarations it recognizes.

- **Language recognition**: `vlie_common::Language::KotlinScript` (`crates/vlie-common/src/language.rs`) maps the `.kts` extension and participates in string-template lexing.
- **Parsing**: `vlie_parser::queries::parse_with` (`crates/vlie-parser/src/queries.rs`) routes `Language::KotlinScript` to the ordinary `parse_kotlin` (`parse_source_file`) entry point, which expects only top-level declarations and reports `KUnexpectedInDeclaration` on top-level statements and expressions, which stay in the tree as flat recovery tokens. Linked label editing reads those tokens to bind a top-level label to its jumps (`SPC-0282`).
- `vlie fmt` includes `.kts` files in recursive discovery. The Kotlin formatter preserves runs of top-level recovery nodes verbatim so formatting a declaration leaves neighboring script expressions intact (`SPC-0340`).
- **`Language::KotlinScript` handling across crates**: Analysis queries such as `vlie-analysis` `builtin_semantic_checks` and `vlie-infer` `type_parameter_misuse_diagnostics` and `member_delegate_diagnostics` match `Language::Kotlin | Language::KotlinScript`, while Kotlin CST validators (such as `crates/vlie-parser/src/analysis/kotlin/version_gates.rs`) match only `Language::Kotlin`. Name resolution (`crates/vlie-resolve/src/resolve/mod.rs`), `vlie-service` spelling, and the Kotlin fix providers in `fixes.rs` (`AddImport`, `OrganizeImports`, `FixAll`) also handle `Language::KotlinScript`.
- **Notebook notifications**: `crates/vlie-lsp/src/notebooks.rs` registers no-op handlers for `notebookDocument/didOpen`, `didChange`, `didSave`, and `didClose`, and `vlie-lsp` does not advertise `notebookDocumentSync` in server capabilities.
- **Gradle build scripts**: `crates/vlie-lsp/src/disk_sync.rs` classifies a file named `build.gradle`, `build.gradle.kts`, `settings.gradle`, `settings.gradle.kts` or `pom.xml` as a build file (`is_build_file`), by file name alone, and `disk_sync::files_changed` checks it before any other rule, so a change to `build.gradle.kts` or `settings.gradle.kts` is a sync trigger, a prompt or an automatic sync as `vlie.sync` says (`SPC-0264`), and is never synced as a source file. Any other `.kts` file is a source (`disk_sync::is_source`). In `crates/vlie-project/src/sync/gradle.rs`, `drop_kotlin_dsl_roots` explicitly drops `generated-sources/kotlin-dsl` accessor roots during Gradle sync to avoid false positives while Gradle's Kotlin DSL runtime classpath is absent.

## Failure paths

Malformed inputs, unresolved symbols, and missing classpath entries degrade gracefully via error sentinel values and targeted diagnostics without panicking. Salsa cancellation unwinds cleanly across query boundaries, and isolated unit panics are caught at the analysis driver boundary.
