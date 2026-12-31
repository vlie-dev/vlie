---
id: SPC-0700
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-3005,
    REQ-3006,
    REQ-3007,
    REQ-3008,
    REQ-8361,
    REQ-8491,
    REQ-8492,
    REQ-6216,
  ]
---

# The declaration model

## Status

| Aspect                    | State                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation status     | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Owning crates and modules | `vlie-salsa` (`core_types.rs`, `interned.rs`), `vlie-def` (`item_tree.rs`, `ast_ids.rs`, `decl_provider.rs`, `decl_provider/{types,item_nav,source,source_supertypes,source_facade,method_type_params,mapped_types,bytecode,bytecode_supertypes,bytecode_mapping,type_decl,member_index,kotlin_api,kotlin_builtins,kotlin_builtins_members,kotlin_types,schema}.rs`, `decl_queries.rs`, `decl_queries/{source_index.rs, visibility.rs, facades.rs, method_owners.rs, nested_types.rs, archive_views.rs}`, `jvm_projection.rs`, `jvm_projection/{class,members,types,value_classes,wildcards}.rs`, `jvm_names.rs`, `extensions.rs`, `extensions/{host,config,convert,apply}.rs`, `override_visibility.rs`, `override_visibility/signature.rs`, `api_model.rs`, `api_declarations.rs`, `expect_actual.rs`, `actuals.rs`, `serialization.rs`, `source_nullability.rs`, `persist.rs`), `vlie-hir` (`def_id.rs`, `lib.rs`), `vlie-stubs` (`class_stub.rs`, `queries.rs`, `disk_cache.rs`), `vlie-store` (`lib.rs`), `vlie-ext-abi`, `vlie-starlark`, `vlie-workspace`, `vlie-service` (`symbol.rs`, `library.rs`, `workspace_symbols.rs`) |

## Scope

This specification defines the cross-cutting declaration model that
turns workspace source files and classpath bytecode into uniform
declarations consumed by name resolution, type inference, semantic
checks, and IDE services. It owns the declaration identifier taxonomy,
the view-scoped declaration boundary, cross-language presentation rules,
synthetic member augmentation, and declaration persistence.

Detailed contracts for individual components live in sibling
specifications: per-file `ItemTree` extraction (`SPC-0710`), the
`DeclProvider` trait and declaration queries (`SPC-0720`), bytecode
stubs and Kotlin `@Metadata` decoding (`SPC-0730`), classpath indexing
and the stub cache (`SPC-0740`), the persistent LMDB store (`SPC-0175`),
and symbol indexing (`SPC-0270`). Name resolution (`SPC-0600`), HIR
lowering (`SPC-0610`), and type representation (`SPC-0500`) are out of
scope.

## Boundary

Semantic phases read declarations through `vlie-def`'s query boundary
rather than inspecting raw source trees or `.class` files directly
(`REQ-3006`).

- **Origins (`DeclOrigin`):** `vlie-salsa::DeclOrigin` distinguishes
  `Source(FileId)`, `Bytecode` (keyed by binary name alone across
  compilations), `Anonymous`, `Local`, `MethodTypeParams`,
  `BytecodeMethodTypeParams`, `InnerMethodTypeParams`, `Schema`, and
  `Error`. The `Schema` origin describes a Kotlin compiler-plugin schema
  produced at a source expression. The body location, producing call's
  occurrence index in the body's expression arena, and ordered column
  names identify its declaration. Its element types are arguments of the
  applied schema type. The declaration is derived from expression
  analysis and lives outside `ItemTree`. A source shift does not change
  this identity; a change to the column names produces a new schema.
