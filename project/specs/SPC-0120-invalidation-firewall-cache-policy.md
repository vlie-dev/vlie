---
id: SPC-0120
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-1060, REQ-1061, REQ-1062, REQ-1063, REQ-1371]
---

# Invalidation firewall and query cache policy

## Status

| Dimension            | Current state                                                                                                                                                                                                                  |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state | **Implemented** — `ItemTree` firewall, LMDB warm-start bypass, LRU caps, pool/scale sizing, `gc_sweep`, and fixpoint eviction guard live                                                                                       |
| Owning crates        | `vlie-parse-queries` (`src/queries.rs`), `vlie-declaration-index` (`decl_queries.rs`), `vlie-hir-queries`, `vlie-name-resolution`, `vlie-inference-bodies`, `vlie-cfg-queries`, `vlie-analysis`, `vlie-core` (`memo_capacity`) |

## Scope

This specification owns the incremental query phases from source text to
type inference, how the `ItemTree` invalidation firewall stops body-only
and trivia-only edits from cascading across files, and which Salsa query
memos are LRU-evicted versus retained. Database storage, durability,
equality, and cancellation rules live in `SPC-0110`; LMDB disk
persistence lives in `SPC-0175`.

## Boundary

| Phase | Query                                                                                            | Cache policy                                                                                             | Purpose                                                                                                                                                                                                                              |
| ----- | ------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 1     | `lexed`                                                                                          | LRU `max(128, 8 * workers) * scale`                                                                      | Per-file `TokenSnapshot` (source handle, tokens, offsets, lexer diagnostics, and restart checkpoints), shared by `lexer_diagnostics` and both parse modes; reuses the updated snapshot on `reparse_base` after an open-document edit |
| 1a    | `diet_cst`                                                                                       | LRU `max(1024, 64 * workers) * scale` (`[analysis] diet_trees` overrides)                                | Declaration-only CST for `item_tree` and background `parser_diagnostics`                                                                                                                                                             |
| 1c    | `full_cst`                                                                                       | LRU `max(64, 4 * workers) * scale`                                                                       | Complete CST with method bodies for open files, syntax checks, and HIR                                                                                                                                                               |
| 1d    | `lexer_diagnostics`                                                                              | LRU `max(128, 8 * workers) * scale`                                                                      | Per-file lexer and encoding diagnostics; reads `lexed`, independent of parse mode                                                                                                                                                    |
| 1e    | `parser_diagnostics`                                                                             | LRU `max(128, 8 * workers) * scale`                                                                      | Parser errors from `diet_cst` (declarations only); safe for background indexing                                                                                                                                                      |
| 1e2   | `full_parser_diagnostics`                                                                        | LRU `max(128, 8 * workers) * scale`                                                                      | Errors-only projection of `full_cst`; backdates when an edit leaves the parser errors equal (`REQ-8153`)                                                                                                                             |
| 1f    | `syntax_check_diagnostics`                                                                       | LRU `max(128, 8 * workers) * scale`                                                                      | Built-in CST structural checks from `full_cst`; open or analyzed files only                                                                                                                                                          |
| 1g    | `syntax_diagnostics`                                                                             | LRU `max(128, 8 * workers) * scale`                                                                      | Aggregated syntax-stage diagnostics from `lexer_diagnostics`, `full_parser_diagnostics`, and `syntax_check_diagnostics`                                                                                                              |
| 2     | `item_tree`                                                                                      | Persistent (no LRU); reads `SourceFile::shared` (`SPC-0140`), then `SourceFile::persisted` on warm start | Per-file declaration firewall (`crates/frontend/vlie-item-tree/src/queries.rs`)                                                                                                                                                      |
| 2a    | `file_package`                                                                                   | Persistent (no LRU)                                                                                      | Package-only projection of `item_tree`; backdates on non-package edits (`crates/frontend/vlie-item-tree/src/queries.rs`)                                                                                                             |
| 3     | `function_body`, `file_has_contract_candidate`, `function_contract`, `body_sites`, `body_syntax` | LRU `max(128, 8 * workers) * scale`                                                                      | Per-body HIR lowering, per-file contract text pre-scan, source contract extraction, and syntax sites (`crates/frontend/vlie-hir-queries/src/lib.rs`, `crates/frontend/vlie-hir-queries/src/contracts.rs`)                            |
| 3a    | `declaration_ptrs`, `declaration_starts`, `body_base_offset_value`                               | LRU `max(128, 8 * workers) * scale`                                                                      | File declaration CST pointers, declaration starts, and per-body base offset projection (`crates/frontend/vlie-hir-queries/src/bodies.rs`)                                                                                            |
| 3b    | `flow_plan`, `flow_skeleton`                                                                     | LRU `max(128, 8 * workers) * scale`                                                                      | Type-independent control-flow projection and its graph. Equal plans after type-only edits keep the skeleton cached.                                                                                                                  |
| 4     | `inference_acyclic`, `inference_cyclic`, `inference_complete`                                    | LRU 128 for acyclic bodies, persistent for fixpoints                                                     | Per-body type inference (`REQ-1065`)                                                                                                                                                                                                 |
| 4a    | `body_inference_with_facts` (`body_lowering_facts`)                                              | LRU `max(128, 8 * workers) * scale`; opt-in only                                                         | Opt-in single-pass per-body inference + lowering facts and coercions (`crates/infer/vlie-inference-lowering-facts/src/lowering_facts.rs`); never enters a cycle and never executes during batch `vlie check`                         |
| 5     | `body_flow_graph`                                                                                | LRU `max(128, 8 * workers) * scale`                                                                      | Materialized diagnostic blocks and operations from the structural and typed flow stages (`crates/analysis/vlie-cfg-queries/src/flow_body.rs`)                                                                                        |

