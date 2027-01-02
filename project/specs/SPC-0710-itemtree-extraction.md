---
id: SPC-0710
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-1371,
    REQ-3000,
    REQ-3001,
    REQ-3002,
    REQ-3003,
    REQ-3004,
    REQ-8133,
    REQ-8134,
    REQ-8135,
    REQ-8136,
    REQ-8282,
    REQ-8284,
    REQ-9103,
    REQ-9749,
  ]
---

# ItemTree extraction

## Status

| Aspect                    | State                                                                                                                                                                                                                                                                              |
| ------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation status     | **Implemented**                                                                                                                                                                                                                                                                    |
| Owning crates and modules | `vlie-item-tree` (`item_tree.rs`, `ast_ids.rs`, `decl_syntax.rs`, `import_spans.rs`, `persist.rs`, `collector/mod.rs`, `collector/types.rs`, `collector/java/`, `collector/kotlin/`), `vlie-declaration-index` (`decl_queries.rs`), `vlie-hir-queries` (`lower/entry.rs` consumer) |

## Scope

This specification covers the `ItemTree` data model, single-file
declaration extraction from a diet CST for Java, Kotlin, and Kotlin
scripts (`.kts`), compiler-synthesized item-tree members, and the
`FileAstId` numbering shared between `vlie-declaration-index` and HIR
body lowering.

How declarations are adapted and served across files and compilations is
specified in `SPC-0700` and `SPC-0720`. Bytecode stubs live in
`SPC-0730`, and LMDB persistence mechanics live in `SPC-0175`.

## Boundary

`ItemTree` (`crates/frontend/vlie-item-tree/src/item_tree.rs`) is a
plain, serializable Rust struct returned as `Arc<ItemTree>` by the Salsa
tracked query `vlie_def::queries::item_tree(db, file)`:

```rust
pub struct ItemTree {
 pub file: FileId,
 pub items: Box<[Item]>,
 pub imports: Box<[ImportItem]>,
 pub package: Option<PackageName>,
 pub file_annotations: Box<[Annotation]>,
}
```

- **Query lifecycle:** `item_tree(db, file)` first checks the in-memory
  daemon interner slots in `SourceFile::shared` (SPC-0140), selecting a
  slot by content, language and Java parser entry point. It then checks
  the workspace LMDB store via
  `vlie_def::persist::stored_unadopted::<ItemTreeIndex>(db, file)`. Both
  stores retain the same path-independent declaration tree: a compact
  compilation unit's class remains unnamed until adoption into the
  reading file, when its inferred permits use the reader's stem.
  Adoption also rebinds the file ID, and an ordinary tree with a
  matching ID is reused without copying. On a cache miss, it extracts
  from `vlie_parse_queries::queries::diet_cst(db, file)` and populates
  the matching shared slot.
- **Firewall invariant and consumer boundary:** `ItemTree` holds no
  `SyntaxNode` handles, no statement-level body IR, and no source
  offset: no `TextRange` or `TextSize` appears anywhere in its type
  graph (`REQ-3000`, `REQ-3001`). A declaration is located by its
  `FileAstId` alone, and whether it writes a body or a default is a flag
  (`FunctionItem::has_body`, `FunctionItem::has_expression_body`,
  `FunctionItem::has_default_value`, `ParamItem::has_default`,
  `PropertyItem::has_initializer`), never the range of what it writes.
  `item_tree_names_no_syntax_node_and_no_source_offset` (`queries.rs`)
  fails if the model names a syntax or offset type. Body-level
  declarations (local and anonymous classes) stay out of `ItemTree` and
  belong to HIR lowering or on-demand helpers so body edits do not
  invalidate cross-file dependents. Downstream cross-file queries must
  read declaration facts from `ItemTree` rather than re-walking the CST,
  because reading syntax trees directly couples cross-file queries to
  CST revisions and forfeits Salsa backdating.
- **Equality and declaration-edit trade-off:** `item_tree(db, file)` is
  file-granular and `ItemTree` derives structural `PartialEq` across its
  fields. Because it holds no offset, an edit inside a function body of
  any length, and a trivia or comment edit anywhere that toggles no Java
  `@deprecated` tag, produce an equal `ItemTree` (`REQ-3003`,
  `REQ-1371`), so every declaration after the edit compares equal though
  it moved. Structural declaration changes (such as adding a field) and
  semantically neutral declaration-level edits (such as reordering
  modifiers) change `ItemTree` and re-run downstream dependents
  (`REQ-8284`).
