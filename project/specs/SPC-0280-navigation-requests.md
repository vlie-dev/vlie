---
id: SPC-0280
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1330,
    REQ-8606,
    REQ-8607,
    REQ-8608,
    REQ-8609,
    REQ-9834,
    REQ-9847,
    REQ-9848,
    REQ-9849,
    REQ-9850,
    REQ-9852,
    REQ-9874,
    REQ-9875,
    REQ-9924,
    REQ-6061,
    REQ-6062,
    REQ-1332,
    REQ-1334,
  ]
---

# Navigation requests

## Status

| Field          | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation | Partially implemented                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Owning modules | `crates/ide/vlie-ide-symbol-queries/src/{navigation,implementation,hierarchy,moniker,structure}.rs`, `crates/ide/vlie-ide-declaration-rendering/src/library.rs`, `crates/analysis/vlie-analysis-symbols/src/navigation/`, `crates/analysis/vlie-analysis-symbols/src/{body_classes,symbol,spelling}.rs`, `crates/analysis/vlie-analysis-references/src/references.rs`, `crates/infer/vlie-type-hierarchy/src/subtypes.rs`, `crates/infer/vlie-type-hierarchy/src/subtypes/workspace.rs`, `crates/app/vlie-lsp/src/{navigation,hierarchy,library}.rs`, `crates/app/vlie-lsp-editor-state/src/document.rs`, `crates/app/vlie-lsp-session/src/document.rs`, `crates/app/vlie-lsp-protocol/src/convert.rs` |

All ten navigation feature families — go to definition, declaration,
type definition, and implementation, document and workspace symbols,
call and type hierarchy, monikers, and read-only library content
(`vlie-lib:` and cache-extracted fallback) — are implemented across the
IDE navigation and rendering crates and `vlie-lsp`.

## Scope