## Behaviour

`classpath_kotlin_facades` reads Kotlin module mappings and the
requested package's direct entries in the merged classpath index for
archives without mappings (`SPC-0740`). The query keys library discovery
by classpath data independently of source bodies.

### Analysis tracing

Debug analysis spans observe executing query bodies. A memo hit emits no
query stage span or elapsed event. Trace identities introduce no tracked
reads, so changing the log filter preserves invalidation and
recomputation.

### The `ItemTree` invalidation firewall

`ItemTree` captures a file's declaration surface — package, imports,
modules, class/interface/enum/record/object shapes, supertypes, type
parameters, modifiers, annotations, method/constructor signatures,
fields, and properties — and omits function bodies and doc strings other
than the semantic Java `@deprecated` block-tag bit
(`Modifiers::DEPRECATED_BY_DOC` and
`EnumConstantItem::deprecated_by_doc`, JLS 9.6.4.6), which invalidates
`item_tree` when toggled. `ItemTree` holds no source offset
(`SPC-0710`): where an import is written lives in the separate
`import_spans` query, and a declaration's syntax is found again from its
`FileAstId`. The flags `has_body`, `has_expression_body`,
`has_default_value`, `has_default`, and `has_initializer` describe
declaration syntax. Changes to body length or nonsemantic trivia leave
`ItemTree`, `file_header`, and the corresponding class items equal.

When an edit touches only statements inside a method or function body,
whether or not it changes the body's length:

- `diet_cst` and `full_cst` re-run for the edited file (incrementally
  splicing only the edited body when `SourceFile::reparse_base` applies,
  `SPC-0170`).
- `item_tree` re-extracts the declarations. Its derived `PartialEq`
  compares every declaration, including those that moved. Salsa
  backdates the equal result, keeping cross-file consumers of those
  declarations cached (`REQ-1060`, `REQ-3003`).
- `indexed_file_types` reads each file's class names and optional Kotlin
  facade from its in-memory shared item tree (`SourceFile::shared`,
  `SPC-0140`), its matching persisted index, or live declarations. The
  projection owns the content-hash dependency and backdates on body-only
  edits, keeping `workspace_type_index` and `source_facade_classes`
  memoized.
- For Kotlin, `file_top_levels` reads the in-memory shared item tree
  (`SourceFile::shared`, `SPC-0140`), the matching persisted item tree
  in place, or the live declarations. It projects the package, whether
  the file is a `@file:JvmMultifileClass` part, and each top-level
  function, property and typealias: its name, declaration index,
  visibility, and whether it is an extension. Its equal result backdates
  on body-only edits, so both `unit_top_levels` (`SPC-0270`) and
  `source_facade_classes` (which reads `file_top_levels` to avoid full
  `item_tree` deserialization or parsing on warm starts and backdate on
  unrelated edits) stay memoized. File membership is held in
  `module_partition`, with one name-to-position index over the ordered
  module lists. A reassignment changes that partition, but an equal
  `unit_files` result backdates, keeping dependent tables for unaffected
  modules cached.
