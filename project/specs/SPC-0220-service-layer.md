---
id: SPC-0220
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-0723,
    REQ-0724,
    REQ-0725,
    REQ-0726,
    REQ-1225,
    REQ-1226,
    REQ-1227,
    REQ-1228,
    REQ-1229,
    REQ-1230,
    REQ-8751,
    REQ-8752,
    REQ-6217,
    REQ-0782,
  ]
---

# Protocol-agnostic IDE service layer

## Status

| Field              | Value                                                                                                                                                     |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation     | **Implemented** — IDE features used by `vlie-lsp`, shared reporting and workspace indexes used by `vlie check`.                                           |
| Owning crates      | The responsibility-specific `crates/ide/vlie-ide-*` owners listed in SPC-0100, with index persistence through `vlie-item-tree::persist` and `vlie-store`. |
| Related boundaries | `vlie-analysis` (diagnostics), `vlie-script` (script host), `vlie-formatter` (formatting), `vlie-lsp` (protocol adapter and capability gating).           |

The IDE owners expose protocol-neutral queries and operations directly
to both the LSP and script adapters. `vlie-analysis` computes
diagnostics; `vlie-ide-diagnostic-reports` prepares the reported
findings shared by CLI batch, watch, and LSP.
`vlie-ide-workspace-indexes` composes the persisted workspace indexes
and their memo capacity policy.

## Scope

This specification defines the protocol-agnostic IDE layer under
`crates/ide/`: its crate boundaries, exported feature APIs, shared
identity and transaction models, persisted per-file indexes,
availability model, and failure behavior.

Detailed behavior for individual feature families is owned by their
dedicated specifications: diagnostic aggregation and multi-file
scheduling in `SPC-0130` and `SPC-0240`, LSP transport and capability
registration in `SPC-0260`, symbol indexing in `SPC-0270`, navigation
and structure in `SPC-0280`–`SPC-0290`, completion in `SPC-0300`, hover
and signature help in `SPC-0310`, semantic tokens in `SPC-0320`,
formatting in `SPC-0340`, refactoring transactions and rename in
`SPC-0350`–`SPC-0360`, and code actions in `SPC-0370`.

## Boundary

```mermaid
flowchart LR
 LSP["vlie-lsp (LSP 3.18)"] --> SVC["IDE owner crates"]
 SCR["vlie-script (script host)"] --> SVC
 LSP --> ANA["vlie-analysis (diagnostics)"]
 CLI["vlie check (CLI)"] --> ANA
 CLI --> SVC
 SVC --> ANA
 SVC --> CORE["vlie-parse-queries, vlie-formatter, vlie-declaration-index, vlie-hir-queries, vlie-name-resolution, vlie-inference-bodies, vlie-cfg-queries, vlie-library-index"]
 SVC --> STORE["vlie-store (LMDB) & vlie-salsa"]
```

- **Protocol-agnostic portable types (`REQ-1225`, `REQ-1229`)**: The IDE
  owners have no dependency on `gen-lsp-types`, `async-lsp`, `clap`, or
  any MCP/protocol crate. Functions accept a database, `SourceFile` or
  `SyntaxDocument`, `FileId`, and `rowan::{TextSize, TextRange}`, and
  return plain owned structs with byte ranges. The database is
  `&VlieDatabase` where the answer depends on the availability level, as
  for `hover`, `definition` and `completion`, and `&dyn vlie_salsa::Db`
  everywhere else. Protocol adapters convert byte offsets to negotiated
  line/character encodings and URIs at the edge.
- **Read-only over Salsa (`REQ-1230`)**: Every service function reads
  from an immutable snapshot, `&VlieDatabase` or `&dyn Db`, and never
  mutates database inputs. Edits are returned as
  `RefactoringTransaction` values
  (`crates/ide/vlie-ide-edit/src/transaction.rs`) validated against
  current file content hashes and, by default, full-parse error counts
  before a front end applies or sends them. The script transaction mode
  can omit syntax verification while retaining all structural checks.
