---
id: SPC-0290
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1334,
    REQ-1335,
    REQ-1336,
    REQ-1337,
    REQ-1338,
    REQ-1339,
    REQ-1340,
    REQ-3900,
    REQ-7431,
    REQ-7433,
    REQ-8604,
    REQ-9204,
    REQ-9905,
    REQ-9929,
  ]
---

# Find references

## Status

| Aspect                | State                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Owning crates         | `crates/analysis/vlie-analysis-references/src/references.rs`, `crates/analysis/vlie-analysis-documentation/src/documentation.rs`, `crates/analysis/vlie-analysis-symbols/src/{spelling,symbol,navigation,argument_labels}.rs`, `crates/ide/vlie-ide-symbol-queries/src/{references,usages,symbol}.rs`, `crates/frontend/vlie-source-index/src/word_filter.rs`, `crates/ide/vlie-ide-symbol-queries/src/{references,usages}/`, `crates/app/vlie-lsp/src/navigation.rs`, `crates/app/vlie-lsp-usage-collection/src/lib.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs` |
| Provided capabilities | Visibility-scoped workspace search (`Local`, `Private`, `PackagePrivate`, `Public`/`Protected`, `Internal`), LMDB-persisted Bloom word filter (`Table::WordIndex`), stamp-validated persisted usage index (`Table::Usage`), semantic confirmation via `file_references`, method and property override families, cross-language Kotlin JVM spellings (`REQ-9905`, `REQ-9929`), Java annotation element value references (`REQ-1334`), library-document lookups, and `textDocument/references`                                                                                 |

## Scope