- **Declaring file (`declaring_file`):** A file of a Kotlin
  multiplatform source set has one view (`FileId`) in the source set
  that owns it and one in each compilation that refines that set.
  `vlie_salsa::declaring_file(db, file)` maps a refining view to the
  view of the least refined compilation it refines along
  `kmp_depends_on`, and any other file to itself. `TypeId::new` names
  the declaring file in every origin that carries a `FileId`, so a view
  mints no identity of its own (`REQ-2547`). The generated constructor
  `TypeId::new_raw` is banned in `clippy.toml`. Views of a root that
  unrelated compilations compile, such as a multi-release variant, stay
  separate, because each compilation builds its own classes from it. The
  map reads file paths and refinement edges and no file text, so an edit
  leaves it valid. A check whether a declaration is in the file being
  read compares with `same_declaring_file`, as the reader's `FileId` can
  be a view. The Java checks use `SemanticContext::declares` for it, and
  an editor request matches the declaration at the cursor by its
  declaring file, so definition, references, highlights and rename work
  from any view. A workspace with no refinement edges returns each
  file's own identifier directly. In a workspace with refinement, the
  file-compilation input keys the memoized declaring-file map. The
  shared-source index groups nonempty logical paths in workspace order
  independently of declaration ownership. The
  `vlie_salsa::physical_views` lookup returns all views of a physical
  source, including unrelated compilations, and a singleton for a file
  without shared views. The declaring-file map reads this same index
  before applying the refinement relation.
- **Providers (`TypeDecl`):** `vlie-def` wraps one provider in
  `TypeDeclKind` alongside a shared, lazily initialized
  `OnceLock<MemberIndex>` (`all`, `by_index`, `by_name`,
  `by_kotlin_name`, `by_java_name`, `kotlin_entries`); `TypeDecl::eq`
  compares the type index and the provider's contents, never the member
  cache (`SPC-0720`). Implemented providers are `SourceTypeDecl`,
  `BytecodeTypeDecl`, `SourceFacadeDecl`, `KotlinBuiltinDecl`,
  `MethodTypeParamsDecl`, `BytecodeMethodTypeParamsDecl`, `SchemaDecl`,
  and `ErrorDecl`. A schema declaration represents a nominal interface
  with one type parameter per ordered column. Column index `i` has
  property member indices `2 * i` for the scalar row view and
  `2 * i + 1` for the column view (`DataColumn<T>`). Both slots share
  the same column element type parameter. The producing body's inference
  result records each column's name expression or originating schema
  member. Navigation follows this provenance and reads the current
  original expression range from the body source map. `SchemaDecl` has
  no item-tree `SourceLocation` because item-tree declaration IDs skip
  bodies. `TypeDecl::bytecode_method_class_type_params` exposes a
  bytecode method's declaring class identity and type parameters from
  the method owner's exact archive copy, so its generic bounds resolve
  against that class.
- **View-scoped reads (`ClassViewKey`):** Every declaration read that
  depends on classpath shadowing or source language passes a
  `ClassViewKey`, combining:
- a `LibraryView` selecting the pool's first copy
  (`ClassViewKey::POOL`), a projected archive selection, or an interned
  compilation for Java (`LibraryView::Compilation`) or Kotlin
  (`LibraryView::KotlinCompilation`, reading
  `Compilation::kotlin_platform` when set); declarations retain this
  compilation-and-platform choice as a `CompilationView` so nested type,
  bound, and supertype lookups preserve the reader's platform, and
- a `SourceView` (`Declared` for each file's own declarations and for
  all Kotlin callers; `Jvm` for Java files reading Kotlin source through
  `jvm_projection` and bytecode without Kotlin-only members).
- **Mixed-compilation memoization trade-off**: Java and Kotlin files in
  a mixed compilation carry distinct `ClassViewKey`s (`SourceView::Jvm`
  vs. `SourceView::Declared`), duplicating view-keyed memoized reads of
  shared library classes (single-language compilations pay nothing).
- **Entry points:** `declarations_in(db, key, file)` returns the file's
  `ItemTree` in `key`'s view (`jvm_projection` for Kotlin read from
  Java; `source_declarations` otherwise). `type_decl(db, type_id)`
  resolves a `TypeId` in the default pool/declared view;
  `type_decl_in(db, key, tid)` and `type_decl_from(db, from, tid)`
  resolve it in the caller's view. `workspace_type_index(db)` indexes
  source top-level types and Kotlin source facades, while
  `resolve_type_id(db, package, name)` checks `workspace_type_index`
  first and falls back lazily to `classpath_type_id`.