- `file_has_contract_candidate` (`lru = 128`) memoizes the per-file
  contract text pre-scan read by `file_contracts` and
  `function_contract`, avoiding repeated per-function file text scans
  and skipping full parsing on Kotlin files without a `kotlin.contracts`
  candidate.
- If a consumer requests `import_spans`, Salsa rechecks the locations.
  Imports above the edited body keep their spans, so Salsa can backdate
  that result too.
- Queries that read the edited file's `full_cst` directly, including
  `function_body`, can re-execute when requested. Their relative source
  maps can backdate when the declaration has only moved, preserving
  downstream inference memos.

Java declaration augmentation reads `normalized_java_declarations`,
which classifies nullability in the raw `item_tree` using the declaring
file's import scope and visible types. A read-only scan skips copying
classes with no candidate annotation, and the raw tree remains shared
when no type changes. Changes to those types can invalidate
normalization without changing the raw ItemTree.
`plugin_outputs(db, file, id)` and `java_declarations(db, file)` read
this normalized declaration view. Each plugin output memo tracks its own
extension descriptor and backdates when its outputs remain equal.
Body-only edits leave these declaration memos cached; extension content
writes re-execute only the changed extension's output queries and the
augmented declarations whose outputs change (`SPC-0330`).

The Kotlin declaration augmentation query `kotlin_declarations` reads
`item_tree`, the visible type index and classpath to identify
serialization annotations and meta-annotations. Source annotation
declarations are read from the raw item tree. Workspace name filtering
uses indexed facade names and written source visibility, so lookup does
not depend on the augmented declarations it helps build. A read-only
scan retains the raw tree when no class receives generated members,
copying only the paths of affected declarations. An equal augmented tree
backdates.

```text
SourceFile input updated (body-only edit)
├── lexed re-runs once when lexer_diagnostics or a full parse reads it
├── diet_cst re-runs (incremental body stub splice if open)
│   ├── parser_diagnostics re-runs (declarations only)
│   └── item_tree backdates, keeping declaration consumers cached
├── indexed_file_types backdates, keeping the type and facade indexes cached
├── file_top_levels backdates for Kotlin, keeping unit_top_levels cached
├── lexer_diagnostics re-runs
└── full_cst re-runs (open/analyzed files only, lazily)
    ├── function_body re-lowers requested bodies
    │   └── inference rechecks changed inputs
    ├── full_parser_diagnostics re-runs (backdates when the parser errors are equal)
    ├── syntax_check_diagnostics re-runs (backdates when the findings are equal)
    └── syntax_diagnostics re-runs only when one of lexer_diagnostics,
        full_parser_diagnostics, or syntax_check_diagnostics changed value
        (REQ-8153)
```