LSP 3.18 wire definitions:
[definition](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_definition),
[references](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_references),
[call hierarchy](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#callHierarchy_incomingCalls),
[workspace symbols](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_symbol),
[textDocument/declaration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_declaration),
[textDocument/typeDefinition](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_typeDefinition),
[textDocument/implementation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_implementation),
[textDocument/prepareCallHierarchy](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_prepareCallHierarchy),
[callHierarchy/outgoingCalls](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#callHierarchy_outgoingCalls),
[textDocument/prepareTypeHierarchy](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_prepareTypeHierarchy),
[typeHierarchy/supertypes](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#typeHierarchy_supertypes),
[typeHierarchy/subtypes](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#typeHierarchy_subtypes),
[textDocument/moniker](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_moniker),
[workspaceSymbol/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_symbolResolve),
[workspace/textDocumentContent](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_textDocumentContent),
[workspace/textDocumentContent/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_textDocumentContentRefresh).

This specification owns Vlie's navigation requests: go to definition,
declaration, type definition, and implementation; call and type
hierarchy; monikers; read-only library content delivery; and the unified
document resolver and location converter shared by `vlie-lsp` handlers.
Workspace symbol indexing lives in `SPC-0270`, document structure
requests in `SPC-0282`, and find references in `SPC-0290`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

The terminal commands `def`, `type-def`, `impls` and `hierarchy` expose
the same declaration, implementation and hierarchy services through the
target grammar (SPC-0220) and CLI location format (SPC-0750). Anonymous
implementations preserve the construction expression's declaration
identity even when their displayed location focuses on the supertype. A
local class is listed at its name. A Kotlin companion object declared
without a name has its `object` keyword as its declared name, and a
position target on that keyword or on `companion` selects it.

A Kotlin DataFrame schema property leads to the column-name expression
in the schema-producing call, using its generated declaration's source
anchor. When no individual column source is recorded, it leads to the
producing expression. The generated declaration carries no JVM moniker
or item-tree AST ID.

### LSP surface and availability

| Feature               | LSP method(s)                                                                                     | Registration level | Backing service entry point(s)                                                            |
| --------------------- | ------------------------------------------------------------------------------------------------- | ------------------ | ----------------------------------------------------------------------------------------- |
| Go to definition      | `textDocument/definition`                                                                         | `FullyParsed`      | `vlie_ide_navigation_targets::navigation_ext::definition`, `library::library_definition`  |
| Go to declaration     | `textDocument/declaration`                                                                        | `FullyParsed`      | `vlie_ide_navigation_targets::navigation_ext::declaration`, `library::library_definition` |
| Go to type definition | `textDocument/typeDefinition`                                                                     | `FullSemantic`     | `vlie_ide_navigation_targets::navigation_ext::type_definition`, `library_type_definition` |
| Go to implementation  | `textDocument/implementation`                                                                     | `FullyParsed`      | `vlie_ide_symbol_queries::implementation`, `library::library_implementations`             |
| Document symbols      | `textDocument/documentSymbol`                                                                     | `FullyParsed`      | `vlie_ide_symbol_queries::document_symbols` (`SPC-0282`)                                  |
| Workspace symbols     | `workspace/symbol`, `workspaceSymbol/resolve`                                                     | `FullyParsed`      | `vlie_ide_symbol_search::workspace_symbols` (`SPC-0270`)                                  |
| Type hierarchy        | `textDocument/prepareTypeHierarchy`, `typeHierarchy/supertypes`, `typeHierarchy/subtypes`         | `FullyParsed`      | `type_at`, `type_item`, `supertypes`, `subtypes`                                          |
| Call hierarchy        | `textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls` | `FullSemantic`     | `callables_at`, `callable_item`, `incoming_calls`, `outgoing_calls`                       |
| Monikers              | `textDocument/moniker`                                                                            | `FullyParsed`      | `vlie_ide_symbol_queries::moniker`, `moniker::library_moniker`                            |
| Library content       | `workspace/textDocumentContent`, `workspace/textDocumentContent/refresh`                          | `initialize` opt   | `vlie_ide_declaration_rendering::library::library_document_at`, `vlie_lsp::library`       |

### Shared resolution (`vlie_ide_symbol_queries::navigation::symbols_at`)

`symbols_at` returns no symbol below `FullyParsed`. At `FullyParsed` it
handles declarations, imports and headers. Body expression lookup
through inference requires `FullSemantic`. Body expression and local
binding lookups project their source maps against the owning body's
current declaration base, so navigation ranges follow a declaration that
moves after an edit to an earlier body.

Go to definition, declaration, implementation, document highlight, find
references, rename and the call hierarchy share one
`symbols_at(db, file, offset) -> Vec<DefKind<'db>>`. Go to definition
runs the same lookup and also takes the overload candidates of a failed
call. Type definition, the type hierarchy, hover and monikers answer for
one symbol and read `symbol_at`, its first:

- **Two symbols at one name (`REQ-9929`, `REQ-9971`)**: A name has one
  symbol, except the target of a Kotlin `++`, `--` or compound
  assignment that writes back to the property of a Java getter. It names
  the getter and then the setter, because the write calls both.
  Definition and implementation answer for each, references and
  highlights cover the uses of either, each once, the call hierarchy
  starts from both, and rename changes both (`SPC-0360`). A plain `=`
  names the setter alone and a read the getter alone.

- **Resolution order**: Header parameters (record components and Kotlin
  primary-constructor `val`/`var` properties), declarations
  (`declared_here`, mapping Kotlin top-level functions and properties to
  their file's facade class), local variables and parameters, each
  segment of a Java or Kotlin annotation's name and a Java annotation's
  `key = value` element keys and a Kotlin annotation's argument labels
  (`in_annotation`), expressions inside `file_bodies` (methods,
  constructors, Java initializer blocks, Java field and enum-constant
  initializers, annotation element values, Kotlin property initializers,
  `init` blocks, default values and property accessors, and
  anonymous/local class bodies — `REQ-1332`, `REQ-1334`), class-level
  type parameters, header/import type references (`in_header`), and
  imported members (`imported_member`): the member a Java static import
  or a Kotlin import names in a class, or else the top-level function or
  property a Kotlin import names in a package, in the workspace or a
  (`kotlin_callables`, `SPC-0270`). The members of a class are those
  that `SPC-0600` binds the import to
  (`vlie_resolve::members_imported_from`), own and inherited ones alike:
  a static that the file's package can use (JLS 7.5.3), for a Kotlin
  import of a Java class too, and each member of a Kotlin object. An
  instance member of the name isn't one. The first overload stands for
  all of them there. Go to definition on an import's last name returns
  every declaration the import brings in (`imported_declarations`,
  `REQ-8606`): the class, each overload of a class's member, and in
  Kotlin the typealias and each visible top-level function and property.
  A Kotlin typealias declaration, import, type reference, classifier
  expression, constructor call, class literal or annotation resolves to
  the alias through `DefKind::TypeAlias(TypeAliasLoc)`. Expression
  lookup uses the class selected by inference to distinguish an alias
  from a shadowing value. The alias has its own source location or
  metadata location. A refining view of a multiplatform file names its
  declaring file’s alias. Type definition, type hierarchy,
  implementation and JVM monikers expand an alias to its class in the
  requesting compilation. A Kotlin `init` block has no body of its own:
  the `ClassInit` body lowers it with the primary constructor's
  parameters, typed, and the class's properties in scope.
- **Operators**: `navigation::use_at` takes the identifier or the Kotlin
  operator that starts at the cursor, and otherwise the one that holds
  or ends at it. So the start of every range find references reports
  selects its own token, in `a+b` and `a[i]` too, and the end of a name
  before a space or a parenthesis still selects the name. Rename alone
  prefers the name (`SPC-0360`). The `by` of a delegated property is
  selected as an operator is, and `symbols_at` returns the delegate's
  `getValue` there (`SPC-0290`). At an operator, `symbols_at` returns
  the function its expression calls by convention (`SPC-0290`), the
  first where it calls two, and `name_at`, hover and monikers use the
  operator's range.
- **Argument labels**: the label of a Kotlin named argument names the
  parameter or property it passes (`SPC-0290`), and nothing else at that
  token.
- **Annotation and expression-level type-name invariants**:
  `in_annotation` resolves names as follows:
- `ANNOTATION` is intentionally omitted from `is_name_reference` so
  `name_segments` does not sweep identifiers from annotation arguments;
  `in_annotation` reads only direct `NAME_REF` children
  (`annotation_name`) up to the cursor token and resolves them via
  `resolve_segments` in the enclosing class scope. Header and annotation
  type references use declaration names for the enclosing class path,
  including an unnamed companion's `Companion` segment and normalized
  escaped identifiers. A Kotlin header retains the declaration whose
  header it is so its classifier scope matches semantic resolution
  (`SPC-0600`).
- `ANNOTATION_ELEM` resolves its leading `NAME_REF` only when `=` is
  present, matching the annotation type's `Method` member
  (`DefKind::Function`).
- The names in a `uses` or `provides` directive of a Java module
  declaration resolve as a header's type names do
  (`navigation::directive_type_names`, JLS 7.7.3, 7.7.4).
- Expression-level type names (qualified nested or package-qualified
  type segments and class literals, including those inside annotation
  arguments via `file_annotation_bodies`) resolve through
  `InferenceResult::type_names` ->
  `vlie_analysis::spelling::resolutions` as `DefKind::Type`, sharing one
  path across definition, references, and rename.
- Package declarations and package prefixes of imports and type
  references produce `DefKind::Package`. A package has no single
  declaration target. Each Kotlin segment contributes its identifier
  without backticks. A Kotlin type alias alone contributes a package
  prefix in Kotlin. Java package lookup uses types, including Kotlin
  file facades. An import names each declared overload once, in first
  occurrence order after projection.
- **Symbol identity (`REQ-1330`)**: In-process navigation targets
  resolve to typed `vlie_hir_queries::DefKind<'db>` handles (normalized
  through `symbol::declared_symbol` from JVM projections back to Kotlin
  source declarations), never bare names. Across requests and edits,
  hierarchy and follow-up payloads carry
  `vlie_ide_symbol_queries::symbol::SymbolId` (`SPC-0270`), which stays
  valid while the declaration exists.
- **Destinations (`Destination`)**: `destination(db, from, &symbol)`
  returns either `Destination::Workspace(NavTarget)` or
  `Destination::Library(LibraryLocation)` for the classpath copy seen by
  `from`'s compilation. A selected Kotlin constructor call goes to the
  constructor declaration in source or the library document. An explicit
  `constructor` keyword is the declaration's focus. A primary
  constructor written without that keyword shares the class name as its
  focus. A request at that name, including its end beside the opening
  parenthesis, resolves to the class. The explicit constructor keyword
  is a navigation anchor for the overload. An implicit default
  construction resolves to the class declaration. Library overload
  locations compare normalized erased parameter types. When no types
  match, navigation uses the first declaration of the same name and
  arity; an ambiguous type match has no location.

### Go to definition, declaration, type definition, and implementation

- **Go to definition (`REQ-1332`, `REQ-1334`, `REQ-8606`, `REQ-8609`)**:
  Resolves each of `symbols_at` to `Destination::Workspace` or
  `Destination::Library`. For a Java or Kotlin method or constructor
  call with no applicable or uniquely most specific overload, inference
  supplies the same-name overload candidates in scope, including
  rejected Kotlin receiver members and further visible callable layers.
  Definition returns their distinct destinations at the callee name,
  including the class name of a creation, the name after `?.` in a safe
  call, and the constructor-delegation keywords `this` and `super`. A
  uniquely selected method or constructor returns its own declaration
  destination. A field of a Java declaration with several, as `second`
  in `int first, second;`, leads to its own declarator. Other symbol
  consumers use what `symbols_at` gives, which for a call that selects
  no overload is its recovery candidate. Returns `LocationLink` (with
  `originSelectionRange` from `name_at`) when the client declares
  `linkSupport`, and plain `Location` at `focus_range` otherwise.
- **Go to declaration (`REQ-9834`)**: Checks
  `vlie_def::expect_actual::workspace_expect_actual_index(db)` by the
  declaration's `SourceLocation`; for a Kotlin `actual`, returns
  matching `expect` declaration locations. For all other symbols, those
  a Java file declares without a look at the index included, returns the
  definition location. The same location converter as definition returns
  `LocationLink` with the origin selection when the client declares
  `textDocument.declaration.linkSupport`, and plain `Location`
  otherwise.
- **Go to type definition (`REQ-8607`)**: When the cursor is on a
  declaration's own name (`declaration_symbol`), resolves that
  declaration's own type directly—the type itself (`DefKind::Type`), the
  alias's expanded class, the member's declared field/property/ return
  type (unwrapping multi-dimensional Java and Kotlin arrays and
  including top-level Kotlin declarations, omitted-type Kotlin
  properties via inference, and local or anonymous class members), or
  the local binding's inferred type—so an enclosing expression such as
  an anonymous class or block never shadows a member declared inside it.
  Elsewhere inside a body, resolves the smallest enclosing expression in
  `file_bodies` via `vlie_inference_bodies::inference` (unwrapping
  capture upper bounds and arrays via `class_of`), falling back to
  `symbol_at`. Returns the target type's workspace or library
  destination. `declared_type` reads a bytecode member's signature from
  the requesting file's class view or the open library document's
  archive. The member index belongs to that copy (`REQ-6217`).
- **Go to implementation (`REQ-8608`)**:
- For types: returns all workspace subtypes at any depth (BFS over
  `subtypes`), including local and anonymous classes, Kotlin object
  expressions and the class bodies of enum constants.
- For methods: returns all overriding members in workspace subtypes
  (`overriders`), including Kotlin properties overriding Java getters or
  setters. Library documents select their own archive view; equivalent
  members are matched by usage identity in each subtype's declaring
  compilation before testing the override. A non-static, non-private
  subtype method overrides a non-static, non-private supertype method of
  the same name when their parameters match in the subtype, as the next
  section states. The methods of named, local and anonymous classes
  follow one rule. Static and private members return an empty override
  relation before any subtype or supertype traversal.
- For Kotlin properties: returns overriding properties with the same
  name, context parameter types and extension receiver type, if any,
  including properties of Kotlin object expressions. Properties share an
  override relation with non-private, non-static Java accessors whose
  names equal the projected getter or setter name. An accessor takes the
  context parameters and the receiver of the property, compared as those
  of a method are. A setter then takes the property type, and requires a
  mutable property with a visible setter. Named Kotlin source setter
  types use the JVM projection, body-local property signatures use the
  written type, and omitted property types come from the value or
  getter’s inferred type. Java anonymous declarations participate using
  the member indexes from the body collector.
- For a Kotlin `expect` class, function or property, a member of an
  `expect` class included: returns every `actual` declaration that
  fulfills it in `workspace_expect_actual_index`, before any subtype or
  override. The pairing is the one go to declaration reads: package,
  name, kind, enclosing classes and signature agree, and, when the build
  supplies source sets, the `actual`'s set refines the `expect`'s. Each
  `actual` declaration is listed once, whichever source set's view the
  request names, so a platform source set, or an intermediate one that
  declares the `actual` for several targets, contributes one location.
  An `actual typealias` implements an `expect class`, and an
  `actual val` or `var` of a primary constructor implements an `expect`
  property. Definition on an `expect` stays on the `expect`.
- Find references shares the same override relation (`SPC-0290`).

### Parameters of an override (`implementation::signatures`)

`ClassReader` compares two methods of one name as members of the class
that has both: the class of the lower one, or a subclass that inherits
the two from classes unrelated to each other.

- **The parameters of a Kotlin function.** On the JVM they are the
  context parameters, the receiver of an extension, the value parameters
  and, for a `suspend` function, a `kotlin.coroutines.Continuation`. The
  last one comes from the JVM projection of the class, or from the class
  file of a library. A Java class compares its methods with that list,
  so `put(String, Continuation)` implements
  `suspend fun put(x: String)`, and `put(String)` is an overload.
- **Reading a parameter.** A parameter type is its JVM erasure, and the
  type variable that it is or is an array of. A type variable of the
  class that declares the method, or of a class around that one, stands
  for the argument in the subclass's `parameterized_supertypes`, so
  `put(T)` of `A<T>` is `put(String)` in a class that extends
  `A<String>`. A type variable erases to its leftmost bound, `Object`
  without one (JLS 4.6). A class that extends the raw type `A` reads
  each parameter as the erasure of its declared type, and the method has
  no type variables of its own (JLS 4.8).
- **Java** overrides when both methods have as many type variables and
  the same parameter types, a type variable being the same only as
  itself or, for one of the methods' own, at the same position. It also
  overrides by a method without type variables whose parameter types are
  the erasures of those above (JLS 8.4.2). Below `A<U>` with
  `U extends Number`, `put(U)` and `put(Number)` override `put(T)`, and
  `put(String)` is an overload.
- **Kotlin** overrides by the same types alone, context parameters by as
  many context parameters and a receiver by a receiver. It reads a Java
  method that takes a `Continuation` last as a `suspend` function. A
  Java method has the context parameters and the receiver of the Kotlin
  function that it overrides itself, and none otherwise. A primitive
  overrides a Java parameter of its box, as `Int` does `Integer`, and
  `Int` and `Int?` both override a Java type variable that stands for
  `Int`.
- Type arguments of a parameter's type and nullability other than that
  of a primitive don't count.
- **Names.** Parameter types resolve through the file's imports, the
  enclosing class path and, in a body, the classes and type variables
  declared around it. A Kotlin builtin type needs no archive that
  declares it. Another name that nothing resolves is compared as it is
  written, so `put(Missing)` doesn't override `put(String)`.
- **Unknown types.** Where the argument or the bound that a type
  variable stands for doesn't resolve, whether the method overrides
  isn't known. `overridden`, `overriders`, go to implementation, the
  implementations lens and find references include such a method. Each
  edge of the relation says whether it is certain (`Related::certain`,
  `OverrideFamily::certain`), and rename refuses a family with one that
  isn't (`SPC-0360`).
- **Clashes.** Two methods that don't override each other, but whose JVM
  methods have declared parameter types of one erasure, can't both be
  members of one class (JLS 8.4.8.3). Neither can two functions that
  differ for Kotlin only in `suspend`. The override relation leaves them
  out, and `replaced_under` counts them as a conflict. The class of a
  Kotlin function in a body has no JVM projection, so its continuation
  doesn't take part in this check.

### The subtype index (`vlie_inference_bodies::known_subtypes`)

One index answers which types extend or implement a type, for
implementations, the type hierarchy, the implementations lens and
diagnostics.

- **`workspace_subtypes(db, tid)`** lists the workspace's direct
  subtypes: named types, then anonymous and local classes. For a
  workspace type other than an implicit root,
  `workspace_spelled_subtypes` joins the per-file subtype edges
  (`SPC-0270`), which a warm start reads from the store, and selects the
  files that spell the type's name or a workspace `typealias` of it as a
  supertype. Only those files' `file_named_edges` are resolved. A class
  can extend an implicit root without spelling it: `java.lang.Object`,
  `Enum` and `Record`, `java.lang.annotation.Annotation`, and
  `kotlin.Any`, `Enum` and `Annotation`, which a workspace that holds a
  class library's sources declares itself. The named subtypes of an
  implicit root and of a library type come from
  `workspace_named_subtypes`, which resolves every file's item tree.
  Both joins lower no body and are warmed in the background after
  indexing (`warm_subtypes`). Kotlin sealed `when` shorthand resolution
  and CFG coverage share `kotlin_sealed_subtypes`, which reads the named
  portion alone through `workspace_named_subtypes_of` for Kotlin source
  declarations, Kotlin sealed-subclass metadata for binaries, and
  resolved Java permits for Java types. It canonicalizes identities in
  the compilation view and compares resolved and declared permit counts,
  distinguishing complete hierarchies from candidate lists that may omit
  unreadable classes. The result also identifies a concrete Java sealed
  class as a case of its own hierarchy.
- **Classes in bodies** come from every function, constructor, property
  value, accessor, class initialization, Java field initializer and
  annotation element value, at any depth. Only the files whose
  `WordFilter` may hold the type's name or a workspace `typealias` of it
  are lowered, so a local class that extends an implicit root without
  naming it, in a file that never spells that name, is not listed.
- **`known_subtypes(db, tid)`** returns `KnownSubtypes`: the `workspace`
  list above, a `classpath` list and a `closed` flag. All entries are
  direct subtypes, so a caller walks the hierarchy itself, and the walk
  is complete only if every type it visits is closed.
- **`classpath`** holds the library classes, among those the workspace's
  declarations load, that name `tid` as a direct supertype: the types
  that single-type imports name and that declared types extend or
  implement, with every supertype of each. A sealed library class also
  lists the classes it permits. Method bodies add none.
- **`closed`** is true when no other direct subtype can exist: for an
  anonymous class; a final, record or object declaration; a Kotlin
  source class without `open`, `abstract` or `sealed`; a source enum,
  whose constant bodies are listed; a sealed type, a library one only
  with its `PermittedSubclasses`; and a private source class. It is
  false for local classes, annotation interfaces, interfaces that aren't
  sealed, and every other type.
- **Invalidation**: the item-tree edges and the body search are separate
  tracked queries, so a body edit that leaves a file's classes and
  supertypes unchanged does not run `known_subtypes` again. A diagnostic
  reads `known_subtypes` only from a check that `check_enabled` let
  through, so a run with no such check enabled builds no index for it.

### Call and type hierarchy (`vlie_ide_navigation_targets::navigation_ext`, `vlie_lsp::hierarchy`)

- **Payload handling**: `TypeHierarchyItem.data` and
  `CallHierarchyItem.data` carry `ResolveData` containing
  `ResolveItem::Symbol { symbol: SymbolId }` for named workspace and
  library declarations, allowing follow-up requests to resolve the
  symbol on any snapshot. Local and anonymous classes carry
  `ResolveItem::Anonymous { offset }`, valid only while
  `ResolveData::is_current` matches the file's content hash. Body-local
  call hierarchy items carry
  `ResolveItem::BodyCall { offset, symbolKind }`. A follow-up checks the
  URI, unchanged content, exact declaration focus and callable kind
  before resolving that item.
- **`textDocument/prepareTypeHierarchy`**: Uses `type_at` (a named type,
  a local class at its name, or an enclosing `Expr::NewAnonymous`) on
  workspace files and `library_symbol_at` on library documents.
- **`typeHierarchy/supertypes` (`REQ-9849`)**: Returns direct supertypes
  from
  `vlie_inference_bodies::direct_supertypes(db, ClassViewKey::POOL, tid)`,
  superclass first, including library and JDK types.
- **`typeHierarchy/subtypes` (`REQ-9850`)**: Lists
  `vlie_inference_bodies::workspace_subtypes`, described under "The
  subtype index".
- **Classes declared in bodies**: A local or anonymous class has no
  symbol, so its item carries `ResolveItem::Anonymous { offset }`, the
  start of its selection: a local class's name, or the type an anonymous
  class extends. The class body of an enum constant is an anonymous
  class of its enum, and its selection is the opening brace, since the
  name before it is the constant's. `body_class_at` finds the class
  there again. All of them are implementations of their supertypes, and
  their methods and properties override as a named class's do. Written
  constructors, fields and enum constants have their own declaration
  selections, and a synthesized local record accessor uses its record
  component's name. A constant with an anonymous subclass keeps the
  enum's member identity at its name.
- **`textDocument/prepareCallHierarchy`**: Uses `callables_at`
  (`symbols_at` filtered to functions, constructors, properties and
  named Kotlin local-function bindings) on workspace files and
  `library_symbol_at` on library documents. A variable of function type
  does not name a declared function. Each hierarchy item retains the
  file's compilation-selected copy or the document's archive view.
- **`callHierarchy/incomingCalls` (`REQ-9847`)**: Runs
  `find_references_in` with the view named by the item's `SymbolId` and
  includes references through every archive holding the same JVM member
  signature. It keeps the uses that call the item, groups them by
  innermost owning executable declaration (methods, constructors,
  fields, properties, enum constants, classes with initializers or named
  Kotlin local functions), including members of local and anonymous
  classes, and streams via `partialResultToken` when provided. Calls in
  an enum constant's constructor arguments belong to the constant. Calls
  inside a nested named Kotlin function belong to that function's HIR
  binding rather than the enclosing body. Backing `incomingCalls` with
  `find_references_in` avoids duplicating the word index plus
  confirmation pass and prevents a second index from drifting. A use
  calls a method, a constructor or a property when it reads it, a method
  or callable reference included, a function when it is a Kotlin
  operator that stands for it (`ReferenceKind::Operator`), and a method
  or a property when it writes it: `j.size = 1` calls `setSize`,
  `j.size++` calls `getSize` and `setSize`, and a write to a Kotlin
  property calls the property. A call in the body of a Kotlin accessor
  is a call from its property. Local and anonymous class property
  initializers and delegates also belong to their property; an actual
  initializer block belongs to the class.
- **`callHierarchy/outgoingCalls` (`REQ-9848`)**: The service reads
  `file_references(db, source)` within the callable's `full_range`. It
  uses the same body owner as incoming calls, omitting calls in
  independently executed nested declarations, including local Kotlin
  named functions, and keeping lambda and argument calls whose owner is
  the enclosing callable. It includes the uses that call a function, a
  constructor or a property by the rule of incoming calls, so an
  operator lists the function it calls and a write the accessors it
  calls in both directions. It groups ranges by callee in source order,
  breaking ties by callee name, detail and symbol key, including library
  callees. It streams via `partialResultToken` when provided, with an
  empty final list. Top-level Kotlin properties retain
  `SymbolKind::Property`. A library caller has no analyzed body and
  returns an empty list.

### Monikers (`vlie_ide_symbol_queries::moniker`, `REQ-9852`)

- Emits monikers under scheme `jvm` with identifier
  `<internal-binary-name>` for types or
  `<internal-binary-name>#<member-name>` (with `<init>` for constructors
  and erased parameter descriptor `(...)` for methods/constructors,
  omitting return types). JVM binary names and erased descriptors are
  used rather than Kotlin source names because Java consumers see JVM
  names, so source-name monikers would fail to match across the
  Java/Kotlin boundary.
- The parameters are those of the JVM method, as its class file lists
  them: the context parameters, the receiver of an extension, the value
  parameters and the continuation of a `suspend` function. For source,
  `moniker::jvm_param_type_refs` takes the continuation from the JVM
  projection of the file, so `suspend fun load(x: Int)` is
  `load(ILkotlin/coroutines/Continuation;)` in both. A function in a
  local class or an object expression has no projection, and its moniker
  has no continuation.
- Source type variables erase to the JVM descriptor of their leftmost
  declared bound, or `Ljava/lang/Object;` without a declared bound. The
  erasure resolves lexical type-variable scopes and follows bound chains
  with cycle protection. Each bound resolves class and alias names in
  the scope of the declaration that wrote it, even when an inner class
  shadows that name. The classfile side uses its recorded JVM parameter
  descriptor, omitting the mandated enclosing instance of an inner-class
  constructor and the mandated name and ordinal of an enum constructor
  to match their written source parameters. Kotlin typealiases are
  expanded transitively (propagating RHS nullability, type arguments,
  arrays, and function types) before erasing; Kotlin built-ins map to
  their JVM binary names; Kotlin primitives map to JVM primitives (or
  boxed classes when nullable or inside `kotlin.Array`); primitive
  arrays (`IntArray`, etc.) map to `[I`-style descriptors; generic
  `kotlin.Array<T>` unwraps to `[` with boxed element erasure and
  participates in generic supertype override substitution; and Kotlin
  function types—structural `(A) -> R`, `suspend`, named
  `kotlin.FunctionK` / `kotlin.jvm.functions.FunctionK`, and
  `kotlin.coroutines.SuspendFunctionK`—emit
  `Lkotlin/jvm/functions/Function{arity};` for JVM arity up to 22 and
  `Lkotlin/jvm/functions/FunctionN;` for arity 23 and above.
- Uniqueness is `MonikerUnique::Global` (sent as LSP
  `UniquenessLevel::Scheme`) for `Public` and `Protected` declarations,
  and `MonikerUnique::Document` otherwise. Kind is `Export` at a
  workspace declaration's own name and `Import` at workspace references
  and inside library documents (`library_moniker`).

### Library content (`vlie_ide_declaration_rendering::library`, `vlie_lsp::library`, `REQ-8609`, `REQ-9874`, `REQ-9875`)

- **URI scheme and fallback**: The server emits library locations as
  `vlie-lib:///<archive-hash>[-<release>][.<source-set>]/<binary-name>.<java|kt>`.
  The archive segment names the classpath entry the requesting
  compilation reads: its content hash, then `-<release>` for an entry
  read at a release, such as a `ct.sym` view or one release of a
  multi-release archive, and `.<source-set>` for one source set of a
  Kotlin Multiplatform composite metadata archive, so each view's
  document opens again by its path. It accepts the empty authority
  written or omitted (`vlie-lib:/<archive-hash>/...`) as the same
  document and refuses a nonempty authority, a relative path, another
  scheme, or a malformed escape. A `SymbolId` names the exact archive
  view by its content hash, optional `-<release>` and optional
  `.<source-set>` so resolving the payload recovers the member index of
  the selected copy. When the client declares
  `workspace.textDocumentContent`, `vlie-lsp` advertises the `vlie-lib`
  scheme and serves read-only text from `workspace/textDocumentContent`.
  Serving `vlie-lib:` rather than always-extracted `file:` copies
  ensures editors treat library views as read-only instead of letting
  users make ineffective edits to cached files. Unconfined clients
  without `workspace.textDocumentContent` receive a fallback `file:` URI
  pointing to a read-only copy extracted atomically via temporary file +
  rename under `$XDG_CACHE_HOME/vlie/library` (or
  `~/.cache/vlie/library`). Copies are compared with bounded scratch
  space, reused only when read-only and identical, and rejected when
  their canonical parent leaves the cache root or the destination is a
  symbolic link. For confined attachments without that capability,
  library locations are omitted and no cache copy is extracted.
  `extracted_document_path` accepts only a nonempty relative sequence of
  normal path components below the configured cache root.
  `parse_document_path` rejects non-hex archive hashes, a release suffix
  that isn't a number, a source set suffix that is empty or holds
  characters other than ASCII letters, digits and `_`, and unsafe path
  segments (empty segments, `.`, `..`, or any segment containing `.`,
  `\`, or `\0`). Debugger source mapping is out of scope and owned by
  the debugger adapter.
- **Source vs. rendered stub**: Prefers source from the build model's
  `JarEntry.sources`, `<name>-sources.jar` beside the binary JAR, or the
  JDK's `src.zip`: `lib/src.zip`, whose entries have a module prefix, or
  a JDK 8's in its root directory, whose entries have none. The source
  file named after the class is taken first. A Kotlin file facade, a
  part of a multi-file facade and a second class of a file have another
  file name, so the file the class's `SourceFile` attribute names comes
  next, in the class's package directory and then anywhere in the
  archive. The attribute supplies a file name, without an archive path
  separator. Each is taken only if it declares the class's package and
  the class or one of the facade's declarations. This selection
  (`Sources::shown` in `library/sources.rs`) is the only one for
  documents, and the text search in library sources (`SPC-0270`) uses it
  too. Both document lookup and text search probe and open source
  archives through the `LibrarySourceReader` port. The classpath can
  carry an immutable reader view, which the editor uses consistently for
  search, document lookup and documentation. Without one it uses the ZIP
  adapter. Replacing the view invalidates source-dependent queries. It
  probes for cancellation at each entry it examines. Collection of
  member classes probes every archive index entry before filtering by
  name. The shared source read limits raw bytes and recovers UTF-8 for
  both hosted and ZIP archive entries. A file longer than 16 MiB, the
  limit of a workspace file, isn't read; the bytes read are counted, not
  the size the archive states. In a file that isn't UTF-8, each invalid
  sequence is a replacement character. When no source is found, Vlie
  renders bodyless signature stubs from `ClassStub`s (top-level class
  plus its member classes, at most 64 deep, without anonymous and local
  ones and enum entries' own classes) rather than decompiling bytecode,
  because decompiled bodies can mislead when wrong. Stubs render in Java
  or Kotlin (when `kotlin_info` is present, rendering Kotlin properties
  without JVM accessors and file facades as top-level declarations,
  typealiases among them, and rendering nested aliases within their
  class), omit private and synthetic members using declaration flags and
  Kotlin metadata roles, retain legal dollar identifiers, use the shared
  renderer (`SPC-0310`) with Kotlin metadata when available, name each
  JVM parameter as its class file does (`MethodParameters` or debug
  information) and otherwise `arg0`, `arg1`, ... so the declaration
  parses, quote a Kotlin name that needs backticks, leave out a class or
  member whose name the stub's language can't write, omit bodies, and
  emit `@Deprecated` only (other annotations and Javadoc/KDoc are not
  carried in `ClassStub`). Kotlin aliases use the same metadata type
  conversion and formatter as other members, including escaped names and
  enclosing type arguments. Unresolved declaration types in generated
  documents use `Any` in Kotlin or `Object` in Java so the stub remains
  parseable; hover uses `?`.
- **Locating inside library documents**: Both source and rendered stubs
  are parsed to extract their `ItemTree` and locate declarations by name
  and parameter count, disambiguating class member overloads by
  parameter types with the documentation matcher (SPC-0310). The
  generated Kotlin document compares metadata types in the package the
  document is written in, using the same formatter as its declarations.
  Every returned range matches the served text. The members of a Kotlin
  file facade are the document's top-level declarations
  (`library/facade.rs`). The two sides are paired one to one, so the
  declaration found for a member always leads back to that member. In
  source they are paired by kind, Kotlin name and the counts of context
  parameters, receivers and value parameters. Of several such
  declarations, those whose receiver, context and value parameter types
  with their arguments and nullability, result type and type-parameter
  bounds agree in most places are paired first. Name comparison
  preserves explicit qualifiers and literal dollars in Kotlin class IDs.
  In a rendered stub they are paired by rendered name and parameter
  count, in the order the stub lists them. Each field of one Java
  declaration is located at its own name. Inside a `vlie-lib` document,
  declarations' own names, headers, and imports resolve; library bodies
  are not analyzed.
- **Refresh (`REQ-9875`)**: `vlie_lsp::library::Served` records the
  xxHash3 text hash of each open served `vlie-lib` document, and
  `didClose` removes closed `vlie-lib:` paths so refreshes target only
  open served documents. After re-indexing, a background job recomputes
  open served documents and sends
  `workspace/textDocumentContent/refresh` for any whose text changed
  (for example, when a newly synced source archive replaces a rendered
  stub). Only a content fetch updates the served hash. A refresh
  response or refusal leaves it intact so a later reload can ask again
  if the client has yet to fetch the new text. Documents whose class is
  absent from the classpath are omitted from refresh because refreshing
  them would only fetch an error.

### Unified document resolution and location conversion

- **`vlie_lsp::document` (`REQ-9924`)**: No LSP document handler
  branches on URI scheme; every document request runs through
  `vlie_lsp::executor::on_document`, which resolves its URI once via
  `locate` (main loop) and `Document::resolve` (snapshot) into
  `Document::Workspace(SourceFile)` or
  `Document::Library(Arc<LibraryDocument>)` (handling `vlie-lib:` URIs
  and extracted cache copies identically). Extracted library copies
  under `library_root` are never opened as workspace `SourceFile`s
  because their classes would collide with classpath declarations and
  produce false diagnostics; `didOpen` ignores them and
  `document::locate` maps them to `Located::Library`. Library documents
  produce no diagnostics, and handlers that edit or require body
  analysis return empty or refuse on library documents.
  `SyntaxDocument::Library` parses library text on demand per request
  rather than caching parses in Salsa.
- **`vlie_lsp::convert::Converter` (`REQ-6061, REQ-6062`)**: Each
  request constructs one `Converter`, caching each workspace file's and
  library document's URI, `LineIndex`, and lazily computed content hash
  for the lifetime of that request, and is shared across all
  place-returning features (definition, declaration, type definition,
  implementation, references, workspace symbols, type and call
  hierarchies, workspace edits, rename, completion imports, code lenses,
  and inlay hints). Every `NavTarget` and `LibraryLocation` converts
  with `full_range` as declaration range and `focus_range` (its name) as
  selection range — so definition, workspace symbols, and document
  symbols agree on the same selection — and
  `LocationLink.originSelectionRange` is the range of the name the
  request was made on (`name_at` or `library_symbol_at`). Every `file:`
  and `vlie-lib:` URI is constructed through `vlie_lsp::uri` alone
  (never by string concatenation in handlers), and location conversion
  lives in `vlie-lsp` rather than the IDE navigation and rendering
  crates because the IDE navigation and rendering crates is unaware of
  URIs and the negotiated position encoding. Unconvertible targets
  return an LSP error. When a confined client lacks library content
  support, the converter omits library locations while retaining
  workspace locations. Semantic token positions encode relative deltas
  and do not go through `Converter`.

## Failure paths

- Below a request's registration level (for example,
  `textDocument/definition` below `FullyParsed`), dynamic clients do not
  register the request and static clients receive `null` or empty when
  the underlying data is unavailable.
- Unresolved names, missing declarations, or stale
  `ResolveItem::Anonymous` payloads after edits yield `null` or empty
  results.
- `workspace/textDocumentContent` returns `-32602 InvalidParams` when
  given a non-`vlie-lib:` URI, an invalid or traversal document path, or
  a class absent from the current classpath.
- Unconvertible files or unwritable cache-extracted library copies
  return `ResponseError` (`InternalError`) via `Converter`.