- **Supertype traversal** uses
  `vlie_infer::supertypes::parameterized_supertypes` for both source and
  `BytecodeTypeDecl` chains. The selected `ClassViewKey` governs both
  the tracked `supertypes_in_view` query and the untracked walk for
  types containing invocation-local captures (`SPC-0510`).

- **Declaration-level hierarchy queries** in `vlie-resolve` answer the
  direct supertypes, whether they are complete, and the declared or
  inherited member types of a `TypeId` in the reader's view (SPC-0600).
  A declaration holds its supertypes as written references. Source
  hierarchy resolution reads them with the imports of the declaring
  file, and bytecode hierarchy resolution reads the declaration's stub.

### Boundary failure paths

- An unhandled `DeclOrigin` (including `Local`, `Anonymous`, and
  `InnerMethodTypeParams`), a missing `FileId`, or a missing class path
  in `type_decl` resolves to `TypeDecl::error(0)` wrapping `ErrorDecl`
  (zero members, empty FQN), so downstream callers degrade safely
  without panicking.
- Type inference reads local and anonymous class members and supertypes
  directly through `vlie_hir::local_or_anon_members`,
  `vlie_hir::class_type_params`, and
  `vlie_infer::supertypes::direct_supertypes` (`SPC-0720`).

## Behaviour

Data classes expose `componentN` and `copy` for their constructor
properties. Enums expose `values`, `valueOf` and `entries`, and supply
themselves as the type argument to their implicit `Enum` superclass
(`kotlin.Enum` in Kotlin declared views, `java.lang.Enum` in Java and
JVM-projected views). These declarations use the source class or
corresponding constructor property for navigation.

Kotlin declarations preserve primary constructor properties, explicit
accessors, initializer blocks and type-alias modifiers. The declaration
model records a getter's written return type and exposes it as the
property signature when there is no written property type, initializer,
or delegate. Property records distinguish the availability of a setter
from an explicit setter declaration. Function types retain context
parameters, receiver and suspension. A definitely non-null type wraps
its underlying type. Source declarations distinguish value classes and
functional interfaces and supply implicit Kotlin supertypes for classes,
enums and annotations.

```mermaid
flowchart LR
 Src["Source file (Java / Kotlin)"] --> Diet["Diet CST (vlie-parser)"]
 Diet --> IT["ItemTree (vlie-def::queries::item_tree)"]
 Store["LMDB workspace store (vlie-store)"] <--> IT
 IT --> Nullability["normalized_java_declarations (vlie-def::source_nullability)"]
 Nullability --> Ext["java_declarations (vlie-def::extensions + ExtensionHost)"]
 IT --> JvmProj["jvm_projection (vlie-def::jvm_projection)"]
 Ext --> Boundary["ClassViewKey + type_decl_in / declarations_in"]
 JvmProj --> Boundary

 CP["Classpath (JAR / jimage / ct.sym)"] --> Nullability
 CP --> Stub["ClassStub (vlie-stubs::lookup_class_stub)"]
 StubCache["LMDB stub cache (vlie-stubs::disk_cache)"] <--> Stub
 Stub --> Boundary

 Boundary --> Consumers["vlie-resolve, vlie-infer, vlie-analysis, vlie-service"]
```

### Declaration and symbol identifiers

Downstream phases identify declarations through a layered set of IDs
matched to their lifetime and scope:

| Identifier         | Crate and module          | Meaning                                                                                                                      | Salsa-interned?            |
| ------------------ | ------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | -------------------------- |
| `TypeId<'db>`      | `vlie-salsa::interned`    | Canonical identity of a type (`DeclOrigin` + `FqName`)                                                                       | Yes (`#[salsa::interned]`) |
| `MemberId<'db>`    | `vlie-hir::def_id`        | Member within a type (`owner: TypeId<'db>`, `index: u32`)                                                                    | No (`Copy` struct)         |
| `MemberId`         | `vlie-salsa::interned`    | Owner-index pair (`owner_id: u32`, `index: u32`)                                                                             | No (plain struct)          |
| `DefId<'db>`       | `vlie-hir::def_id`        | Any definition via `DefKind<'db>` (type, type alias, function, field, property, constructor, local, type parameter, package) | No (plain struct)          |
| `FunctionLoc<'db>` | `vlie-hir::lib`           | Key for a lowered body (`file`, `item_loc`, `member_index`, optional `inner_path` of `InnerStep`s)                           | Yes (`#[salsa::interned]`) |
| `ItemLoc`          | `vlie-def::decl_provider` | Structural path to a class inside an `ItemTree` (`top_level: u32`, `nesting: Box<[u32]>`)                                    | No (plain struct)          |
| `FileAstId`        | `vlie-def::item_tree`     | Pre-order declaration index within a single file (`pub struct FileAstId(pub u32)`)                                           | No (`Copy` `u32` newtype)  |
| `SymbolId`         | `vlie-service::symbol`    | Persistent, cross-request JVM-key identity (`key` such as `p/Box#put(I)` plus optional hex `archive` hash)                   | No (serializable struct)   |