`tests/crates/vlie-lsp-tests/tests/it/invalidation.rs` enforces this
firewall across every LSP request class in Java and Kotlin, verifying
that a length-changing edit of one document's first method body, ahead
of a second method, annotated members, a defaulted parameter and a
sibling type, re-executes zero queries keyed by another document
(`REQ-9880`). `item_tree_body_edit_no_change` and
`item_tree_kotlin_body_edit_no_change`
(`crates/frontend/vlie-item-tree/src/queries.rs`) check the same edit's
`ItemTree` equality directly. Because `ItemTree` discards body trivia
and doc comment text (aside from the Java `@deprecated` block-tag bit),
trivia-only edits inside bodies and comment-only edits anywhere that do
not toggle `@deprecated` leave `ItemTree` and declaration readers
(`file_import_map`, `resolution_diagnostics`, `type_decl`, supertypes,
override tables, and `module_graph`) unchanged (`REQ-1371`).
`item_tree_doc_comment_edit_no_change` and
`item_tree_deprecated_doc_tag_edit_changes`
(`crates/frontend/vlie-item-tree/src/queries.rs`) check that a
length-changing doc comment edit leaves `ItemTree` equal and that
toggling `@deprecated` changes it.
`a_doc_comment_edit_leaves_the_declaration_readers_memoized`,
`toggling_a_deprecated_doc_tag_reruns_the_declaration_readers`, and
`trivia_only_body_edits_leave_declaration_readers_memoized`
(`tests/crates/vlie-lsp-tests/tests/it/invalidation.rs`) log the
executed queries: a comment edit above the imports and inside doc
comments, or a whitespace-only or comment-only edit inside a Java method
or Kotlin function body, re-extracts `unversioned_item_tree`, which
backdates, so `item_tree` and the declaration readers stay memoized,
while `full_cst` and body extraction queries (`function_body`,
`body_sites`) can run again. A later unchanged body's relative HIR and
sites backdate after whitespace, comment, and length-changing expression
edits in an earlier body, keeping the acyclic, cyclic, and completing
inference memos and hints memoized. File-facing diagnostics, hints and
navigation receive the shifted positions.
`shifted_cyclic_and_completing_inference_stays_memoized` exercises the
tracked cyclic and completing passes. When changing a type leaves the
projected control structure equal, `flow_plan` backdates and
`flow_skeleton` remains memoized as well.
`type_only_edit_reuses_the_flow_skeleton`
(`tests/crates/vlie-hir-tests/tests/it/flow_skeleton_internals.rs`)
counts graph construction only in tests and compares the mutated graph
with a fresh database. The third-stage
`materialized_flow_matches_fresh_database_after_type_edit` test
(`crates/analysis/vlie-cfg-queries/src/flow_body.rs`) checks memo reuse
before an edit and compares the edited diagnostic graph with a fresh
database (`REQ-8538`). Flow diagnostics and body uses can re-execute.
`declaration_ptrs` caches each file's declaration `CstPtr`s indexed by
`FileAstId` for `O(depth)` per-body CST lookup. `declaration_starts`
projects the file positions from it separately from the item tree, and
the per-body offset query behind `body_base_offset` backdates when its
own declaration start is unchanged. Adding a Java `@deprecated` tag runs
`item_tree` and its readers again. `file_package` projects the package
out of `item_tree`, so an edit to any other declaration or an import
re-runs it, finds the package equal, and leaves `module_graph`, its only
reader, memoized (`REQ-2821`). The graph also reads `source_modules`,
which merges the owned `descriptor_nodes` projections of compiled Java
descriptors. Descriptor comments and whitespace backdate the projection;
package-only edits leave the descriptor catalog and compilation option
checks memoized. Documentation text comes from the separate
`doc_comment` query (`SPC-0310`), never from `ItemTree`.

On a warm start, `item_tree` reads the matching shared declaration
artifact or `SourceFile::persisted` (`vlie-store` LMDB), keyed by
content and parser entry point. Both retain path-independent compact
class declarations, which are adopted into the reading file without
parsing the file (`REQ-9895`). `file_import_map` and the module-import
checks read import spans through `LazyImportSpans`, only when they
report, so building a valid stored file's import map parses nothing.

### Eviction and memo capacity policy

| Category                 | Representative queries                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | LRU cap                                                       |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------- |
| Full parse               | `full_cst`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | `64` (4 per worker)                                           |
| Diet parse               | `diet_cst`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | `1024` (64 per worker; overridden by `[analysis] diet_trees`) |
| Local body & diagnostics | `function_body`, `file_has_contract_candidate`, `function_contract`, `body_sites`, `body_syntax`, `flow_plan`, `flow_skeleton`, `declaration_ptrs`, `declaration_starts`, `body_base_offset_value`, `decl_name_ranges`, `import_spans`, `body_constants`, `lexed`, `lexer_diagnostics`, `parser_diagnostics`, `full_parser_diagnostics`, `syntax_check_diagnostics`, `syntax_diagnostics`, `resolution_diagnostics`, `type_diagnostics`, `body_flow_graph`, `flow_diagnostics`, `file_flow_diagnostics`, `semantic_diagnostics`, `hir_diagnostics`, `module_diagnostics`, `suppressions`, `class_files_completed`, `source_class_notes`, `receivers_around_body` | `128` (8 per worker)                                          |
| Reference lens targets   | `reference_lens_targets` (exact command locations)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | `128` (8 per worker)                                          |
| Global, never evicted    | `item_tree`, `workspace_type_index`, `type_decl`, `module_graph`, `descriptor_nodes`, `source_modules`, `descriptor_modules`, `classpath_class_index`, `indexed_archive` (behind `jar_class_index`), `jar_symbol_index` (one archive's declaration FST and its top-level Kotlin declarations, which its process-wide memo also keeps whole), `jar_may_hold_callables` (one flag per archive), `unit_top_levels`, `unit_extensions` and `package_units` (each module's top-level Kotlin declarations by name and by receiver, and the modules of each package), `requires_opt_in` (one flag per compilation view and opt-in marker), per-file service indexes     | Unlimited                                                     |
| Class stubs              | `lookup_class_stub`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | `2048`                                                        |
| Fixpoint, never evicted  | `inference_cyclic`, `inference_complete`, `completed_capture_relation`, `implicit_return`, `source_field_constant`, `view_matters`, `supertypes_in_view`, `source_supertypes`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Unlimited (enforced by `fixpoint_queries_never_evict.rs`)     |

