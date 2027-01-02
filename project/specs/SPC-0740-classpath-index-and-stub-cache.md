---
id: SPC-0740
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-5870,
    REQ-7912,
    REQ-7913,
    REQ-7931,
    REQ-7932,
    REQ-3516,
    REQ-3517,
    REQ-3526,
    REQ-3107,
    REQ-3108,
    REQ-3109,
    REQ-3110,
    REQ-3111,
    REQ-3112,
    REQ-3113,
    REQ-3114,
    REQ-3115,
    REQ-3116,
    REQ-3117,
    REQ-3118,
    REQ-3119,
    REQ-3120,
    REQ-3121,
    REQ-3124,
    REQ-3125,
    REQ-3126,
    REQ-7380,
    REQ-7383,
    REQ-7910,
    REQ-8623,
    REQ-8884,
    REQ-8885,
    REQ-9770,
    REQ-9771,
    REQ-9772,
    REQ-9773,
    REQ-9779,
    REQ-6040,
    REQ-6042,
  ]
---

# Classpath indexing and the stub cache

## Status

| Aspect                    | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state      | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Owning crates and modules | `crates/frontend/vlie-library-index/src/{queries.rs, disk_cache.rs, jdk_modules.rs, prefetch.rs, symbol_cache.rs}`, `crates/frontend/vlie-binary-archives/src/{jar.rs, jdk.rs, jimage.rs, automatic_module.rs}`, `crates/frontend/vlie-class-file/src/{class_parser.rs,class_references.rs}`, `crates/base/vlie-store/src/lib.rs`, `crates/base/vlie-salsa/src/{interned.rs, inputs.rs}`, `crates/frontend/vlie-declaration-index/src/decl_queries.rs`, `crates/frontend/vlie-declaration-visibility/src/archive_views.rs`, `crates/frontend/vlie-declaration-index/src/decl_queries/{source_index.rs, facades.rs}`, `crates/workspace/vlie-workspace/src/bootstrap/classpath.rs`, `crates/workspace/vlie-sync-core/src/resolve.rs`, `crates/app/vlied-check/src/load.rs`, `crates/app/vlied-check/src/check.rs`, `crates/app/vlied/src/command.rs` |

## Scope

This specification defines how Vlie discovers, fingerprints, indexes,
caches on disk, and prefetches classpath entries (JAR archives, class
directories, JDK `lib/modules` jimages, JDK `lib/ct.sym`, and JDK 8
`rt.jar`), how Salsa queries expose those indexes and lazy class stubs,
and how per-compilation class views isolate overlapping library copies.

The in-memory `ClassStub` schema and bytecode/Kotlin metadata decoding
rules are specified in `SPC-0730`. Declaration-level queries and
`DeclProvider` live in `SPC-0720`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

```mermaid
flowchart LR
 CP["ClasspathInput (JarEntry list)"] --> CJI["classpath_jar_indexes"]
 CP --> CCI["classpath_class_index"]
 CJI --> JCI["jar_class_index(jar)"]
 JCI --> MEMO["Bounded single-flight memo (cap 1024)"]
 MEMO --> LMDB_IDX["vlie-store Table::DeclIndex (rkyv)"]
 MEMO --> BUILD["JAR / ct.sym / jimage / dir indexer"]
 PRE["prefetch_archives (min(4, jobs) threads)"] --> MEMO
 CCI --> MMEMO["Merged index LRU memo (cap 32)"]
 MMEMO --> MCI["MergedClassIndex (first copy + later_copies + packages)"]
 MCI --> VIEW["vlie-declaration-index ClassView / ClassViewKey"]
 VIEW --> STUB["lookup_class_stub(jar, class_path)"]
 STUB --> LMDB_STUB["vlie-store Table::Stubs (rkyv, v94)"]
 STUB --> PARSE["parse_class_from_bytes"]
```

### Salsa queries and archive identity

Classpath entries are represented in `vlie-salsa` by `JarEntry` (path,
16-byte content hash, optional target Java release, optional Kotlin
source set) and interned as `JarId<'db>` keyed on
`(path, hash, release, source_set)`. Bootstrap registers a Kotlin
Multiplatform composite metadata archive as one entry per source set it
holds a klib component of (`JarEntry::source_set_of`), most specific
first (`SPC-0730`), and every other archive as entries with no source
set.

Vlie parses stubs on demand from each project's own dependencies rather
than shipping prebuilt third-party stub bundles, because dependency
versions and compiler targets vary too widely across projects and most
dependencies go untouched in a given session. Demand-driven decoding
trades predictable startup cost for mid-analysis latency and potential
pool thundering herd, which `prefetch_archives` and the per-archive
single-flight `OnceLock` memo mitigate.