Kotlin type aliases have a `TypeAliasLoc` identity, which holds a source
file and item slot, a source class and member slot, or a library class
and metadata slot. The definition kind `TypeAlias` carries this
location. Source aliases in refining views use the declaring file; the
declaration model and script declaration model both expose the library
alias's recorded visibility, and the script declaration model exposes
its recorded `Deprecated` annotation.

Declaration lookup keys on `TypeId` (`REQ-3007`), and single-request
navigation, references, and rename identify definitions by `DefId` /
`DefKind` (`REQ-3008`), while stored indexes and client round-trips
serialize `SymbolId`. `DefId` carries `TypeId`, positional
`MemberId.index` / `TypeParam.index`, and `FunctionLoc` (`ItemLoc` +
`member_index`) rather than `FileAstId` directly: it stays stable across
body-only incremental edits (`REQ-8361`), whereas structural member or
type-parameter insertions shift positional indices and
cross-edit/persistent identity is owned by `SymbolId`.

- **Why `DefId` is not Salsa-interned**: `DefId<'db>` is a plain struct
  deriving `Clone, PartialEq, Eq, Hash` rather than `#[salsa::interned]`
  because `DefKind<'db>` already wraps Salsa-interned handles
  (`TypeId<'db>`, `FunctionLoc<'db>`) or small keys (`u32`, `u16`,
  `BindingId`); adding a second Salsa interning table adds indirection
  and table overhead for marginal benefit even though Salsa supports
  interning lifetime-parameterized types (as `vlie-types` does for
  `Type<'db>`). Because `DefId` is not interned, equality and hashing
  compare `DefKind` structurally, every `DefKind` variant must derive
  `PartialEq, Eq, Hash`, and `size_of::<DefId>` stays `<= 16` bytes
  (enforced in `crates/vlie-hir/src/tests.rs`).
- **Revision-local `DefKind::Local`**: `DefKind::Local` is scoped to a
  single `inference` revision (`REQ-2621`) because re-lowering a body
  can renumber `BindingId` indices. Storing or comparing a
  `DefKind::Local` beyond the inference revision (and Salsa-tracked
  queries directly invalidated by that body's
  `function_body`/`inference`) that produced it is a defect; persistent
  and cross-request structures (`SymbolId`, `FileUsages`) exclude
  `DefKind::Local`.

### Cross-language presentation

At the declaration boundary and language-view adapters, declarations
adapt to the calling language (`REQ-3005`). Kotlin callers always read
`SourceView::Declared`, so `jvm_projection` applies strictly to Java
callers. Hover and signature help render library signatures in the
requesting file’s language using the declaration model and Kotlin
metadata (`SPC-0310`). Java hover retains the JVM member identity for
signature rendering and uses its declared-view identity for source
navigation and documentation.

