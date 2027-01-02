---
artifact: requirements
topic: workspace
revised: 2026-12-19
---

# Workspace requirements

## REQ-1110

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/dedup.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/discovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/layout.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_resolution.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_copy_identity.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_layout_claims.rs]

Workspace bootstrap MUST analyze every recognized source file under the
workspace root, including files that neither the synced project model
nor convention detection claims.

## REQ-1111

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_resolution.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/working_set.rs]

Workspace bootstrap MUST leave a file discovered only by the
workspace-root catch-all without a module in `ModuleAssignments`.

## REQ-1112

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/working_set.rs]

When either file a module-dependent check compares has an unknown
module, the check MUST NOT report a diagnostic.

## REQ-1113

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_reports_duplicate_classes_in_an_unsynced_module.json,
  tests/commands/smoke/check_reports_incomplete_classpath_once.json,
  tests/commands/smoke/check_unsynced_builds_hint_or_sync_according_to_trust.json,
  tests/crates/vlie-project-tests/tests/it/model_api/completeness.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_ownership.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply_placement.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/generator.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/layout.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_completeness.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_resolution.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_layout_claims.rs]

When a file's owning module was discovered only by the workspace-root
catch-all, was detected by convention for a Maven or Gradle workspace
with no loadable synced model, or belongs to a synced compilation view
whose model is incomplete (marked `classpath_incomplete` or
`generated_sources_incomplete`, transitively depending on a producer
with `generated_sources_incomplete`, in a module with
`unresolved_dependencies`, under a failed nested build, or named in an
`unresolved_only` report of a model without per-compilation flags), the
analyzer MUST NOT report unresolved method, type, or import diagnostics
in that view, while complete sibling compilation views of the same file
continue to report them.

## REQ-1114

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_reports_duplicate_classes_in_an_unsynced_module.json,
  tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_completeness.rs]

For a file marked classpath-incomplete, the analyzer MUST still report
syntax, structural, and non-classpath semantic diagnostics.

## REQ-1115

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_reports_incomplete_classpath_once.json,
  tests/commands/smoke/check_unsynced_builds_hint_or_sync_according_to_trust.json,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_completeness.rs]

The classpath-incomplete suppression MUST apply identically to
`vlie check` and to the LSP, not only to `check-corpus`.

## REQ-1117

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_api/dedup.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/layout.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_copy_identity.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_layout_claims.rs]

The workspace bootstrap MUST retain each of two byte-identical source
files whenever their location gives them distinct semantic meaning: two
`module-info.java` files in different directories (each declaring the
module for its own directory) or two files that the project model places
in different modules of a module source path or patches into different
modules (each belonging to its own module); a byte-identical copy that
differs from an already-accepted file in neither respect is still
analyzed once.

`javac` 25 reads each module descriptor on a module source path
independently, reporting `compiler.err.duplicate.module` for a second
descriptor declaring an already-entered module (`Modules.enterModule`)
and `compiler.err.module.name.mismatch` for any descriptor whose name
differs from its directory (`Modules.setCompilationUnitModules`), so
dropping an identical descriptor would hide both diagnostics.

## REQ-6038

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/classpath.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_cache.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_platform_selection.rs]

When Vlie cannot read the runtime image of the Java Development Kit
(JDK) named by a compilation's toolchain, Vlie MUST report a warning
naming that JDK's home path and the reason it could not be read.

Reporting the failing JDK home and cause prevents silent
platform-loading failures from surfacing as unexplained downstream
errors on standard platform classes.

## REQ-6039

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/classpath.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_cache.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_platform_selection.rs]

When Vlie cannot read the runtime image of the Java Development Kit
(JDK) named by a compilation's toolchain, the compilation MUST fall back
to reading the detected JDK's `ct.sym` at the compilation's language
level, or to reading the detected JDK's runtime image when `ct.sym` has
no view at that level or the compilation specifies no language level.

Falling back to the detected JDK prevents an unreadable toolchain image
from yielding an empty platform that turns every reference to a JDK
class into an error.

## REQ-6223

- class: performance
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [crates/base/vlie-core/src/path.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-declaration-tests/tests/it/warm_types.rs,
  tests/crates/vlie-ide-tests/tests/core/usages_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/portable_compilation_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/usages_contention.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_word_filter.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/cache_identity.rs,
  tests/crates/vlie-project-tests/tests/it/project_model_relocation.rs,
  tests/crates/vlie-project-tests/tests/it/template.rs,
  tests/crates/vlie-store-tests/tests/it/processes.rs,
  tests/crates/vlie-store-tests/tests/it/reclaim.rs,
  tests/crates/vlie-store-tests/tests/it/reclaim_steps_contract.rs,
  tests/crates/vlie-store-tests/tests/it/references.rs,
  tests/crates/vlie-store-tests/tests/it/store_behavior.rs,
  tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs,
  tests/crates/vlie-tests/tests/it/base_overlay.rs,
  tests/crates/vlie-tests/tests/it/daemon/worktrees.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_watcher_event_contract.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/ref_overlay.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/sibling_attach.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/sibling_snapshot_recovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/lazy_text.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/interner.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/placement.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_interner_partitions.rs,
  tests/crates/vlied-tests/tests/it/daemon_host_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_root_watch_contract.rs,
  tests/crates/vlied-tests/tests/it/worktrees.rs]

Vlie MUST share immutable stub, bytecode, and build-fingerprint caches
across sibling Git worktrees via content-addressed storage keyed by
repository group identity and attach new worktrees to an already-loaded
daemon workspace via zero-copy delta overlays.
