---
artifact: requirements
topic: architecture
revised: 2026-12-31
---

# Architecture requirements

## REQ-0305

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A change MUST keep the parser, HIR, semantic, LSP and Starlark
boundaries intact.

## REQ-1000

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-testsuite/tests/it/crate_graph.rs]

A crate in one architecture layer MUST NOT depend on a crate in a layer
above it.

## REQ-1001

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-testsuite/tests/counts.rs]

HIR code MUST NOT depend on service-layer APIs.

## REQ-1002

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-testsuite/tests/counts.rs]

Parser code MUST NOT depend on the LSP layer.

## REQ-1003

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Long-lived semantic data, including HIR bodies, `InferenceResult`, and
symbol indexes, MUST NOT store a `SyntaxNode`.

## REQ-1004

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/counts.rs]

Phase 0 diagnostics, the lexer, parser, and syntax-analysis errors, MUST
NOT depend on `DiagnosticsConfig`, so a user can neither disable nor
re-severity them.

## REQ-1005

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/counts.rs]

A change to diagnostic configuration MUST NOT invalidate any analysis
query upstream of configuration filtering.

## REQ-1006

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

A syntax-analysis check MUST NOT call a Salsa tracked function; it reads
only the already-materialized `SyntaxNode`.

## REQ-1007

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-lsp/src/server/tests.rs,
  crates/vlie-lsp/src/usages/tests.rs,
  crates/vlie-lsp/tests/it/session.rs,
  crates/vlie-resolve/src/subtype_edges.rs,
  crates/vlie-service/src/usages/tests.rs]

Background indexing of files that are not open MUST NOT trigger a full
parse.

## REQ-1008

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-testsuite/tests/it/crate_graph.rs]

Code above the VFS layer MUST NOT read file content from the filesystem
directly.

## REQ-1009

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/it/daemon_e2e.rs]

For the same analysis state, the LSP, MCP, and CLI interfaces MUST
report diagnostics and navigation results with the same meaning.

## REQ-1010

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A protocol layer MUST NOT own a semantic rule; it translates requests
and responses only.

## REQ-1011

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/counts.rs,
  crates/vlie-project/tests/it/trust_gate.rs,
  crates/vlie-project/tests/it/freshness.rs,
  crates/vlie-lsp/tests/it/lifecycle.rs, tests/it/trust_cli.rs,
  tests/it/smoke.rs]

Normal analysis MUST NOT start a JVM. Vlie MAY start a JVM only to
synchronize a trusted workspace's build through `vlie sync`, automatic
sync before answering when a Maven or Gradle model is absent or build
files have changed, or language server sync.

## REQ-1012

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-lsp/tests/it/session.rs]

The server MUST serve lexical features, formatting, syntax highlighting,
and folding, before semantic analysis of the workspace completes.

## REQ-1013

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Code MUST NOT hold an external lock while calling into a Salsa query.

## REQ-1475

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Vlie MUST ship per platform as two self-contained native sibling
binaries—the `vlie` client and the `vlied` multiplexed analysis
daemon—with no external runtime dependencies such as a JVM or external
interpreter.

Shipping `vlie` and `vlied` as self-contained native sibling executables
preserves zero-dependency deployment and fast cold start while allowing
the thin `vlie` CLI, LSP, and MCP frontends to share one warm analysis
engine hosted by `vlied`.

## REQ-1476

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: evaluation
- tests: [crates/vlie-bench/src/bench/memory.rs,
  crates/vlie-bench/src/lsp_client/process.rs,
  crates/vlie-def/tests/it/warm_top_levels.rs,
  crates/vlie-def/tests/it/warm_types.rs, crates/vlie-lsp/src/idle.rs,
  crates/vlie-lsp/src/idle/mapped_pages.rs,
  crates/vlie-lsp/tests/it/session.rs]

The language server SHOULD use under 2 GB of resident memory, and a
batch check SHOULD peak under 4 GB. On the 50,000-file reference
workspace defined in SPC-0830, CI MUST enforce the server threshold
after indexing, after 100 edits, and after the edited documents close,
and the batch threshold on a cold check.

## REQ-1477

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/vlie-testsuite/tests/counts.rs]

Vlie SHOULD start cold in under one second.

## REQ-1478

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/vlie-bench/src/bench/lsp.rs,
  crates/vlie-bench/src/bench/lsp/report.rs,
  crates/vlie-bench/src/bench/lsp/gate/tests.rs,
  .github/workflows/lsp-budgets.yml]

Warm interactive responses SHOULD complete in under 50 ms.

## REQ-1479

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/counts.rs]

CLI output MUST be deterministic for the same inputs.

## REQ-1480

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Vlie MUST NOT generate bytecode.