| Source or bytecode construct                  | Other-language view                                                                                                                                                                                              | Owning mechanism                                                                                                                             |
| --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Kotlin property `foo`                         | Java getter `getFoo` / setter `setFoo` (or static/instance field for `const`, `@JvmField`, `lateinit`, and companion backing fields)                                                                             | `vlie-def::jvm_projection` + `jvm_names`                                                                                                     |
| Kotlin `object` / `companion object`          | Java `final` class with `public static final INSTANCE` field; outer class gains `Companion` (or named) static field, `const`/`@JvmField` static fields, and `@JvmStatic` static copies                           | `vlie-def::jvm_projection`                                                                                                                   |
| Kotlin top-level functions and properties     | Static members of synthetic `FileKt` (or `@file:JvmName` / `@file:JvmMultifileClass`) facade class                                                                                                               | `vlie-def::jvm_projection`, `source_facade_classes`, `SourceFacadeDecl`                                                                      |
| Kotlin `@JvmOverloads` functions/constructors | Additional overloaded Java methods/constructors appended after Kotlin slots                                                                                                                                      | `vlie-def::jvm_projection`                                                                                                                   |
| Kotlin `suspend` functions                    | Projected with a trailing `kotlin.coroutines.Continuation<? super R>` parameter and `java.lang.Object` return type. Written Kotlin `Nothing` uses `Continuation<?>` and `Nothing?` uses raw `Continuation`.      | `vlie-def::jvm_projection`                                                                                                                   |
| Kotlin types read from Java                   | Non-null primitives unboxed (`Int` → `int`), nullable/type-arg primitives boxed (`Integer`), mapped collections (`kotlin.collections.List` → `java.util.List`), `Nothing` → `Void`                               | `vlie-def::jvm_projection` + `vlie-infer::java_view`                                                                                         |
| Java field / getter-setter read from Kotlin   | Java field exposed as property; Java getter/setter pairs exposed as synthetic properties; JVM primitives viewed as Kotlin primitive classes (`int` → `kotlin.Int`)                                               | `vlie-infer::kotlin_view`, `vlie-resolve`, `vlie-infer`                                                                                      |
| Java platform type (`T`)                      | Flexible type (`T!`) carrying `Nullability::Unknown`, normalized across Java nullability and mutability annotation families with per-compilation `strict`/`warn`/`ignore` modes (`java_member_nullability_info`) | `vlie-types::nullability` + `vlie-types::mapping`, `vlie-def::source_nullability`, `vlie-stubs::nullability`, `vlie-infer::java_nullability` |
| Compiled Kotlin library properties            | `MemberKind::Property` decoded from `@kotlin.Metadata` and linked to accessors and backing field                                                                                                                 | `vlie-stubs::kotlin_metadata` (`REQ-9890`)                                                                                                   |

Key `jvm_projection` invariants:

- **Internal JVM names**: The owning compilation's
  `KotlincOptions.module_name` supplies the suffix `$module` for
  internal Kotlin member functions and property accessors read from
  Java. The module name retains Unicode letters, ASCII digits and
  underscores, replacing other characters with underscores. Top-level
  members, fields, `@PublishedApi` members and explicit `@JvmName` names
  have no internal suffix. A setter uses its effective visibility,
  including visibility inherited from the overridden setter. Functions
  inherit visibility from the matching parameter signature. The module
  suffix follows any value-class hash. A missing module name is
  represented by `None` in `JvmProjection`, and the member keeps its
  unsuffixed name. Compiler-option changes invalidate the projection.
- **Slot preservation**: Kotlin classes keep their `ItemLoc` and
  existing members keep their slot indices. When a Kotlin member has no
  JVM member at its own slot (such as a companion `@JvmField` lifted to
  the outer class, an annotation constructor, or a `typealias`),
  `jvm_projection` places a hidden `MemberItem::Initializer` placeholder
  in that slot so subsequent member indices never shift.
  Kotlinc-generated extras (setters, static copies, overloads,
  `INSTANCE`/companion fields, and file facades) are appended after the
  class's Kotlin members, carrying the originating Kotlin `FileAstId`.
  `vlie_def::declared_member` maps any JVM-view member index back to its
  declared-view `DeclaredMember` for navigation, references, hover, and
  rename.
- **`MethodTypeParams` indexing**: `DeclOrigin::MethodTypeParams` always
  indexes the Kotlin `ItemTree` (via `vlie_def::method_type_param_owner`
  / `declared_member_loc`), even for appended or facade methods produced
  by `jvm_projection`.