LSP 3.18 wire definitions:
[textDocument/references](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_references),
[partial results](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#partialResults).

This specification owns workspace-wide reference search: locating every
semantically confirmed usage of a Java or Kotlin symbol across workspace
files while respecting visibility, cross-language JVM projections, and
member override families.

`vlie-ide-symbol-queries` implements the search pipeline and persisted
usage index, `vlie-name-resolution` supplies the per-file Bloom word
filter, and `vlie-analysis` owns the shared semantic reference query and
the unified spelling model. `vlie-lsp` exposes
`textDocument/references`. The terminal command `vlie refs` exposes the
reference search without declaration locations (SPC-0750). A use of an
implicit constructor retains its location and uses the queried class
target when the selected constructor has no canonical declaration
target. Each workspace actor runs background usage collection,
coordinating with other processes through canonical root file locks
(`REQ-0773`). Rename (`SPC-0360`), document highlights (`SPC-0260`),
incoming call hierarchy (`SPC-0280`), code lenses (`SPC-0268`), and
usage-weighted completion (`SPC-0300`) build directly on these queries.

## Boundary

`vlie-analysis` owns semantic reference extraction and its memo.
`vlie-ide-symbol-queries` re-exports the shared query and supplies the
workspace search and persisted usage projection.

```rust
pub fn symbols_at<'db>(db: &'db VlieDatabase, file: SourceFile, offset: TextSize) -> Vec<DefKind<'db>>;
pub fn find_references(db: &VlieDatabase, symbol: &DefKind<'_>, include_declaration: bool) -> Vec<Reference>;

pub enum ReferenceKind { Declaration, Read, Write, TypeRef, Import, Operator }
pub struct Reference { pub file: FileId, pub range: TextRange, pub kind: ReferenceKind }

#[salsa::tracked(returns(clone))]
pub fn file_word_filter(db: &dyn Db, file: SourceFile) -> Arc<WordFilter>;

#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn file_references<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<FileReferences<'db>>;

#[salsa::tracked(lru = 128, returns(clone))]
pub fn file_usages(db: &dyn Db, file: SourceFile) -> Arc<FileUsages>;
```

In `crates/app/vlie-lsp`:

- `registration.rs` registers `textDocument/references`
  (`referencesProvider: true`) at `AvailabilityLevel::FullSemantic`.
- `navigation.rs` handles `textDocument/references` through
  `executor::on_snapshot_to_completion` on a Salsa snapshot, preparing
  the document and URI mapper from current server state for every
  attempt. A request waits for the full workspace index; failed or
  canceled indexing returns an explicit error. A model change retries
  the request.
- For a workspace file, it resolves `symbols_at` and runs
  `find_references_by_file_in` over all of them with the file's declared
  class view, which lists each use once (`SPC-0280`).
- For a read-only `LibraryDocument`, it resolves `library_symbol_at`,
  runs `find_references_by_file_in` with the document's archive view,
  and prepends the library declaration location when
  `include_declaration` is true.
- With a `partialResultToken`, each file's batch is converted and sent
  as it becomes available. The final result is empty and follows the
  last batch (`REQ-9827`). A retry deduplicates already streamed
  locations and checks that every earlier location belongs to the
  completed answer. If an edit or model change removed one, it returns
  `ContentModified` so the client discards the obsolete partial results.

## Behaviour

For a Kotlin internal declaration the reference search restricts source
candidates using the declaration’s module and the directed access
relationship from each candidate. Kotlin library property spellings come
from the decoded property and its JVM relationships. Qualified type
references in Java and Kotlin bodies resolve body-local class names in
their lexical scope before file-level types or imports. Once the first
segment selects a local class, a missing nested type cannot fall back to
a file import. For a simple Kotlin type name, a nearer lexical type
parameter hides an outer body-local class, and a nearer local class can
hide the parameter. Type-parameter lookup includes the local class's
primary-constructor header and member signature. Qualification and
non-inner classifier boundaries retain their normal lookup rules. The
shared body-owner range query locates the containing declaration without
lowering unrelated functions.

### Reference search pipeline

```mermaid
flowchart TD
 Pos["Cursor offset"] --> Sym["symbols_at / library_symbol_at"]
 Sym --> Fam["Expand method or property override family"]
 Fam --> Names["Spellings::of_in -> own + JVM + Kotlin property names"]
 Fam --> Cand["candidate_files (visibility filter)"]
 Cand --> Bloom["may_spell (archived WordIndex or file_word_filter)"]
 Names --> Bloom
 Bloom -->|"may_contain = true"| Kind{"Has SymbolId key?"}
 Kind -->|"Type / Member"| Usages["usages::for_key (archived Usage with a current stamp)"]
 Usages -->|"Stale / missing"| Fresh["confirmed_references (owned keys)"]
 Fresh -->|"No current memo"| Contexts["file_references (semantic index)"]
 Kind -->|"DefKind::Local"| FileRefs["file_references (inference + type/import resolution)"]
 Usages --> Out["Sort by (file, range.start) and dedup"]
 Fresh --> Out
 Contexts --> Out
 FileRefs --> Out
```

`find_references` executes in these steps:

1. **Validate spellability**: Returns `[]` if
   `Spellings::of_in(db, view, symbol)` is `None`.
2. **Optional declaration**: When `include_declaration` is true, adds
   `def_target(db, symbol)` as `ReferenceKind::Declaration` (for
   workspace declarations).
3. **Override family (`REQ-1337`, `REQ-8604`)** traverses the connected
   override relation in both directions for methods and Kotlin
   properties, including sibling overrides, anonymous Java classes,
   Kotlin object expressions and the class bodies of enum constants, and
   matching Java getter/setter members, matching library copies by usage
   identity in each compilation view before reading override edges.
   Mapped JVM owners and their Kotlin counterparts are also searched. A
   workspace subtype contributes an override only through its declaring
   compilation when its supertype walk reaches the ancestor. Source
   members' ancestors come from their declaring compilation. Each family
   member is searched using its own spellings and visibility, and once
   where two searched accessors share a family. Properties with the same
   name in one class use the per-file semantic index to distinguish
   extension receivers when the persisted property key is ambiguous. The
   internal search retains the member each reference names, including
   short Kotlin template entries, for rename. Static and private members
   do not traverse the override graph. A member that may override
   another one, as a type that decides it doesn't resolve (`SPC-0280`),
   belongs to the family, and `judged_override_family` tells an edit
   that the family has one.
4. **Visibility (`REQ-1335`)** combines the member's visibility with
   every enclosing class before selecting candidate files. Source Kotlin
   type aliases follow their own visibility, narrowed by enclosing class
   visibility for nested aliases. A body-local or anonymous class and
   its members can only be named in their declaring file. Named
   ancestors in an override family retain their own visibility scopes.

| Visibility                                                                    | Candidate files searched                                                               |
| ----------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| `DefKind::Local`, body-local/anonymous class member, or `Visibility::Private` | Declaring file only; a Kotlin parameter as **Parameter search scope** says             |
| `Visibility::PackagePrivate`                                                  | Workspace files with matching `file_package`                                           |
| `Visibility::Protected` or `Visibility::Public`                               | All workspace files (JLS 6.6.2 allows subclasses in any package)                       |
| Kotlin `Visibility::Internal`                                                 | Declaring module and unassigned files, or all files when the declaration is unassigned |

1. **Bloom word-filter pre-screening (`REQ-7431`)**: For each candidate
   file, `word_filter::may_spell` probes the archived Bloom bits in
   `Table::WordIndex` (format version 5) for the target spellings. On a
   miss it uses the tracked `file_word_filter` query. `WordFilter` is a
   Bloom filter (`MIN_BITS = 2048`, 4 hash positions via `xxh3_64`
   double hashing, sized at 10 bits per distinct word rounded up to a
   power of two, ~1% false-positive rate) populated from every
   identifier-like token (starting with a letter, `_`, or `$`, stripping
   Kotlin backticks, keywords included so soft keywords are never
   dropped). It also adds the name in each Kotlin short template entry,
   without its dollar prefix or backticks, and the functions each Kotlin
   operator token can call by convention
   (`vlie_resolve::operator_functions`: `plus` and `unaryPlus` for `+`,
   `get` and `set` for `[`, `contains` for `in`), because a file that
   writes `a + b` never spells `plus`. For the same reason it adds the
   functions that a `for` loop, a `by` delegate, a destructuring
   declaration and a call of a value can call (`SPC-0270`).
2. **Semantic confirmation (`REQ-7433`)**:

- For types and members, `usages::for_key` scans the validated archive
  for the target `SymbolId::index_key` while the list's stamp holds
  (`SPC-0270`). It emits only matching ranges and reference kinds. A
  stale or missing archive falls back to the in-process confirmed keys
  of the file. The key index is built from `file_references`, sorted by
  stable usage key, and read by binary search. It contains only owned
  keys, ranges, and reference kinds. The per-file Salsa slot depends on
  the file's own text, language, path, target versions, and the
  workspace declaration fingerprint. Both `file_usages` (base LRU 128)
  and the confirmed-reference slots (base LRU 4096) are LRU-bounded and
  sized or flushed by `MemoBudget`. A comment or method-body edit in
  another file leaves its slot valid. A declaration change invalidates
  the slot conservatively, and persisted closure-stamped lists can still
  answer without resolution.
- For `DefKind::Local` (which has no `SymbolId`), it reads
  `file_references(db, source)` directly.

1. **Deterministic output** groups hits by file in source order. The
   search emits each physical path, range and reference kind once across
   compilation views for reference delivery. File moves use the same
   semantic search with each view's hits retained until package and
   import actions are collected (SPC-0266).

#### Word-filter design rationale

Word-level pre-filtering followed by semantic confirmation is chosen
over lazy on-demand Salsa resolution alone (lower memory, but slower for
high-frequency Java and Kotlin find-references on large files), lazy
semantic scanning (correct by construction, but slow on large
workspaces), and a full scan with no reference index (viable only at
smaller scale). Per-file identifier Bloom filters (`WordFilter`) serve
find-references narrowing, whereas per-module trigram postings
(`text_search.rs`) serve workspace regex search.

Maintaining the word index costs extra disk and memory and must stay
synchronized with every file change; an index match is never itself a
result (`REQ-7433`), because each hit needs a resolved reference from a
current archive or a fresh semantic query.

### Per-file semantic indexing (`file_references` and `file_usages`)

- **`file_references`**
  (`crates/analysis/vlie-analysis-references/src/references.rs`) indexes
  one file revision by owned declared-view `DefKind` keys. The query
  retains ranges and symbol identities, with no syntax nodes or tokens,
  and uses the inference and declaration dependencies of that file. Both
  editor features and diagnostic-stage queries read this index. A
  workspace check can read each file of interest through
  `SemanticContext::reference_index`, which requests reference
  extraction and its resolution dependencies without requesting the
  file's diagnostic stages. Kotlin type references and imports that name
  type aliases use `DefKind::TypeAlias` and the alias usage key. The
  services and providers that the `uses` and `provides` directives of a
  Java module declaration name are type references, with the packages
  that qualify them; the packages and modules of the other directives
  aren't in the index.
- **Documentation references**: The same index records resolved Kotlin
  KDoc links and Javadoc references by their declared-view symbol and
  range. Resolution uses the scope of the documented declaration, as
  document-link navigation does (`SPC-0282`), including explicit KDoc
  overload signatures. Javadoc references come from the file's
  `doc_reference_targets` table (`SPC-1828`). The index exposes code
  uses through `of` and `iter`, documentation uses through
  `documentation_of` and `documentation`, and both kinds of symbol
  through `mentions` and `symbols`. Editor reference search and the
  persisted usage projection use the code references.
- **Body references**: Walks every body in
  `navigation::file_bodies(db, file)` (including Java annotation
  element-value bodies per `REQ-1334`), reading `spelling::resolutions`
  (path, field, method-ref, call, constructor, type-name, and
  value-callee resolutions from `vlie_inference_bodies::inference`) and
  `spelling::operator_resolutions`. Each reference records
  `ReferenceKind::Write` if the CST expression is the LHS of an
  assignment (`ASSIGN_EXPR`, `KT_ASSIGNMENT_STMT`) or the operand of
  `++`/`--`, and `ReferenceKind::Read` otherwise. An operator that calls
  a function by convention records `ReferenceKind::Operator` at the
  operator token. A construct that calls one without naming it records
  the same kind at the source `BodySourceMap::convention_sites` gives:
  the `by` of a delegated property for `provideDelegate`, `getValue` and
  `setValue`; the iterable of a `for` loop for `iterator`, `hasNext` and
  `next`; the entry of a destructuring declaration for its `componentN`;
  and the callee of a call of a value for `invoke`, which is the value's
  name where the callee has one and the whole callee where it has none.
  `spelling::convention_resolutions` reads what each site calls. A
  property a Kotlin class's `ClassInit` body declares as a binding, in
  the class body or by a `val`/`var` primary-constructor parameter, is
  mapped by `navigation::class_property` to the class's
  `DefKind::Property`, so its uses in other properties' initializers and
  `init` blocks are references of the property. A Kotlin assignment
  target is inferred like any other operand, so it is a `Write`
  reference. A Kotlin short template entry such as `"$size"` contributes
  a read at the identifier range after the template prefix, using the
  symbol inferred for that entry. A package-qualified Kotlin source
  property is indexed by the member of the declaring file facade that
  inference resolves.
- **Argument labels**: the label of a named argument in Kotlin is a
  `ReferenceKind::Read` of the parameter it passes, so definition, find
  references, highlights and rename agree on it. A `val` or `var`
  constructor parameter, and the parameter of a data class's `copy`, is
  the property. The callee is the function or constructor inference
  selected, a local function included; for a superclass or `this(...)`
  call, the constructor overload selection picks, by argument names,
  arity and types (`InferenceResult::delegated_constructor`), and none
  where it picks no single one. An annotation's label names a parameter
  of the annotation class, or the element of a Java annotation type. A
  library callee has no parameter declaration, so its labels are no
  references. Each label looks up its unquoted name in a parameter
  index. When declarations repeat a name, the first resolved symbol
  wins. For nonlocal callees a separate Salsa query holds the index, so
  an edit that keeps the parameters recomputes no caller's index. It
  keeps at most 512 callees, or the session's memo budget.
- **Parameter search scope**: a Kotlin parameter that is no property is
  a `DefKind::Local` searched in every file that can see its function,
  or for a constructor its class, where its labels are. A `val` or `var`
  constructor parameter is searched wherever its class is visible, even
  when the property is private, because a caller of the constructor
  labels it. A local function's parameter stays in its file.
- **Smart-cast ranges**: `FileReferences::smart_casts` yields the name
  ranges a smart cast narrows, for semantic tokens (`SPC-0320`).
  `body_references` derives them body by body: for each expression in
  `InferenceResult::smart_casts` (`SPC-0560`) it records the name token
  of each symbol the expression resolves to. The implicit `it`, read or
  called, names no symbol, so its own `it` token is recorded instead.
  The ranges are no references, and `file_usages` doesn't store them.
- **Value nullness**: in a Kotlin file, `FileReferences::nullness`
  yields, for each name of a local, field, property or function whose
  expression has a nullable or a platform type, that type's nullness,
  for semantic tokens (`SPC-0320`). The callee of a call of a value has
  none.
- **Per-walk cost**: The walk lists each symbol's `Spellings` once per
  file and builds a syntax node only for an expression that resolves to
  a symbol, so its cost follows the file's size and its distinct
  symbols. Semantic tokens read this index on each request after an edit
  (`REQ-1380`).
- **Alias expression references**: The written classifier, constructor
  call or class literal is paired with the class inference selects. When
  the name denotes an alias, its token contributes a
  `ReferenceKind::TypeRef` of `DefKind::TypeAlias`. Annotation names and
  imports use the same alias identity.
- **Aliases of functions and constructors**: A Kotlin use of a function
  or property by the name an `import p.f as g` gives it isn't a
  reference, because it doesn't spell the name, and neither is a Kotlin
  call or callable reference of a constructor by a typealias of its
  class, in any file. `aliased_references` gives these uses to a rewrite
  that edits calls (`SPC-0370`).
- **Type and import references**: Walks non-nested type references and
  imports segment by segment with `qualified_symbol`, emitting
  `ReferenceKind::Import` or `ReferenceKind::TypeRef`. The enclosing
  class path and header declaration identity are those of navigation,
  including unnamed Kotlin companions (`SPC-0600`). An import's last
  name also emits a `ReferenceKind::Import` for each member or top-level
  function and property it imports, every overload
  (`navigation::imported_callables`), those that the named class
  inherits included: `import static p.B.bar` is a reference of the `bar`
  that `B` inherits from `A`. It is none of an instance member `bar` of
  either class, which no import of a class member names.
- **Annotation references**: Each segment of a Java or Kotlin
  annotation's name emits a `ReferenceKind::TypeRef`, and the key of a
  Java `key = value` element a read of the annotation type's method,
  resolved as `navigation::in_annotation` does for a request at that
  name (`SPC-0280`).
- **`file_usages`** (`crates/ide/vlie-ide-symbol-queries/src/usages.rs`)
  projects non-local references in the file's declared class view into
  `FileUsages { stamp, usages }` keyed by `SymbolId::index_key`
  (`SPC-0270`). JVM member keys include the binary owner, raw JVM name
  and complete erased descriptor, so a member present in multiple
  archives matches uses through each copy. Kotlin properties and their
  JVM accessors share the property's JVM signature key. Mapped built-in
  members use the equivalent JVM owner, name and erased descriptor.
  Other metadata-only members use their unique erased signature; only
  ambiguous overloads retain archive-specific slot identity. Library
  type usage keys match across copies by binary name. Resolving a
  library location identity uses the binary owner and its selected
  archive's declared class segments, preserving literal dollars in Java
  class names. `UsageIndex` stores the lists in LMDB `Table::Usage`
  (format version 25), including Kotlin operator, convention and
  constructor uses, alias expressions, annotation names and the types of
  module directives, with separate keys for compilation views of a
  shared source. The value under a key is a `StoredUsages`: one
  `FileUsages` per declaration state, each with the checkouts that claim
  it (`SPC-0175`). A reader takes the list whose `stamp` equals the
  current fingerprint, whichever checkout stored it, and treats the
  value as stale when there is none.
- Usages are keyed by `SymbolId::index_key` rather than `DefKind`
  because `DefKind` contains process-local Salsa interned IDs that do
  not survive restarts; locals are excluded from `Table::Usage` because
  only their declaring file can name them.
- `usage_counts_for` leaves `ReferenceKind::Operator` out, because
  completion ranks the names a project writes.
- `for_key` and `usage_counts_for` read current `FileUsages` directly
  from the memory map. Callers that need completion contexts use
  `file_usages`, which deserializes a matching archive without running
  inference. On a missing or stale archive, reference searches read the
  in-process confirmed keys, while usage collection reads `file_usages`.
- When absent or stale, `file_usages` recomputes through
  `vlie_analysis::references::file_references_with_contexts`, which also
  gives each use a `UsageContext { receiver, expected }` for completion
  ranking. Only this path computes contexts: `file_references` and its
  memo hold none.
- A declaration edit makes stale the stored lists of the edited file and
  of the files that reach its declarations through the names they spell,
  which include every transitive subtype, before or after the edit. An
  edit that reaches a type a classpath archive or an extension names
  makes every list stale. A list with a dependency those names are not
  known to lead to, such as a static import of a workspace type's
  member, is stale after any declaration edit. `SPC-0270` defines the
  closure and the `Stamp`. Background aggregation omits invalid archives
  for unopened files; explicit reference searches resolve and confirm
  those files on demand through the context-free index.
- The LSP collector (`REQ-3988`) runs after indexing, on document open
  and close, on save, and when edits pause. It writes missing content
  indexes for saved files and missing or stale usage lists for saved
  open files in batches, refreshes changed persisted handles and updates
  `CompletionStats` only when counts change, and calls `db.gc_sweep`
  when either changes (`SPC-0175`). `vlie check` does not compute or
  persist usage lists. Background collection workers take one permit for
  each canonical workspace folder, in canonical path order, and check
  revision cancellation while waiting. Collectors with a folder in
  common cannot collect simultaneously, even across builds using
  separate store formats in the same user cache.

### Cross-language spellings and declared-view identity

`vlie_analysis::spelling` and `vlie_analysis::symbol::declared_symbol`
unify Java and Kotlin references so definition, find references,
document highlights, and rename agree (`REQ-1336`, `REQ-9905`,
`REQ-9929`):

- **Spelling collection**: `Spellings::of_in` reads the symbol in the
  file or archive view that supplied its member index and collects its
  declared name, every JVM-projected name from `vlie_def::jvm_names` for
  Kotlin source declarations (`FooKt` / `@file:JvmName`,
  `get*`/`is*`/`set*` and `@get:JvmName`/`@set:JvmName`, `@JvmField`,
  `Companion`, `INSTANCE`, `@JvmStatic`, `@JvmOverloads`, `@JvmName`),
  including the complete module-suffixed function and accessor names
  recorded by `JvmProjection`, the Kotlin synthetic property names of a
  Java accessor (`name` for `getName`, and `open` and `isOpen` for
  `setOpen`), which a Kotlin override of a Java accessor has too, and
  the Kotlin metadata name of a bytecode function with a mangled JVM
  name.
- **Declared-view identity**: Every resolution read from a Java file
  viewing Kotlin source passes through `symbol::declared_symbol`,
  mapping JVM-projected members (such as `setSize`, `Outer.make`,
  `Outer.NAME`, `Reg.INSTANCE`, or `BoxKt.topIt`) back to the underlying
  Kotlin declaration in `navigation::symbol_view`.
- **Token selection (`spelling::name_token`)**: Extracts the exact
  identifier token by role:
- `NameRole::Use` skips argument lists, type arguments, lambdas, and
  class bodies and takes the **last** matching identifier (so `a.m(m)`
  selects the callee `m` and `new Foo` selects `Foo`). A legacy Java
  `yield(yield)` call stored as a `YIELD_STMT` selects the direct
  identifier token naming the method, outside its parenthesized
  argument.
- `NameRole::Declaration` skips types, modifiers, and annotations and
  takes the **first** matching identifier (so `Foo foo = foo` selects
  `foo`).
- One skip list cannot serve both roles because the type a use must read
  is the type a declarator must skip. `navigation::header_name`
  intentionally remains separate for outlines and library documents
  where no `DefKind` or `Spellings` exists.
- **Operator selection (`spelling::use_token`)**: A use is the name
  `name_token` finds (`UseToken::Name`) or, in a Kotlin operator
  expression, the operator that calls the function
  (`UseToken::Operator`). An operator is a use of the function when it
  can call one of that name: the operator between two operands, a prefix
  or postfix operator, the `in` of `in` and `!in` and of a `when`
  condition, `..` and `..<`, the `[` of an index expression, and the
  operator of a compound assignment, for the assignment or the value
  function inference selects. The `[` of `a[i] += v` and `a[i]++` is a
  use of `get` and `set`, and go to definition takes `get`. `==` and
  `!=` record no use of the functions they call. Destructuring, `for`
  loops, property delegates and calls of values write no operator, and
  record their uses at their convention sites (**Body references**). A
  function that `operator_resolutions` holds is matched only against an
  operator token (`spelling::operator_use`), never a name, so a variable
  spelled `invoke` isn't a use of the `invoke` it reaches by that name.
- **Shared resolution invariant (`REQ-9929`)**: For ordinary identifier
  tokens, both `navigation::symbols_at` (`in_body`) and
  `references::file_references` (`body_references`) share the inference
  resolution lists in `spelling.rs`: `raw_resolutions` (including
  `constructor_resolution` on Java `new` expressions and Kotlin
  constructor calls, and `update_setter` on the target of a Kotlin `++`,
  `--` or compound assignment, which is a use of the Java getter and of
  the setter) and `operator_resolutions_of` on Kotlin operators. A
  Kotlin safe call `k?.name` resolves as the access or call inside it.
  Both normalize the symbols to the declared view with
  `spelling::declared` and match the token via `Spellings::of_in` and
  `use_token` or `operator_use`, so definition, find references,
  highlights, and rename agree on what those expression names denote.
  The matcher strips Kotlin identifier backticks before comparing a
  token with a symbol’s spellings. A Kotlin operator, an index
  expression and an `in` condition name their function with no
  identifier, so the operator token is the use and an operand spelled
  like the function isn't one. Rename refuses a function an operator
  calls (`SPC-0360`). An infix call's name is its middle identifier. The
  call `v()` of a value names the value: a member through
  `call_resolutions`, a local through `InferenceResult::value_callee`,
  as lowering gives the callee no expression of its own. Find references
  on the value's `invoke` answers the same range from the call's
  convention site. Of the convention sites, only the `by` of a delegated
  property selects its function for definition and highlights,
  `getValue` first; at any other site the source names something else,
  which the cursor selects.
- **Kotlin constructor calls**: The callee identifier is a read of the
  selected constructor. Each overload has its own uses across Kotlin and
  Java source. An implicit default construction names its class. A
  constructor of a Kotlin source class uses the class name as its
  declaration reference. References of a source class include the uses
  of its constructors as type references, deduplicated against existing
  type references. Document highlights use the same class and
  constructor name ranges. Incoming calls use the selected constructor's
  read references.
- **Document highlights**: `vlie_ide_symbol_queries::highlights` marks
  the same-file uses from `file_references` together with the same-file
  declaration focus range (`def_target`), falling back to lexical
  same-text identifier matching only when no name resolves (or in a
  library document whose body is not analyzed).

### Performance targets

Nightly checks validate Java private-symbol references using the
facts-derived positions and answer validation in SPC-0830. The
exact-answer reference scenario also checks package-private and common
public results. Manual benchmarks measure the Java private-symbol target
at p95, the package-private and common public symbol targets at p95 for
repeated searches on generated Java, Kotlin, and mixed workspaces, and
the first complete common-public answer after indexing the fixed
2,000-source mixed workspace. They also record the open, index, and edit
latencies. The stable `vlie_service::references` logging target reports
candidate, archive, resolution and result-delivery times, and counts of
candidate probes, archived, cached, and freshly resolved file searches.

| Scope                                                         | Target                       |
| ------------------------------------------------------------- | ---------------------------- |
| Private symbol                                                | Under 20 ms (`REQ-3900`)     |
| Package-private symbol                                        | Under 50 ms (`REQ-1339`)     |
| Public symbol with common name                                | Under 200 ms (`REQ-1340`)    |
| First common public search after indexing the mixed benchmark | Under 5 seconds (`REQ-1338`) |

## Failure paths

| Condition                                                          | Result                                                                                                                                                                                                                       |
| ------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Cursor on no symbol, or unnamed symbol (`Spellings::of` is `None`) | `null` (LSP) / `[]` (service)                                                                                                                                                                                                |
| Single-file body edit                                              | The search rebuilds the edited file's word filter and confirmed keys as needed. Unchanged files use their valid stored lists or existing confirmed keys.                                                                     |
| Declaration edit                                                   | Makes stale the `file_usages` of the files whose closure holds the declaration, and of the files stamped with `workspace_declaration_fingerprint`, and invalidates in-process confirmed keys, which are recomputed on demand |
| Salsa cancellation mid-request                                     | Unwinds `salsa::Cancelled`; `vlie_lsp::executor` reruns after document edits and internal changes, including workspace reloads, on the new snapshot (`SPC-0260`)                                                             |