- **Unified document, symbol, and spelling models**:
- `SyntaxDocument` (`document.rs`) lets syntax-only requests serve both
  workspace `SourceFile`s and read-only `LibraryDocument`s
  (`library.rs`, backed by source archives or rendered bytecode stubs).
- `SymbolId` (`symbol.rs`) gives types and members a serializable,
  cross-revision identity. Library members with JVM signatures use the
  binary owner, JVM member name and complete descriptor, plus the
  archive view that locates the declaration.
- The declaration renderer (`render.rs`) shares type and signature
  formatting between hover, signature help, and generated library
  documents.
- `Spellings` (`spelling.rs`) centralizes Java/Kotlin cross-language
  symbol spelling (JVM projections, `@JvmName`, Java getter/setter
  properties) across navigation, references, usages, and rename.
- **Per-compilation class views:** Document-scoped requests pass the
  requesting file's `ClassViewKey` (`view_of` / `symbol_view`) because a
  library member index counts one copy's members. Library documents read
  their own archive view. `SymbolId::of_in` records the reader's archive
  view, `SymbolId::of` uses the pool view, and `resolve` selects the
  named archive. Find references, reference lenses and incoming call
  hierarchy compare usage keys across compilations, with each library
  member matched by its shared usage identity before reading override
  edges. Type hierarchy walks use the pool view.
- **One answer for each surface (`REQ-0782`)**: `vlie-script` calls the
  same functions as `vlie-lsp`, on the snapshot its caller supplies, so
  a script reads what the editor shows for the same state. Its edit
  primitives invoke the same rename, file-move, `quickfix` code action,
  import and formatting services and return their merged transaction
  (SPC-0350). The script semantic gate uses the dependent search and
  diagnostic reporting in this layer. The IDE owners have no dependency
  on `vlie-script`.
- **Diagnostic reporting**: `vlie-ide-diagnostic-reports` sits above
  `vlie-analysis` and consumes its reports. `vlie-ide-semantic-tokens`
  reads the effectively-final Java local flow fact from
  `vlie-cfg-queries` for semantic tokens (`SPC-0320`). CLI and LSP
  schedule source analysis with `vlie_analysis::diagnostics_for`. Batch,
  watch, and LSP share `report_view` and `merge_reported_views` for
  severity resolution, origin and floor filtering, and compilation
  labels. They use `report_compilations` for compilation reports. An
  explicit diagnostic configuration overrides the one the database has
  for a file. With no override, `report_view` selects the database's. A
  compilation report has the level its finding carries. Workspace
  diagnostic pulls use `vlie_analysis::diagnostics_for_streaming` to
  deliver results in schedule order (`SPC-0130`).
  `vlie_ide_code_actions::code_actions::code_actions` receives
  already-computed diagnostics from the caller rather than running
  analysis itself. The driver selects the diagnostics available at the
  editor's current level. `vlie_ide_diagnostic_reports` holds the
  protocol-agnostic gate over those requests (`REQ-1837`, `REQ-1838`): a
  `DiagnosticScope` admits a file as `Demand::Open`, `Demand::Requested`
  (a pull or `vlie check`), or `Demand::PriorReport` (a closed file that
  still holds a report, `REQ-8804`). `vlie-lsp` takes the targets it
  picks itself from the scope, so a file outside it is no target, and
  marks a file that a request names as `Demand::Requested`.

## Behavior

### Implemented API surface

Each row identifies its public production owners. Consumers import the
owner of the needed query or operation. The declaration graph behind
usage freshness belongs to `vlie-ide-invalidation` (`SPC-0270`). Shared
reference extraction, callable lookup, body-owner range lookup and
cross-language spellings live in `vlie-analysis-symbols` (`SPC-0290`).