- **Single-file `TypeMapper` shadowing**: Unqualified names such as
  `Int` or `List` map via Kotlin default imports unless shadowed by a
  class or `typealias` declared in the same file or by an explicit
  import. Because `jvm_projection` operates per file, a same-package
  class in another file sharing a Kotlin built-in's name can be misread
  as the built-in. Types left to inference remain unwritten in the
  projection and are mapped by
  `vlie_infer::java_view::kotlin_type_for_java`.
- **Omitted property types**: A property that writes no type gives its
  field, getter result and setter parameter the type of its initializer,
  delegate or getter body. The projected getter writes no return type
  and carries `has_expression_body`, as an expression-bodied function
  does; the field and setter parameter are `TypeRef::Error`. A Java
  reader types all three from the property's body in `vlie-infer`,
  viewed as `kotlin_type_for_java` views it, type arguments included,
  also across compilations. `omitted_member_type` supplies a field or
  setter parameter to calls, member signatures (override, hiding and
  name-clash checks), parameter erasure and `member_field_type`, each of
  which then adapts it as it adapts a written type: a superclass's type
  variables take the subclass's arguments, or erase through a raw
  superclass. A type that no body gives, such as a recursive one, is
  unknown.

### Annotation-processor plugins (Java)

Java annotation-processor member synthesis is implemented via bundled
and in-project Starlark extensions (`REQ-8491`, `REQ-8492`):

- **Runtime and sources:** `vlie-starlark` loads manifest-driven
  extensions (`vlie-extension.toml` + `.star`, checked against the
  supported API versions 1.5.0 and 2.0.0) from bundled sources
  (`extensions/lombok/`, compiled into the binary) and project-local
  `.vlie/extensions/`, enforcing a deterministic tick budget and 10 MB
  heap cap. `vlie-workspace` installs the runtime as an `ExtensionHost`
  on the database alongside its WebAssembly host (`SPC-0333`).
  Per-extension queries in `vlie-def` read raw class declarations and
  call the host via `vlie-ext-abi` (`SPC-0330`).
- **Declaration augmentation:**
  `vlie_def::extensions::java_declarations(db, file)` applies enabled
  plugins' outputs on each Java class's `ItemTree` (never mutating the
  CST; `REQ-8492`), appends synthetic members after source members to
  preserve source slot indices, supports source
  modifier/field-type/annotation updates, and records `SyntheticMember`
  (origin, cause `FileAstId` for go-to-definition,
  `PluginConstructorInit` for definite-assignment checking, and
  `Constant` values for `@FieldNameConstants`), `ClassFact`
  (`SneakyThrows`, `ExtensionMethods`, `ReportUses`, `Delegate`,
  `RetypedField`), `ExtensionReport` (`J33059`/`J33060`), and
  `ExtensionFailure` (`J33058`).
- **Activation:** A plugin runs on a Java file when not listed in
  `[extensions].disable` and either listed in `[extensions].enable`,
  marked `always = true`, or its declared
  `javax.annotation.processing.Processor` service provider is present on
  the file's processor path or classpath. A processor does not run when
  `-proc:none` or `-processor-module-path` is active, or when an
  explicit `-processor` list omits it.
- **Visibility:** `source_declarations`, `declarations_in`, `type_decl`,
  and method type-parameter lookups all read Java files through
  `java_declarations`, so resolution, inference, flow, semantic checks,
  completion, and navigation see synthetic members uniformly. Kotlin
  files bypass `java_declarations` and use `kotlin_declarations`.
- **Kotlin serialization:** The declared view supplies serialization
  members for source classes annotated with
  `kotlinx.serialization.Serializable` or with an annotation marked
  `kotlinx.serialization.MetaSerializable` in source or Kotlin bytecode.
  A class's existing companion receives the generated `serializer`, or
  the declared view supplies a companion when none exists. The method
  has its own unbounded invariant type parameters and one
  `KSerializer<T>` parameter per class type parameter, in declaration
  order. It returns `KSerializer<Class<T, ...>>`. A serializable object
  or companion receives its own serializer. A serializable companion's
  own member takes priority over an enclosing serializable class's
  member. Enum classes, sealed interfaces, and interfaces with a custom
  serializer also receive companion serializers; inner classes do not.
  Synthesis is suppressed only when the target already declares a
  non-extension, non-context `serializer` method whose parameter count
  matches the class's type-parameter arity (zero for objects and
  companions) and whose parameter types all resolve to
  `kotlinx.serialization.KSerializer`. The synthetic declarations use
  the annotated class's source location and preserve all written member
  slots. The JVM projection reads the same view.

