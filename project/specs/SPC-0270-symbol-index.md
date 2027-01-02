---
id: SPC-0270
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-0734,
    REQ-1315,
    REQ-1316,
    REQ-1317,
    REQ-1318,
    REQ-1319,
    REQ-1320,
    REQ-1322,
    REQ-1323,
    REQ-7432,
    REQ-7434,
    REQ-8356,
    REQ-8357,
    REQ-8600,
    REQ-8601,
    REQ-9920,
    REQ-1344,
  ]
---

# Symbol and text indexes

## Status

| Field          | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | Implemented                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| Owning modules | `crates/ide/vlie-ide-symbol-queries/src/{callables,scope,symbol,usages}.rs`, `crates/ide/vlie-ide-invalidation/src/{declarations,portable,dependencies,dependents}.rs`, `crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs`, `crates/ide/vlie-ide-text-search/src/text_search.rs`, `crates/frontend/vlie-source-index/src/{subtype_edges,word_filter,declaration_tokens}.rs`, `crates/frontend/vlie-library-index/src/{library_symbols,library_callables,symbol_cache,disk_cache,cache_writer}.rs`, `crates/frontend/vlie-metadata-kotlin/src/kotlin_names.rs`, `crates/frontend/vlie-item-tree/src/{persist,module_units}.rs`, `crates/frontend/vlie-declaration-index/src/source_callables.rs`, `crates/base/vlie-store/src/lib.rs`, `crates/app/vlie-lsp/src/{navigation,text_search}.rs` |

Workspace declaration indexing (per-module FSTs behind
`workspace/symbol`), per-file persistence in `vlie-store`, declaration
fingerprinting, the Bloom-filter word index, trigram regex text search,
and unified `SymbolId` identity are implemented in the symbol-query,
invalidation, symbol-search and text-search crates. The service accepts
a `SearchScope` for both searches. `Workspace` includes all workspace
files, `SourceRoot(PathBuf)` restricts them to a directory, and
`WorkspaceAndDeps` adds the types and members of every classpath archive
for symbols and attached sources for text.

## Scope

LSP 3.18 wire definitions:
[textDocument/documentSymbol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentSymbol),
[workspace/symbol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_symbol),
[workspaceSymbol/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_symbolResolve).

This specification owns Vlie's in-memory and persisted workspace
indexes: the FST declaration index behind `workspace/symbol`, the index
of top-level Kotlin declarations by name and by extension receiver, the
subtype edges and declaration fingerprints that validate persisted usage
lists, the per-file Bloom word filter that narrows reference search, the
trigram index behind workspace regex text search, the search for the
files a changed declaration reaches, and the cross-request `SymbolId`
identity. There is no separate `vlie-index` crate; the index queries
live in the symbol-query, invalidation, symbol-search and text-search
crates, except the module partition and the workspace's Kotlin tables,
which name resolution reads in `vlie-declaration-index`, and persist
through `vlie_def::persist` into `vlie-store` (`SPC-0175`). Reference
verification and usage-index consumers live in `SPC-0290`, completion
ranking in `SPC-0300`, and classpath archive stub and class index
caching (`JarClassIndex`) in `vlie-library-index`. Each classpath
archive's declaration FST (`LibrarySymbolIndex`) is built, persisted and
read in `vlie-library-index` and searched by `workspace_symbols`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Public API surface

```rust
// crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs
#[salsa::tracked(returns(clone))]
pub fn file_symbols(db: &dyn Db, file: SourceFile) -> Arc<FileSymbols>;

#[salsa::tracked(returns(clone))]
pub fn unit_index<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> Arc<UnitIndex>;

pub fn workspace_symbols(db: &VlieDatabase, query: &str, scope: &SearchScope) -> Vec<FoundSymbol>;
pub fn all_symbol_matches(db: &VlieDatabase, query: &str, scope: &SearchScope, kind: Option<SymbolKind>) -> Vec<FoundSymbol>;

// crates/frontend/vlie-library-index/src/queries.rs
#[salsa::tracked(returns(clone))]
pub fn jar_symbol_index<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Arc<LibrarySymbolIndex>;

pub fn jar_callable_index<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Option<Arc<LibrarySymbolIndex>>;

pub fn index_builds() -> IndexBuilds;

// crates/frontend/vlie-library-index/src/library_callables.rs
impl LibraryCallables {
 pub fn named(&self, name: &str) -> impl Iterator<Item = LibraryCallable<'_>>;
 pub fn without_receiver<F: Fn(&str) -> bool>(
 &self,
 keep: F,
 ) -> impl Iterator<Item = LibraryCallable<'_>>;
 pub fn extensions_on(
 &self,
 receiver: &str,
 name: Option<&str>,
 ) -> impl Iterator<Item = LibraryCallable<'_>>;
}

// crates/frontend/vlie-item-tree/src/module_units.rs
#[salsa::tracked(returns(ref))]
pub fn symbol_units<'db>(db: &'db dyn Db) -> Box<[SymbolUnit<'db>]>;

#[salsa::tracked(returns(clone))]
pub fn unit_files<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> Arc<[FileId]>;

// crates/frontend/vlie-declaration-index/src/source_callables.rs
pub fn source_callables_named<'db>(db: &'db dyn Db, name: &str) -> Vec<SourceCallable<'db>>;

pub fn source_callables_without_receiver<'db>(
 db: &'db dyn Db,
 keep: &dyn Fn(&str) -> bool,
) -> Vec<(&'db str, SourceCallable<'db>)>;

pub fn source_extensions_on<'db>(
 db: &'db dyn Db,
 receiver: &str,
 name: Option<&str>,
) -> Vec<(&'db str, SourceTopLevel<'db>)>;

// crates/analysis/vlie-analysis-symbols/src/callables.rs
pub enum CallableLookup<'a, 'db> {
 Name(&'a str),
 Receiver(Type<'db>),
 Extension { receiver: Type<'db>, name: &'a str },
}

pub fn kotlin_callables<'db>(
 db: &'db dyn Db,
 file: SourceFile,
 lookup: CallableLookup<'_, 'db>,
) -> Vec<KotlinCallable<'db>>;

// crates/ide/vlie-ide-invalidation/src/declarations.rs
#[salsa::tracked(returns(clone))]
pub fn file_declaration_hash(db: &dyn Db, file: SourceFile) -> DeclarationHash;

#[salsa::tracked(lru = 128, returns(clone))]
pub(crate) fn declaration_hashes(db: &dyn Db, file: SourceFile) -> HashedDeclarations;

#[salsa::tracked(returns(clone))]
pub fn workspace_declaration_fingerprint(db: &dyn Db) -> u64;

// crates/ide/vlie-ide-invalidation/src/dependents.rs
pub struct ChangedFile {
 pub path: SmolStr,
 pub before: Option<Arc<str>>,
 pub after: Option<Arc<str>>,
}

pub struct Dependents {
 pub files: Vec<FileId>,
 pub whole_workspace_reason: Option<WholeWorkspaceReason>,
}

pub fn dependent_files(db: &dyn Db, changes: &[ChangedFile]) -> Dependents;

// crates/frontend/vlie-source-index/src/word_filter.rs
#[salsa::tracked(returns(clone))]
pub fn file_word_filter(db: &dyn Db, file: SourceFile) -> Arc<WordFilter>;
pub fn may_spell(db: &dyn Db, file: SourceFile, names: &[SmolStr]) -> bool;

impl WordFilter {
 pub fn may_contain(&self, word: &str) -> bool;
}

// crates/ide/vlie-ide-text-search/src/text_search.rs
#[salsa::tracked(returns(clone))]
pub fn file_trigrams(db: &dyn Db, file: SourceFile) -> Arc<TrigramSet>;

pub fn text_search(
 db: &dyn Db,
 pattern: &str,
 limit: usize,
 scope: &SearchScope,
 reader: &dyn LibrarySourceReader,
) -> Result<TextSearch, TextSearchError>;

// crates/ide/vlie-ide-symbol-queries/src/symbol.rs
pub struct SymbolId {
 pub key: SmolStr,
 pub archive: Option<SmolStr>,
}
```