- **Unified pool and scale sizing (`vlie_core::memo_capacity`,
  `vlie_analysis::set_memo_capacity`)**: Each bounded query declares its
  single-threaded base capacity via `#[salsa::tracked(lru = N)]`.
  `vlie_analysis::set_memo_capacity(db, budget)` in pool mode computes
  `max(base, threads * per_worker) * max(scale, 1)` (`4` per worker for
  `full_cst`, `64` for `diet_cst`, `8` for `128`-cap queries;
  `scale = 0` is clamped to `1`). Because re-asserting an
  already-declared `lru = N` value is not free in Salsa (on `pmd`,
  calling the setter with unchanged values increases allocations from
  176.7M to 186.5M), `memo_capacity` returns `Option<usize>` (`None`
  when the computed capacity equals `base`) and the default path
  (`memo_scale = 1` up to 16 workers) skips calling `set_lru_capacity`
  (`crates/base/vlie-core/src/lib.rs`). Leaving default caps small in
  batch mode and scaling only above 16 workers or with `memo_scale > 1`
  reflects how batch checking visits each file once (on `pmd`, every
  query executes once per input at 1 and 16 workers, while larger caps
  add RSS without speed because `full_cst` retains ~84% of allocations);
  above 16 workers an LRU of 64 becomes smaller than simultaneously live
  parses, and workloads that revisit files (such as editors) require
  `memo_scale > 1`. `[analysis] diet_trees` overrides the diet-tree cap
  via `vlie_parse_queries::queries::set_diet_capacity` (`0` disables
  eviction). `vlie check` and `vlie lsp` apply the configured
  `[analysis] diet_trees` and `memo_scale`. The same budget sizes
  `import_spans`, `decl_name_ranges`, and `suppressions`. The persisted
  type-name index can serve a warm workspace without loading item trees.
  The service's memo budget sizes `reference_lens_targets`; the per-file
  confirmed usage-key slots remain associated with the file and
  workspace declaration fingerprint (`SPC-0290`).
- **Explicit sweep (`gc_sweep`)**: Both `vlie check`
  (`crates/app/vlied-check/src/load.rs`, after shared workspace warmup)
  and `vlie-lsp` (`crates/app/vlie-lsp-session/src/server/indexing.rs`,
  after installing the classpath) call `db.gc_sweep`
  (`trigger_lru_eviction`) so closed files keep their `ItemTree` and
  release transient diet CSTs (`REQ-9897`). Explicit daemon GC also
  calls the sweep on each retained command workspace under its session
  lock. Checks attached to an editor analyze snapshots in waves, release
  them before writer sweeps, and wake its idle reclamation ticker.
- **Global queries and memory budget**: Global declaration and index
  queries are never evicted (`REQ-1061`) because evicting them would
  force full-workspace re-traversal. Bounding CST and body memos keeps
  parse retention low toward Vlie's working-set target of under 2 GB
  (`REQ-1062`); `lookup_class_stub` memos are LRU-bounded at `2048`
  (`vlie_stubs::set_memo_capacity` sizes the cap to
  `max(2048, 64 * workers) * scale`), and an evicted stub is read back
  from the library stub cache (`SPC-0740`), while uncapped `inference`,
  import, hint, and reference memos remain in memory for the life of the
  database.
- **Initial indexing**. Before warming the shared queries, `vlie check`
  requests item trees in full waves of 512 indexed files. It sweeps the
  LRU caches and purges free allocator pages after each full wave. The
  module graph and workspace type index reuse those declarations and
  request any remaining trees. This bounds the syntax retained while a
  cold workspace loads.
