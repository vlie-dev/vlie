---
artifact: requirements
topic: bytecode-stubs
revised: 2027-01-02
---

# Bytecode Stubs requirements

## REQ-3100

- class: functional
- status: approved
- revised: 2027-01-02
- verification: static
- tests: [crates/frontend/vlie-class-file/src/class_parser.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jimage.rs]

Bytecode stub extraction MUST NOT extract method bodies, bytecode
instructions, stack maps, or debug tables until a diagnostic needs
control-flow facts from dependencies, except the parameter names a
method's `LocalVariableTable` gives (`REQ-8705`). The narrow constant
inspections for plugin names and proprietary package keys MUST leave
unsupported or incomplete initializers without inferred facts.

## REQ-3101

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/frontend/vlie-class-file/src/class_parser.rs,
  crates/frontend/vlie-class-file/src/nullability.rs,
  tests/crates/vlie-analysis-tests/tests/it/java_nullability.rs,
  tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs,
  tests/crates/vlie-declaration-tests/tests/it/bytecode_bound_variables.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_provider/bytecode.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/bytecode_members.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/bytecode_mapping.rs,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-bytecode-module-null-marked.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-bytecode-package-null-marked.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-source-module-null-marked.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-source-package-null-marked.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_jsr305-unknown-default.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_jsr305-unknown-meta.kt]

Stub parsing MUST recognize nullability annotations from the
`org.jetbrains.annotations`, JSR-305, Jakarta, JSpecify
(`org.jspecify.annotations`), Android, `org.eclipse.jdt.annotation`,
Checker Framework, FindBugs, and Error Prone families, and apply them to
`ClassStub::nullability_default` and `MemberStub::nullability`. An
explicit unknown nullability qualifier MUST retain its FQN and override
a scope default.

## REQ-3102

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/analysis/vlie-analysis-symbols/src/symbol.rs,
  crates/frontend/vlie-library-index/src/library_callables.rs,
  tests/crates/vlie-binary-library-tests/tests/it/binary_kotlin_model.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jimage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_proto_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_public.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_reconcile_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_relocated_classes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_proto_limits.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_relocation_reconciliation.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/member_index.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constructors.rs,
  tests/diagnostics/kotlin/03-imports-and-packages/HiddenCallableBinaryImports.kt]

Kotlin metadata enrichment MUST override the visibility, modality,
Kotlin name, and nullability of the structurally parsed member that
matches a decoded function or property by name and JVM descriptor, and
add a new member, typed from its metadata, only when no structural
member matches, because a duplicate of a matched member lets a lookup
match the stale `private` original. A Kotlin function whose JVM method
is synthetic or absent MUST retain its known Kotlin declaration and
annotation facts for Kotlin lookup, without claiming an unrelated
structural overload. Kotlin-only members MUST be excluded from Java
source lookup, with declaration indices preserved. An ambiguous function
match MUST make no metadata claim. Its structural candidates that no
declaration claims MUST remain available to Kotlin member and package
lookup.

## REQ-3103

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/frontend/vlie-binary-archives/src/jar.rs,
  crates/frontend/vlie-binary-archives/src/klib.rs,
  crates/frontend/vlie-binary-archives/src/kotlin_project_structure.rs,
  crates/frontend/vlie-metadata-kotlin/src/kotlin_module.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/fragment_name_budget.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jimage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_builtins_public.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_proto_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_public.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_reconcile_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_proto_limits.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs]

When a Kotlin metadata tag has the wrong wire type, the payload is
truncated or overlong, a varint exceeds 64 payload bits, or decoding
exceeds the nesting or total type expansion limit, the decoder MUST
return a `ProtoError` and preserve the structural JVM members. The
65,536-type expansion budget MUST cover all declarations of each class,
package or package fragment. Archive metadata reads MUST be bounded by
entry count and total bytes. Expanded module mappings MUST be bounded
across the archive. A module mapping with an invalid part reference or a
malformed module file MUST leave the archive's facade discovery open to
class-file scanning. The reader MUST reject invalid field numbers and
bound field counts, packed lists, expanded type bytes and resolved
names. Only direct children with nonempty fragment names qualify as klib
fragments.

## REQ-3104

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jimage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

The Kotlin metadata decoder MUST choose how to interpret `d1` by the
container kind `k`: decode `ProtoBuf.Class` for `k = 1`, decode
`ProtoBuf.Package` for `k = 2` and `k = 5`, extract multi-file facade
part internal names directly from `d1` for `k = 4`, and perform no
payload decode for `k = 3` (synthetic) or any kind it does not
enumerate.