### Declaration index (`workspace/symbol`)

- **Per-file outline extraction (`file_symbols`)**: Flattens
  `document_symbols` (built from `ItemTree` mapped back to CST ranges),
  omitting `SymbolKind::Constructor` because its enclosing class already
  names it. A declaration is selected by its own name, a module by its
  whole dotted name, an unnamed companion by its `object`, and a Kotlin
  constructor by its `constructor` or else by its class's name. A
  declaration whose name isn't written is not listed, and the ones
  inside it take its place. Each `FileSymbol` stores `name`, dotted
  `container` (package plus enclosing declarations), `kind`, `file`,
  full `range`, `selection_range`, and `deprecated`.
- **Module sharding (`SymbolUnit`, `unit_index`)**: `symbol_units`
  partitions workspace files by `ModuleAssignments` (with unassigned
  files grouped into one unit with an empty module name). This satisfies
  `REQ-8601`'s source-root sharding requirement at module granularity
  via `SymbolUnit`, while library indexes in `vlie-library-index` remain
  completely decoupled per JAR. The shared partition records module
  order and file order once, and indexes module names for constant-time
  expected lookup. Each `unit_index` reads only its own `unit_files`,
  which backdates when its membership stays equal. It sorts symbols by
  `(name.to_lowercase, file, outline ordinal)` and builds an immutable
  in-memory `fst::Map<Vec<u8>>` mapping each lowercased name to a packed
  `(start << 32) | len` run into `symbols: Box<[(FileId, usize)]>`.
  Editing a file rebuilds only its own module's FST (`REQ-8357`,
  `REQ-8601`). The FST itself is never persisted; on warm start it
  builds from stored per-file `OutlineIndex` entries without parsing
  closed files.
- **Types for completion and imports.** The tracked `unit_types` query
  keeps only type declarations in workspace file and outline order for
  each module. It reads a matching archived outline in place or falls
  back to `file_symbols`. `workspace_types` borrows the resulting
  slices. Repeated requests reuse them without opening new LMDB
  transactions. File changes invalidate the affected module through its
  source and persisted inputs.
- **Library declarations (`LibrarySymbolIndex`, `REQ-1322`,
  `REQ-7432`)**: Each classpath archive, at its target release and
  source set, has one `LibrarySymbolIndex` that holds the declarations
  `workspace/symbol` can return from it: every nameable type (anonymous
  and local classes, `package-info`, `module-info` and the JDK's
  internal packages are excluded; decoded metadata identifies Kotlin
  file facades, including custom JVM names) and the public and protected
  members of each class stub, as a method, field, enum constant or
  Kotlin property, each in its own kind. Dollar-bearing binary names use
  the class's own declared member name, decoded lexical owner and that
  owner's member declarations to find their source spelling. Literal
  dollar characters in top-level and member class names remain part of
  the name. An unreadable class or a metadata-only class falls back to
  its binary spelling convention. Completion excludes facades identified
  by the archive metadata map and checks possible remaining candidates
  against the selected class stub. Unambiguous class names need only the
  class index to enter the candidate list. Dollar-bearing names read
  ownership metadata in each archive copy, so compilations can select
  different source spellings for the same binary name. A member whose
  outer is in another archive remains a candidate using its own recorded
  enclosing chain. Import resolution checks that chain in the requesting
  compilation's class view. Synthetic and unnamed member boundaries
  exclude their descendants in both unified and split archives.
  Constructors and private and package-private members are excluded.
  Class-file decoding omits synthetic and bridge members, so legal Java
  `$` characters in remaining member names are preserved. The
  conventional `Kt` spelling is used for unreadable facade candidates.
  Kotlin file facades, multifile parts and the built-ins' synthetic
  facades contribute members only. The members of a facade have the
  facade as their container, a part's members have the facade the part
  names, and the synthetic facade's members have their package. Each
  entry holds `name`, `container` (the package and enclosing classes of
  a type, the owning class of a member, dotted as source spells them)
  and a `LibrarySymbolKind`. Entries sort by lowercased name, and an
  immutable FST maps each lowercased name to the packed
  `(start << 32) | len` run of entries with that name, as the module
  FSTs do. The index also holds the archive's top-level Kotlin
  declarations (`LibraryCallables`, below). All are stored as one rkyv
  value.
- **Library index persistence and reuse**: `jar_symbol_index` reads the
  archive's class index, then a process-wide single-flight memo (the one
  the class index uses), then the shared library store's `decl_index`
  table, and only then builds the index from the archive's class stubs.
  The stored key is the archive's 16-byte content hash, a symbol marker,
  the symbol layout version (`LIBRARY_SYMBOL_SCHEMA_VERSION`),
  `INDEX_SCHEMA_VERSION`, `CACHE_FORMAT_VERSION`, the optional release
  and the optional source set, so an archive whose content changes or a
  build whose layout changes never reads another's entry, and retiring
  an archive deletes its symbol indexes with its stubs and class
  indexes. The build opens the archive once for every class whose stub
  the stub cache misses and checks for cancellation between classes. It
  stores none of the stubs it parses, so the disk writes of a build grow
  with its index and not with the class files it reads. It queues its
  index on the cache writer thread, which commits the queued indexes in
  one transaction, so no query writes the store. An archive read without
  a nameable class is stored as an empty index, as is its class index.
  An archive that changed after the scan hashed it, or a class that
  could not be read, keeps the index out of the store and the memo. A
  stored index is served only after its FST verifies, every run it names
  lies inside its entries, and the table of Kotlin declarations is
  intact: every position names one of its rows, its receivers and
  declarations are in search order, and its extension rows list each
  extension once; one that fails is a miss and is built again.
  `vlie_library_index::index_builds` counts the class indexes and symbol
  indexes a process built from archives, and a process that starts on an
  unchanged classpath over a warm library cache builds none of either.