### Persistence and caching

Declaration and index persistence uses `vlie-store` (LMDB via `heed`,
`rkyv` payloads with 8-byte xxHash3 checksums, per-table version
prefixes retaining the 4 most recent versions, and atomic write
transactions; `SPC-0175`):

| Data                                                                                                                        | Current storage and lifecycle                                                                                                                                                                                                                       |
| --------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Library `ClassStub`                                                                                                         | Persisted in the library LMDB store (`Table::Stubs`, format v66) keyed by archive hash + class path via `vlie-stubs::disk_cache`                                                                                                                    |
| Library archive class index (`JarClassIndex`), symbol index (`LibrarySymbolIndex`) and class references (`ClassReferences`) | Persisted in the library LMDB store (`Table::DeclIndex`) keyed by content hash, optional target release and, for the last two, source set                                                                                                           |
| Source `ItemTree`                                                                                                           | Persisted in the salted workspace LMDB store (SPC-0175, `Table::ItemTree`, format v26) via `vlie-def::persist::ItemTreeIndex`; probed in one read transaction on startup and decoded lazily in `item_tree(db, file)` only when content hash matches |
| Per-file IDE indexes (`FileSymbols`, `WordFilter`, `TrigramSet`, `DeclarationHash`, `SubtypeEdges`, `FileUsages`)           | Persisted in the workspace LMDB store (`Table::Symbols`, `Table::WordIndex`, `Table::Trigrams`, `Table::DeclarationHash`, `Table::SubtypeEdges`, `Table::Usage`) via `vlie-def::persist::PerFileIndex`                                              |
| Workspace type index (`workspace_type_index`)                                                                               | Interns names from `Table::TypeIndex` after dropping the read transaction. A miss derives the names from the item tree.                                                                                                                             |
| Workspace symbol FST (`UnitIndex`)                                                                                          | Built per module (`SymbolUnit`) in memory from persisted `file_symbols` (`vlie-service::workspace_symbols`)                                                                                                                                         |
| Library source navigation                                                                                                   | Implemented via `vlie-service::library` (`vlie-lib:` URIs): reads source from sibling source JARs / JDK `src.zip` when available, or renders a Java/Kotlin stub from `ClassStub`                                                                    |

### Closed `TypeDeclKind`, structural per-class backdating, and facade index

- **Closed `TypeDecl` / `TypeDeclKind`:** Declarations dispatch through
  the value type `TypeDecl` wrapping the closed 8-variant
  `enum TypeDeclKind` (`Source`, `Bytecode`, `KotlinBuiltin`, `Facade`,
  `Schema`, `Error`, `MethodTypeParams`, `BytecodeMethodTypeParams`)
  rather than `Arc<dyn DeclProvider>` trait objects, enabling structural
  `PartialEq` comparison.
- **Per-class backdating:** `SourceTypeDecl` stores its own
  `Arc<ClassItem>`, enclosing class FQN/kind metadata, and
  `file_header(db, file)` (package + imports only) instead of the whole
  file's `ItemTree`, allowing Salsa to backdate `type_decl(B)` and
  `supertypes_in_view(B)` when an edit leaves class `B`'s slice
  unchanged.
- **Compact `MemberIndex` & property mutability:**
  `MemberIndex::by_name`, `by_kotlin_name`, `by_java_name`, and
  `by_index` store indices into `Arc<[MemberDecl]>` (avoiding duplicate
  member storage). `TypeDecl::members_named_in` serves Kotlin lookups
  from `by_kotlin_name` (mapping renamed Kotlin functions to their
  source names and excluding JVM `Field` entries on compiled Kotlin
  classes with decoded `@Metadata`), serves Java lookups from
  `by_java_name` (filtering positions for names that include Kotlin-only
  members, falling back to `by_name`), and `members` / `member` /
  `members_by_name` preserve the raw class-file member list.
  `MemberDeclKind::Property` carries `is_var` uniformly for both source
  and bytecode declarations.
