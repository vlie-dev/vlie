---
artifact: requirements
topic: navigation
revised: 2026-12-31
---

# Navigation requirements

## REQ-1315

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-name-resolution-tests/tests/it/source_word_filter.rs,
  tests/crates/vlie-script-tests/tests/it/answers.rs]

The word index MUST NOT omit a file that contains a reference to the
queried name; it may over-include.

## REQ-1316

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/outline_contract.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/workspace_symbols.rs]

Declaration-index search MUST be case-insensitive in exact, prefix, and
fuzzy subsequence modes.

## REQ-1317

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/scale.rs]

A fuzzy `workspace/symbol` query over 1M symbols SHOULD complete in
under 10 ms.

## REQ-1318

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/scale.rs]

Rebuilding the symbol index after one file changes SHOULD take under 5
ms.

## REQ-1319

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/scale.rs]

Updating the word index for one file SHOULD take under 1 ms.

## REQ-1320

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/scale.rs]

A warm start that reuses persisted library indexes SHOULD complete in
under 2 s.

## REQ-1322

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  crates/frontend/vlie-library-index/src/library_symbols.rs,
  crates/frontend/vlie-library-index/src/symbol_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_symbols.rs,
  tests/crates/vlie-ide-tests/tests/scale.rs]

Library declaration indexes MUST be persisted on disk keyed by JAR
content hash, so a cold start does not rebuild them.

## REQ-1323

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Reference and navigation results MUST identify a declaration by `DefId`,
not by name.

## REQ-1330

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/navigation_qualified.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

A navigation target's `DefId` MUST stay valid as long as its declaration
exists, even when the file is edited.

## REQ-1332

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/reference_ordering.rs,
  tests/crates/vlie-analysis-tests/tests/it/reference_index.rs,
  tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs]

Go to definition MUST answer the declaration for every name in Java
source that resolves to one, including an annotation's name, the type of
a class literal, each segment of a qualified type name, and an
annotation element's name.

An annotation, a class literal, and a nested type reached through its
owner are names the user reads and jumps from as often as any other, and
returning `null` for them reads as a declaration that does not exist.

## REQ-1334

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs]

Every name in an annotation's element values that resolves to a
declaration MUST be found by references and rename and answered by go to
definition and hover.

Expressions such as `@JsonDeserialize(builder = T.class)` and
`include = JsonTypeInfo.As.X` name types and constants the user renames
and jumps from, and a rename that skips them leaves code that no longer
compiles.

## REQ-1335

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/references_and_usages.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs]

Find references MUST limit its candidate files by the symbol's
visibility: the declaring file for a private or local symbol, or a
body-local or anonymous class and its members, the package for a
package-private one, the declaring compilation and compilations granted
access through directed friend or refinement edges for a Kotlin
`internal` one, and the workspace plus dependencies for a public or
protected one.

## REQ-1336

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Find references on a Kotlin property MUST search for the property name,
its getter name, and its setter name.

## REQ-1337

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs]

Find references on an overridable member MUST include, recursively,
references to its overrides and implementations.

## REQ-1338

- class: non-functional
- status: approved
- revised: 2026-12-26
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs,
  .github/workflows/lsp-budgets.yml]

With an empty store and a usable workspace index, the first complete
references answer for the common public symbol in the 2,000-source mixed
reference benchmark SHOULD arrive in under five seconds on the reference
benchmark runner (`SPC-0830`).

## REQ-1339

- class: non-functional
- status: approved
- revised: 2026-12-26
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-bench-tests/tests/bench_api.rs,
  .github/workflows/lsp-budgets.yml]

Find references on a package-private symbol SHOULD complete in under 50
ms.

## REQ-1340

- class: non-functional
- status: approved
- revised: 2026-12-26
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-bench-tests/tests/bench_api.rs,
  .github/workflows/lsp-budgets.yml]

Find references on a public symbol with a common name SHOULD complete in
under 200 ms.

## REQ-1342

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs]

Hover on a local variable or parameter MUST show the declared or
inferred binding type, except at a Kotlin use where a smart cast narrows
it. There it MUST show the narrowed type.

Capture conversion changes the type of each use site, so hovering a use
would otherwise show `Class<capture of ?>` where the source code
declares `Class<?>`.

## REQ-1344

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/matching_contract.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/workspace_symbol_index_contract.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/workspace_symbols.rs]

