---
artifact: requirements
topic: salsa
revised: 2026-12-23
---

# Salsa requirements

## REQ-1030

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [crates/base/vlie-salsa/src/lib.rs,
  tests/crates/vlie-salsa-tests/tests/it/database_queries.rs,
  tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

Every tracked function MUST take the one `Db` trait defined in
`vlie-salsa` rather than a per-domain database trait.

## REQ-1031

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Only the LSP main loop or CLI main thread MUST mutate shared workspace
inputs. A read request MUST leave those inputs and their revision
intact; commands that select alternate source or diagnostic settings use
an independent database.

## REQ-1032

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply.rs,
  tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs]

The system MUST NOT create a second `SourceFile` input for a `FileId`
that already has one; an existing input is updated through its setters.

## REQ-1033

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs,
  tests/crates/vlie-parser-tests/tests/it/edit_durability.rs,
  tests/crates/vlie-salsa-tests/tests/it/database.rs,
  tests/crates/vlie-salsa-tests/tests/it/rebuild.rs,
  tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs]

Input writes MUST carry the durability of their source: `LOW` for editor
overlays, `MEDIUM` for saved files and `DiagnosticsConfig`, and `HIGH`
for JDK and dependency stubs.

## REQ-1034

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

A Salsa input, tracked struct, or query result MUST NOT hold a
`SyntaxNode`; a `SyntaxNode` lives only for short operations such as
lowering, formatting, or cursor lookup.

## REQ-1035

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs,
  tests/crates/vlie-analysis-tests/tests/incremental_property.rs]

A change of availability level MUST NOT invalidate any memoized query
result.

## REQ-1036

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

Every Salsa struct field and every tracked function MUST declare its
return mode explicitly as `returns(ref)`, `returns(clone)`, or
`returns(copy)`.

## REQ-1037

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

The `PartialEq` of a value Salsa stores MUST NOT compare a summary, such
as a collection length, in place of the value's full structure.

## REQ-1038

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

Every hand-written `impl PartialEq` in a workspace crate MUST appear,
with a justification, in the `REVIEWED` table of
`tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs`.

Because Salsa backdates query memos using `PartialEq`, a manual
implementation that omits or summarizes fields can silently suppress
invalidation across revisions; requiring an explicit reviewed entry
prevents unverified `PartialEq` implementations from entering the
workspace.

## REQ-1039

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs,
  crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/token_cache.rs,
  tests/crates/vlie-analysis-tests/tests/incremental_property.rs,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_indirect-recursion-edit-declaring-one-return-type-breaks-the-cycle.kt,
  tests/diagnostics/java/11-call-application/EditChangesGenericMethodBound.java]

After any input mutation, a query result computed incrementally MUST
equal the result a fresh database computes on the post-mutation state.,
high)

## REQ-1040

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/salsa_value_guard.rs]

Each use of `unsafe(non_salsa_values)` on a tracked function MUST carry
a `// SAFETY:` comment naming the specific blocker that makes the
`SalsaValue` derive impossible.

## REQ-1041

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: static
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs]

The Salsa query graph MUST NOT be serialized to disk.

## REQ-1042

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

A parallel API MUST NOT require the database handle to implement `Sync`;
it bounds the handle on `Db + Clone + Send`.

## REQ-1043

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A parallel pipeline MUST create one database handle per worker thread
and reuse it across that worker's items, never one per work item.

## REQ-1044

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/input_handle_guard.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

Every Salsa input handle of `vlie-salsa`, such as `SourceFile`,
`ClasspathInput`, `Workspace`, and `DiagnosticsConfig`, and `FileId`
MUST implement `Send` and `Sync`.

## REQ-1045

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

A Cargo build profile of the workspace MUST NOT set `panic = "abort"`.

## REQ-1046

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/salsa_value_guard.rs]

A value Salsa retains across revisions MUST implement `SalsaValue`
unless its type is `'static`.

## REQ-1047

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/salsa_value_guard.rs]

The `vlie-core` and `vlie-diagnostics` crates MUST NOT depend on
`salsa`.

## REQ-1048

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

The `REVIEWED` table of
`tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs` MUST NOT
list a `PartialEq` implementation that no longer exists in the
workspace.

Keeping stale entries in the allowlist would silently permit a future
type with the same name to bypass `PartialEq` backdating review.

## REQ-1060

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/invalidation.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_imported_package_type_alias.kt,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs,
  tests/crates/vlie-declaration-tests/tests/it/warm_top_levels.rs,
  tests/crates/vlie-declaration-tests/tests/it/warm_types.rs]

An edit confined to a function body MUST NOT invalidate any cross-file
query, including name resolution, type inference of other functions, and
symbol indexes.