## REQ-3105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jimage.rs]

`KotlinClassInfo.kind` MUST keep its default value for every metadata
container whose `k` is not 1, because the class kind answers a different
question than the container kind.

## REQ-3106

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A protobuf field number the metadata decoder reads MUST be verified by
decoding a real jar before code depends on it, never copied from memory
or from a specification. An earlier guess of 1/2/3 for
`ProtoBuf.Package` was wrong; the verified numbers are 3/4/5.

## REQ-3107

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs]

A classpath entry that is a directory of `.class` files MUST be indexed,
readable, cached, and invalidated as a JAR entry is, so that classes in
a build's own output tree resolve.

## REQ-3108

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/base/vlie-core/src/file_id/mod.rs,
  crates/frontend/vlie-binary-archives/src/automatic_module.rs,
  crates/frontend/vlie-binary-archives/src/jar.rs,
  crates/frontend/vlie-binary-archives/src/jimage.rs,
  crates/frontend/vlie-binary-archives/src/module_descriptor/descriptor.rs,
  crates/frontend/vlie-library-index/src/jdk_modules.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_cache_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_symbols_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/runtime_image_identity.rs,
  tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/freshness.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_freshness_inputs.rs]

A classpath entry's fingerprint MUST change when the entry's content
changes, or a stale index survives an edit. Newly read facts for
replacement content MUST NOT populate caches keyed by an earlier content
identity. Derived classpath indexes MUST distinguish the actual archive
indexes from which they are built. Content-keyed class indexes and
module descriptor lists MUST be admitted only from the opened archive or
directory snapshot that supplied their facts. A class directory's
service descriptor arrivals, removals and content changes MUST
invalidate its identity just like class-file changes. A JDK runtime
image MUST hash its whole file and verify index and resource bytes
against that identity, including on platforms without a reliable change
stamp. ZIP64 archives MUST hash the whole file even when legacy
end-record fields fit. A module descriptor MUST come from a valid
module-info class with one Module attribute and bounded expanded names.
A ZIP reader MUST verify that the directory it parses belongs to its
identity even when a writer restores timestamps. A JDK descriptor MUST
uniquely identify its release directory and match its module name.

## REQ-3109

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Support for directory classpath entries MUST NOT add a per-entry `stat`
to a classpath made only of JARs.

## REQ-3110

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs,
  tests/crates/vlie-declaration-tests/tests/it/visibility_api/module_archives.rs,
  crates/frontend/vlie-binary-archives/src/jar.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_cache.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/classpath.rs,
  tests/crates/vlied-tests/tests/it/toolchain_engine.rs,
  tests/diagnostics/java/06-resolution/ClassFileUnreadable_legacy_base_negative.java]

For an archive declaring `Multi-Release: true` in its main manifest
section, stub loading MUST select each class's highest versioned entry
from 9 through the requesting compilation's `--release` or, without it,
compiling JDK feature version. If no such entry exists it MUST use the
base entry when present. The same selection MUST apply to the module
descriptor. A compilation MUST NOT see another compilation's higher
version. Plain archives and class directories MUST share one index
across releases. Only an absent descriptor permits an automatic name. An
unreadable selected descriptor or invalid explicit automatic name MUST
NOT fall back to a filename-derived name.

## REQ-3111

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/frontend/vlie-binary-archives/src/jar.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

A stub's origin MUST record the selected multi-release entry path, so
diagnostics and navigation can name the class version used.

## REQ-3112

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

Each stub cache write MUST become visible atomically, so a crash never
leaves a partially written stub in place.

## REQ-3113

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

When the stub cache's recorded format version is missing or differs from
the current format version, every cache read MUST behave as a miss.