- **Boundary evolution criteria:** Split `item_tree` into narrower
  per-consumer queries if profiling shows it invalidating dependents
  whose outputs stay equal, and introduce a separate query if a
  cross-file analysis ever requires a body-level fact that `ItemTree`
  omits.

## Behaviour

The collector records delegated supertypes separately and stores
type-use annotations on the written type references. Annotation
arguments preserve numeric spelling and decoded constant strings,
booleans, enum constants, class literals, nested annotations and arrays.

Constructor property extraction routes use-site annotations to their
targets. Explicit getter and setter records and initializer blocks have
file-local identities. A getter record retains its written return type.
The property record uses that type when its header omits a type and it
has no initializer or delegate. A `var` has a setter even when the
source omits the accessor. Extension properties retain type parameters
and context parameters.

### Extracted declarations

`extract_item_tree(file, root, language)` dispatches `Language::Java` to
`collector::java::collect_java` and
`Language::Kotlin | Language::KotlinScript` to
`collector::kotlin::collect_kotlin` (`REQ-8133`, `REQ-8134`, `REQ-8135`,
`REQ-8136`, `REQ-8282`):

| Source construct  | ItemTree representation                                                                              | Notes                                                                                                                                                                                                                                                                                                                        |
| ----------------- | ---------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Package directive | `PackageName`                                                                                        | Dotted `Box<[Name]>` segments                                                                                                                                                                                                                                                                                                |
| File annotations  | `file_annotations: Box<[Annotation]>`                                                                | Kotlin `@file:` annotations                                                                                                                                                                                                                                                                                                  |
| Imports           | `ImportItem::{Named, Star, StaticNamed, StaticStar, Module}`                                         | Preserves the path, alias, and Java 25 `import module M;`; where each import is written lives in `import_spans`                                                                                                                                                                                                              |
| Type declarations | `ClassItem` (`ClassKind::{Class, Interface, Enum, Record, AnnotationDecl, Object, CompanionObject}`) | Kind, name, visibility, 64-bit `Modifiers`, annotations, `TypeParam`s (variance, bounds, `is_reified`, Java type-param annotations), superclass, interfaces, `permits`, `record_components`, and recursive `MemberItem`s                                                                                                     |
| Members           | `MemberItem::{Method, Field, Property, Constructor, EnumConstant, Initializer, Nested, TypeAlias}`   | Signatures, unresolved `TypeRef`s with three-state `Nullability`, `throws` lists, Kotlin extension receivers, Kotlin 2.4+ named `context(name: Type)` parameters, body/default/initializer flags, and Java `@deprecated` doc-tag flags. A Java receiver parameter, `A this`, isn't in a method's or constructor's parameters |
| Kotlin properties | `PropertyItem`                                                                                       | `is_var`, `has_getter`, `has_setter`, `setter_visibility`, `has_delegate`, `has_initializer`, `receiver_type`, `context_params`                                                                                                                                                                                              |
| Type aliases      | `TypeAliasItem`                                                                                      | Top-level (`Item::TypeAlias`) or nested in a class body (`MemberItem::TypeAlias`)                                                                                                                                                                                                                                            |
| Java modules      | `ModuleItem` (`collector/java/module.rs`)                                                            | Reads the `MODULE_DECL` the module entry point builds for a file named `module-info.java` (`diet_cst` and `full_cst` hold the same tree), and extracts all five JPMS directives: `requires` (`static`/`transitive`), `exports [to]`, `opens [to]`, `uses`, and `provides ... with`                                           |

Additional Java and Kotlin rules applied during extraction:

- **Implicit Java modifiers and permits:** Interface and annotation
  members receive implicit `public`/`abstract` and interface fields
  receive implicit `public static final`; nested
  interfaces/enums/records and member types of interfaces/annotations
  receive implicit `static`. For a Java `sealed` type or implicitly
  sealed enum (an enum with a constant body) that omits a `permits`
  clause, `fill_implicit_permits` populates `ClassItem::permits` by
  resolving written direct supertype references against classes in the
  same compilation unit through lexical scope, inherited
  compilation-unit member types (cycle-guarded and excluding the
  subtype's own supertypes), package qualification, and explicit or
  wildcard imports. Where the file's target release does not parse
  sealed classes (`!JavaFeature::SealedClasses.parsed_in`), `item_tree`
  clears any written `permits` clause and recomputes
  `ClassItem::permits` via `fill_implicit_permits` so every consumer
  reads the implied list instead of the unread clause while
  `unversioned_item_tree` stays release-independent.
- **Type-use annotations:** `collector/types.rs` preserves JSR-308
  annotations on `TypeRef::Annotated` with their written names and
  positions. Written Java reference types have `Unknown` nullability in
  the ItemTree, except the non-null service and implementation types of
  module `uses` and `provides` directives. The source declaration view
  classifies annotations by resolved qualified name (SPC-0500,
  SPC-0720). Kotlin parenthesized type modifiers retain their type
  annotations, and a nullable suffix applies to the wrapped type while
  preserving those annotations. A preceding Kotlin annotation or type
  modifier list belongs to the type only when adjacent through trivia;
  declaration names and colon tokens separate declaration annotations
  from type annotations. This applies to function types, context
  parameters and explicit backing fields. Declaration modifier lists
  come from the declaration prefix, including modifiers on either side
  of a context clause. A modifier list after the signature starts is
  owned by the written type. Context function type entries are read from
  their type or named parameter nodes.
- **Kotlin `where` constraints and unnamed companions:**
  `where T : Bound` clauses on classes and functions merge into the
  inline `TypeParam` bounds in source order using a name index. A
  recovery constraint with a duplicate parameter name binds to its first
  declaration. An unnamed `companion object` is recorded with the
  implicit name `Companion` (`REQ-3010`). Legacy unnamed `context(Type)`
  receivers (without `name:`) are skipped to avoid fabricating bogus
  named parameters.
- **Detached texts:** `item_tree_of_text(path, root, language)` extracts
  the tree of a text parsed outside the database and names a compact
  compilation unit's implicit class after the path, as the `item_tree`
  query does. The tree's `file` names no file.
- **On-demand body-local extraction helpers:** Because `ItemTree` never
  descends into method bodies, `collector/mod.rs` also exposes
  single-node extraction helpers (`class_item_from_node` for named Java
  and Kotlin types, `method_item_from_node`,
  `java_constructor_item_from_node`, `java_field_items_from_node`,
  `java_anonymous_class_members`, `kotlin_object_literal_members`, and
  `kotlin_class_header_from_node`) reused by HIR lowering,
  `vlie-hir-queries` and `vlie-inference-bodies` for local and anonymous
  classes. `kotlin_class_header_from_node` reads the same class or
  object header as the full collector with an empty member list. HIR
  registration walks the nested member classes on its own worklist, so
  reading their headers never recursively collects their bodies.
  `java_anonymous_class_members` takes the `CLASS_BODY` of a Java
  anonymous class creation. `kotlin_object_literal_members` takes the
  `KT_CLASS_BODY` of a Kotlin object expression (`KT_OBJECT_LITERAL`)
  and reads it with the collector that reads an `object` declaration's
  body (`ClassKind::Object`), returning the members in collector index
  order. Neither adds anything to the `ItemTree`:
  `vlie_hir_queries::local_or_anon_members` finds the expression through
  the `AnonymousClassInfo::declaration_site` of the body that declares
  it and calls the helper on that body's class body on each lookup.

### Diet parse consistency

A diet CST replaces method and function bodies with `BLOCK_STUB` or
`EXPRESSION_BODY_STUB` leaves (keeping Kotlin `inline` bodies and
annotation/constant expressions as specified in `SPC-0190`):

| Mode              | Output                       | Use                                                  |
| ----------------- | ---------------------------- | ---------------------------------------------------- |
| `ParseMode::Full` | Full CST with bodies         | Open-file diagnostics, completion, HIR body lowering |
| `ParseMode::Diet` | Diet CST with stubbed bodies | `ItemTree` extraction, background symbol indexing    |

Extraction walks declaration nodes only to produce identical `ItemTree`
values from `ParseMode::Diet` and `ParseMode::Full`, including on files
with parse errors (`REQ-3002`).

### `FileAstId` numbering and node lookup

`ItemTreeCollector::alloc_id` assigns a sequential `FileAstId(u32)` in
pre-order to each declaration node (skipping bodies). A Java
multi-declarator field (`int a, b;`) allocates one ID per declared
variable. Both the collector and the declaration-node walk enumerate the
same named field declarators, including when a type or name is missing
during parser recovery. Java and Kotlin member collection uses an
explicit worklist of declarations and completed member groups. The
collector allocates each declaration's ID before entering its members,
closes nested type and enum-entry bodies in member order, and appends
synthetic members after written members.

`vlie_item_tree::declaration_nodes` replays the collector's order over
the current CST (`REQ-3004`) with a heap worklist of active sibling
iterators. It visits each nested class or enum-entry body after its own
declaration and any constructor or accessor prefixes. `declaration_node`
stops the traversal as soon as its requested ID is emitted. A consumer
that resolves several IDs in the same root builds one
`DeclarationNodeTable` from the walk and borrows each node by its
`FileAstId` index. Each variable in a Java multi-declarator field maps
to the same field node. An ID outside the table returns no node.

The table and its syntax nodes stay local to the consuming query. The
item tree records declaration locations as IDs, so syntax offsets do not
affect its backdating.

### Source locations outside the tree

A consumer that reports at, or reads the syntax of, something a
declaration writes finds it outside `ItemTree` (`REQ-3001`):

- **Import spans:** `vlie_def::queries::import_spans(db, file)`
  (`lru = 128`, sized by `vlie_def::queries::set_memo_capacity`) returns
  `Arc<[ImportSpan]>` from `diet_cst`, index for index with
  `ItemTree::imports`. Each `ImportSpan` holds the declaration's `span`
  (the import node's range, its leading trivia included), `selected_at`,
  the offset of the `.` before a Java single-type import's last name,
  where javac's `JCFieldAccess` sits, and the span's start for every
  other import, and `dots`, the offset of the `.` before each name of a
  Java import's path but the first, where javac reports about the class
  that name selects. `extract_import_spans(root, language)` and the
  collector read each import node through one function per language
  (`java::import_decl`, `java::module_import`,
  `kotlin::import_directive`), so an import enters both or neither, a
  malformed one such as `import foo.;` included. A trivia edit above the
  imports moves the spans while `ItemTree` stays equal.
- **Lazy span reads:** `vlie_def::LazyImportSpans` reads `import_spans`
  the first time a span is asked for. `file_import_map`
  (`vlie-name-resolution`) and the module-import checks
  (`vlie-analysis::module_graph`) report through it, so a file whose
  imports all resolve never reads the parse, and a file whose `ItemTree`
  the persistent store holds stays unparsed (`REQ-9895`). Checks that
  already walk the file's syntax, such as the qualified-type-use and
  profile-import checks, read `import_spans` directly.
- **Declaration syntax** comes from the current CST. Given a node from
  `declaration_nodes`, `vlie_def::decl_syntax` finds declaration
  annotations with `annotation_nodes`, parameters and Java record
  components with `parameter_nodes`, and Java element or Kotlin
  parameter defaults with `default_value_node`. The collector and
  `source_class_notes` share these accessors. The latter indexes the
  full CST once per file and reads each Java field declaration once,
  even when it declares several variables. Record components expose only
  leading declaration annotations through `annotation_nodes`;
  annotations following the written type on a varargs dimension belong
  to the type reference. Kotlin implicit-return diagnostics (`K10001`,
  `K10002`) use `kt_expression_body_range` on the full CST only when a
  diagnostic needs a location. Its expression-body range begins at the
  preceding trivia owned by the diet stub, or at the equals token when
  no trivia intervenes. Both parse modes identify the same byte range,
  including UTF-8 declaration text.

### Compact compilation units (Java 25+)

Java 25 compact compilation units (top-level methods or fields outside
any explicit `class`, optionally interleaved with top-level member type
declarations such as `class`, `interface`, `enum`, `record`, or
`@interface`) are extracted into one implicit class (`REQ-9749`, JLS
7.3, 8.1.8):

1. `vlie-parse-queries`
   (`parser/java/declarations/02_compilation_unit.rs` and
   `03_type_declarations.rs`) checks via
   `unit_has_implicit_class_member` whether the compilation unit
   contains any top-level method or field outside explicit type
   declarations and, when so, wraps every top-level declaration in the
   unit (methods, fields, and member types in any order) inside one
   `CLASS_DECL` -> `CLASS_BODY` without a `CLASS_KW` or name.
2. `collect_java` extracts that `CLASS_DECL` as an unnamed `ClassItem`
   whose nested types and members sit in `ClassItem::members`.
3. `vlie_def::queries::item_tree` (`name_implicit_class`) detects the
   keyword-less `CLASS_DECL`, assigns the file stem (stripping `.java`,
   defaulting to `"Main"`) as its `name`, stamps
   `Modifiers::FINAL | Modifiers::IMPLICIT`, and runs
   `fill_implicit_permits` so any sealed member type in the compact unit
   that omits a `permits` clause gets its enclosing-qualified permitted
   subtypes.
4. Downstream HIR lowering, resolution, and analysis treat it as an
   ordinary top-level `Item::Class`. The implicit
   `import module java.base;` is handled during name resolution
   (`SPC-0600`).

### Synthesized members

Declarations with their own syntax receive a `FileAstId`.
Compiler-generated members without a CST node borrow an existing ID so
later declarations keep their IDs (`REQ-9103`).

- The synthesized field, accessor, and implicit canonical constructor
  parameter reuse the record component type. The declaration view
  normalizes the annotated component type and supplies it to the
  synthesized members, including variadic components (SPC-0500).
- A Java record declares a canonical constructor with the component
  types in header order (JLS 8.10.4). A compact constructor takes its
  implicit parameters from the header, including the array type and
  `Modifiers::VARARG` of a variadic component. It retains its own
  `FileAstId`, visibility, modifiers and annotations. A written
  parameter list, even `()`, supplies its own parameters.
- `synthesize_record_members` supplies the canonical constructor only
  when no declared constructor has the canonical signature. It also
  supplies `private final` component fields and any missing `public`
  zero-argument component accessors. It indexes written and synthesized
  member names so component synthesis scans each list once. Each
  synthesized member uses the record's `FileAstId`.
- **Java enums (`synthesize_enum_members`):** `public static E[] values`
  and `public static E valueOf(String)` (unless explicitly declared with
  matching signature) reuse the enum's `FileAstId`.
- **Kotlin primary constructors
  (`collect_primary_constructor_properties`):** Each `val` or `var`
  primary-constructor parameter is represented as a
  `MemberItem::Property` with its own `FileAstId` pointing to the
  parameter node. Its default getter leaves `has_getter` false, which
  describes written getter syntax. Its `has_setter` flag is true for a
  `var` and false for a `val`. The written accessor list is empty.
- Type-use annotations wrap the type they annotate in
  `TypeRef::Annotated`, in Java and Kotlin signatures alike: a type
  argument, bound, supertype, wildcard bound, thrown type, receiver, and
  each array dimension. An annotation inside a qualified Java name wraps
  the whole class type, and `outward` says how many classes out of the
  named one it stands on: 1 for `@A` in `@A Outer.@B Inner`, 0 for `@B`.
  An annotation among a Java declaration's modifiers stays on the
  declaration, as its `@Target` decides what it applies to (JLS 9.7.4).
  Readers of a type's shape go through `TypeRef::unannotated`. A Kotlin
  `?` marks the underlying named or function type nullable through any
  parenthesized type-use annotation wrappers, preserving the annotations
  themselves. Typealias expansion uses the same nullability operation,
  `TypeRef::or_nullable`. Object and primitive array factories in
  annotation arguments contribute their elements.

Additional invariants and boundaries for synthesized members:

- **Consumer invariant**. A synthesized member's borrowed `FileAstId`
  identifies its owner. Navigation and diagnostics use the originating
  declaration. `source_class_notes` reads Java record component
  annotations directly on the record and Kotlin constructor property
  annotations on the primary constructor parameters. It skips
  synthesized members. Compiler plugins identify their synthesized
  members with synthetic `DefId`s and origin markers.

## Failure paths

- A mismatch in which declarations the collector and `declaration_nodes`
  visit shifts the IDs that follow it (`REQ-3004`). The parity tests in
  `ast_ids.rs` check collector IDs and table lookups against the CST
  declaration sequence.
- Malformed Java imports that break before a complete qualified name
  (such as `import foo.;`) are skipped by `import_name` so resolution
  does not cascade past the syntax error; `import_spans` skips them too,
  so the two stay index for index. Unparseable type positions lower to
  `TypeRef::Error`.
- `LazyImportSpans::get` panics on an index `ItemTree::imports` doesn't
  hold, which only a tree and spans extracted by different collectors
  could produce; a change to `ItemTree`'s serialized layout or extracted
  values bumps `ItemTreeIndex::FORMAT_VERSION` (`SPC-0175`), so a stored
  tree is always one the running collector extracts.