## REQ-1481

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Vlie MUST NOT execute annotation processors during analysis.

## REQ-1482

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/counts.rs]

`vlie check` MUST be able to emit its diagnostics as SARIF for
code-scanning systems.

## REQ-1483

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Vlie MUST NOT replace the build system; Gradle and Maven still resolve
builds and Vlie consumes their output.

## REQ-6213

- class: maintainability
- status: approved
- revised: 2026-12-20
- verification: static
- tests: [crates/vlie-testsuite/tests/it/workspace_lints.rs]

The workspace Cargo manifest and `clippy.toml` MUST enforce
workspace-inherited Clippy lints (`allow_attributes`,
`allow_attributes_without_reason`, `undocumented_unsafe_blocks`,
`dbg_macro`, `todo`, `unwrap_used`, `disallowed_types`,
`disallowed_methods`, `print_stdout`, `print_stderr`, `unimplemented`,
`large_enum_variant`, `result_large_err`, `redundant_clone`,
`cloned_instead_of_copied`, `inefficient_to_string`,
`needless_pass_by_value`, `manual_let_else`,
`semicolon_if_nothing_returned`, `missing_safety_doc`, `mem_forget`, and
`exit`), banning `std::collections::{HashMap, HashSet}` and
`std::sync::{Mutex, RwLock}` in favor of
`rustc_hash::{FxHashMap, FxHashSet}` and `parking_lot::{Mutex, RwLock}`,
and banning the unsafe unchecked slice and string accessors
(`get_unchecked`, `get_unchecked_mut`, `from_utf8_unchecked`,
`from_utf8_unchecked_mut`), with production code free of `#[allow]`
suppressions, direct stdout/stderr printing outside the five
command-line binaries' crate roots, helper `std::process::exit` calls,
panicking unwraps, unsafe unchecked slices, and lock poisoning risks. A
proven invariant MAY use `.expect("invariant: ...")` or `assert!`, so
the manifest does not deny `panic` or `expect_used` outright.

## REQ-6214

- class: reliability
- status: approved
- revised: 2026-12-19
- verification: behavioural

Salsa queries MUST remain free of filesystem side effects, preserve VFS
line-ending and `.gitignore` metadata across updates, and salt
persistent stub caches by toolchain identity with bounded eviction.

## REQ-6216

- class: maintainability
- status: approved
- revised: 2026-12-27
- verification: static
- tests: [crates/vlie-testsuite/tests/it/crate_graph.rs,
  crates/vlie-resolve/tests/it/hierarchy.rs,
  crates/vlie-resolve/tests/it/body_hierarchy.rs,
  crates/vlie-resolve/tests/it/supertypes.rs,
  crates/vlie-resolve/tests/it/implicit_supertypes.rs,
  crates/vlie-resolve/tests/it/classpath_supertypes.rs,
  crates/vlie-resolve/tests/it/patched_classes.rs,
  crates/vlie-resolve/tests/it/override_visibility.rs,
  crates/vlie-resolve/tests/it/internal_names.rs,
  crates/vlie-resolve/tests/it/value_class_abi.rs,
  crates/vlie-resolve/src/import_map.rs]

Declaration, stub, HIR, and resolution crates MUST maintain strict
acyclic crate boundaries with cross-language Kotlin-to-Java projection
and supertype resolution owned solely by their designated layers without
duplicate import resolution or cyclic optional features.

## REQ-6222

- class: operational
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/it/lsp_process/scheduling.rs,
  crates/vlie-common/src/path.rs, crates/vlie-common/src/scheduler.rs,
  crates/vlie-analysis/src/driver/pool.rs,
  crates/vlied/src/daemon/host.rs, crates/vlied/src/daemon/listen.rs,
  crates/vlied/src/daemon/reclaim.rs, crates/vlie-lsp/src/host_link.rs,
  tests/it/daemon/ends.rs,
  crates/vlie-testsuite/tests/it/crate_graph.rs,
  tests/it/daemon/address.rs, tests/it/daemon/address/mapped.rs,
  tests/it/daemon/address/mcp.rs, tests/it/ipc_protocol.rs,
  crates/vlie-ipc/tests/it/remote.rs, crates/vlie-config/src/lib.rs,
  crates/vlie-ipc/src/address.rs, crates/vlie-ipc/src/wire.rs,
  crates/vlie-project/src/path_map.rs,
  crates/vlie-project/tests/confined_discovery.rs,
  crates/vlie-project/tests/it/path_map.rs,
  crates/vlie-store/tests/confined_store.rs,
  crates/vlie-project/src/sync/model_file.rs,
  crates/vlie-project/tests/confined_configuration.rs,
  crates/vlie-vfs/tests/confined_reader.rs,
  crates/vlie-workspace/src/config.rs,
  crates/vlie-workspace/src/freshness.rs,
  crates/vlie-workspace/tests/confined_writer.rs,
  crates/vlie-lsp/src/uri.rs, crates/vlied/src/daemon/path_stream.rs,
  crates/vlied/src/output/path_translation.rs,
  crates/vlied/src/workspace_session/script/tests.rs,
  crates/vlied/src/workspace_session/script/tests/sharing.rs,
  crates/vlied/src/workspace_session/tests.rs, tests/it/daemon/mcp.rs,
  tests/it/daemon_e2e.rs]