## REQ-1061

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The global analysis queries `item_tree`, `diet_cst`, and
`workspace_type_index` MUST NOT be LRU-evicted.

## REQ-1062

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: evaluation
- tests: [tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

For a 50K-file project, the analysis working set SHOULD stay under 2 GB.

## REQ-1063

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

A semantic query result MUST NOT change when only trivia, whitespace or
comments, changes in its input.

## REQ-1065

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- elaborates: SPC-0120

A Salsa tracked query that declares `cycle_fn` or `cycle_initial` MUST
NOT declare `lru`.

Salsa cannot distinguish a memo slot cleared by LRU eviction from one
left empty by a panicked cycle head, so evicting a fixpoint query causes
subsequent reads in the same revision to fail with `PropagatedPanic`
even though no query panicked.

## REQ-7920

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/database.rs,
  tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

A change of the server's availability level MUST NOT cancel valid
in-flight Salsa queries.

## REQ-7921

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

Error types produced while recovering from a query cycle MUST NOT
trigger further fixpoint iterations.

## REQ-7927

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs]

Salsa MUST NOT backdate `type_decl` past an edit to a type's `extends`
clause.

## REQ-8302

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

LSP request handlers MUST read warm `Clone` snapshots when the workspace
inputs suffice. A request that needs alternate inputs MUST rebuild a
private database, whose writes cannot cancel a shared snapshot.

## REQ-8303

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: evaluation
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The item tree and type index SHOULD persist across sessions, so the
per-file workspace indexing cost is paid once per project rather than
once per session.

## REQ-8304

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-ide-invalidation-tests/src/persisted_hash.rs,
  tests/crates/vlie-ide-symbol-search-tests/tests/it/workspace_symbol_index_contract.rs,
  tests/crates/vlie-ide-text-search-tests/tests/search.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_subtype_edges.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-workspace-tests/tests/it/lazy_text.rs,
  tests/crates/vlied-tests/tests/it/worktrees.rs]

Analysis results MUST NOT depend on whether a previous session warmed a
persisted index.

## REQ-8305

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/frontend/vlie-class-file/src/class_references.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-ide-invalidation-tests/src/closure_contract.rs,
  tests/crates/vlie-ide-invalidation-tests/src/core_declaration_hashes.rs,
  tests/crates/vlie-ide-invalidation-tests/src/declaration_hash_contract.rs,
  tests/crates/vlie-ide-invalidation-tests/src/dependency_condensation.rs,
  tests/crates/vlie-ide-invalidation-tests/src/environment_contract.rs,
  tests/crates/vlie-ide-invalidation-tests/src/persisted_hash.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/persisted_usages.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/references_and_usages.rs,
  tests/crates/vlie-ide-tests/tests/core/usages_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/usage_freshness.rs,
  tests/crates/vlie-ide-tests/tests/scale.rs,
  tests/crates/vlie-ide-workspace-indexes-tests/src/contracts.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_subtype_edges.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

When a file changes, a persisted index MUST invalidate every entry that
depends on it, including entries in other files, such as subtypes of a
changed supertype.

## REQ-8306

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/workspace_store_identity.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/workspace_store.rs,
  tests/crates/vlie-store-tests/tests/it/processes.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/doctor_cli.rs,
  crates/app/vlied-output/src/doctor.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

A persisted workspace index SHOULD live under `~/.cache/vlie/`, keyed on
the project model and toolchain with the same salt discipline as the
stub cache.

## REQ-8307

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

When a Salsa-stored value's `PartialEq` cannot see content changes, its
update MUST always invalidate rather than let that equality decide
backdating.

## REQ-8309

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/cancellation_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_executor.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_request_contracts.rs]

While a document is unchanged, a diagnostics pull for it MUST return an
answer other than a cancellation within one retry, even after a cycle in
its analysis panicked earlier in the same revision.

A retryable cancellation that repeats on every subsequent retry stalls
diagnostics for the document until the next edit.

## REQ-8311

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [tests/crates/vlie-lsp-tests/tests/it/protocol_log_registry.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_logging.rs]

When a query panics inside a Salsa cycle, the server MUST log the
panic's message and source location once, before any request that
propagates the panic fails.

Logging only the downstream propagation hides the original panic and
prevents root-cause diagnosis.

## REQ-9101

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

The `vlie-salsa` crate MUST NOT depend on parser-specific types.

## REQ-9102

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When inference types `this` inside an anonymous class method, it MUST
resolve to the anonymous class's own type without a circular Salsa query
dependency.

## REQ-9103

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A member the item-tree collector synthesizes without a CST node of its
own MUST NOT shift the `FileAstId` of any item collected after it.

## REQ-9105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When an import's resolution changes, the `FileImportMap` query MUST
report its value as changed to dependent queries.