## REQ-3114

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person
- tests: [crates/frontend/vlie-library-index/src/cache_writer.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

Stub cache writes MUST happen outside Salsa queries, so that
`lookup_class_stub` stays pure. Pending writes MUST be bounded and a
full queue MUST NOT wait for disk I/O or prevent analysis from using the
decoded values.

## REQ-3115

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/archive_memo.rs,
  tests/crates/vlie-runtime-tests/tests/it/archive_memo.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

When several threads miss the archive index memo for one archive at the
same time, the process MUST build that archive's index exactly once and
hand every thread the same index. The process memo MUST bound retained
idle slots and keep in-flight slots until their callers release them.
Only a result belonging to the key may be shared; a transient build
result is returned solely to its builder.

## REQ-3116

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The archive index memo's map lock MUST NOT be held while an index is
built, so indexing one archive never blocks a thread that wants a
different one.

## REQ-3117

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/archive_memo.rs,
  tests/crates/vlie-runtime-tests/tests/it/archive_memo.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

When an archive index build unwinds, by a panic or a Salsa cancellation,
the archive index memo MUST stay usable and the next caller for that
archive MUST build the index again, with every later caller sharing that
build.

## REQ-3118

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

When two classpath archives hold a class with the same fully qualified
name, class lookup MUST return the one in the earlier archive, as JVM
classpath shadowing does.

## REQ-3119

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The merged classpath index MUST NOT hold database-lifetime handles; it
names an archive by classpath position so it stays a plain derived
value.

## REQ-3120

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  crates/frontend/vlie-library-index/src/prefetch.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_prefetch.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

Analysis results MUST NOT depend on whether classpath prefetch has
reached an archive; prefetch decides only whether a later lookup blocks.

## REQ-3121

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/frontend/vlie-library-index/src/prefetch.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_prefetch.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_prefetch_workers.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_cache.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/classpath.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs]

Classpath prefetch MUST be capped at `min(4, jobs)` workers, so a run
pinned to `--jobs 1` does not acquire four more workers. A session with
a shared analysis scheduler MUST admit prefetch on its background lane.
A standalone CLI check MUST use a separate bounded I/O pool. Canceling
or dropping the prefetch MUST stop its workers from starting further
archives, and replacing the prefetch MUST NOT add threads beyond that
cap. A vacated worker MUST count against admission until its handle
finishes. Joining a shared prefetch MUST permit queued background work
to progress even on a scheduler worker, and a stopped finite caller MUST
abandon its unclaimed queue.

## REQ-3122

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk_func.rs,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_metadata-only-property-read-is-typed-by-its-metadata.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_metadata-only-property-of-other-type.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_inline-only-stdlib-member-result-is-accepted.kt,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

When a bytecode member carries no return type, the analyzer MUST treat
its return type as unknown (`Error`), never as `Unit`.

## REQ-3123

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Kotlin metadata MUST be decoded at the stub boundary, so later semantic
phases see Kotlin declarations instead of JVM artifacts.

## REQ-3124

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Vlie MUST NOT ship prebuilt stub bundles for third-party libraries;
stubs come from the project's own dependencies.

## REQ-3125

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

Stub loading MUST parse a `.class` file only when a lookup first needs
it, because most dependencies are never touched in a given session.

## REQ-3126

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/sync_core_api/resolve.rs,
  crates/base/vlie-core/src/file_id/mod.rs]

The stub cache MUST key cached `ClassStub` values on the archive's
content hash, not on file timestamps.

## REQ-6036

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/frontend/vlie-binary-archives/src/jimage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jimage.rs]

Vlie MUST read classes from a Java Development Kit (JDK) runtime image
(`lib/modules`) in both jimage format 1.0 and jimage format 1.1. The
resource count MUST agree with the occupied offset slots, and resource
names MUST be unique.

JDK 27 writes its runtime image in jimage format 1.1; failing to decode
format 1.1 leaves a compilation on a JDK 27 toolchain with no platform
classes.

## REQ-6037

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jimage.rs]

Vlie MUST NOT read classes from a JDK runtime image's preview entries
under `/<module>/META-INF/preview/` for a compilation that does not
enable preview features.

`javac` loads preview versions of platform classes from a runtime image
only when `--enable-preview` is enabled.

## REQ-7380

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

When two threads or two `vlie` processes write the same stub cache entry
concurrently, the stub cache MUST NOT hold a corrupt entry afterwards.

## REQ-7383

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

A per-archive index SHOULD be reused by every project on the machine
that depends on the same archive.

## REQ-7385

- class: non-functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_longest_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_pool_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_shared_workers.rs,
  crates/base/vlie-runtime/src/scheduler.rs,
  tests/crates/vlie-runtime-tests/tests/it/scheduler.rs]

The number of CPU-bound analysis threads `vlie check` runs MUST NOT
exceed the configured `jobs` value.

## REQ-8705

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/frontend/vlie-class-file/src/class_parser.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs]

A method's stub MUST name its parameters from the class file's
`MethodParameters` attribute and, where a method has none, from the
`LocalVariableTable` of its `Code` attribute, which a class compiled
with `-g` and without `-parameters` carries.