Vlie MUST ship a thin client executable (`vlie`) and a multiplexed
per-user daemon executable (`vlied`) as a matching sibling pair. The
daemon auto-starts lazily on first CLI, LSP, or MCP request, proxies
stdio sessions concurrently across workspaces, shuts down after
configurable inactivity, and supports host-to-container path translation
and opt-in TLS-authenticated multi-user remote mode. The local daemon
MUST share one bounded analysis pool and one async runtime across its
sessions, reserving interactive capacity while bounding batch and
background work. A session's jobs setting MUST cap its share of batch
work without creating additional analysis threads.

## REQ-8660

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-project/src/resolve.rs]

`vlie sync` MUST resolve dependency coordinates to JAR paths and content
hashes from `~/.gradle/caches` and `~/.m2/repository`.

## REQ-8661

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [crates/vlie-bench/src/bench/edit/tests.rs,
  crates/vlie-project/src/resolve.rs,
  crates/vlie-project/src/sync/gradle/failure_tests.rs,
  crates/vlie-project/src/sync/gradle/generation_failure_tests.rs,
  crates/vlie-project/src/sync/gradle/generation_integration_tests.rs,
  crates/vlie-project/src/sync/gradle/java_classpath_tests.rs,
  crates/vlie-project/src/sync/gradle/kmp_export_tests.rs,
  crates/vlie-project/src/sync/gradle/output_tests.rs,
  crates/vlie-project/src/sync/gradle/resolution_generation_tests.rs,
  crates/vlie-project/src/sync/gradle/resolution_output_tests.rs,
  crates/vlie-project/src/sync/gradle/resolution_tests.rs,
  crates/vlie-project/src/sync/nested/wire/tests.rs,
  crates/vlie-workspace/src/bootstrap/classpath/tests.rs,
  crates/vlie-workspace/src/bootstrap/model/tests.rs,
  crates/vlied/src/load/tests.rs, crates/vlied/src/watch/tests.rs,
  tests/it/lsp_process.rs, tests/it/smoke.rs, tests/it/sync_cli.rs]

When a dependency is missing or cannot be resolved, `vlie sync` and
every command that reads the synced model, such as `vlie check`, MUST
report it where its user reads warnings rather than silently drop it.

## REQ-8662

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/vlie-stubs/src/class_parser.rs]

The class file parser MUST tolerate unknown attributes without failing.
Before decoding, the reader MUST bound expanded pool references and
attribute nesting and reject a long or double missing its second pool
slot.

## REQ-8663

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/vlie-stubs/src/class_parser.rs,
  crates/vlie-stubs/src/signature.rs]

The class file parser MUST extract generic type information from the JVM
`Signature` attribute and round-trip real JDK class files. It MUST
reject an overflowing array dimension or an over-deep or incomplete
signature without panicking, retaining descriptor-derived information.
Generic types MUST satisfy the grammar of their position before
replacing descriptor facts.

## REQ-8664

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-stubs/src/kotlin_metadata/tests.rs,
  crates/vlie-stubs/tests/it/jar_integration.rs,
  crates/vlie-stubs/src/kotlin_proto.rs]

The stub layer MUST decode the `@kotlin.Metadata` annotation of a Kotlin
library class and attach its nullability, suspend markers, extension
receivers, and type aliases to the class stub without a second parse
pass.

## REQ-8666

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-def/src/decl_queries/tests.rs,
  crates/vlie-def/src/decl_queries/tests/classpath.rs]

Every JAR listed in `.vlie/project.json` MUST be on the classpath when
`vlie check` starts, with its types resolving lazily through
`resolve_type_id` to correct superclasses and interfaces.

## REQ-8667

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [crates/vlie-testsuite/tests/it/fixpoint_queries_never_evict.rs]

A bytecode type MUST report its kind, declared members, resolved
superclass and interfaces, and visibility from its class stub, for Java
and Kotlin classes.

## REQ-8995

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: static
- tests: [crates/vlie-common/src/token.rs]

A lexer token MUST occupy 8 bytes: a 16-bit kind and a 32-bit length.