| Category                     | Production owner(s)                                                                                                                                                | Primary public functions and types                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Diagnostic reporting         | `vlie-ide-diagnostic-reports`                                                                                                                                      | `report_view`, `merge_reported_views`, `report_compilations`, `reported_severity`, `FindingMetadata`, `MergedFinding`, `CompilationReport`, `DiagnosticScope`, `DiagnosticCache`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| Document structure           | `vlie-ide-symbol-queries::structure`, `document`; `vlie-ide-navigation-targets::structure_links`                                                                   | `document_symbols` (hierarchical tree from `ItemTree`, `REQ-8752`), `folding_ranges`, `selection_ranges`, `highlights`, `document_links`, `linked_label_ranges`, `SyntaxDocument`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| Navigation & hierarchies     | `vlie-ide-symbol-queries::{navigation, implementation, hierarchy}`, `vlie-ide-navigation-targets::navigation_ext`                                                  | `definition`, `symbol_at`, `symbols_at`, `name_at`, `type_definition`, `implementation`, `implementations`, `overriders`, `declaration`, `supertypes`, `subtypes`, `incoming_calls`, `outgoing_calls`, `warm_subtypes`, `Destination`, `NavTarget`, `HierarchyItem`                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Declaration targets          | `vlie-ide-navigation-targets::target`                                                                                                                              | `resolve_target`, `resolve_target_in_root`, `canonical_target`, `resolve_position`, `declaration_at_position`, `source_file`, `indexed_declarations` (the declarations one classpath symbol match stands for), `top_level_class`, `Resolved`, `Candidate`, `TargetError`                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Extension data model         | `api_types`, `declaration_parts`, `expression_types`                                                                                                               | `declaration_type`, `type_at_offset`: a declaration's or expression's type as the `vlie-extension-abi` `Type` a script reads (`SPC-0330`), which `type_text` writes as Java or Kotlin source; a declared name has its declaration's type, including written types and inferred Kotlin member and property types of local and anonymous classes; Kotlin reads a primitive array as `IntArray`, and a flexible type uses its lower bound's shape with its own outer nullness; `declaration_part`, `part_at`: where a parameter, type parameter, annotation, or import of a header is written, and the part at a position; `expression_types` holds the inference that `api_types` and `implementation` share |
| References & search          | `vlie-ide-symbol-queries::references`, `vlie-ide-symbol-search::workspace_symbols`, `vlie-ide-text-search::text_search`, `vlie-ide-invalidation::dependents`       | `file_references`, `find_references`, `find_references_by_file_in`, `file_symbols`, `workspace_symbols` (per-module FST + subsequence/Levenshtein-2), `symbol_matches` (the same answer with the number of matches its bound left out), `all_symbol_matches` (every match, optionally of one kind), `text_search` (per-module roaring-bitmap trigrams), `file_word_filter`, `may_spell`, `dependent_files`                                                                                                                                                                                                                                                                                                 |
| Completion & assistance      | `vlie-ide-completion`, `vlie-ide-symbol-queries::{access, callables}`, `vlie-ide-edit::member_stub`, `vlie-ide-declaration-rendering::hover`, `vlie-ide-signature` | `completion`, `inline_suggestion`, `override_insertion`, `hover`, `symbol_documentation`, `hover_linked`, `symbol_hover`, `signature_help`, `kotlin_callables`, `Completions`, `HoverResult`, `SignatureHelp`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Semantic tokens & hints      | `vlie-ide-semantic-tokens`, `vlie-ide-decorations::inlay_hints`                                                                                                    | `semantic_tokens`, `TOKEN_TYPES`, `TOKEN_MODIFIERS`, `inlay_hints`, `resolve_hint` (note: range slicing and delta encoding live in `vlie-lsp/src/semantic.rs`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Lenses, colors & debug       | `vlie-ide-decorations::{lenses, colors, inline_values}`, `vlie-ide-symbol-queries::moniker`                                                                        | `code_lenses`, `lens_targets`, `lens_targets_shared` (memoized exact reference targets), `document_colors`, `color_presentation`, `inline_values`, `moniker`, `library_moniker`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Code actions & refactoring   | `vlie-ide-code-actions`, `vlie-ide-edit`, `vlie-ide-rename`, `vlie-ide-parameter-edits`, `vlie-ide-change-signature`, `vlie-ide-extract`                           | `vlie_ide_edit::types::type_node`, `vlie_ide_parameter_edits::change_signature::add_default_parameter`, `vlie_ide_change_signature::refactor_signature::change_signature_with_answers` (`SPC-0370`), `code_actions`, `compute_code_action`, `resolve_diagnostic_code_actions`, `offered_kinds`, `CodeActionRegistry`, `RefactoringOption`, `check_identifier`, `ImportBlock`, `import_transaction`, `prepare_rename`, `rename`, `rename_declaration`, `moved_files`, `RefactoringTransaction`, `admit`, `AdmitError`                                                                                                                                                                                       |
| Formatting & indentation     | `vlie-ide-edit::{formatting, on_type}`                                                                                                                             | `format`, `format_range`, `formatting::format_ranges` (`FormatOptions`, `IndentStyle`, `REQ-8751`), `indent_edit` (formatter-backed indentation for `textDocument/onTypeFormatting`, `REQ-9860`, `REQ-9972`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Library documents & identity | `vlie-ide-declaration-rendering::library`, `vlie-ide-symbol-queries::{symbol, spelling}`                                                                           | `library_document`, `library_document_at`, `document_view`, `library_location_in`, `library_symbol_at`, `library_hover`, `library_implementations`, `SymbolId`, `Spellings`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Persisted workspace indexes  | `vlie-ide-workspace-indexes`, `vlie-ide-invalidation`, `vlie-ide-symbol-queries::usages`, `vlie-ide-text-search`, `vlie-ide-symbol-search`                         | `content_indexes` (7 per-file LMDB indexes: `ItemTreeIndex`, `TypeIndexPersist`, `WordFilterIndex`, `TrigramIndex`, `OutlineIndex`, `DeclarationHashIndex`, `SubtypeEdgesIndex`), `workspace_indexes` (adds `UsageIndex`), `file_declaration_hash`, `file_usages`, `usage_counts_for`; the word filter and subtype edge indexes belong to `vlie-source-index`                                                                                                                                                                                                                                                                                                                                              |

`usage_counts_for` aggregates current archives and takes a
caller-provided predicate that admits semantic resolution of missing or
stale usage lists. The language server admits only open document views
as resolution targets during background collection (`REQ-1007`,
`SPC-0300`). Semantic resolution can demand inferred types from closed
Kotlin declarations (`SPC-0470`).

### Declaration targets

The `target` module resolves declaration names against a read-only
database snapshot. The CLI rename command resolves its declaration
through this module (`SPC-0750`). `resolve_target_in_root` resolves path
forms relative to the workspace root and returns relative path
candidates. `resolve_target` accepts one-based line and Unicode scalar
column positions (`path:line:column`), a file path and simple name
(`path::Name`), a qualified type name (`a.b.Outer.Inner`), a member name
(`a.b.Outer#member`), or a unique simple name. Parameter lists
distinguish overloads, such as `a.b.Outer#member(int)`. The parser also
accepts JVM parameter descriptors. Constructors use `<init>` as their
simple and qualified member name. The resolver uses logical paths in the
database; its workspace-root entry point accepts workspace-relative
logical paths and recognizes absolute logical paths independent of the
host platform. File-qualified names use the same normalized parameter
grammar as global targets. Positions on package names return `NotFound`.
Spaces in Kotlin escaped declaration names are significant;
parameter-list whitespace is ignored.

A member name without parameters searches all matching member kinds.
`#name@field` selects a field or enum constant, `#name@property` selects
a Kotlin property, and `#name@property(ReceiverType)` selects an
extension property by its receiver. These forms distinguish a field from
a same-named method and overloaded extension properties.

Kotlin type aliases accept package-qualified names, class-qualified
names for nested aliases, file-qualified names and positions for source
aliases. The target names the alias declaration through `TypeAliasLoc`.
The `@typealias` suffix distinguishes an alias from a same-named
declaration.

Kotlin top-level functions and properties accept both package-qualified
names and JVM facade member names, including custom `@file:JvmName`
facades. Library metadata supplies the package and public multi-file
facade aliases of declarations held by their part classes. JVM
forwarding members resolve to their part declaration. Qualified library
names are looked up in the class index irrespective of import-completion
filtering.

Resolution is case-sensitive and reports zero, one, or all matching
declarations. An ambiguous result carries the verified canonical target
of each candidate. `canonical_target` selects a unique qualified source
name or library binary name, adding a parameter list or member-kind
selector as needed. Source declarations can fall back to a
file-qualified name or position when their qualified name is ambiguous.
A local class has a canonical position at its name, and an anonymous
class at the opening keyword of its construction expression. Its
supertype reference retains its own identity. An unnamed Kotlin
companion object is `Outer.Companion`, and a position on its `companion`
or `object` keyword selects it. `resolve_position` gives the file and
offset of a position target for a query about what is written there, and
`source_file` the file at a logical path. If no supported spelling
resolves uniquely, the service returns `TargetError::Unnameable`
(REQ-0723–REQ-0726).

### Availability gating

`vlie_salsa::AvailabilityLevel` defines four monotonically rising levels
(`REQ-9891`, `REQ-9910`): `Lexical`, `OpenFilesParsed`, `FullyParsed`,
and `FullSemantic`, stored outside Salsa so level changes invalidate no
memos.

The LSP executor checks the method before taking a snapshot. Untracked
service entry points take `&VlieDatabase`, read `db.availability()` and
return successful partial answers immediately (`REQ-1226`, `REQ-1227`).
Tracked queries take `&dyn Db`, which has no such method, so they can't
branch on this untracked value. `SymbolId::resolve`, which both call,
resolves a declaration's identity alike at every level.

- At `Lexical`, progressive services return empty results.
- At `OpenFilesParsed`, the open tree supplies declaration hover, local
  source signatures, syntax completion, lexical tokens and syntax
  diagnostics.
- At `FullyParsed`, `symbol_at` resolves declarations and header names,
  hover includes written local types, signature help searches workspace
  declarations, tokens include outlines and diagnostics include
  resolution. Completion stays syntax-only.
- At `FullSemantic`, the services can use expression inference,
  reference indexes, classpath candidates and the full diagnostic
  pipeline.

## Failure paths

- **Cancellation**: Salsa signals cancellation by unwinding with
  `salsa::Cancelled`. Every `catch_unwind` inside the IDE owners
  re-throws `salsa::Cancelled` (`fixes.rs::offered`,
  `inlay_hints.rs::body_hints`, `completion.rs::guarded`) so
  cancellation always propagates to the caller's executor
  (`vlie-lsp/src/executor.rs`) or analysis driver
  (`vlie-analysis/src/driver.rs`) and never turns into a silent partial
  result. A `Cancelled::PropagatedPanic` is a panic on another thread
  unless the revision was cancelled or marked stale by a lazy source
  load, so `completion::completion` probes `Db::has_stale_load` and
  `unwind_if_revision_cancelled` before treating it as a panic: a
  cancelled or stale revision unwinds, otherwise the request answers its
  empty list.
- **Typed domain errors**: Expected refusals return typed errors rather
  than panics — `RenameError` (`rename.rs`), `TransactionError` and
  `AdmitError` (`transaction.rs`), and `TextSearchError`
  (`text_search.rs`).
- **Local panic containment in the IDE owners**:
- `fixes::code_actions` wraps each `CodeActionProvider` offer call in
  `catch_unwind`, logs a warning on panic, and returns actions from the
  remaining providers.
- `completion::completion` catches non-cancellation panics, logs a
  warning, and returns an empty incomplete `Completions` at the cursor.
- `inlay_hints::body_hints` catches non-cancellation panics per function
  body and returns an empty hint slice for that body.
- **Diagnostic stage failures (`REQ-1228`, `SPC-0240`)**. The analysis
  composer returns the findings of completed stages and marks the report
  partial when a stage panics. The diagnostic cache never retains a
  partial report. Cancellation unwinds to the driver.
- **Request and unit boundaries outside the IDE owners**. The LSP
  executor converts a panic that escapes a request to LSP
  `InternalError`. The analysis driver reports panics outside diagnostic
  stages as partial file reports (`REQ-9888`).
