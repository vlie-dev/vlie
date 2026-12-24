---
id: SPC-0270
artifact: spec
status: live
revised: 2026-12-24
states:
  [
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

| Field          | Value                                                                                                                                                                                                                                                                                                             |
| -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | Implemented                                                                                                                                                                                                                                                                                                       |
| Owning modules | `crates/vlie-service/src/{scope,workspace_symbols,declarations,word_filter,text_search,symbol,usages}.rs`, `crates/vlie-stubs/src/{library_symbols,symbol_cache,disk_cache,cache_writer}.rs`, `crates/vlie-def/src/persist.rs`, `crates/vlie-store/src/lib.rs`, `crates/vlie-lsp/src/{navigation,text_search}.rs` |

Workspace declaration indexing (per-module FSTs behind `workspace/symbol`), per-file persistence in `vlie-store`, declaration fingerprinting, the Bloom-filter word index, trigram regex text search, and unified `SymbolId` identity are implemented in `vlie-service`. The service accepts a `SearchScope` for both searches. `Workspace` includes all workspace files, `SourceRoot(PathBuf)` restricts them to a directory, and `WorkspaceAndDeps` adds the types and members of every classpath archive for symbols and attached sources for text.

## Scope

This specification owns Vlie's in-memory and persisted workspace indexes: the FST declaration index behind `workspace/symbol`, the declaration fingerprint that validates persisted usage lists, the per-file Bloom word filter that narrows reference search, the trigram index behind workspace regex text search, and the cross-request `SymbolId` identity. There is no separate `vlie-index` crate; all index queries live in `vlie-service` and persist through `vlie_def::persist` into `vlie-store` (`SPC-0175`). Reference verification and usage-index consumers live in `SPC-0290`, completion ranking in `SPC-0300`, and classpath archive stub and class index caching (`JarClassIndex`) in `vlie-stubs`. Each classpath archive's declaration FST (`LibrarySymbolIndex`) is built, persisted and read in `vlie-stubs` and searched by `workspace_symbols`.

## Boundary

This specification governs the owning workspace crate(s) listed in `## Status`. Callers interact exclusively through the public traits, Salsa queries, and data structures documented in `## Behaviour`; cross-layer dependencies follow the workspace layer hierarchy enforced by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Public API surface

```rust
// crates/vlie-service/src/workspace_symbols.rs
#[salsa::tracked(returns(clone))]
pub fn file_symbols(db: &dyn Db, file: SourceFile) -> Arc<FileSymbols>;

#[salsa::tracked(returns(clone))]
pub fn unit_index<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> Arc<UnitIndex>;

pub fn workspace_symbols(db: &dyn Db, query: &str, scope: &SearchScope) -> Vec<FoundSymbol>;

// crates/vlie-stubs/src/queries.rs
#[salsa::tracked(returns(clone))]
pub fn jar_symbol_index<'db>(db: &'db dyn Db, jar: JarId<'db>) -> Arc<LibrarySymbolIndex>;

pub fn index_builds() -> IndexBuilds;

// crates/vlie-service/src/declarations.rs
#[salsa::tracked(returns(clone))]
pub fn file_declaration_hash(db: &dyn Db, file: SourceFile) -> DeclarationHash;

#[salsa::tracked(returns(clone))]
pub fn workspace_declaration_fingerprint(db: &dyn Db) -> u64;

// crates/vlie-service/src/word_filter.rs
#[salsa::tracked(returns(clone))]
pub fn file_word_filter(db: &dyn Db, file: SourceFile) -> Arc<WordFilter>;

impl WordFilter {
 pub fn may_contain(&self, word: &str) -> bool;
}

// crates/vlie-service/src/text_search.rs
#[salsa::tracked(returns(clone))]
pub fn file_trigrams(db: &dyn Db, file: SourceFile) -> Arc<TrigramSet>;

pub fn text_search(
 db: &dyn Db,
 pattern: &str,
 limit: usize,
 scope: &SearchScope,
) -> Result<TextSearch, TextSearchError>;

// crates/vlie-service/src/symbol.rs
pub struct SymbolId {
 pub key: SmolStr,
 pub archive: Option<SmolStr>,
}
```

### Declaration index (`workspace/symbol`)

- **Per-file outline extraction (`file_symbols`)**: Flattens `document_symbols` (built from `ItemTree` mapped back to CST ranges), omitting `SymbolKind::Constructor` because its enclosing class already names it. Each `FileSymbol` stores `name`, dotted `container` (package plus enclosing declarations), `kind`, `file`, full `range`, `selection_range`, and `deprecated`.
- **Module sharding (`SymbolUnit`, `unit_index`)**: `symbol_units` partitions workspace files by `ModuleAssignments` (with unassigned files grouped into one unit with an empty module name). This satisfies `REQ-8601`'s source-root sharding requirement at module granularity via `SymbolUnit`, while library indexes in `vlie-stubs` remain completely decoupled per JAR. Each `unit_index` reads only its own `unit_files`, sorts symbols by `(name.to_lowercase, file, outline ordinal)`, and builds an immutable in-memory `fst::Map<Vec<u8>>` mapping each lowercased name to a packed `(start << 32) | len` run into `symbols: Box<[(FileId, usize)]>`. Editing a file rebuilds only its own module's FST (`REQ-8357`, `REQ-8601`). The FST itself is never persisted; on warm start it builds from stored per-file `OutlineIndex` entries without parsing closed files.
- **Types for completion and imports.** The tracked `unit_types` query keeps only type declarations in workspace file and outline order for each module. It reads a matching archived outline in place or falls back to `file_symbols`. `workspace_types` borrows the resulting slices. Repeated requests reuse them without opening new LMDB transactions. File changes invalidate the affected module through its source and persisted inputs.
- **Library declarations (`LibrarySymbolIndex`, `REQ-1322`, `REQ-7432`)**: Each classpath archive, at its target release and source set, has one `LibrarySymbolIndex` that holds the declarations `workspace/symbol` can return from it: every nameable type (`library_class_name` leaves out anonymous and local classes, `package-info`, `module-info`, the JDK's internal packages and Kotlin file facades, the same filter completion applies to import candidates) and the public and protected members of each class stub, as a method, field, enum constant or Kotlin property, each in its own kind. Constructors, private and package-private members, and members whose names hold `$` or `<` are left out because a class names its constructors and no source names the others. A Kotlin file facade, a part of a multi-file facade and the built-ins' synthetic facade are no types. The members of a facade have the facade as their container, a part's members have the facade the part names, and the synthetic facade's members have their package. Each entry holds `name`, `container` (the package and enclosing classes of a type, the owning class of a member, dotted as source spells them) and a `LibrarySymbolKind`. Entries sort by lowercased name, and an immutable FST maps each lowercased name to the packed `(start << 32) | len` run of entries with that name, as the module FSTs do. Both are stored as one rkyv value.
- **Library index persistence and reuse**: `jar_symbol_index` reads the archive's class index, then a process-wide single-flight memo (the one the class index uses), then the shared library store's `decl_index` table, and only then builds the index from the archive's class stubs. The stored key is the archive's 16-byte content hash, a symbol marker, the symbol layout version (`LIBRARY_SYMBOL_SCHEMA_VERSION`), `INDEX_SCHEMA_VERSION`, `CACHE_FORMAT_VERSION`, the optional release and the optional source set, so an archive whose content changes or a build whose layout changes never reads another's entry, and retiring an archive deletes its symbol indexes with its stubs and class indexes. The build opens the archive once for every class whose stub the stub cache misses and checks for cancellation between classes. It queues its index on the cache writer thread, which commits the queued indexes in one transaction, so no query writes the store. An archive read without a nameable class is stored as an empty index, as is its class index. An archive that changed after the scan hashed it, or a class that could not be read, keeps the index out of the store and the memo. A stored index is served only after its FST verifies and every run it names lies inside its entries; one that fails is a miss and is built again. `vlie_stubs::index_builds` counts the class indexes and symbol indexes a process built from archives, and a process that starts on an unchanged classpath over a warm library cache builds none of either.
- **Searching the libraries**: For `SearchScope::WorkspaceAndDeps`, `ranked_symbols` runs the subsequence automaton over each classpath archive's FST beside the module FSTs, in classpath order. An entry several archives hold is one candidate. `SearchScope::Workspace` and `SearchScope::SourceRoot` read no archive. A `FoundSymbol::Library` carries the name, the qualified name (`p.Outer.Inner` for a type, `p.Outer.method` for a member), the container and the `SymbolKind`; types and members compete in one ranking under one bound.
- **Rationale and trade-offs**: Per-module FSTs are chosen over per-document hash sets (exact lookup only; prefix and fuzzy matching degrade to linear scan), mutable B-tree disk indexes (range scans lack fuzzy matching and clash with Salsa's immutable per-module outputs), persistent hash maps with memory overlays (exact lookup only; require a second index for prefix and fuzzy search), and linear name-hashed vectors (`workspace/symbol` becomes a linear scan). FSTs support exact, prefix, and fuzzy automaton search over immutable per-module maps at roughly 3–5x smaller footprint than hash maps and roughly 1–5 ms per-module rebuild cost. Because an FST cannot be mutated in place, editing one file rebuilds its entire owning module's FST whole, and all unassigned files share one empty-module unit.
- **Automaton matching (`workspace_symbols`, `REQ-1316`)**: Queries run case-insensitively over every `UnitIndex` as two separate sequential FST searches per module — `fst::automaton::Subsequence` followed by `fst::automaton::Levenshtein` (edit distance 2) when the query has 3 to 16 Unicode scalar values (`REQ-1316`, `REQ-8600`). Gating the distance-2 Levenshtein automaton to `3..=16` scalar values avoids matching nearly every symbol within 2 edits on shorter queries and avoids inflating DFA size on longer queries. The search deduplicates matching runs and scores declarations within scope. Library declarations must match the subsequence and take no typo match. A max-heap holds the best 256 matches across all sources, with the worst retained match at the root. Only the final results are cloned.
- **Repeated searches**. After checking availability, `workspace_symbols` interns the case-sensitive query and its scope. The `ranked_symbols` Salsa query keeps a base of 32 result vectors, scaled or flushed by `MemoBudget`. Its dependencies include the selected module indexes and, for searches that include dependencies, every classpath archive's `jar_symbol_index`. A changed declaration invalidates the corresponding answer even when the previous search found nothing.
- **Ranking (`score`)**: Deterministic Vlie-owned ranking with no external matcher dependency:

| Priority | Match kind                | Score                    | Rule                                                                                                                                                                                      |
| -------- | ------------------------- | ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1        | Exact                     | `1000` (`+1` exact case) | `name.to_lowercase == query.to_lowercase`                                                                                                                                                 |
| 2        | Capital-hump abbreviation | `900`                    | Query starts with uppercase and has >= 2 capitals, each with trailing chars matching consecutive humps from the first (`REQ-1344`; e.g., `AD` ranks `AbstractDeserializer` above `ADMIN`) |
| 3        | Prefix                    | `800` (`+1` exact case)  | Lowercased name starts with lowercased query                                                                                                                                              |
| 4        | Camel-case humps          | `600`                    | Case-insensitive prefix of consecutive humps from the first (humps split on case transitions, digit runs, `_`, and `$`)                                                                   |
| 5        | Substring                 | `500`                    | Lowercased name contains lowercased query                                                                                                                                                 |
| 6        | Subsequence               | `300`                    | Lowercased query is a character subsequence of lowercased name                                                                                                                            |
| 7        | Typo (Levenshtein <= 2)   | `100`                    | Matched only by the distance-2 Levenshtein automaton                                                                                                                                      |

Ties break by shorter byte length, then lexicographic name. Workspace declarations precede equally ranked library declarations. Workspace ties use file ID and declaration start, then index position. Library ties use the container, then the kind.

- **LSP integration (`crates/vlie-lsp/src/navigation.rs`, `registration.rs`)**:
- `workspace/symbol` registers at `AvailabilityLevel::FullyParsed` (`workspaceSymbolProvider`, `SearchScope::Workspace`).
- Returns `WorkspaceSymbol` entries with full `Location` at `selection_range`, `SymbolTag::Deprecated` when deprecated, and `container_name` when non-empty.
- Streams results via `partialResultToken` (`crate::delivery::stream_partial`) when the client supplies one.
- `workspaceSymbol/resolve` is registered as an identity pass-through because every symbol already carries its full `Location`.

| LSP request                   | Backing component                                                         |
| ----------------------------- | ------------------------------------------------------------------------- |
| `workspace/symbol`            | Per-module FST (`workspace_symbols`) and custom ranking                   |
| `textDocument/signatureHelp`  | Exact callee lookup at `FullyParsed` (`declaring_files`)                  |
| `textDocument/documentSymbol` | `ItemTree`-backed outline (`document_symbols`), no FST                    |
| `textDocument/definition`     | Name resolution to source or bytecode location (`SPC-0280`)               |
| `textDocument/references`     | Word filter, visibility narrowing, and semantic verification (`SPC-0290`) |
| `textDocument/rename`         | Exhaustive reference search plus validation (`SPC-0360`)                  |

### Declaration fingerprint (`crates/vlie-service/src/declarations.rs`)

- **`file_declaration_hash`**: Walks `diet_cst` for Java and `full_cst` for Kotlin and Kotlin scripts and hashes non-trivia tokens with xxHash3, replacing method, constructor, and initializer block bodies (`BLOCK` / `BLOCK_STUB` / `KT_BLOCK` under `METHOD_DECL`, `CONSTRUCTOR_DECL`, `INITIALIZER_BLOCK`, `KT_FUN_DECL`, `KT_INIT_BLOCK`, `KT_SECONDARY_CONSTRUCTOR`) with a fixed marker (`\0{}\0`). Kotlin expression bodies and property initializers remain hashed because declaration types can be inferred from them. Body-only edits produce an equal hash and backdate in Salsa.
- **`unit_declaration_hash`**: Combines each file's path, `file_declaration_hash`, compilation assignment, and resolved target language versions per `SymbolUnit`.
- **`workspace_declaration_fingerprint`**: Joins every `SymbolUnit`'s declaration hash with compilation definitions, module dependency edges, and every classpath archive's content hash. Persisted `FileUsages` entries (`Table::Usage`, `SPC-0290`) are reused without re-running inference while their stored fingerprint matches.

### Word filter (`crates/vlie-service/src/word_filter.rs`)

- **`file_word_filter`**: Builds a per-file Bloom filter (`WordFilter`) from identifier-like tokens produced directly by the Java or Kotlin lexer on a cache miss (starting with an alphabetic character, `_`, or `$`, trimming backticks so Kotlin soft keywords and backticked identifiers are included). A short Kotlin string-template token contributes its identifier without the dollar prefix or backticks.
- **Sizing and probing**: Minimum `2048` bits, scaled at `10` bits per distinct identifier rounded up to a power of two, probed with `4` double-hashed bit positions derived from one 64-bit `xxh3_64` hash (~1% false-positive rate).
- **Rationale and trade-offs**: Word-level pre-filtering paired with semantic verification is chosen over lazy on-demand Salsa resolution (lower memory but slower for high-frequency Java and Kotlin reference searches on large files), lazy semantic scanning (correct by construction but slow on large workspaces), and full scans without a reference index (viable only at smaller scale). A Bloom filter is chosen over exact word postings because it is ~30x smaller (~256 bytes/file), tests derived JVM names in 4 bit reads with no inverted-table rebuild, and false positives are removed by semantic resolution (`REQ-7433`). Per-file identifier Bloom filters serve reference-search narrowing, whereas per-module trigram postings (`text_search.rs`) serve workspace regex search. Maintaining the word filter costs additional disk and memory and must stay synchronized with every file change.
- **Contract**: The filter never omits an identifier spelled in the file (`REQ-1315`), and an index match is never itself a result (`REQ-7433`, `SPC-0290`). As a per-file tracked query, editing one file recomputes only that file's filter (`REQ-1319`).

### Trigram text search (`crates/vlie-service/src/text_search.rs`)

- **`file_trigrams`**: Computes the sorted, deduplicated set of ASCII-lowercased byte trigrams (`TrigramSet(Box<[u32]>)`) over a file's text.
- **`unit_trigrams`**: Per-module Salsa query mapping each trigram to a `RoaringBitmap` of file positions within `unit_files`, so an edit rebuilds only its own module's postings (`REQ-8357`). Postings are rebuilt in memory from persisted `file_trigrams` and are not persisted themselves. Per-module `RoaringBitmap` trigram postings are chosen over per-file trigram Bloom filters so text search avoids scanning every file while keeping trigram postings exact. Plain trigrams serve as the baseline over sparse n-grams because sparse n-grams require corpus gram-frequency weights.
- **Query planner (`plan`)**: Parses the regex with `regex-syntax` and derives a necessary `Query` (`All`, `Trigram(u32)`, `And`, `Or`):
- Literals and character classes up to `16` chars produce exact ASCII-folded string sets; larger classes, zero-minimum repetitions, and anchors yield `Query::All`.
- Concatenation multiplies exact sets up to `64` strings, falling back to `Query::And`.
- Alternation unions exact sets up to `64` strings, falling back to `Query::Or`.
- Repetitions with `min >= 1` require their body's query; any exact string shorter than 3 bytes yields `Query::All`.
- **Execution (`text_search`)**: The service validates the regex before reading any file. An invalid expression returns `TextSearchError::Pattern`. A zero limit returns an empty result without reading files. For a positive limit, the service intersects the trigram candidates with the scope, runs `regex::Regex::find_iter` in workspace order and deduplicates matches by `(path, range)` across compilation views. `WorkspaceAndDeps` then scans attached Java and Kotlin sources in classpath order, once per source archive. `TextSearch` reports `matches`, `library_matches` and `files_read`. Both match lists share one limit.
- **LSP**: `vlie/textSearch` accepts a regex `pattern`, an optional `scope` (`"workspace"`, `"workspaceAndDeps"` or `{"sourceRoot": "file:///w/src"}`), and an optional `limit`. The defaults are the workspace and 1,000 matches. The server caps the limit at 10,000 and returns locations in search order. Invalid patterns and invalid source root URIs give `InvalidParams`.

A library text hit must have a valid document path and a matching binary name in the archive's class index before it counts toward the limit.

### Symbol identity (`crates/vlie-service/src/symbol.rs`)

- **In-process identity (`REQ-1323`)**: Navigation, reference search, and semantic queries identify declarations by typed handles (`vlie_hir::DefKind<'db>`, wrapping `TypeId<'db>`, `MemberId<'db>`, or local IDs), normalized through `declared_symbol` from JVM projections back to Kotlin source declarations, never by bare names. Bare names cannot serve as identity keys because overloads, properties, imports, and inherited members collide by name; consequently, candidate files narrowed by `file_word_filter` must undergo semantic resolution to confirm hits, and unresolved references cannot be counted. Index-based in-process handles (`DefKind::Local`, `MemberId` indices) are valid only within a single Salsa revision because unrelated declaration or body edits can shift indices, so cross-request and persisted identity must project through `SymbolId`.
- **Cross-request and persisted identity (`SymbolId`, `REQ-9920`)**: Identifies a type or member by `key` (moniker key: owner JVM binary name plus `#member` and erased descriptor, e.g., `p/Box#put(I)` or `p/FileKt#f(I)`) and optional `archive` (hex content hash of the owning classpath archive, `None` for workspace types). Moniker keys plus archive content hash are chosen over persistent numeric IDs (which require maintaining a side table across edits and are opaque to tools) and over source positions (which shift on edits above a declaration and do not exist stably for library classes). Locals intentionally have no `SymbolId` (`SymbolId::of` returns `None`) because only their declaring body can name them; they keep per-request `DefKind::Local`. Kotlin built-ins map to their underlying JVM class and archive. `SymbolId::index_key` formats `<key>` or `<key>@<archive>` for `Table::Usage`. `SymbolId::resolve` locates the declaration back in the current database (or returns `None` if removed); for workspace owners containing `$`, it checks both nested classes (`Outer$Inner`) and literal-`$` top-level class names (`Foo$Bar`), then confirms the target member by round-trip `SymbolId::of` equality.

### Persistence (`vlie-def::persist`, `vlie-store`)

`vlie_service::content_indexes` and `workspace_indexes` register per-file indexes with the shared LMDB workspace store (`SPC-0175`), using build-scoped format versions and keys derived from file path and content hash. Usage keys also distinguish compilations of the same file.

| Index type             | LMDB table               | Stored payload                               | Invalidation condition                                          |
| ---------------------- | ------------------------ | -------------------------------------------- | --------------------------------------------------------------- |
| `ItemTreeIndex`        | `Table::ItemTree`        | Declaration tree                             | File content hash or format version change                      |
| `TypeIndexPersist`     | `Table::TypeIndex`       | Package, classes and facade                  | File content hash or format version change                      |
| `OutlineIndex`         | `Table::Symbols`         | `FileSymbols` (file IDs adopted on load)     | File content hash or format version change                      |
| `DeclarationHashIndex` | `Table::DeclarationHash` | `DeclarationHash(u64)`                       | File content hash or format version change                      |
| `WordFilterIndex`      | `Table::WordIndex`       | `WordFilter` (Bloom bitset)                  | File content hash or format version change                      |
| `TrigramIndex`         | `Table::Trigrams`        | `TrigramSet` (sorted `u32`s)                 | File content hash or format version change                      |
| `UsageIndex`           | `Table::Usage`           | `FileUsages` (`fingerprint` + resolved uses) | File content hash or `workspace_declaration_fingerprint` change |

The shared library store keeps each archive's `LibrarySymbolIndex` in `Table::DeclIndex` beside its `JarClassIndex`; archive content, release, source set, or any layout version change makes the stored entry unreachable.

In-memory per-module joins (`UnitIndex` FSTs and `UnitTrigrams` postings) are never persisted because persisting them would rewrite a whole module's stored value on any edit or checkout and create a second source of truth that could disagree with per-file values; warm start rebuilds them from memory-mapped per-file entries without parsing closed files. Revisit only if rebuilding joins from memory-mapped per-file values exceeds `REQ-1320`'s warm-start budget on a 50K-file workspace. Borrowed `rkyv` views supply Bloom probes, trigram postings, FST names, declaration hashes, usage counts and matching references. The symbol search materializes matching outline entries with current file IDs.

The 16-byte content hash prefixes every `Table::Stubs` and `Table::DeclIndex` key. A class path selects the stub, an optional release selects the archive class index, and a symbol marker with the release and source set selects the archive symbol index (`SPC-0740`). JDK module descriptors use a separate fingerprint key.

## Performance budgets

| Operation                                    | Target      | Requirement            | Current status                                                                                                                                                   |
| -------------------------------------------- | ----------- | ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `workspace/symbol`, fuzzy, 1M symbols        | Under 10 ms | `REQ-1317`             | Measured over one million outline entries                                                                                                                        |
| `workspace/symbol`, 50K-file workspace       | Under 10 ms | `REQ-8356`, `REQ-7434` | 50 modules with 1,000 files each                                                                                                                                 |
| Incremental symbol index rebuild, one file   | Under 5 ms  | `REQ-1318`             | Timed on the edited file's module                                                                                                                                |
| Word filter update, one file                 | Under 1 ms  | `REQ-1319`             | Timed after a declaration edit                                                                                                                                   |
| Warm start reusing persisted library indexes | Under 2 s   | `REQ-1320`             | `vlie bench workspace` reports it over 50,000 files and 400 archives; two processes over one isolated library cache build no class or symbol index on the second |

`cargo xtask bench lsp` (`crates/vlie-bench/src/bench/lsp.rs`) and `cargo xtask bench workspace` provide the measurement harness; `vlie bench workspace` searches the classpath's types and members and reports the cold first search, the hot first and later searches, the warm start (time to `FullyParsed` plus the first search) and the indexes built on a hot run (`SPC-0830`). `crates/vlie-service/tests/scale.rs` checks bounded results and edits across 50,000 files and reuse of persisted workspace indexes across 10,000 files. The scale test uses the same mimalloc allocator as the server and sweeps transient parse trees after indexing. Its debug timing bounds are separate from the release targets. Optimized tests time a repeated search, the edited module's `unit_index` rebuild, and the per-file word-filter update separately. The restart test starts two processes over one isolated library cache and a classpath of an archive and a 20,000-class directory: the first builds each class index and symbol index and finds a dependency type and member, and the second builds none of either, reads them from the store, finds the same symbols, and completes within the budget.

## Failure paths

- **Word-filter false positives**: Accepted candidate files are checked by semantic resolution in `find_references`, which rejects non-matching references (`REQ-7433`); false negatives are disallowed by construction (`REQ-1315`).
- **Corrupt store entries**. `vlie-store` verifies the xxHash3 checksum and validates the `rkyv` archive before exposing its contents. The `bytecheck` verifier for `ArchivedRange` rejects `start > end` before conversion to `TextRange`. Either integrity failure causes a miss, disables further reads for the session, and marks the store for recovery on the next open (`SPC-0175`).
- **Invalid regex in `text_search`**: Returns `TextSearchError::Pattern` without reading any workspace file.
- **Changed JAR archive**. A new content digest invalidates the stubs, the class index and the symbol index, and changes the workspace fingerprint. Identical copies share the same index at a given release.