`crates/frontend/vlie-library-index/src/{queries.rs, jdk_modules.rs}`
exposes seven `#[salsa::tracked(returns(clone))]` queries (plus the
readers `jdk_module_descriptors_for_file` and
`jdk_module_descriptors_for_release`, and the per-compilation JDK
archive selectors `jdk_module_archive_for_file`,
`jdk_module_archive_for_release`, and `jdk_module_archive_for_platform`,
which return the selected archive's `JarId`):

| Query                                | Signature                                                                        | Responsibility                                                                                                                                                                                                                                                                                                                                  |
| ------------------------------------ | -------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lookup_class_stub`                  | `(db, jar: JarId<'db>, class_path: InternedPath<'db>) -> Option<Arc<ClassStub>>` | Lazily loads a single `ClassStub` on first need (`REQ-3124`, `REQ-3125`) and queues cache misses for `Table::Stubs`; resolves `<kotlin-builtins>:` sentinel paths directly from `jar_class_index`                                                                                                                                               |
| `jar_class_index`                    | `(db, jar: JarId<'db>) -> Arc<JarClassIndex>`                                    | Returns the FQN-to-entry index for one JAR, `ct.sym`, jimage, or class directory at `jar.release(db)`, or of source set `jar.source_set(db)` of a composite metadata archive, persisting misses to `Table::DeclIndex`                                                                                                                           |
| `jar_symbol_index`                   | `(db, jar: JarId<'db>) -> Arc<LibrarySymbolIndex>`                               | Returns the archive's declaration FST for `workspace/symbol` (types and members) and its top-level Kotlin declarations, from the process memo, `Table::DeclIndex`, or a build from the archive's class stubs (`SPC-0270`)                                                                                                                       |
| `jar_class_references`               | `(db, jar: JarId<'db>) -> Arc<ClassReferences>`                                  | Returns the outside top-level classes the archive's class files name, from `Table::DeclIndex` or one read of every class file. It takes in each class name of the constant pools: class entries, descriptors, generic signatures and Kotlin metadata strings. An archive with klib declarations outside the `kotlin` package may name any class |
| `classpath_class_references`         | `(db, classpath: ClasspathInput) -> Arc<ClassReferences>`                        | Joins the references of every archive but a JDK's, for the implicit files of the declaration graph (`SPC-0270`)                                                                                                                                                                                                                                 |
| `classpath_jar_indexes`              | `(db, classpath: ClasspathInput) -> Arc<Vec<Arc<JarClassIndex>>>`                | Collects `jar_class_index` for every entry in a `ClasspathInput`                                                                                                                                                                                                                                                                                |
| `classpath_class_index`              | `(db, classpath: ClasspathInput) -> Arc<MergedClassIndex>`                       | Builds the merged classpath lookup map across all archives in classpath order                                                                                                                                                                                                                                                                   |
| `jar_module`                         | `(db, jar: JarId<'db>) -> Option<Arc<JarModule>>`                                | Reads the descriptor or automatic module name. Verified archive answers include absence. Directories are read fresh and runtime images have no single module                                                                                                                                                                                    |
| `jar_services`                       | `(db, jar: JarId<'db>) -> Arc<FxHashMap<SmolStr, Vec<SmolStr>>>`                 | Reads service lists. Verified archives share a memo. Directories are read fresh and runtime images return empty                                                                                                                                                                                                                                 |
| `jdk_module_descriptors_for_archive` | `(db, archive: JarId<'db>) -> Arc<[ModuleDescriptor]>`                           | Returns decoded JDK module descriptors for one `lib/modules` image or `lib/ct.sym` at `archive.release(db)`, backed by a single-flight process memo and persistent LMDB `Table::DeclIndex` cache (`REQ-9779`)                                                                                                                                   |

### Host-owned binary archives

The classpath's optional immutable `LibraryBinaries` view supplies
ZIP-based binary archives through `LibraryBinaryReader`. The tracked
`binary_archive` query reads the host's answer for a `JarId`: an entry
owned by the filesystem, an unreadable host entry, or immutable archive
bytes. All class, stub, callable, symbol, reference, service and module
queries for that identity depend on the same host answer. The database
rebuild preserves the reader handle. Replacing the handle invalidates
its dependent queries even if a caller holds an earlier `JarId`. The
observed archive identity also enters the semantic environment
fingerprint, using a distinct tag for filesystem ownership, host
unreadability and the digest of the full host byte buffer. The scanned
archive digest retains its existing central-directory identity.

Host bytes use the ordinary ZIP compatibility, class-file, metadata and
multi-release decoding, including `ct.sym` release views. Host-owned
unreadable entries never fall back to the filesystem.
Release-availability queries read the selected signature archive through
the same class-index query. A host-owned JDK without a listed signature
archive has no filesystem signature fallback. The filesystem adapter
continues to serve unowned ZIPs, class directories and JDK runtime
images, and the filesystem prefetch path is independent of the host
reader.

The index compares the host ZIP's central-directory digest with the
scanned digest. For a replaced archive, the class index and direct
stub/symbol lookup can describe the observed content and the reference
summary remains conservative. Host-owned bytes never read or publish
through the filesystem's content-keyed process and disk caches; Salsa
memoizes the host queries and source-set/merged maps key on the actual
index identities.

### Parsed stub sharing

The process-wide bounded `StubMemo` shares immutable parsed class stubs
between distinct Salsa databases using the archive content hash and
class entry path. Concurrent misses for one key take a per-key decode
lock, then check the memo again before reading the persistent cache or
parsing. The shard lock protects only the map and its generations;
unrelated keys decode concurrently. Weak references to in-flight locks
expire when their callers finish, including when a decoder unwinds. The
last caller removes its own expired key under the shard lock. GC
releases evicted stubs after unlocking their shard. Tests compare the
parsed stub identities and class-parser counts across isolated databases
for shared JARs and the JDK.

Daemon status sums the entry counts of both generations in every shard.
Daemon GC clears both generations under their shard locks and preserves
the per-key decode locks, so concurrent misses continue to share one
decoder.

### Two index layers and single-flight memos

Classpath indexing splits durable per-archive state from derived
per-classpath lookup maps:

| Layer                        | Type                 | Key                                                                           | Scope                                                  | Persistence                                         |
| ---------------------------- | -------------------- | ----------------------------------------------------------------------------- | ------------------------------------------------------ | --------------------------------------------------- |
| Per-archive index            | `JarClassIndex`      | 16-byte content digest and optional release                                   | Shared across all projects on the machine (`REQ-7383`) | Persisted in `vlie-store` `Table::DeclIndex` (rkyv) |
| Per-archive symbols          | `LibrarySymbolIndex` | 16-byte content digest, optional release and optional source set              | Shared across all projects on the machine              | Persisted in `vlie-store` `Table::DeclIndex` (rkyv) |
| Per-archive class references | `ClassReferences`    | 16-byte content digest, optional release and optional source set              | Shared across all projects on the machine              | Persisted in `vlie-store` `Table::DeclIndex` (rkyv) |
| Merged classpath map         | `MergedClassIndex`   | `ClasspathInput` (and process LRU of ordered index identities, capacity `32`) | One workspace classpath                                | In-memory only                                      |

- **Per-archive contents:** a `JarClassIndex` maps each class FQN to its
  entry, holds the metadata stubs of classes with no class file (the
  archive's `.kotlin_builtins` classes and package facades, the
  synthesized ordinary, suspend, and reflective function families from a
  JAR or klib component that supplies built-ins (`SPC-0530`,
  `SPC-0730`), or a `.klib`'s classes and package facades) under the
  `<kotlin-builtins>:` sentinel path, and the archive's merged
  `META-INF/*.kotlin_module` package parts
  (`JarClassIndex::kotlin_module`). An archive whose path ends in
  `.klib` is indexed from its metadata fragments alone (`SPC-0730`). A
  composite metadata archive is indexed once, from the klib components
  of all its source sets, and the index keeps each source set's stubs
  apart (`JarClassIndex::source_sets`). `JarClassIndex::source_set`
  serves one source set's stubs as an index of their own, as a `.klib`'s
  are served, and `jar_class_index` returns that view for an entry with
  a source set. An archive's per-source-set entries therefore share one
  build and one persisted index.
- **Two-layer rationale:** Scanning per-archive `JarClassIndex` maps in
  classpath order costs O(archives) per unresolved name (for example, 91
  archives in `hikaricp`), while persisting a single merged artifact per
  classpath destroys cross-project reuse because each project has a
  distinct classpath order. Keeping per-archive indexes durable and
  shared while deriving `MergedClassIndex` in memory provides both O(1)
  lookup with complete negative caching and cross-project reuse.

Per-archive indexing (`cached_jar_class_index`) uses a two-layer cache:

1. **Process-global single-flight memo (`REQ-3115`, `REQ-3116`).** A
   process-wide LRU holds up to 1,024 idle or active slots by content
   hash and release. A zero digest bypasses the memo and the disk index.
   Active slots may temporarily exceed the capacity; eviction removes
   the least recently used idle slot and runs on acquisition and
   release, including unwind. The `parking_lot` mutex protects only slot
   lookup, insertion, and eviction. The slot outlives the registry lock.
   Each slot contains a per-key build lock and a `OnceLock` for an
   admitted result. Concurrent misses for one archive share the
   resulting `Arc<JarClassIndex>` (verified by
   `concurrent_index_misses_build_once`).

- **Single-flight rationale and precondition:** Building outside a plain
  mutex causes N-way duplicate ~30k-class jimage builds (multiplying
  CPU, transient memory, and concurrent disk writes), while holding a
  map-wide mutex during builds serializes unrelated archives behind a
  slow jimage build. Single-flight per-archive indexing is a hard
  precondition for both the parallel analysis driver (`SPC-0130`) and
  background prefetching (`vlie_library_index::prefetch_archives`).
- **Panic, lifecycle, and reversal conditions:** A panic during a build
  releases the per-key lock and leaves the result uninitialized. A
  transient result is returned to its builder alone; it never becomes
  visible to another caller waiting on the same content key. Another
  caller may build an index from its own archive path and publish it if
  the result belongs to that key. An unreadable archive yields an empty,
  transient index and a warning describing the failure. A separate
  1,024-slot path-and-reason memo shares the warning state so each
  caller context hears a repeated failure once. Remove the hand-built
  slot map if archive indexing moves into a Salsa-managed mechanism
  providing cross-database single-flight guarantees, or if archive
  indexes are always pre-built on disk fast enough that concurrent
  misses never trigger a build.

1. **Shared on-disk index (`Table::DeclIndex`).** On a process-memo
   miss, the first thread checks
   `disk_cache::read_archive_index(hash, release)` before indexing from
   disk and queuing persistence on the library cache writer.

Archive indexes share the hash and release key used by prefetch and
demand reads. Archive symbol indexes (`jar_symbol_index`) use the same
single-flight memo discipline with their own slot map, are built on
first use by a `WorkspaceAndDeps` symbol search or, for an archive that
can hold a Kotlin file facade, by a lookup of top-level Kotlin
declarations (`jar_callable_index`), and are queued for the cache writer
like class indexes. Prefetch does not build them. Unhashed, transient,
and host-owned archive views build from the selected reader directly,
bypassing the shared content-keyed memo and disk cache. An archive
without a complete module mapping is first searched for a class with
Kotlin metadata (`jar_may_hold_callables`, `SPC-0270`). The writer
stores the answer only after a complete read under the requested
identity. A process-wide counter (`index_builds`) records the class
indexes and symbol indexes built from archives and those searches, which
a warm start over an unchanged classpath leaves at zero (`REQ-7432`).
Module and service metadata use the scanned content hash and a separate
in-process fingerprint of path and filesystem metadata. Their results
are retained only when the opened archive supplies that hash. Module and
service files in class directories are read directly. The symbol and
source-set view memos each retain up to 256 slots, module and archive
service memos up to 1,024 each, directory snapshots up to 64, and shared
scan and open-file identities up to 1,024, JDK module descriptor lists
up to 64, and proprietary package tables up to 16. In-flight values
retain their slots until callers release them.

`MergedClassIndex` (`crates/frontend/vlie-library-index/src/queries.rs`)
provides:

- `location(fqn) -> Option<&ClassLocation>`: the pool's first copy in
  classpath order, implementing JVM shadowing and negative caching
  (`REQ-3118`).
- `copies(fqn)`: iterator over the first copy followed by `later_copies`
  in classpath order.
- `has_package(package)`: O(1) lookup over `packages`, which stores
  every package holding a class along with all ancestor prefixes.
- `classes_in_package(package)`: the sorted simple (binary) names of the
  classes declared directly in `package`. The merged index stores full
  binary names by package and adds each name once, at its first
  classpath copy. Package and module imports and name completion use
  this index.
- `may_have_kotlin_facades(package)`: checks whether a module mapping
  names the Kotlin package or an unmapped archive may supply a facade
  among its direct classes. The declaration lookup uses this check
  before creating package-scoped facade query keys.
- `kotlin_facade_candidates(package)`: the sorted full binary names from
  Kotlin module mappings for the package, including mappings that
  relocate classes to a different JVM package, and the direct entries in
  the package index whose first copies come from archives without a
  module mapping. The fallback examines only the requested package's
  direct classes.

`ClassLocation` stores `{ jar_index: u32, class_path: SmolStr }` with no
`'db` handles (`REQ-3119`). `classpath_class_index` additionally caches
up to 32 merged maps per process keyed by the ordered vector of actual
archive index identities, including any source-set views. The key owns
its index references, preventing address reuse and keeping a transient
replacement index distinct from an index for the scanned archive.
Repeated database creation over the same archive indexes avoids
re-merging tens of thousands of JDK entries.

### Per-compilation class views and multi-copy resolution

Every classpath type has a single interned `TypeId` keyed by binary name
(`DeclOrigin::Bytecode`), independent of which archive holds it
(`REQ-7912`). Subtyping and assignability compare `TypeId`s directly, so
giving each archive copy its own `TypeId` splits one class into
incompatible types across compilations (spurious
`'T' cannot be converted to 'T'`). Matching javac's model
(per-compilation symbol table, cross-compilation references by binary
name), identity is the binary name and contents vary by `ClassViewKey`:

- **Multi-copy listing:** `vlie_def::class_copies(db, tid)` lists every
  `ClassLocation` for `tid` in pool order.
- **Archive ranking order
  (`crates/frontend/vlie-declaration-visibility/src/archive_views.rs`):**
  The internal `class_views(db, compilations, classpath)` query maps
  each compilation to an `Arc<ClassView>`. Equal views share one
  allocation. Readers use `class_view`, `archives_in`, and
  `class_copy_named` through the public declaration API. A dense
  `Box<[u32]>` holds one rank per pool archive. `HIDDEN` excludes an
  archive and `UNRANKED` searches it after ranked archives in pool
  order. Each `ClassView` ranks archives in strict order:

1. The compilation's own `--patch-module` archive files
   (`vlie_salsa::Compilation::patches`, never source directories), in
   search order, hiding every other compilation’s patches (`REQ-7932`).
   Repeated patch archives retain their first search rank.
2. The compilation's own platform archive
   (`vlie_salsa::Compilation::platform: Option<PlatformArchive>` for
   Java files and `vlie_salsa::Compilation::kotlin_platform` for Kotlin
   files when set, each keyed by `(path, release)` because one `ct.sym`
   file serves every release), hiding all other compilations' and
   languages' platforms (`REQ-7931`).
3. The compilation's `--module-path` archives (`REQ-7930`).
4. The compilation's ordered `classpath` archives (`REQ-9995`) and
   unanalyzed compiler outputs (`REQ-9993`, `REQ-7913`). A composite
   metadata archive on the classpath ranks the entries of the source
   sets `vlie_salsa::Compilation::kmp_source_sets` names for it, in that
   order, most specific first, so an `actual` declaration the
   compilation sees ranks before its `expect`. The archive's other
   source sets stay hidden. A compilation with no source sets recorded
   for the archive, such as a platform compilation, reads none of them
   (`SPC-0150`).

- **Explicit classpath isolation and fallback:** When a compilation
  records a classpath (`archives: Some(_)`), every pool archive not in
  `own`, `own_patches`, or the compilation's own `platform` is hidden
  (`REQ-5870`). When a compilation records no classpath
  (`archives: None`, such as an ad-hoc bare directory), unhidden pool
  archives remain readable in pool order (other compilations' patches
  and platforms stay hidden, without subtracting sibling compilations'
  archives). If a build system's javac classpath cannot be recorded
  completely by sync, leniency applies only to that build kind;
  otherwise missing archives indicate a sync defect rather than a
  class-view rule.
- **Explicit `ClassViewKey` and per-compilation backdating:**
  `ClassViewKey` pairs a `SourceView` with a `LibraryView` for the pool,
  an interned archive selection, or an interned compilation (Java or
  Kotlin, so Kotlin files read `Compilation::kotlin_platform` when it
  differs from `Compilation::platform`). Queries and helpers take this
  `Copy` key explicitly. An ambient view causes memoized queries to
  capture whichever caller ran first and breaks Salsa dependency
  tracking, while `FileId` multiplies memo entries across thousands of
  files.
  `compilation_class_view(db, compilations, classpath, key, kotlin)`
  sits over `class_views(db, compilations, classpath)` so editing one
  module's classpath backdates every other compilation's view and avoids
  re-running unchanged compilations' analyses.
- **Copy memoization and service selection:**
  `type_decl_in(db, view, tid)` resolves the declaration for the copy
  selected by `ClassViewKey` and memoizes per `(jar_index, class_path)`
  copy so compilations seeing the same copy share one declaration. The
  JVM member view shares that stub and memoizes the filtered member
  declaration when Kotlin-only members exist. File-scoped service/LSP
  requests (hover, go-to-definition, completion, navigation) read
  declarations and open `vlie-lib:` archive sources through the
  requesting file's view (`class_copy_from`/`type_decl_from`).
  `ClassViewKey::of_archive` validates and prefers a named archive,
  keeping the other pool entries available for classes absent from that
  archive. Library documents and resolved `SymbolId` payloads use that
  view to recover the exact copy and its member indices. Workspace
  symbol and type hierarchy pool walks use `ClassViewKey::POOL`. Library
  reference search compares shared JVM or unique erased member
  identities across copies (`SPC-0220`, `SPC-0290`).
- **Hierarchy equality**. The tracked `hierarchy_copies_differ` query
  compares bytecode kind, static and inner class status, readability,
  nullability defaults, type parameters and complete superclass and
  interface references, including generic arguments on enclosing
  classes. Differences confined to members do not split a supertype
  memo. A reference shadowed by workspace source in any copy requires
  the caller's own compilation.
- **Supertype memo sharing (REQ-9897).** The cycle-safe `view_matters`
  query joins `ViewDependence` across all ancestors, including parents
  named only by later copies. `None` pools the walk across compilations.
  `Compilation` preserves the reader's own compilation when workspace
  visibility matters. `Copies(scope)` keys the walk on the interned
  `ArchiveSelection(scope, ordered_visible)` with no compilation. All
  three paths preserve the Kotlin source view.
- **Archive selection.** `archive_selection` restricts the reader's
  search order to the visible archives in `scope`. The scope includes
  every archive holding a hierarchy copy that can affect the walk.
  `selection_class_view` ranks the visible subsequence, hides the other
  archives in scope and leaves every archive outside it unranked and
  readable in pool order. This lets compilations share walks through
  nested bytecode supertypes even when only one lists the declaring
  library. A change to the order or visibility of relevant copies
  selects a different key. Ordinary compilation reads still use the full
  class view (REQ-5870).

### Release selection and JDK detection

Release-aware indexing combines `ct.sym`, multi-release JARs, and
per-compilation views (`REQ-9773`, `REQ-7931`, `REQ-3110`, `REQ-3111`):

- **Multi-release JARs.** `JarReader` recognizes `Multi-Release: true`
  in the main manifest section, case-insensitively. `Class-Path` and
  `Automatic-Module-Name` use the same main-section reader, with
  continuation lines and CR, LF, and CRLF line endings normalized.
  Manifest class-path entries resolve as local file URI references
  relative to the archive, decoding percent escapes and normalizing
  relative URI segments. Non-file and malformed references do not name
  missing local paths. For `module-info.class`, a versioned descriptor
  overrides the base only in a multi-release archive and only when its
  version is eligible for the selected release. For each class the index
  selects the highest `META-INF/versions/M/` entry with
  `9 <= M <= release`, falling back to the base entry. A direct reader
  with no release cap selects the highest eligible version.
  `ClassLocation.class_path` records the selected path (`REQ-3110`,
  `REQ-3111`). Plain archives ignore all versioned entries. Only absence
  allows fallback from descriptor to manifest name to filename. Invalid
  and unreadable selections stay transient (`SPC-0630`).
- **Compilation selection.** Bootstrap indexes a multi-release
  dependency or patch once for each distinct `--release` or compiling
  JDK feature version requested by its readers. `-source` alone leaves
  the compiler's JAR view intact. `class_views` looks up
  `(path, FileCompilations::jar_releases[id])` and falls back to
  `(path, None)` for shared plain archives and class directories. Each
  recorded classpath hides the other versions, including classes present
  only in a higher release. Plain dependencies retain a single index and
  share declaration memos.
- **JDK `ct.sym` and `lib/modules`.**
  `jdk_release_view(jdk_image, release)` checks for `lib/ct.sym` beside
  the runtime image and returns it when `ct.sym` contains classes for
  `release` (`javac --release N` behavior, excluding private and
  package-private members). Both `ct.sym` and `lib/modules` indexing
  share the same anonymous and local inner-class filter, omitting any
  class with a digit-prefixed `$` segment (including nested classes such
  as `Outer$1$Inner`). For a `--release N` compilation, bootstrap checks
  the detected host JDK's `ct.sym` first and then the compilation's
  toolchain JDK's `ct.sym` when the host `ct.sym` lacks `N`, unless
  `--enable-preview` targets the compiling JDK itself (in which case
  `javac` reads the runtime image). An unrestricted compilation (no
  `--release`), a `--enable-preview` compilation targeting its compiling
  JDK, or a `--release N` compilation whose `ct.sym` lacks `N` selects
  its toolchain JDK's runtime image (`lib/modules` or JDK 8 `rt.jar`)
  when its feature version differs from the detected host JDK's or is
  unknown. It selects the detected host JDK's full runtime image
  (`release: None`) when no toolchain is specified or its feature
  version is known to match the host. An unreadable toolchain image
  warns and falls back as specified in SPC-0150. Platform selection is
  independent of any release-filtered sibling or workspace default view.
  Neither a `ct.sym` release view nor the detected host JDK's runtime
  image is passed as `--system` (only an alternate toolchain runtime
  image is). `bootstrap::scan_classpath` aggregates the workspace
  default JDK view across all modeled roots (keeping the runtime image
  whenever any Java compilation is unrestricted or enables preview on
  its compiling JDK) and registers every compilation's selected
  `PlatformArchive` in the classpath pool so `ClassView` isolates each
  compilation's platform.
- **Release filtering.** `classpath_type_id_from` excludes, for a file
  whose target versions request `--release N` from a platform that
  serves a newer API, the JDK classes `jdk_has_class_at` finds absent at
  `N`. A compilation's view reads its platform archive, which bootstrap
  sets to `ct.sym` at `N` for a `--release N` compilation, so the
  classes, members and supertypes of every JDK class it reads come from
  that release (`REQ-7931`). A source level alone does not restrict
  platform APIs.
- **JDK module descriptors.**
  `vlie_library_index::jdk_module_descriptors_for_file` selects each
  file's JDK module descriptors from its compilation's `PlatformArchive`
  first, then `--release` `ct.sym` (at Java 9+; empty below Java 9),
  then the workspace default JDK entry. The selection reads pool entries
  only: a `--release` view is a `ct.sym` the pool holds (the bootstrap
  adds one at each release a compilation names), preferring the entry at
  that release beside the compilation's runtime image, else any pool
  `ct.sym` whose descriptors at the release are non-empty, else the
  runtime image or workspace default; no query probes the file system
  for a `ct.sym` the pool doesn't hold. The selected archive's `JarId`
  therefore carries the hash of that archive's own `ClasspathInput` pool
  entry, so replacing a runtime image or a `ct.sym` in place, each
  recorded with a new hash, re-reads its descriptors. The descriptor
  fingerprint uses `JDK_MODULES_SCHEMA_VERSION = 7`; the process memo
  retains 64 lists. The list is admitted only when its opened image or
  signature archive matches the scanned digest and every selected
  descriptor is readable. A descriptor must declare the valid Java
  module name of its directory. Overlapping signature groups for one
  release and module are ambiguous. A partially decoded list excludes
  ambiguous and invalid modules, retains healthy siblings and stays
  transient. `jdk_module_descriptors_for_release` shares the archive
  query with the file reader and uses the workspace platform for callers
  without a file. The selection feeds `vlie-declaration-index`'s
  `jdk_module_import_packages` and `is_internal_proprietary` queries as
  well as `vlie-analysis`'s per-compilation module graph (`SPC-0630`).
- **Classpath-first supertype resolution.** Bytecode supertypes resolve
  against the classpath before falling back to workspace source so a
  compiled library does not collide with newer sources in the same tree.
- **Zero-config JDK detection (`REQ-8623`).**
  `vlie_binary_archives::jdk::detect_jdk` checks `$JAVA_HOME`, then
  macOS `/usr/libexec/java_home`, then the standard install directories,
  and last the `java` launcher on `PATH`. The directories are
  `/Library/Java/JavaVirtualMachines` on macOS, `/usr/lib/jvm` and
  `/usr/java` on Linux, and on Windows the `Java`, `Eclipse Adoptium`,
  `Microsoft`, `Zulu`, `Amazon Corretto`, `BellSoft`, and `Semeru`
  directories under `%ProgramFiles%`, `%ProgramW6432%`, and
  `%ProgramFiles(x86)%`. The system roots and bundle layouts live in
  `vlie-core::jdk` and are shared with Gradle sync. A directory of JDKs
  gives its newest, sorted by the version numbers in each name. The
  `PATH` step takes the first `java` or `java.exe` file, resolves its
  links, and uses the parent of its `bin` directory as the home, so a
  package manager's shim reaches the JDK it points to. No step starts a
  JVM or runs `java -version` (a build's own JDK is found separately by
  the sync, `SPC-0160`).

`vlie doctor` reports the default analysis platform candidate from
`JAVA_HOME`, standard installation directories, or `PATH`. It reads only
the filesystem. On macOS it leaves the system-selected default
unconfirmed when discovery proceeds past `JAVA_HOME`.

### Archive reading and class directories

- **ZIP archive repair.** `vlie_binary_archives::jar::open_archive`
  opens JARs using `zip::ZipArchive`. If `zip` rejects an archive due to
  stale CRC checksums in Info-ZIP Unicode Path (`0x7075`) or Unicode
  Comment (`0x6375`) extra fields (which `java.util.zip` ignores), Vlie
  copies the archive into memory, retags those extra-field header IDs to
  an unassigned tag, and re-opens it.
- **Class directories (`REQ-3107`, `REQ-3108`, `REQ-3109`).** Any
  classpath entry that is a directory on disk is supported alongside
  JARs. `JarEntry` intentionally omits an `Archive`/`Directory`
  discriminant to match the JVM's own classpath rule and the
  `is_jimage_path` idiom without changing `JarEntry` serialization or
  its producers, keeping the LMDB stub cache, single-flight memo, and
  `lookup_class_stub` unchanged because they key on the entry hash. A
  directory snapshot walks the tree without following symlinks and holds
  its sorted tree digest and each class and direct
  `META-INF/services/<service>` file's content hash. Its paths supply
  the directory index (`a/b/C.class` maps to `a.b.C`) as well as the
  identity used to admit it. A class read opens
  `jar_path.join(class_path)` directly and populates the shared cache
  only when its bytes match the verified snapshot. A generated class
  carries its own digest, so matching its bytes needs no tree walk. A
  replacement snapshot can reject more matching probes without a second
  walk. A changed probe or an index request checks the tree again. The
  replacement cannot populate the requested cache entry.
  `entry_fingerprint` reads metadata once for the entry's kind and
  fingerprint. The module and service readers skip runtime images and
  memoize verified archive answers by fingerprint and digest. The module
  fingerprint also accounts for the selected release. Elsewhere an entry
  is first opened as what it is named (class bytes, class index, module
  readers, service providers): a `modules` path as a runtime image, a
  `ct.sym` path read at a release as a signature archive, and any other
  as an archive or file. Only an open that fails asks `Path::is_dir` and
  reads a class directory, so a directory named `modules` or `ct.sym` is
  read as a directory, and support for directories adds no `stat` to a
  JAR entry. A class directory without a root `module-info.class` is no
  module.
- **Class directory JPMS rule
  (`crates/frontend/vlie-binary-archives/src/automatic_module.rs`):** A
  class directory is a JPMS module only when it contains a root
  `module-info.class` (exploded module, with no automatic module name).
  The descriptor is read through an authorized handle with the same
  entry size limit as an archive descriptor.
- **Fingerprint freshness:** Fingerprints are content identities
  computed before class metadata is read. Class directory snapshots hash
  the tree once per retained content identity; each class read verifies
  its own bytes. File identities are verified from the open handle and
  can be reused only under the settled status-change stamp rule below.
- The directory digest includes each class and service descriptor's
  contents. An arrival, removal or same-size replacement changes the
  classpath key even if modification times match. Service descriptor
  names denote providers and do not enter the class index. Retained
  bootstrap freshness checks use the same content identity.

### Persistent LMDB cache

Stub, archive index, symbol index, class reference, Kotlin
class-presence, and JDK module descriptor misses acquire a mandatory
`PublisherLease` from the open library store when decoding begins and
attempt to enqueue writes with that lease on the same bounded background
queue (SPC-0170). A write for an archive also carries the archive's
location identity. When no tracked lease can be acquired, queueing is
skipped. The writer groups batches by open store instance. Inside each
commit transaction, it rejects any archive write where
`archive_retired(hash)` is true or `archive:<location>` is already
registered to different content. This prevents both delayed publishers
and stale `JarId` snapshots from resurrecting retired content even after
a retirement marker has been pruned, while keeping unregistered
standalone archives cacheable. The transaction also prunes eligible
retirement markers from earlier retirements, and the writer drops its
publisher leases when the transaction finishes or fails.

`vlie_workspace::scan_classpath` opens the shared library store via
`vlie_library_index::open_stub_cache`, carries the resulting
`LibraryCacheLease` in `ClasspathScan`, and `apply_classpath` attaches
it to `VlieDatabase` (cloned onto Salsa snapshots and copied across
`rebuild_into`). Query-time lookups in `disk_cache` and `symbol_cache`
acquire a short-lived `ReaderLease` for each read. Dropping a database
and its snapshots releases the session lease so idle library
environments retire once no session, prefetch worker, reader, or
publisher lease remains (`SPC-0175`).

The on-disk cache uses `vlie-store` (LMDB via `heed`) located at
`default_cache_dir(None)`: `$XDG_CACHE_HOME/vlie/stubs` when
`XDG_CACHE_HOME` is set, else `~/.cache/vlie/stubs` (under
`<cache_dir>/format-<STORE_FORMAT_VERSION>`):

| Table              | Key                                                                                                                                                 | Value encoding                                                          | Current version                                                                                |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| `Table::Stubs`     | 16-byte archive hash + entry `class_path` bytes                                                                                                     | rkyv-encoded `ClassStub`                                                | `CACHE_FORMAT_VERSION = 96` (`disk_cache.rs`)                                                  |
| `Table::DeclIndex` | 16-byte archive hash, optional 2-byte release, `INDEX_SCHEMA_VERSION` and `CACHE_FORMAT_VERSION`                                                    | rkyv-encoded `JarClassIndex`                                            | `DECL_INDEX_FORMAT_VERSION = 59` (`disk_cache.rs`); `INDEX_SCHEMA_VERSION = 32` (`queries.rs`) |
| `Table::DeclIndex` | 16-byte archive hash, a symbol marker, `LIBRARY_SYMBOL_SCHEMA_VERSION`, `INDEX_SCHEMA_VERSION`, `CACHE_FORMAT_VERSION`, release and source set      | rkyv-encoded `LibrarySymbolIndex`                                       | `LIBRARY_SYMBOL_SCHEMA_VERSION = 5` (`symbol_cache.rs`)                                        |
| `Table::DeclIndex` | 16-byte archive hash, a reference marker, `CLASS_REFERENCES_SCHEMA_VERSION`, `INDEX_SCHEMA_VERSION`, `CACHE_FORMAT_VERSION`, release and source set | rkyv-encoded `ClassReferences`                                          | `CLASS_REFERENCES_SCHEMA_VERSION = 1` (`symbol_cache.rs`)                                      |
| `Table::DeclIndex` | 16-byte archive hash, marker `kotlin\0\0`, presence schema 2, index schema, stub format, release, source set                                        | rkyv-encoded `bool`: whether a class of the archive has Kotlin metadata | `DECL_INDEX_FORMAT_VERSION = 59` (`disk_cache.rs`)                                             |

- The wire snapshot in `library_disk_cache_contract.rs::wire_snapshot`
  pairs the storage versions with the `xxh3_64` hash of a representative
  archived class stub and archive index (`REQ-3526`). Both failure
  variants of `UnreadableClass` retain their kind and reason through
  storage in `Table::Stubs`.

- **Atomic writes and concurrency (`REQ-3112`, `REQ-3516`,
  `REQ-7380`).** Each stub or index write commits in a single LMDB write
  transaction, serializing concurrent threads and `vlie` processes
  without corrupt partial entries and satisfying temp-file uniqueness
  (`REQ-3516`) structurally through LMDB transactions.
- **Current cache key implementation.**
  `vlie_sync_dispatch::compute_jar_hash`
  (`vlie_core::ContentHash::of_classpath_entry_cached`) hashes a ZIP
  archive's central directory, which holds each entry's name, size, and
  CRC-32, with `xxh3_128` into `[u8; 16]`. A file with no
  end-of-central-directory record, a runtime image, or a ZIP64 archive
  (recognized by its locator even when the legacy fields fit) hashes as
  a whole file, and a class directory hashes each `.class` and direct
  service descriptor's relative path and content hash in sorted order.
  On Unix, the shared file hash registry may reuse a settled open-file
  stamp of size, modification time, device, inode, and status-change
  time, taken from the opened file before hashing. The whole-file hash
  uses that same opened file. A file changed within the preceding second
  is hashed again until its change time settles. Other platforms hash
  each entry on verification. The content identity keeps the same key on
  a rewrite of the same entries and changes when entry bytes change.
  Request-derived workspace archive fingerprints use
  `ContentHash::of_authorized_classpath_entry_cached`, which reads
  through authorized file and directory handles and shares the hash
  registry. Both readers use the same class-directory walk: a failure to
  list a directory or to open or hash a listed file is returned, so part
  of a tree never has a content identity. `load_class_stub_through`
  passes `path_str` (the entry path inside the archive, such as
  `java/lang/String.class` or `META-INF/versions/17/Foo.class`) as the
  second half of the stub key. ZIP and jimage readers verify the
  identity of the open file, which also supplies index names, manifest,
  Kotlin fragments, service lists, and descriptors. ZIP entry reads
  check the central-directory CRC. Directory parsing checks a settled
  open-file stamp or verifies the directory and footer in blocks from
  the identity stream. Jimage reads check the settled open-file stamp or
  block hashes from the same streamed whole-file digest (`SPC-0730`). A
  stale session can reuse an observed image with the same path stamp.
  Bytes under a different identity can be decoded for the caller but
  cannot populate the shared decoded-stub memo or writer. Indexes of
  replacement content stay transient. They have no persistent symbol
  key, their callable presence is conservative, and their references are
  open (may name any class). A failed read alone adds no references. An
  incomplete read cannot populate the persistent reference cache. A
  Kotlin class-presence fact is keyed by the index's release and source
  set as well as content and schema versions; a negative result at one
  release cannot exclude facades at another.
- **Maintenance helpers.** `disk_cache::invalidate_stale_cache` prunes
  obsolete archive stubs and indexes while preserving cached JDK module
  descriptors (`jdk_modules:*`) in `Table::DeclIndex`.
  `library_cache_status`, `clear_library_cache`, and
  `compact_library_cache` delegate explicit maintenance of the shared
  library environment to `vlie-store` (SPC-0175).
- A classpath scan updates the archive registry so writes for retired
  archive content are ignored.

### Class-file facts and corruption checks

`parse_class_from_bytes`
(`crates/frontend/vlie-class-file/src/class_parser.rs`) decodes the
bytecode facts required for Java and Kotlin semantic checking (detailed
in `SPC-0730`):

- Reads generic `Signature` attributes, including enclosing-class type
  arguments on parameterized inner classes (`REQ-9770`).
- Filters out synthetic, bridge, and `<clinit>` members and reads
  nested-class visibility, `static`, `is_inner`, and `is_anonymous`
  flags from `InnerClasses` (`REQ-9771`).
- Keeps `MethodParameters` names for non-synthetic, non-mandated
  parameters, `Exceptions`, `Record` components, `PermittedSubclasses`,
  `ConstantValue`, `Deprecated` / `@Deprecated(forRemoval)`,
  `AnnotationDefault` presence, `@Target`, `@Retention`, `@SafeVarargs`,
  `@Documented`, `@jdk.internal.javac.Restricted`,
  `@jdk.internal.RequiresIdentity`, `@jdk.internal.ValueBased`, `ct.sym`
  profile annotations, and class-file major/minor versions (`REQ-9772`),
  without reading `NestHost` or `NestMembers`, and reading a `Code`
  attribute only for the `LocalVariableTable` that names a method's
  parameters (`REQ-8705`). Kotlin `@Metadata` enrichment runs afterward.
- **Version-agnostic stub caching and use-time rejection
  (`REQ-6040, REQ-6042`).** `parse_class_from_bytes` records
  `read_notes.major` and `read_notes.minor` without making a version
  verdict so `Table::Stubs` stores a single stub per class file
  regardless of which compiling JDK reads it. At use time,
  `ClassStub::rejected_at` compares `read_notes.major` and
  `read_notes.minor` against `TargetVersions::java_compiler` (`N`,
  `REQ-6040`): `major == 0` (`ct.sym` synthetic stubs, whose host
  headers `read_stub` zeroes) skips version rejection; versions from
  `(45, 3)` through major `N + 44` are accepted; major `N + 45` is
  accepted with `J33048` only when `minor != 0xFFFF` (not preview); and
  versions `< (45, 3)`, `> N + 45`, or `(N + 45, 0xFFFF)` are rejected.
  Parseable class files also carry semantic read notes
  (`bad_constant_value`, `method_in_old_interface`, `invalid_utf8`) in
  `ClassStub::read_notes` / `unreadable`.
- **Corrupt class-file detection (`REQ-7910`).**
  `vlie_def::classpath_class_unloadable` reuses the Salsa-memoized,
  disk-cached `lookup_class_stub` rather than running a fresh
  read-and-parse probe per import (which doubles corpus analysis time).
  Unparseable or truncated class files return a minimal named stub with
  `UnreadableClass::ParseFailed`, which `classpath_class_unloadable`
  detects. Declaration readers and symbol indexes consume no decoded
  facts from that stub. An unreadable entry or one containing a
  different class returns `None`. Sibling classes in the archive
  continue resolving. Because corruption detection inherits the stub
  disk cache, a stale cached stub entry can mask a class that became
  corrupt until the cache is invalidated or cleared.

### Prefetching

`vlie_library_index::Prefetch` and `prefetch_archives`
(`crates/frontend/vlie-library-index/src/prefetch.rs`) warm per-archive
indexes in classpath order without holding a Salsa database handle, a
snapshot, or any syntax node; workers receive owned `JarEntry` values:

- **Priority is flat classpath order.** `scan_classpath` lists the JDK
  platform archives (`ct.sym` view, jimage, or `rt.jar`, with boot
  companions) first, the Kotlin stdlib next and the project dependencies
  after them in a stable order. The prefetch keeps that order. It does
  not map the imports of the item-tree pass to archives, because naming
  the archive that holds a package requires the archive indexes the
  prefetch is building, and stub decode is 0–1% of large-project
  analysis time. Demand lookups already build any archive the prefetch
  has not reached.
- **Bounded prefetch.** Workers claim owned entries from a shared queue
  and call `warm_archive_index`. Their count is capped at
  `min(4, analysis_jobs).min(archives.len).max(1)` (`REQ-3121`). A
  session with a shared analysis scheduler takes available background
  permits without waiting, using its fixed analysis workers
  (`SPC-0755`). A standalone CLI check uses a dedicated I/O pool
  (`vlie-prefetch-{i}`). A worker exits when the queue is empty, and
  unavailable workers are skipped, since the demand path still works.
- **Same memo as demand.** `warm_archive_index` populates the same
  single-flight `OnceLock` slot as `jar_class_index`, keyed by content
  hash and release. An unhashed entry bypasses the memo. Analysis
  threads share an in-flight build: unreached archives build on demand,
  in-flight archives are awaited, a release-specific view keeps its own
  slot, and results, diagnostics and classpath precedence are identical
  whether the prefetch is absent, joined, concurrent or canceled
  (`REQ-3120`).
- **Cancellation.** `Prefetch::cancel` empties the queue. It is
  idempotent and non-blocking, and dropping the handle cancels it
  without waiting. An archive a worker has claimed finishes, so the memo
  never holds a partial index and completed entries stay usable. The
  default prefetch pool holds a `LibraryCacheLease` only while
  background workers are active and drops it outside its state lock when
  the last worker exits or an idle pool is canceled. `Prefetch::join`
  waits for admitted workers to finish. A scheduler worker may claim its
  own queued prefetch permits and drain the queue directly. The joiner
  keeps its stop flag on the background lane, checks it between archives
  and runs no unrelated pool jobs. A runtime-context caller polls
  completions without a blocking oneshot receive. A stopped finite call
  abandons its queue, leaving claimed archives to finish. The demand
  path builds archives left unclaimed when admission is unavailable.
- **Replacement.** `Prefetch::replace` swaps the queue without waiting.
  Live workers take the new list over after the archive in hand, and
  only missing ones are admitted, so no more than `min(4, jobs)`
  prefetch workers are alive across a reload. A vacated seat still
  counts against admission until its worker handle finishes; an
  unavailable seat leaves its work to demand. When the job count
  shrinks, the surplus workers exit before the new list is claimed.
- **Wiring.** Stub decode accounts for 0–1% of large-project analysis
  time, so the prefetch serves thundering-herd avoidance under
  concurrency and clean warm-up and phase attribution rather than raw
  speedup. `vlie check` (`crates/app/vlied-check/src/load.rs`,
  `crates/app/vlied-check/src/check.rs`) starts it during workspace load
  and, after resolving the analyzed file set (`only`, working set and
  severity-gated unbuilt-file exclusion), decides whether to join it
  (`PrefetchPolicy::decide`, `REQ-8884`). It joins only when the check
  is not a single-file `--file` check, the classpath has bytes on disk,
  and the analyzed source bytes times 8 (`PREFETCH_ARCHIVE_WEIGHT`)
  reach the on-disk bytes of every classpath archive. Otherwise the
  check holds the prefetch while analysis runs beside it and cancels it
  once analysis returns. The predicate compares bytes, not archive
  count, because decode cost per archive spans 380x. A joined wait is
  the `prefetch` phase, outside the analysis time, and
  `CheckTimings::classpath_prefetch_joined` is `true` only when the
  check waited. Prefetch workers skip decode accounting. Serial
  `file_analysis` subtracts only the analysis-side time recorded by
  `stub_decode_elapsed`, including a wait for an archive a worker is
  still building. `vlie check --watch`
  (`crates/app/vlied-watch/src/watch/session.rs`) and `Session::open`
  join nothing and hold the running prefetch for the session. The
  language server (`crates/app/vlie-lsp-session/src/server/indexing.rs`)
  starts it after `apply_classpath` installs a classpath, sized by the
  analysis job count, and holds the pool in `ServerState`. The next
  installed classpath replaces its queue, a reload
  (`supersede_indexing`) and the `shutdown` request cancel it, and the
  session's end drops it with the state. After `shutdown`, a classpath
  that is still being indexed is installed without warming. The event
  loop only swaps the queue and spawns threads.

### Bounded LRU and asynchronous stub persistence

`lookup_class_stub` is declared
`#[salsa::tracked(lru = 2048, returns(clone))]`, and
`vlie_library_index::set_memo_capacity` resizes the cap through
`MemoBudget::capacity(2048, 64)` to `max(2048, 64 * workers) * scale`
(`SPC-0120`); evicted stubs reload from the persistent LMDB cache. Stub
and JDK module descriptor disk writes are queued to the background
`vlie-stub-cache` writer thread
(`crates/frontend/vlie-library-index/src/cache_writer.rs`, `SPC-0170`)
rather than executing synchronously inside the tracked query
(`REQ-3114`). Only `lookup_class_stub` attempts to queue stubs. A full
queue refuses the write and leaves the memo's stub eligible for a later
enqueue. `jar_symbol_index` skips the classes no source can name, takes
built-in metadata stubs from the class index, and takes every other stub
from the memo or the disk cache before it parses a class. It queues its
index and none of the stubs it parses; a later lookup queues the stub of
the class it requests.

## Failure paths

- **Unwound index build (`REQ-3117`).** If a panic or a Salsa
  cancellation unwinds out of an archive index build, the
  `cached_jar_class_index` memo stays usable, because its `parking_lot`
  lock never poisons and is not held across the build, and the archive's
  slot stays empty, so the next caller builds the index again and every
  later caller shares that build.
- **Archive replacement.** A scan supplies each entry’s identity. On a
  miss, the index builder verifies the identity of the open archive or
  directory snapshot that supplied the index. A mismatch prevents
  publication under the scan’s digest. A new scan picks up the
  replacement.
- **Tests.** Hermetic `java-fixtures.jar` and `kotlin-fixtures.jar`
  tests run unconditionally in
  `tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs`
  and unit tests in `crates/frontend/vlie-library-index/src/queries.rs`
  and
  `tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs`,
  `tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs`,
  and
  `crates/frontend/vlie-declaration-visibility/src/archive_views.rs`.
  Tests of `kotlin-stdlib`, `kotlinx-coroutines-core-jvm`,
  `kotlinx-serialization-core-jvm`, and the JDK jimage skip locally when
  their external artifacts are absent and fail under `CI`, which
  provisions each at a pinned version and hash
  (`KOTLINX_COROUTINES_JAR`, `KOTLINX_SERIALIZATION_JAR`,
  `KOTLIN_STDLIB`).
  `the_stub_queries_write_no_disk_cache_inside_a_query` holds the
  store's writer while `jar_class_index` and `lookup_class_stub` run and
  shows neither waits for it nor writes the cache, and
  `untouched_class_entries_are_never_parsed` counts every class-file
  parse by content, so it shows that an archive index and the prefetch
  parse no `.class` file and that a lookup parses exactly one.