A workspace symbol whose name's capital letters match a query of
capitals in order MUST rank above a symbol matched only by a
case-insensitive prefix.

A user who types `AD` for `AbstractDeserializer` intends the camel-case
abbreviation, and prefix matches such as `ADMIN` and `add` would
otherwise crowd it out of a capped result list.

## REQ-1345

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests:
  [tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  .github/workflows/lsp-budgets.yml,
  tests/crates/vlie-lsp-tests/tests/it/invalidation.rs]

A completion request SHOULD return within 50 ms wall clock at p95,
including on large codebases.

## REQ-1346

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When completion fails, it MUST return an empty list without crashing the
server.

- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

## REQ-1347

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_library_ranking_contract.rs]

Completion MUST return at most 100 candidates, chosen by score from at
most 1,000 gathered candidates. The gathered candidates are the best
ranked, whatever order they were found in.

## REQ-1348

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_completion.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_recency_capacity.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_recency.rs]

Accepting a completion MUST NOT invalidate any Salsa query.

## REQ-1349

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/completion_types.rs,
  crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

When accepting a candidate would import a simple name that an existing
import already binds to a different FQN, completion MUST insert the
fully qualified name at the call site instead of adding an import.

## REQ-1351

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/edit_import_comments.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_imports.rs]

In a Kotlin file, an import added by completion MUST be inserted into
the import block in alphabetical order, respecting the formatter's
grouping rules.

## REQ-1352

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/source_callables.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_callables.rs]

After a Kotlin `?.` safe-call operator, completion MUST check extension
applicability against the receiver's non-null type. After an ordinary
dot on a nullable receiver, completion MUST offer only extensions whose
receiver accepts null.

## REQ-1353

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_types.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Inside an import directive, completion MUST offer only types and
packages.

## REQ-1354

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Completion MUST restrict members to those visible from the current
module, package and enclosing class and applicable to the receiver. It
MUST rank compatible expected types using semantic types.

## REQ-1355

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_completion.rs,
  tests/crates/vlie-lsp-scheduling-tests/tests/it/superseding.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_executor.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/middleware.rs]

When a newer `textDocument/completion` request arrives for the same
document, the LSP main loop MUST cancel the earlier in-flight completion
request with `-32800 RequestCancelled`, without cancelling completions
for other documents or other request methods for the same document.

## REQ-1356

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

Completion context detection MUST take the syntax after the cursor into
account, such as a `)` that closes a parameter list.

## REQ-1358

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-ide-decorations-tests/src/inline_values_contract.rs,
  tests/crates/vlie-ide-decorations-tests/src/view_inline_values.rs]

Inline values MUST cover the bindings visible on the line where the
stopped location ends, including those declared on that line.

The stop line is where a debugger paused execution, and a parameter
declared on that line, as in `setHeight(int h) { _height = h; }`, is one
of the values the user expects to inspect.

## REQ-1365

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/tools/vlie-bench-interactive/src/lsp.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  .github/workflows/lsp-budgets.yml]

Hover SHOULD respond within 100 ms.

## REQ-1366

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [.github/workflows/lsp-budgets.yml,
  tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_cursor_owners.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/cursor_recovery.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Signature help SHOULD respond within 50 ms, because it fires on every
keystroke inside an argument list.

## REQ-1367

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature.rs,
  tests/crates/vlie-ide-tests/tests/it/signature_help.rs]

When a Java symbol is hovered from a Kotlin file, hover MUST render it
in Kotlin style with platform-type nullability shown as `T!`.

## REQ-1368

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs]

The hover range MUST cover the hovered name token only, not the whole
qualified expression.

## REQ-1369

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/view_signature_arguments.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature_calls.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature.rs]

Signature help MUST return accessible overloads of the callee, including
inherited methods and applicable Kotlin extensions, with
`activeSignature` set to the best match.

## REQ-1370

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/view_signature_arguments.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature.rs]

Signature help MUST trigger on `(` and `,` in both Java and Kotlin.

## REQ-1371

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs,
  tests/crates/vlie-lsp-tests/tests/it/invalidation.rs]

A comment-only edit MUST NOT invalidate the `ItemTree`.

## REQ-1372

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature.rs,
  tests/crates/vlie-ide-tests/tests/it/signature_help.rs]

Hover MUST render a signature in the language of the file being hovered,
Kotlin style in a `.kt` file and Java style in a `.java` file.

## REQ-1380

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: evaluation
- tests:
  [tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  .github/workflows/lsp-budgets.yml]