- **Classpath facade index:**
  `classpath_facade_members(db, package, view)` builds a tracked sorted
  table of public static file-facade members per package and class view
  from `@Metadata` for O(log N) binary-search lookup. The merged
  classpath index supplies the facade candidates (`SPC-0740`). The
  package lookup checks that index before interning the package name or
  creating the facade memo, including Kotlin packages whose facades have
  relocated JVM names. The lookup returns the whole matching range, so
  every compilation reads the same declaration facts; use sites filter
  it by the reader's Kotlin API version (`SPC-0720`).
  `package_type_alias` uses that same package existence predicate before
  interning a package name for the library alias table. A source match
  is resolved first.

### Opt-in per-body lowering facts (`body_lowering_facts`)

Code generators, Java/Kotlin converters, and rich IDE services read
per-body lowering facts through
`vlie_infer::body_lowering_facts(db, body)` (backed by the LRU-bounded,
non-cyclic tracked query `vlie_infer::body_inference_with_facts`).
Default batch checking leaves `SourceFile::collect_lowering_facts` at
`false`, never executes `body_inference_with_facts`, and collects no
lowering facts. Opted-in files share a single pass between
`type_diagnostics`, `inference`, `implicit_return`, and
`body_lowering_facts`—via `body_inference_with_facts` for acyclic bodies
and via optional retention inside the cycle-safe
`inference_cyclic_inner` and `inference_complete_inner` memos for bodies
that may participate in a cycle—without entering any Salsa cycle through
an LRU query (`SPC-0110`, `SPC-0120`, `SPC-0540`).

Every type stored in `BodyLoweringFacts` is grounded and every table has
deterministic order:

- **Kept inference tables**: `invocations` (selected function or
  constructor `DefId`, signature polymorphism, substituted varargs
  element type, unchecked arguments and bound flag, and polymorphic cast
  target, cleared and replaced when a call is retyped),
  `method_type_args` (`SolvedTypeArgs`), `assignment_targets`,
  `functional_targets` (validated functional/SAM interface targets),
  `lambda_targets` (expected lambda result types), `reference_sites`
  (`Option<Type>` qualifier—`None` for unqualified Kotlin top-level
  references—bound vs. unbound, member name, raw qualifier, and Kotlin
  callable-reference adaptation/mutability), `lambda_receiver_scopes`
  (literal `ExprId`, receiver type, and effective label), and
  `captured_mutable_locals` (mutated bindings with sorted closure/member
  write sites and grounded value types).
- **Recorded coercions (`coercions: Box<[(ExprId, Coercion)]>`)**:
  Sorted by expression ID and `CoercionKind`, emitted only from
  validated conversion decisions (never invented for incompatible
  assignments, wrapper reference equality, or empty/already-`Unit`
  lambdas), pairing each grounded `(from, to)` transition:
  `PrimitiveWidening` (Java JLS 5.1.2 assignments, call arguments, and
  validated binary/unary/shift/XOR operator promotions),
  `PrimitiveNarrowing` (Java JLS 5.2 verified constant narrowing and
  Kotlin contextual integer constant adaptation), `Boxing` and
  `Unboxing` (Java JLS 5.1.7/5.1.8 and validated Java operator/boolean
  unboxing, plus Kotlin primitive/reference/platform transitions),
  `SamConversion` (Java and Kotlin validated SAM attribution carrying
  the pre-conversion function type), `UncheckedErasure` (Java JLS 5.1.9
  raw-to-parameterized unchecked conversions), `SmartCast` (Kotlin
  narrowed reads), `NullCheck` (Kotlin validated platform-to-non-null
  checks across assignments, calls, and expression-bodied returns),
  `SuspendConversion` (Kotlin plain function to `suspend` target), and
  `UnitCoercion` (recorded on the discarded non-`Unit` tail expression
  of a Kotlin `Unit`-returning lambda).

## Failure paths

Malformed inputs, unresolved symbols, and missing classpath entries
degrade gracefully via error sentinel values and targeted diagnostics
without panicking. Salsa cancellation unwinds cleanly across query
boundaries, and isolated unit panics are caught at the analysis driver
boundary.