- **Batch memory limits**. `vlie check` processes up to 512 files per
  wave. It records completed classes by origin and qualified name, drops
  the wave reports, sweeps bounded memos and calls
  `vlie_core::memory::purge()` after every wave. When work remains, a
  count above 500,000 Salsa structs or 200,000 memos triggers a database
  rebuild. Each threshold is at least twice the corresponding count
  immediately after the last rebuild so that a large shared workspace
  index alone cannot trigger repeated rebuilds.
- **Rebuilds**. Before the first rebuild, the check attaches the indexed
  files' item trees as content-keyed persisted inputs. It writes and
  reloads them through the workspace store when available. With
  `VLIE_STORE=0` or an unavailable store, a shared in-memory reader
  serves the encoded trees. The batch keeps the same inputs across
  waves. `VlieDatabase::rebuild_into` copies them into a fresh database
  and discards the old interned values and fixpoint memos. The check
  reapplies the pool and diet-tree capacities, warms the module graph,
  workspace type index and classpath module names, sweeps and purges.
  The wave loop retains file IDs and owned results across replacements
  and resolves source and diagnostic configuration handles from the
  active database for each wave. Warming the declaration index requires
  no new source parses. The final compilation diagnostics combine
  completed classes from all waves.
- **Server memory pressure**. The server releases resident store pages
  under pressure with documents open. With documents closed, it can also
  rebuild its database after an idle flush (SPC-0260). The reference
  workspace CI gate measures server RSS and batch peak RSS against
  separate budgets (SPC-0830).
- **Durability isolation**: `LOW`-durability editor buffer updates
  invalidate only queries depending on that file's content, while
  `MEDIUM`-durability saved files and configuration/usage singletons
  (`DiagnosticsConfig`, `ExtensionConfigFiles`, `CompletionStats`) and
  `HIGH`-durability workspace, classpath, and build-model singletons
  skip revalidation on keystrokes. A `MEDIUM`-durability disk or
  configuration write still leaves `HIGH`-durability workspace,
  classpath, and build-model singletons on the fast path.

### Acyclic vs. cyclic inference split, `MemoBudget`, and cross-file cache policy

Body inference splits at the Salsa boundary into three inference queries
and a shared capture-relation query:

- `inference_acyclic` (`lru = 128`, no cycle recovery): handles bodies
  no other inference query reaches.
- `inference_cyclic` (persistent, no LRU, fixpoint query, `REQ-1065`):
  handles bodies declaring an anonymous or local class, Kotlin member
  bodies of those classes, and Kotlin bodies that supply omitted
  function or property types. Dependencies inside the first-stage
  inference graph call `inference_cyclic` so `inference_acyclic` never
  participates in a cycle.
- `inference_complete` (persistent, no LRU, fixpoint query): completes
  Kotlin bodies with capturing writes and their class members using the
  first-stage assignment types and validated member lexical
  environments. Omitted type inference reads completed results, so
  completion can take part in an inference cycle.
- `completed_capture_relation` (persistent, no LRU, fixpoint query):
  shares the completed capture relation of a declaring body with its
  class members. It reads completed inference and participates in the
  same cycle recovery.
- `body_inference_with_facts` (`lru = 128`, non-cyclic, scaled by
  `vlie_inference_bodies::set_memo_capacity`): backs the opt-in
  `body_lowering_facts(db, body)` query. It never enters a Salsa cycle.
  Default batch `vlie check` leaves `SourceFile::collect_lowering_facts`
  set to `false`, so `body_inference_with_facts` never runs and
  `inference_cyclic_inner` / `inference_complete_inner` store `None` for
  lowering facts at zero collection cost. When a file opts in,
  non-cyclic bodies share `body_inference_with_facts` between
  `inference` and `body_lowering_facts`, and cyclic or
  capture-completing bodies retain `Some(BodyLoweringFacts)` inside
  their cycle-safe `inference_cyclic_inner` and
  `inference_complete_inner` memos so `implicit_return`,
  `type_diagnostics`, `inference`, and `body_lowering_facts` share one
  pass without duplicate walks.