A cold full-semantic token request for a 1,000-line file SHOULD complete
within 30 ms at p95.

## REQ-1381

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  .github/workflows/lsp-budgets.yml]

A cached semantic-token delta request SHOULD complete within 5 ms at
p95.

## REQ-1382

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-semantic-tokens-tests/src/contracts.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens_contract.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/stage_contract.rs]

When a semantic token and a lexical token start at the same offset, the
semantic token MUST win.

## REQ-1383

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_refresh_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When availability advances, the server MUST send
`workspace/semanticTokens/refresh`.

## REQ-1384

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-ide-semantic-tokens-tests/src/contracts.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens_contract.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/stage_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The server MUST serve lexical semantic tokens for an open file before
name resolution for the open file is available.

## REQ-7431

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_word_filter.rs]

Find-references SHOULD narrow the files it resolves to those whose
identifiers contain the target name before running semantic resolution
on any of them.

## REQ-7432

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/scale.rs,
  crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/workspace_symbols.rs,
  crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  crates/frontend/vlie-library-index/src/symbol_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_symbols.rs]

Symbol indexes built for classpath archives MUST survive a server
restart, so that a warm start does not rebuild them.

## REQ-7433

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/persisted_usages.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/usages_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/layers/semantic/java/DeclaratorScopes.java,
  tests/layers/semantic/java/LocalCallableTargets.java,
  tests/layers/semantic/java/LocalClassReferences.java,
  tests/layers/semantic/java/ReferencesToKotlin.java,
  tests/layers/semantic/java/SignatureReleaseEight.java,
  tests/layers/semantic/kotlin/LocalTypeParameterShadow.kt,
  tests/layers/semantic/kotlin/ReferencesByConvention.kt]

Every result of find-references and go-to-definition MUST be confirmed
by semantic resolution. Each package segment in a qualified name MUST
refer to the full package prefix through that segment.

## REQ-7434

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/scale.rs]

Symbol indexing SHOULD serve `workspace/symbol`, go-to-definition, and
find-references on Java and Kotlin workspaces of 50K or more files.

## REQ-8600

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/importable_contract.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/outline_contract.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/workspace_symbols.rs]

Workspace symbol search MUST support exact, prefix, fuzzy (edit distance
up to 2), and camel-case subsequence matching, ranked by relevance.

## REQ-8601

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/module_units.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/binary_callables.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/source_callables.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/importable_contract.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/outline_contract.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/workspace_symbol_index_contract.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_callables.rs]

When a file changes, only the symbol index of its source root MUST be
rebuilt, leaving library symbol indexes untouched.

## REQ-8604

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_implementation_parameters.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_implementation_signatures.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/implementation_contract.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_member_identity.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs]

Find references and rename on a method or Kotlin property MUST include
the members it overrides and the members that override it, including
Java accessor methods that share the property override relation.

## REQ-8606

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/overload_navigation.rs]

Go-to-definition MUST navigate from local variables, parameters, fields,
methods, types, packages, and imports, and return every candidate for an
overloaded or ambiguous reference.

## REQ-8607

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/type_definition.rs,
  tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs]

Go-to-type-definition MUST navigate to the definition of the inferred
type of the expression at the cursor.

## REQ-8608

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/binary_views.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/changed_signatures.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_implementation_parameters.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_implementation_signatures.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/implementation_contract.rs,
  tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/multiplatform_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs]

Go-to-implementation MUST return every implementing type of an interface
or abstract class and every overriding method of a method. On a Kotlin
`expect` class, function or property it MUST also return every matching
`actual` declaration in the source sets that refine the `expect`'s.

## REQ-8609

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/archive_document.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-text-search-tests/tests/search.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

Navigation to a library declaration MUST open a decompiled view or stub
file for it.

## REQ-9934

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/edit_imports.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_import_comments.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

In a Java file, an import added by completion or a code action MUST be
inserted at its sorted position in the import block: among non-static
single-type and on-demand imports in path order, before any static
imports by default or after them when the file's `static_imports`
setting is `"first"` (`REQ-3313`), or after the package declaration (or
at the top of the file if there is no package declaration) when the file
has no imports.

Appending a non-static import after the last existing import would place
it among static imports (for example, inserting `import java.util.List;`
after `import static org.junit.Assert.assertEquals;`), forcing a
subsequent organize-imports pass to relocate it.