- **Searching the libraries**: For `SearchScope::WorkspaceAndDeps`,
  `ranked_symbols` runs the subsequence automaton over each classpath
  archive's FST beside the module FSTs, in classpath order. An entry
  several archives hold is one candidate. `SearchScope::Workspace` and
  `SearchScope::SourceRoot` read no archive. A `FoundSymbol::Library`
  carries the name, the qualified name (`p.Outer.Inner` for a type,
  `p.Outer.method` for a member), the container and the `SymbolKind`;
  types and members compete in one ranking under one bound.
- **Rationale and trade-offs**: Per-module FSTs are chosen over
  per-document hash sets (exact lookup only; prefix and fuzzy matching
  degrade to linear scan), mutable B-tree disk indexes (range scans lack
  fuzzy matching and clash with Salsa's immutable per-module outputs),
  persistent hash maps with memory overlays (exact lookup only; require
  a second index for prefix and fuzzy search), and linear name-hashed
  vectors (`workspace/symbol` becomes a linear scan). FSTs support
  exact, prefix, and fuzzy automaton search over immutable per-module
  maps at roughly 3–5x smaller footprint than hash maps and roughly 1–5
  ms per-module rebuild cost. Because an FST cannot be mutated in place,
  editing one file rebuilds its entire owning module's FST whole, and
  all unassigned files share one empty-module unit.
- **Automaton matching (`workspace_symbols`, `REQ-1316`)**: Queries run
  case-insensitively over every `UnitIndex` as two separate sequential
  FST searches per module — `fst::automaton::Subsequence` followed by
  `fst::automaton::Levenshtein` (edit distance 2) when the query has 3
  to 16 Unicode scalar values (`REQ-1316`, `REQ-8600`). Gating the
  distance-2 Levenshtein automaton to `3..=16` scalar values avoids
  matching nearly every symbol within 2 edits on shorter queries and
  avoids inflating DFA size on longer queries. The search deduplicates
  matching runs, preserving whether the Levenshtein automaton found
  them. The byte-oriented subsequence automaton's candidates must match
  Unicode characters when scored, or be a verified typo match. The
  search scores declarations within scope, reporting each physical
  file's declaration once across compilation views. Library declarations
  must match the subsequence and take no typo match. A max-heap holds
  the best 256 matches across all sources, with the worst retained match
  at the root. Only the final results are cloned. `all_symbol_matches`,
  which the command line uses (SPC-0750), ranks the same way with no
  bound and no memo, and filters by kind before ranking.
- **Repeated searches**. After checking availability,
  `workspace_symbols` interns the case-sensitive query and its scope.
  The `ranked_symbols` Salsa query keeps a base of 32 result vectors,
  scaled or flushed by `MemoBudget`. Its dependencies include the
  selected module indexes and, for searches that include dependencies,
  every classpath archive's `jar_symbol_index`. A changed declaration
  invalidates the corresponding answer even when the previous search
  found nothing.
- **Ranking (`score`)**: Deterministic Vlie-owned ranking with no
  external matcher dependency:

| Priority | Match kind                | Score                    | Rule                                                                                                                                                                                      |
| -------- | ------------------------- | ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1        | Exact                     | `1000` (`+1` exact case) | `name.to_lowercase == query.to_lowercase`                                                                                                                                                 |
| 2        | Capital-hump abbreviation | `900`                    | Query starts with uppercase and has >= 2 capitals, each with trailing chars matching consecutive humps from the first (`REQ-1344`; e.g., `AD` ranks `AbstractDeserializer` above `ADMIN`) |
| 3        | Prefix                    | `800` (`+1` exact case)  | Lowercased name starts with lowercased query                                                                                                                                              |
| 4        | Camel-case humps          | `600`                    | Case-insensitive prefix of consecutive humps from the first (humps split on case transitions, digit runs, `_`, and `$`)                                                                   |
| 5        | Substring                 | `500`                    | Lowercased name contains lowercased query                                                                                                                                                 |
| 6        | Subsequence               | `300`                    | Lowercased query is a character subsequence of lowercased name                                                                                                                            |
| 7        | Typo (Levenshtein <= 2)   | `100`                    | Matched only by the distance-2 Levenshtein automaton                                                                                                                                      |

Ties break by shorter byte length, then lexicographic name. Workspace
declarations precede equally ranked library declarations. Workspace ties
use the file's path and the declaration's start, then index position, so
they don't depend on the order in which files were loaded (`REQ-0787`).
Library ties use the container, then the kind.

- **LSP integration (`crates/app/vlie-lsp/src/navigation.rs`,
  `registration.rs`)**:
- `workspace/symbol` registers at `AvailabilityLevel::FullyParsed`
  (`workspaceSymbolProvider`, `SearchScope::Workspace`).
- Returns `WorkspaceSymbol` entries with full `Location` at
  `selection_range`, `SymbolTag::Deprecated` when deprecated, and
  `container_name` when non-empty.
- Streams results via `partialResultToken`
  (`crate::delivery::stream_partial`) when the client supplies one.
- `workspaceSymbol/resolve` is registered as an identity pass-through
  because every symbol already carries its full `Location`.

| LSP request                   | Backing component                                                                                                                                                |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `workspace/symbol`            | Per-module FST (`workspace_symbols`) and custom ranking                                                                                                          |
| `textDocument/signatureHelp`  | Exact callee lookup at `FullyParsed` (`declaring_files`), and at `FullSemantic` inference and, for Kotlin's top-level functions, `kotlin_callables` (`SPC-0310`) |
| `textDocument/documentSymbol` | `ItemTree`-backed outline (`document_symbols`), no FST                                                                                                           |
| `textDocument/definition`     | Name resolution to source or bytecode location (`SPC-0280`)                                                                                                      |
| `textDocument/references`     | Word filter, visibility narrowing, and semantic verification (`SPC-0290`)                                                                                        |
| `textDocument/rename`         | Exhaustive reference search plus validation (`SPC-0360`)                                                                                                         |

### Top-level Kotlin declarations (`kotlin_callables`)

Kotlin's top-level functions, properties and typealiases are indexed by
simple name, and its extensions by receiver class, in two kinds of table
that are never merged. A lookup answers "which package declares
`launch`" and "which extensions take a `List`" without a package to
start from.

- **Archive table (`LibraryCallables`)**: Part of each archive's
  `LibrarySymbolIndex`, so it is built, persisted and shared with it,
  and no workspace edit reaches it. Its entries are sorted by name, and
  each receiver key has the sorted run of its extensions, so a lookup by
  name, by receiver, or by both is a binary search that reads no other
  entry. A stored table is served only when its positions, its order and
  its extension runs are valid. Each entry has the Kotlin name, the
  Kotlin package, the facade class or the part of a multi-file facade
  that declares it, the kind, its index there (among the class's
  members, or among the metadata's typealiases), the receiver key of an
  extension, and whether it is `internal`. Private declarations are left
  out. A facade's unclaimed structural method that remains a candidate
  for an ambiguously reconciled Kotlin function is indexed by its JVM
  name and visibility, with no known extension receiver. The facades are
  the classes the archive's `.kotlin_module` files name and the
  synthetic facades of its metadata-only packages. When the module
  mapping is missing, incomplete or malformed, every class whose
  `@kotlin.Metadata` marks it a facade contributes.
- **Archives that are read (`jar_callable_index`)**: Building a symbol
  index reads every class of the archive, so the query decides first
  whether the archive can hold a facade, and gives `None` where it
  can't. A JDK's runtime image and `ct.sym` never do. An archive with a
  complete module mapping does when the mapping names one, and an
  archive with a metadata-only package does. `@file:JvmName` can give a
  facade any name. With a missing, incomplete or malformed mapping,
  class names alone say nothing about facade presence.
  `jar_may_hold_callables` searches the class files of such an archive
  for the descriptor of `kotlin.Metadata`, stops at the first, and
  parses none. The answer is stored per archive content (`SPC-0740`), so
  a Java archive is searched once. An archive with an unreadable class
  counts as one that can hold a facade, and that answer is not stored.
- **Workspace tables (`unit_top_levels`, `unit_extensions`)**: Each
  module (`SymbolUnit`) has a table of its functions, properties and
  typealiases sorted by name, joined from what each file declares
  (`file_top_levels`), and a table of its extensions by receiver key.
  The second resolves each receiver's type reference, which can expand a
  typealias found through the first, so the two are separate queries. A
  body edit recomputes neither, and a declaration edit rebuilds the name
  table of its own module (`REQ-8357`, `REQ-8601`). An edit that changes
  what a receiver's type name resolves to recomputes the receiver tables
  that read it. `package_units` lists the modules that declare something
  in each package, so `source_package_members` and `package_type_alias`
  (`SPC-0600`) read the same tables and probe only the package's own
  modules. These tables are not persisted. `file_top_levels` reads an
  in-memory shared item tree (`SourceFile::shared`, `SPC-0140`) or a
  matching stored item tree in place (`SPC-0175`), so a warm workspace
  builds the name tables without reparsing. The receiver tables load the
  trees of the files that declare extensions, when an extension lookup
  first asks.
- **Receiver key (`vlie_metadata_kotlin::kotlin_names::receiver_key`)**:
  The receiver type's class as source spells it, dotted, without type
  arguments and nullability: `kotlin.String`,
  `kotlin.collections.Map.Entry`, `kotlin.Function1`,
  `kotlin.coroutines.SuspendFunction0`. A typealias counts as the class
  it expands to. One function gives the key in both kinds of table and
  in every lookup. A JVM class that Kotlin maps has the key of the
  Kotlin type, the read-only one for a collection: `java.lang.String` is
  `kotlin.String`, `java.lang.Integer` is `kotlin.Int`, `java.util.List`
  is `kotlin.collections.List` and `kotlin.jvm.functions.Function1` is
  `kotlin.Function1`. A receiver that is a type parameter has the key
  `kotlin.Any`, whatever its bound, so generic extensions such as `let`
  are in one bucket with those on `Any`. A workspace extension whose
  receiver names no class has no key and is found by name only.
- **Service query (`kotlin_callables`)**: Reads both kinds of table for
  one asking file, by name (`Name`), by receiver type (`Receiver`), by
  both (`Extension`), or by package (`Packages`), which reads each
  module's and each archive's whole table for the functions and
  properties of the packages given. That package lookup excludes
  typealiases from both kinds of table. A lookup by name gives the
  workspace's declarations and then the classpath's, whose archives come
  in the order the file's class view searches them. A receiver lookup
  does the same for one receiver key after another. It gives only
  declarations the file can refer to, and opens only the archives the
  file's class view reads. A workspace declaration must be in a
  compilation the file's compilation sees (`compilation_sees`,
  `SPC-0720`). A private one is found only in its own file, an internal
  one only where `can_read_internal` allows. A library declaration must
  be in the copy of its facade that the file's class view reads, and an
  internal one in a friend archive. A Java file gets nothing, because it
  reads the facade classes. Name completion also needs every name a
  typed prefix matches, which `callables::kotlin_top_levels` reads under
  the same rules: it takes a predicate on the name and walks every entry
  that is no extension, in each workspace table
  (`source_callables_without_receiver`) and each archive's
  (`without_receiver`).
- **Receiver lookup**: The query looks up the keys of the type's class,
  of each supertype, and of `kotlin.Any` last. A Java collection is
  looked up under its mutable Kotlin name and then its key, so an
  `ArrayList` finds the extensions on `MutableList` and `List`. The
  interfaces that only the JVM class of a builtin has come after its
  declared supertypes
  (`vlie_inference_bodies::undeclared_jvm_interfaces`, the rule
  subtyping uses, `SPC-0530`): `IntArray` finds the extensions on
  `java.io.Serializable` and `kotlin.Cloneable`. A type parameter has
  the keys of its bounds, and an erroneous type has none. The match is
  by class: the caller checks type arguments, the bounds of a
  type-parameter receiver, and nullability, as
  `vlie_inference_bodies::extension_overloads` does.
- **Consumers**: Signature help (`SPC-0310`) finds the top-level
  functions and extensions in scope through it, completion (`SPC-0300`)
  the extensions on a receiver (an implicit lambda receiver's among
  them), the functions and properties a bare `::` can refer to, and the
  top-level declarations a plain name can mean, and go-to-definition on
  an import (`SPC-0280`) finds the functions, properties and typealias
  the import names. Alias declarations have a `TypeAliasLoc` identity,
  distinct from the classes their types expand to.

### Declaration fingerprints (`crates/ide/vlie-ide-invalidation/src/declarations.rs`)

- **`file_declaration_hash`**: Walks `diet_cst` for Java, Kotlin, and
  Kotlin scripts and hashes non-trivia tokens with xxHash3, replacing
  method, constructor, and initializer block bodies (`BLOCK` /
  `BLOCK_STUB` / `KT_BLOCK` under `METHOD_DECL`, `CONSTRUCTOR_DECL`,
  `INITIALIZER_BLOCK`, `KT_FUN_DECL`, `KT_INIT_BLOCK`,
  `KT_SECONDARY_CONSTRUCTOR`) with a fixed marker (`\0{}\0`). Kotlin
  expression bodies and property initializers remain hashed, including
  their significant tokens in lossless `EXPRESSION_BODY_STUB` nodes,
  because declaration types can be inferred from them. When an
  expression stub (including a delegate) or accessor `BLOCK_STUB`
  contains a Kotlin function, class, object, or interface keyword,
  `expand_kotlin_declaration_stub` parses just that fragment with the
  full expression or block grammar. The hash walks the fragment in place
  of its flat stub, replacing nested declaration body blocks with the
  same marker and skipping their doc comments. No file-wide full parse
  query is executed. A doc comment outside a skipped block contributes a
  marker when it contains `@deprecated`. Edits within replaced body
  blocks produce an equal hash and backdate in Salsa.
  `declaration_hash_of_text` uses the same diet parse mode for comparing
  saved and editor text.
- **`declaration_hashes`** (`declarations/each.rs`): Hashes each
  declaration the source writes under its simple name, in source order
  and by the same walk and token rule, and ends with one entry named
  `<file>` for the tokens no declaration covers. The list changes
  exactly when `file_declaration_hash` does. A type or type alias has
  the hash of its header alone beside it.
  - A constructor has the name of its class. An initializer block and
    the body of an enum constant or of an object expression have no
    entry and count for the declaration around them. The variables of
    one Java field declaration share its hash.
  - A type's hash covers its members' declarations, because an
    implementor spells the interface and not the abstract method it
    gains.
  - A member's hash covers the header of each type around it: its doc
    tag, annotations, modifiers, kind, name, type parameters and
    supertypes, without the constructor or record parameters and the
    permitted subtypes.
  - A token hashes with each named import that binds the word it spells
    or, in Kotlin, a function it calls by convention. The package, the
    star, static star and module imports, and the file annotations count
    for every declaration. An import that only bodies use therefore
    changes the `<file>` entry alone.
- **`unit_declaration_hash`**: Combines each file's path,
  `file_declaration_hash`, build module, compilation assignment, and
  resolved target language versions per `SymbolUnit`.
- **`environment_fingerprint`**: Joins the compilation definitions and
  their archive releases, the build modules' dependency edges, declared
  names and generated roots, the set of test compilations, Java module
  source-path and patch placements keyed by portable source path and
  compilation view, each classpath archive's portable path, content
  hash, source-set and release view and JDK platform. The observed
  hosted archive bytes contribute a digest of the complete byte buffer,
  including ZIP local headers and entry data. An unreadable host answer
  has its own identity, even when the scanned directory digest stays the
  same. It also joins structural `ActiveExtensions` (including content
  hashes and activation overrides) with the extension configuration
  files.
- **`workspace_declaration_fingerprint`**: Joins every `SymbolUnit`'s
  declaration hash with `environment_fingerprint`.
- **Workspace roots** (`portable.rs`): Each of these fingerprints hashes
  its paths, module names and compiler arguments with every workspace
  root in them replaced by a marker of the root's place, the longest
  root first. `Portable` rewrites the fields of a compilation, a module
  assignment and an extension configuration file before anything formats
  them, so an escaped separator hides no path, and it accepts each
  spelling of a Windows directory (`SPC-0160`). Sibling worktrees with
  equal declarations have equal fingerprints.

### Subtype edges (`crates/frontend/vlie-source-index/src/subtype_edges.rs`)

`SubtypeEdgesIndex` stores one `SubtypeEdges` value per file, computed
from the file's content alone:

- **`types`** lists every named type and type alias the file declares,
  nested ones included, under its stable binary name (`p/Outer$Inner`),
  with the simple names of the direct supertypes it spells. The list is
  empty for a type whose only supertype is implicit. A Kotlin type alias
  has one edge, to the type it names. An anonymous class (a Java class
  body creation, a Kotlin object expression, or an enum constant with a
  body) has no edge, because finding one takes a full parse, which
  background indexing of a closed file does not run (`REQ-1007`). Its
  supertypes are among the `spelled` names, so the closure fingerprint
  covers them. A supertype spelled through a Kotlin import alias with a
  different spelling is listed by both names; a same-name alias
  (`import p.A as A`) is not duplicated.
- **`links`** (`DeclarationLinks`) holds sorted 32-bit name hashes: the
  simple names of the types and type aliases the file declares, nested
  ones included, its Kotlin facade, its Kotlin top-level functions and
  properties, and the names its declarations spell outside bodies. The
  names come from the tokens `file_declaration_hash` hashes, read by the
  same walk of `diet_cst` and its expanded stubs, without the name a
  declaration gives itself, and without an import that no declaration
  uses. A local of a Kotlin stub that needs no expansion keeps its name
  in the list. In Kotlin, an operator token adds the convention
  functions it can call.
- **`spelled`** holds the hashes of every name the whole file spells,
  operator conventions included.
- **`links.implicit`** marks a file that others resolve against without
  spelling a name: `package-info.java`, `module-info.java`, and a file
  of a `java` or `kotlin` package.

`file_type_edges` and `file_links` read the stored value in place, or
compute it from the item tree and declaration tokens without reading a
body. `SPC-0280` describes how subtype requests read the edges.

### Closure fingerprint (`crates/ide/vlie-ide-invalidation/src/dependencies.rs`)

`declaration_graph` has a node for each file's declarations and one for
each declared name, nested type names included. A file leads to each
declared name its declarations spell, and a name leads to each file that
declares it. A Java file leads to type names only. A supertype is a name
the subtype's declaration spells, so the files that lead to a changed
type contain its transitive subtype closure. Names are not resolved, so
the graph can hold an edge resolution does not follow.

- **Implicit files.** Some declarations are reached with no name in a
  source file, so every file depends on them and on all they reach. They
  are the files `links.implicit` marks and each file that declares a
  type something outside the workspace's sources names:
  - a class file of a classpath archive names it
    (`classpath_class_references`, `SPC-0740`), so the overload a
    library call selects can follow from its supertypes although the
    caller spells no parameter type
  - the classpath declares a class of the same binary name
  - a loaded extension's `ExtensionInfo::referenced_names` or a
    configuration file (including imports) names it by its qualified
    name. The host supplies the candidates; Starlark collects them from
    manifest and script text at load time. The graph checks each dotted
    candidate and its qualified prefixes, so `p.Log.of` includes
    `p.Log`.

  A type becomes implicit when a file declares it, so a class a library
  names and nothing declares is covered too. A klib's declarations are
  not read for names, so a classpath that holds one outside the `kotlin`
  package makes every file implicit.

- **Component fingerprints.** `Condensation::of`
  (`dependencies/graph.rs`) finds the strongly connected components in
  one iterative pass of Tarjan's algorithm, so a cyclic hierarchy ends
  the walk and shares one fingerprint. A component's fingerprint joins
  its nodes' hashes with the fingerprints of the components it leads to
  by an order-independent sum, so the pass visits each node and edge a
  fixed number of times and sorts nothing. A file's hash covers its
  path, declaration hash, build module, compilation and language
  versions. Reparenting or deleting a type therefore changes the
  fingerprint of every file that reached it before and of every file
  that reaches it after.
- **`closure_fingerprint(file)`** joins the fingerprints of the names
  the file spells with the one fingerprint of all implicit files, the
  file's own hash and `environment_fingerprint`. It makes one lookup for
  each distinct name and walks no closure. A name that no file declares
  adds nothing, and declaring it changes the fingerprint.
- **`Stamp`** says which fingerprint keeps a `FileUsages` list fresh.
  `Stamp::Closure` holds `closure_fingerprint`. `Stamp::Workspace` holds
  `workspace_declaration_fingerprint` and is used when
  `has_untracked_dependency` holds: a Java static import names a
  workspace type, an alias dependency is outside the graph, or inference
  met a workspace type or supertype, type arguments included, that the
  graph does not lead to within `REACH_LIMIT` (16,384) edges. The
  bounded traversal completes as soon as it reaches the last required
  target, even if other edges remain. Each referenced source type alias
  records its declaring file and resolves its expanded target type
  through the declaring file's import map rather than the using file's
  imports, so an edit to the true expanded class invalidates the using
  file even when the using file shadows or omits that name.

A declaration change builds the graph again. A stored `FileUsages` list
remains usable while the fingerprint named by its stamp holds. Reference
search also uses an in-process per-file index of owned usage keys and
ranges, which depends on the workspace declaration fingerprint and the
file's own text (`SPC-0290`).

### Word filter (`crates/frontend/vlie-source-index/src/word_filter.rs`)

- **`file_word_filter`**: Checks the in-memory daemon interner slot
  `SourceFile::shared` (`SPC-0140`) and the workspace LMDB store before
  building a per-file Bloom filter (`WordFilter`) from identifier-like
  tokens produced directly by the Java or Kotlin lexer on a cache miss
  (starting with an alphabetic character, `_`, or `$`, trimming
  backticks so Kotlin soft keywords and backticked identifiers are
  included). `may_spell` likewise checks `SourceFile::shared` before
  probing LMDB. Transform file selection uses `may_spell` to share the
  mapped probe used by reference searches (`SPC-0330`). A short Kotlin
  string-template token contributes its identifier without the dollar
  prefix or backticks. A Kotlin operator token contributes the name of
  every function it can call by convention
  (`vlie_name_resolution::operator_functions`): `+` contributes `plus`
  and `unaryPlus`, `+=` contributes `plusAssign` and `plus`, `[`
  contributes `get` and `set`, and `in` contributes `contains`. A Kotlin
  construct that calls functions without an operator contributes them
  too: `for` contributes `iterator`, `hasNext` and `next`, the word `by`
  contributes `getValue`, `setValue` and `provideDelegate`, and `(` or
  `{` contributes `invoke`. A `(` or `[` after `val`, `var`, `{`, `(` or
  `,` may open a destructuring declaration, and stands for every
  `componentN`.
- **Sizing and probing**: Minimum `2048` bits, scaled at `10` bits per
  distinct identifier rounded up to a power of two, probed with `4`
  double-hashed bit positions derived from one 64-bit `xxh3_64` hash
  (~1% false-positive rate).
- **Rationale and trade-offs**: Word-level pre-filtering paired with
  semantic verification is chosen over lazy on-demand Salsa resolution
  (lower memory but slower for high-frequency Java and Kotlin reference
  searches on large files), lazy semantic scanning (correct by
  construction but slow on large workspaces), and full scans without a
  reference index (viable only at smaller scale). A Bloom filter is
  chosen over exact word postings because it is ~30x smaller (~256
  bytes/file), tests derived JVM names in 4 bit reads with no
  inverted-table rebuild, and false positives are removed by semantic
  resolution (`REQ-7433`). Per-file identifier Bloom filters serve
  reference-search narrowing, whereas per-module trigram postings
  (`text_search.rs`) serve workspace regex search. Maintaining the word
  filter costs additional disk and memory and must stay synchronized
  with every file change.
- **Contract**: The filter never omits an identifier spelled in the
  file, nor the convention name of an operator written there
  (`REQ-1315`), so a search of `plus` reads a file that writes only
  `a + b`. A token contributes the names whatever its operands are,
  since the lexer doesn't know them: an operator on two numbers is a
  false positive, never a missing file, and an index match is never
  itself a result (`REQ-7433`, `SPC-0290`). As a per-file tracked query,
  editing one file recomputes only that file's filter (`REQ-1319`).

### Dependent search (`crates/ide/vlie-ide-invalidation/src/dependents.rs`)

`dependent_files` answers which workspace files a set of changed files
can affect through declaration names and subtype relationships
(`REQ-0734`). Each `ChangedFile` has a path and an optional text before
and after the change: an added file has no before text, and a deleted
one no after text. The caller supplies the texts, so the answer depends
on them and not on what the store last persisted.

- **Comparison.** A before text, and an after text the database doesn't
  hold for the path, is parsed outside the database in diet mode, and
  `vlie_def::item_tree_of_text` extracts its declarations. A held after
  text is read through the LRU-bounded `declaration_hashes` memo. A
  declaration changed when the two sides hold its name and hash a
  different number of times, so moving one changes nothing, and neither
  does an edit of block bodies. A type or type alias header changed when
  the two sides hold its name and header hash a different number of
  times.
- **Seed names.** Each changed declaration adds its simple name and
  every other name a file can spell it by: the `vlie_def::jvm_names`
  projection of a Kotlin declaration, with the file's facade for a
  top-level function or property; the Kotlin properties of a Java
  accessor; `copy` and each `componentN` of a data class; and the
  component names of a record. A Java field adds its `get`, `is`, `set`
  and `with` accessors when it or its class has an annotation, from
  which an extension can generate them; a name such as `isOpen` counts
  both whole and without its `is`. An enum constant adds the other
  constants, because an exhaustive `switch` spells those and neither the
  enum nor a constant it misses. For an internal Kotlin function or
  accessor, or an override that can inherit internal visibility, the
  known normalized module name of the owning file supplies additional
  module-suffixed probes. The dependent search keeps both base and
  possible suffixed names when comparing detached text; a pinned JVM
  name or a field has no such suffix.
- **Widening.** A worklist of new names expands the seed set to a
  fixpoint. Each declaration it reaches adds the same spellings as a
  seed declaration:
  - Named workspace subtypes of a type are followed transitively with
    `hierarchy::subtypes`. The search also includes the files of the
    hierarchy results, anonymous and local classes included. Written
    supertype names and Kotlin type aliases provide conservative edges
    when a type is deleted or a hierarchy cannot be resolved.
  - A type or type alias whose header changes (appearing, disappearing,
    or changing modifiers, type parameters, or supertypes) adds the
    direct subtypes of each sealed supertype it names on either side of
    the change, following import aliases, type aliases, and nested
    sealed supertypes.
  - A type or type alias whose header changes—and transitively its
    workspace subtypes and type aliases—adds each workspace method,
    function, property, field, or Java record component whose declared
    type spells it, directly or through a cycle-safe chain of bounded
    type parameters in scope (including enclosing non-static inner-class
    type parameters, respecting static/non-inner boundaries and
    shadowing). A change to a type's members alone leaves its header
    hash unchanged and does not trigger this step.
  - A name that can denote an interface on either side of a change also
    reaches methods and constructors whose parameter types mention it,
    directly or through type aliases, import aliases, and a cycle-safe
    chain of bounded type parameters resolved in their lexical scopes
    (including enclosing non-static inner-class type parameters while
    respecting shadowing by inner type parameters). Kotlin properties
    and annotated Java fields also contribute the parameters of their
    projected JVM accessors under the same scoped bound traversal. Every
    interface is a candidate, so a change that removes its
    functional-interface shape still reaches lambda callers. This can
    include callers of non-functional interfaces.
  - A Kotlin property without a written type or a function without a
    written return type contributes its names when its initializer,
    delegate, or expression body mentions a name in the worklist. The
    search reads the value's words, including convention names and
    imported aliases, without inferring a type. A property delegate
    contributes `getValue`, `setValue`, and `provideDelegate` through
    its `by` token. Explicitly typed declarations and block-bodied
    functions create no inferred-type edge.

  Each name, each potential interface name, each changed type header,
  each candidate sealed supertype, and each resolved hierarchy type is
  processed at most once in its respective worklist, so cyclic
  hierarchies and mutually inferred declarations terminate.

- **Lookup.** `may_spell` tests the widened names against the word
  filter of every workspace file. `Dependents::files` holds the accepted
  files and the files reached through the hierarchy in workspace order,
  without the changed ones. Name matches are conservative, so a file
  that spells an unrelated declaration of the same name can be accepted.
- **`whole_workspace_reason`** names the first seed or widened
  declaration that other files can reach without a word of the filter,
  and tells the caller to take the whole workspace. It is set for a
  Kotlin function with the `operator` modifier; for a non-static member
  `iterator()` or `close()` without parameters, which a Java enhanced
  `for` or try-with-resources statement calls; and for a changed file
  that others resolve against without naming it
  (`DeclarationLinks::implicit`); and for a removed Kotlin file with
  potentially module-suffixed declarations whose compilation is unknown.
  An `override` of an operator function without the modifier, and a
  generated `componentN`, set no reason, because the filter holds the
  convention names of a Kotlin operator and of a destructuring
  declaration.

### Trigram text search (`crates/ide/vlie-ide-text-search/src/text_search.rs`)

The LSP adapter resolves each matched archive document once per request,
sharing its text and location conversion across all matches.

- **`file_trigrams`**: Computes the sorted, deduplicated set of
  ASCII-lowercased byte trigrams (`TrigramSet(Box<[u32]>)`) over a
  file's text.
- **`unit_trigrams`**: Per-module Salsa query mapping each trigram to a
  `RoaringBitmap` of file positions within `unit_files`, so an edit
  rebuilds only its own module's postings (`REQ-8357`). Postings are
  rebuilt in memory from persisted `file_trigrams` and are not persisted
  themselves. Per-module `RoaringBitmap` trigram postings are chosen
  over per-file trigram Bloom filters so text search avoids scanning
  every file while keeping trigram postings exact. Plain trigrams serve
  as the baseline over sparse n-grams because sparse n-grams require
  corpus gram-frequency weights.
- **Query planner (`plan`)**: Parses the regex with `regex-syntax` and
  derives a necessary `Query` (`All`, `Trigram(u32)`, `And`, `Or`):
- Literals and character classes up to `16` chars produce exact
  ASCII-folded string sets; larger classes, zero-minimum repetitions,
  and anchors yield `Query::All`.
- Concatenation multiplies exact sets up to `64` strings, falling back
  to `Query::And`.
- Alternation unions exact sets up to `64` strings, falling back to
  `Query::Or`.
- Repetitions with `min >= 1` require their body's query; any exact
  string shorter than 3 bytes yields `Query::All`.
- **Execution (`text_search`)**: The service validates the regex before
  reading any file. An invalid expression returns
  `TextSearchError::Pattern`. A zero limit returns an empty result
  without reading files. For a positive limit, the service intersects
  the trigram candidates with the scope and runs
  `regex::Regex::find_iter` in workspace order over the text of each
  path once, whichever compilation views share it. `WorkspaceAndDeps`
  then scans attached Java and Kotlin sources in classpath order,
  probing and opening sources through `LibrarySourceReader` and grouping
  classpath views that share a source archive and layout so each archive
  entry is searched once. A match names the document that shows its
  file, in the first view that has one, with the view's full prefix
  (including `-<release>` and `.<source-set>` when present). An entry is
  read as a library document is (`SPC-0280`): one longer than 16 MiB is
  skipped, and an invalid UTF-8 sequence becomes a replacement
  character, so a match has the document's offsets. `TextSearch` reports
  `matches`, `library_matches` and `files_read`. Both match lists share
  one limit.
- **Whole-word literal search**: `whole_word_matches` reports byte
  offsets within text already selected by a semantic rename
  (`SPC-0360`). Letters, digits, underscores and dollar signs are word
  constituents.
- **LSP**: `vlie/textSearch` accepts a regex `pattern`, an optional
  `scope` (`"workspace"`, `"workspaceAndDeps"` or
  `{"sourceRoot": "file:///w/src"}`), and an optional `limit`. The
  defaults are the workspace and 1,000 matches. The server caps the
  limit at 10,000 and returns locations in search order. Invalid
  patterns and invalid source root URIs give `InvalidParams`. For a
  confined client without library document support, library locations
  are omitted (SPC-0280).

The document of a file is that of the class the file is named after,
else of the first class the file declares, a Kotlin file's facade and
its part of a multi-file facade among them. The class must be in the
view's class index, and the selection the library documents use
(`SPC-0280`) must give this file for it, so the match's range fits the
text its path opens. A file no document shows has no matches and none
that count toward the limit: one that declares no class of the
classpath, one whose class has another file, as in `META-INF/versions`,
and one of an archive whose content an earlier classpath entry has. The
scan probes for cancellation at each archive entry.

### Symbol identity (`crates/ide/vlie-ide-symbol-queries/src/symbol.rs`)

- **In-process identity (`REQ-1323`)**: Navigation, reference search,
  and semantic queries identify declarations by typed handles
  (`vlie_hir_queries::DefKind<'db>`, wrapping `TypeId<'db>`,
  `MemberId<'db>`, or local IDs), normalized through `declared_symbol`
  from JVM projections back to Kotlin source declarations, never by bare
  names. Bare names cannot serve as identity keys because overloads,
  properties, imports, and inherited members collide by name;
  consequently, candidate files narrowed by `file_word_filter` must
  undergo semantic resolution to confirm hits, and unresolved references
  cannot be counted. Index-based in-process handles (`DefKind::Local`,
  `MemberId` indices) are valid only within a single Salsa revision
  because unrelated declaration or body edits can shift indices, so
  cross-request and persisted identity must project through `SymbolId`.
- **Cross-request and persisted identity (`SymbolId`, `REQ-9920`)**:
  Identifies a type, member or alias by `key`, optional `archive`, and
  optional shared `usage` key. Workspace keys use the moniker key
  (`p/Box#put(I)` or `p/FileKt#f(I)`). The key of a bytecode member with
  a JVM signature incorporates the owner's unmapped binary name, raw JVM
  member name (including Kotlin value-class mangling), and full
  class-file descriptor, such as `p/Box#put:(I)V` or `p/Box#size:I`. The
  `archive` is the content hash in hex with optional release and source
  set suffixes, and is absent for workspace owners. Kotlin properties
  use their metadata getter, field, or setter JVM signature, including a
  linked accessor signature when necessary. Metadata-only members use
  the reconstructed erased signature when unique in the class, and use
  the immutable archive's member slot (`p/Box#~3`) when erasure would
  conflate overloads. Mapped Kotlin built-in members retain their own
  location key and share the corresponding Java JVM member usage key,
  including special JVM names for properties and functions. A source
  alias key contains its declaring file and qualified alias name; its
  usage key uses the portable form of that file path. A library alias
  key contains the metadata owner's binary name and the alias name, with
  its archive for location. The alias's identity is distinct from the
  identity of its expanded type. `SymbolId::of_in` reads the supplied
  view; `SymbolId::resolve` selects the named archive and confirms the
  member's identity within it, or returns `None` when it is gone. For
  workspace owners containing `$`, resolution checks both nested classes
  (`Outer$Inner`) and literal-`$` top-level class names (`Foo$Bar`).
  Locals have no `SymbolId`.
- **Usage keys:** `SymbolId::index_key` yields the workspace key, the
  shared JVM or unique erased member key, the binary type key with
  `@library` for library types, or the member slot key with `@<archive>`
  for ambiguous metadata-only overloads. Kotlin properties and their
  linked JVM accessors share one usage key. This preserves one
  binary-name type identity across classpath copies while distinguishing
  workspace declarations from classpath declarations. Archive-qualified
  symbol ids remain the location-bearing identity for cross-request
  payloads. Erased source member keys follow the scoped type-variable
  bounds and Kotlin alias expansions described in SPC-0280. Library JVM
  member keys use their recorded descriptors. The usage index stores
  these keys per file's compilation view.

### Persistence (`vlie-declaration-index::persist`, `vlie-store`)

`vlie_ide_workspace_indexes::content_indexes` and `workspace_indexes`
register per-file indexes with the shared LMDB workspace store
(`SPC-0175`), using build-scoped format versions. Item trees,
declaration hashes, word filters and trigram sets are keyed by content
hash and language. The other indexes are keyed by content hash with the
file's compilation and its path in the worktree.

| Index type             | LMDB table               | Stored payload                                                                    | Invalidation condition                                                     |
| ---------------------- | ------------------------ | --------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `ItemTreeIndex`        | `Table::ItemTree`        | Declaration tree                                                                  | File content hash or format version change                                 |
| `TypeIndexPersist`     | `Table::TypeIndex`       | Package, classes and facade                                                       | File content hash or format version change                                 |
| `OutlineIndex`         | `Table::Symbols`         | `FileSymbols` (file IDs adopted on load)                                          | File content hash or format version change                                 |
| `DeclarationHashIndex` | `Table::DeclarationHash` | `DeclarationHash(u64)`                                                            | File content hash or format version change                                 |
| `WordFilterIndex`      | `Table::WordIndex`       | `WordFilter` (Bloom bitset)                                                       | File content hash or format version change                                 |
| `TrigramIndex`         | `Table::Trigrams`        | `TrigramSet` (sorted `u32`s)                                                      | File content hash or format version change                                 |
| `SubtypeEdgesIndex`    | `Table::SubtypeEdges`    | `SubtypeEdges` (edges + sorted name hashes)                                       | File content hash or format version change                                 |
| `UsageIndex`           | `Table::Usage`           | `StoredUsages` (one `FileUsages`, `stamp` + resolved uses, per declaration state) | File content hash change, or a change to the fingerprint its `Stamp` names |

The shared library store keeps each archive's `LibrarySymbolIndex` in
`Table::DeclIndex` beside its `JarClassIndex` and its `ClassReferences`;
archive content, release, source set, or any layout version change makes
the stored entry unreachable. A transient archive index whose bytes no
longer match the scanned identity contributes open class-reference facts
(it may name any class), and its symbol index is not persisted.

In-memory per-module joins (`UnitIndex` FSTs and `UnitTrigrams`
postings) are never persisted because persisting them would rewrite a
whole module's stored value on any edit or checkout and create a second
source of truth that could disagree with per-file values; warm start
rebuilds them from memory-mapped per-file entries without parsing closed
files. Borrowed `rkyv` views supply Bloom probes, trigram postings, FST
names, declaration hashes, usage counts and matching references. The
symbol search materializes matching outline entries with current file
IDs.

The 16-byte content hash prefixes every `Table::Stubs` and
`Table::DeclIndex` key. A class path selects the stub, an optional
release selects the archive class index, and a symbol or reference
marker with the release and source set selects the archive's symbol
index or class references (`SPC-0740`). A Kotlin class-presence marker
selects the result of a metadata search in that same release and source
set. JDK module descriptors use a separate fingerprint key.

## Performance budgets

| Operation                                    | Target      | Requirement            | Current status                                                                                                                                                   |
| -------------------------------------------- | ----------- | ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `workspace/symbol`, fuzzy, 1M symbols        | Under 10 ms | `REQ-1317`             | Measured over one million outline entries                                                                                                                        |
| `workspace/symbol`, 50K-file workspace       | Under 10 ms | `REQ-8356`, `REQ-7434` | 50 modules with 1,000 files each                                                                                                                                 |
| Incremental symbol index rebuild, one file   | Under 5 ms  | `REQ-1318`             | Timed on the edited file's module                                                                                                                                |
| Word filter update, one file                 | Under 1 ms  | `REQ-1319`             | Timed after a declaration edit                                                                                                                                   |
| Warm start reusing persisted library indexes | Under 2 s   | `REQ-1320`             | `vlie bench workspace` reports it over 50,000 files and 400 archives; two processes over one isolated library cache build no class or symbol index on the second |

`cargo xtask bench lsp`
(`crates/tools/vlie-bench-interactive/src/lsp.rs`) and
`cargo xtask bench workspace` provide the measurement harness;
`vlie bench workspace` searches the classpath's types and members and
reports the cold first search, the hot first and later searches, the
warm start (time to `FullyParsed` plus the first search) and the indexes
built on a hot run (`SPC-0830`).
`tests/crates/vlie-ide-tests/tests/scale.rs` checks bounded results and
edits across 50,000 files and reuse of persisted workspace indexes
across 10,000 files. The scale test uses the same mimalloc allocator as
the server and sweeps transient parse trees after indexing. Its debug
timing bounds are separate from the release targets. Optimized tests
time a repeated search, the edited module's `unit_index` rebuild, and
the per-file word-filter update separately. The restart test starts two
processes over one isolated library cache and a classpath of an archive
and a 20,000-class directory: the first builds each class index and
symbol index and finds a dependency type and member, and the second
builds none of either, reads them from the store, finds the same
symbols, and completes within the budget.

## Failure paths

- **Word-filter false positives**: Accepted candidate files are checked
  by semantic resolution in `find_references`, which rejects
  non-matching references (`REQ-7433`); false negatives are disallowed
  by construction (`REQ-1315`).
- **Corrupt store entries**. `vlie-store` verifies the xxHash3 checksum
  and validates the `rkyv` archive before exposing its contents. The
  `bytecheck` verifier for `ArchivedRange` rejects `start > end` before
  conversion to `TextRange`. Either integrity failure causes a miss,
  disables further reads for the session, and marks the store for
  recovery on the next open (`SPC-0175`).
- **Invalid regex in `text_search`**: Returns `TextSearchError::Pattern`
  without reading any workspace file.
- **Changed JAR archive**. A new content digest invalidates the stubs,
  the class index and the symbol index, and changes
  `environment_fingerprint`, so every stored usage list is stale.
  Identical copies share the same index at a given release.