`vlie_analysis::set_memo_capacity(db, budget)` and
`vlie_ide_workspace_indexes::set_memo_capacity(db, budget)` size every
registered LRU-bounded query via `MemoBudget`: `Pool { threads, scale }`
scales caps with the configured jobs ceiling for the session (`4` per
worker for `full_cst`, `2` for `ranked_symbols`, `8` for 128-cap
queries, `64` for `member_closure` and `confirmed_references`),
`Restore` reapplies configured caps, and `Flush` sets each bounded cap
to `1` for idle sweeps.

Cross-file query cache policies:

| Query                      | Crate                      | Cache policy        | Role                                                                                                                                           |
| :------------------------- | :------------------------- | :------------------ | :--------------------------------------------------------------------------------------------------------------------------------------------- |
| `file_import_map`          | `vlie-name-resolution`     | LRU 128             | Per-file import map read across files                                                                                                          |
| `member_closure`           | `vlie-name-resolution`     | LRU 1024            | Parameterized member closure keyed by type, name, reading file, access mode, parameter keying, and field scope (unrestricted vs instance-only) |
| `inherited_methods`        | `vlie-inference-bodies`    | LRU 512             | Owned method signatures and hierarchy edges keyed by class view and type (`SPC-1280`)                                                          |
| `decl_name_ranges`         | `vlie-hir-queries`         | LRU 128             | Cross-file declaration name ranges for diagnostic locations                                                                                    |
| `receivers_around_body`    | `vlie-analysis-hir-kotlin` | LRU 128             | Implicit receivers of one Kotlin body outside its lambdas                                                                                      |
| `file_header`              | `vlie-declaration-index`   | Persistent (no LRU) | Per-file package and imports (part of the declaration firewall)                                                                                |
| `import_spans`             | `vlie-declaration-index`   | LRU 128             | Per-file import source spans, index for index with `ItemTree::imports`, read only to report                                                    |
| `classpath_facade_members` | `vlie-declaration-index`   | Persistent (no LRU) | Sorted per-package static file-facade members from `@Metadata` for binary-search lookup                                                        |
| `file_references`          | `vlie-analysis`            | LRU 128             | Shared per-file semantic reference index                                                                                                       |
| `doc_reference_targets`    | `vlie-analysis`            | LRU 128             | What each documentation reference of a Java file names                                                                                         |
| `declaration_hashes`       | the IDE owner crates       | LRU 128             | Per-declaration and per-type header hashes of a held changed file for the dependent search                                                     |
| `doc_comment`              | the IDE owner crates       | LRU 128             | Declaration documentation as CommonMark, shared by hover, completion resolve and signature help                                                |
| `source_docs`              | the IDE owner crates       | LRU 128             | Attached library source declarations and comments for hover, signature help, completion resolve, and inlay hint tooltips                       |
| `body_hints`               | the IDE owner crates       | LRU 128             | Per-body inlay hints for visible open bodies                                                                                                   |
| `owner_ranges`             | the IDE owner crates       | LRU 128             | Declaration ranges of one file with the bodies they own, read again when the file changes, for lookups by position                             |
| `file_usages`              | the IDE owner crates       | LRU 128             | Per-file owned usage index backed by the workspace store                                                                                       |
| `confirmed_references`     | the IDE owner crates       | LRU 4096            | Per-(file, symbol) confirmed semantic reference ranges                                                                                         |
| `ranked_symbols`           | the IDE owner crates       | LRU 32              | Bounded workspace symbol results keyed by query and scope                                                                                      |

The `inherited_methods` query uses `max(512, 32 * workers) * scale` for
pool sizing and restoration. Its callers share a result across files in
the same class view. Changes to source signatures or classpath
declarations invalidate the affected hierarchy.

## Failure paths

- **Diet-only diagnostics**: `parser_diagnostics` reads `diet_cst` and
  therefore does not see syntax errors inside skipped method bodies;
  open and analyzed files obtain body-level syntax errors through
  `syntax_diagnostics` (`full_cst`).
- **Eviction recomputation**: Evicted local memos (`full_cst`,
  `diet_cst`, `function_body`, diagnostic queries) recompute
  transparently on demand; global queries are never configured with
  `lru`.
- **Fixpoint + LRU hazard**: Combining `lru` with `cycle_initial` or
  `cycle_fn` in Salsa 0.28 causes spurious
  `salsa::Cancelled::PropagatedPanic`;
  `tests/crates/vlie-testsuite/tests/it/fixpoint_queries_never_evict.rs`
  fails CI if any tracked query declares both.
