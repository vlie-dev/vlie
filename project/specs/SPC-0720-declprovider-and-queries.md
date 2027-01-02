---
id: SPC-0720
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-5721,
    REQ-5723,
    REQ-9772,
    REQ-3009,
    REQ-3010,
    REQ-3011,
    REQ-3012,
    REQ-3013,
    REQ-3014,
    REQ-3015,
    REQ-3016,
    REQ-3017,
    REQ-8666,
    REQ-8667,
  ]
---

# The DeclProvider trait and declaration queries

## Status

| Aspect                    | State                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation status     | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Owning crates and modules | `vlie-item-tree` (item records, collection, and persistence), `vlie-declaration-index` (providers, canonicalization, tracked declaration and source queries), `vlie-declaration-types` (member records, contracts, and pure type projections), `vlie-declarations-kotlin` (aliases, projection, and override checks), `vlie-extension-declarations` (extension synthesis), `vlie-binary-declarations` (owned stub data), `vlie-library-index` (binary lookup), `vlie-salsa`, `vlie-hir-queries`, and `vlie-type-hierarchy` |

## Scope

This specification covers the `DeclProvider` abstraction and its
`TypeDecl` wrapper, the Salsa declaration and visibility queries in
`vlie-declarations-kotlin`, JVM name projection for Kotlin declarations,
companion-object resolution, and declaration/member lookup for local and
anonymous classes in `vlie-hir-queries` and `vlie-inference-bodies`.

It reads per-file `ItemTree`s (`SPC-0710`) and bytecode `ClassStub`s
(`SPC-0730`, `SPC-0740`). The high-level identifier and cross-language
model is specified in `SPC-0700`.

## Boundary

`vlie_declaration_index::DeclProvider`
(`crates/frontend/vlie-declaration-index/src/decl_provider.rs`) is a
`Send + Sync + Debug + 'static` trait. `TypeDecl` delegates to the
provider in `TypeDeclKind` and shares a lazily initialized
`Arc<OnceLock<MemberIndex>>` (`all`, `by_index`, `by_name`,
`by_kotlin_name`, `by_java_name`, `kotlin_entries`).

Core declaration methods:

- **Identity and shape:** `fqn`, `origin`, `kind` (`DeclKind`),
  `visibility`, `modifiers`, `annotations`, `source_location`,
  `class_copy`, `with_compilation`, `references_workspace_type`.
- **Generics and hierarchy:** `type_params`, `type_param_bounds`,
  `type_param_bound_vars`, `type_param_annotations`, `superclass`,
  `interfaces`, `supertype_type_args`, `supertype_enclosing_type_args`,
  `nested_types`, `permitted_subtypes`. The binary `TypeDecl` also
  exposes the declared permit count before resolution drops unreadable
  types, allowing coverage to distinguish a complete hierarchy from a
  partial list.
- **Members:** `members`, `member`, `members_by_name`,
  `members_named_in`, `member_type_ref`, `member_param_type_refs`,
  `java_member_nullability_info`, `member_param_names`,
  `member_param_count`, `member_declares_type_params`,
  `member_generic_signature` (returning `Option<Box<[TypeParamDecl]>>`,
  the member's own declared type parameters without re-converting
  parameter types), `member_throws`, `member_constant`,
  `member_is_kotlin_property`,
  `member_is_kotlin_synthetic_or_property_part`,
  `member_kotlin_param_shape`, `member_kotlin_value_params`,
  `member_contract`, `member_inline_param_kind`,
  `member_param_allows_non_local_return`, `member_deprecation`,
  `member_kotlin_api_availability`, `member_preview_api`,
  `member_restricted`, `member_safe_varargs`,
  `member_polymorphic_signature`, `member_param_requires_identity`,
  `jvm_member_descriptor`, `kotlin_declaration`,
  `kotlin_value_parameter_names`, `source_block_function_address`.
- **Language and class-file metadata:** `is_inner_class`,
  `is_anonymous_class`, `is_value_based`,
  `type_param_requires_identity`, `profile`, `is_documented`,
  `class_file_targets`, `class_file_annotations`, `deprecation`,
  `deprecated_by_doc`, `kotlin_api_availability`, `preview_api`,
  `rejected_at`, `read_notes`, `companion_object_name`,
  `companion_fact`, `is_kotlin_file_facade`,
  `is_kotlin_multifile_facade`, `is_kotlin_class`,
  `is_kotlin_value_class`, `is_source_facade`,
  `record_component_type_refs`.

Notes on specific methods:

- `record_component_type_refs(db)` is `Some` for every record, with an
  empty list for a record that has no component. A class file is a
  record when its superclass is `java.lang.Record`.
- `deprecation(db)` and `member_deprecation(db, member_index)` read
  `@Deprecated` and `@java.lang.Deprecated` in source of both languages,
  `@kotlin.Deprecated` in Kotlin source, and the doc comment tag.
- A supertype argument `T & Any` is the type parameter with a stated
  non-null occurrence, from source and from Kotlin metadata.
- `member_inline_param_kind(db, member_index, param_index)` classifies a
  Kotlin member's 0-based value parameter into `InlineParamKind`
  (`NonInline`, `Noinline`, `Crossinline`, `Inline`) from its `inline` /
  `noinline` / `crossinline` modifiers and syntactic parameter type
  (rejecting primitives, arrays, type variables, and nullable types as
  `NonInline`). `member_param_allows_non_local_return` delegates to it
  and returns `true` only for `InlineParamKind::Inline`.
- `members_named_in(db, language, name)` returns the members code of
  `language` calls `name` without altering the raw member list exposed
  by `members`, `member`, and `members_by_name`. For Java callers, it
  reads `by_java_name` (excluding `MemberStub::kotlin_only` members) and
  falls back to `members_by_name`, returning the class file's raw names
  and `Field` entries. For Kotlin callers, it consults `by_kotlin_name`
  before falling back to `members_by_name`: functions renamed by
  `@JvmName` or value-class mangling are indexed under their Kotlin
  source names, and on a compiled Kotlin class with decoded `@Metadata`
  (`kotlin_class_info().is_some_and(|info| !info.metadata_undecoded)`),
  `MemberDeclKind::Field` entries are omitted because every
  Kotlin-declared value member is a `Property` or `EnumConstant`.
  Instance methods absent from decoded Kotlin class metadata are omitted
  as well, except the exact structural candidates of ambiguous metadata
  reconciliation. The omitted methods include JVM forwarding methods
  generated for legacy interface defaults. Kotlin callers inherit the
  interface declaration with its metadata-backed signature, including
  parameter and lambda receiver types. JVM static members and
  constructors keep their lookup rules. Java classes and Kotlin classes
  whose `@Metadata` did not decode keep their JVM members for Kotlin
  callers.
- `kotlin_api_availability` and `member_kotlin_api_availability` (and
  the free helpers `source_api_availability`,
  `source_property_api_availability`, `top_level_fn_api_availability`,
  `script_property_api_availability`, and `type_alias_api_availability`
  in
  `crates/frontend/vlie-declaration-index/src/decl_provider/kotlin_api.rs`)
  return a
  `KotlinApiAvailability { property, getter, setter, hidden_since }`
  whose bounds are three-part
  `SinceKotlinVersion { major, minor, patch }` values checked against a
  `KotlinApiUseSite` (`Read`, `Write`, or `Reference`). Source
  availability resolves its annotations using the first named import of
  each simple name and the distinct star-imported packages in source
  order. The pure `KotlinAnnotationImports` table in
  `vlie-declaration-types` reads each import once and is loaded only
  when an unqualified annotation requires it. Declaration-level bounds
  restrict all use sites, `@get:SinceKotlin` restricts `Read` only, and
  `@set:SinceKotlin` restricts `Write` only. Bounds come from
  `@SinceKotlin("V")` on source declarations (including source
  `MemberItem::EnumConstant` entries, while bytecode enum constants
  remain unrestricted) and accessors (`@get:`, `@set:`, or explicit
  `get()`/`set()` annotations), and from binary annotations plus
  `hidden_api_since` on compiled classes, `.kotlin_builtins`, and klibs.
  `type_alias_api_availability` merges the typealias's own bound with
  the expanded class's `kotlin_api_availability`. Declarations paired
  with `@WasExperimental` remain unrestricted because kotlinc enforces
  them through opt-in diagnostics rather than hiding them.
- `superclass` and `interfaces` return the references as the declaration
  writes them, unresolved and without implicit supertypes: the clauses
  of a source class, or the names in a class file. In a Kotlin class the
  first written supertype takes the superclass's place, whatever its
  kind.
- `vlie-name-resolution` resolves the hierarchy (`direct_supertypes_in`,
  `resolved_superclass_in`, `resolved_interfaces_in`,
  `resolve_nested_type_in`, `inherited_nested_types_in`, SPC-0600), and
  every reader above it asks there. `vlie-declaration-index` itself
  reads the class a written type names and the direct supertypes through
  the `DeclarationResolver` entry that `vlie-name-resolution` submits
  (`declaration_resolver.rs`). Kotlin alias lookup in
  `vlie-declarations-kotlin` reads actual declared classifiers along
  that superclass chain. `TypeScope` carries the class chain, the
  declaration’s own type parameters, and `TypeParameterScope`. For
  Kotlin it checks capture before advancing past each class; for a class
  header it starts at the parent and accounts for whether the declaring
  class is `inner`. A nested alias RHS hides all enclosing type
  parameters. Enclosing classifiers remain in scope for both paths. Java
  declaration lookup retains its existing enclosing type-parameter
  search. Supertype arguments and bounds use the same scope as
  superclass lookup.
- Non-qualified local and anonymous classes in both Java and Kotlin
  resolve their direct supertypes and inherited nested types through the
  same functions across `vlie-name-resolution`, `vlie-inference-bodies`,
  and `vlie-analysis`. Java qualified anonymous creations
  (`outer.new Inner() {}`) and local or anonymous classes lexically
  enclosed by them resolve their receiver-dependent supertype edges,
  inherited nested types, and body lookups through
  `vlie-inference-bodies` (`qualified_anonymous`).
- `TypeDecl::binary_supertypes` gives the direct supertypes of a
  declaration whose names no import binds: a class file and a modeled
  Kotlin builtin. It answers `None` for a source class.
- Class-file-only attributes (`member_throws`, `permitted_subtypes`,
  `record_component_type_refs`, `member_constant`, `read_notes`,
  `rejected_at`, `class_file_targets`, `profile`, `is_value_based`,
  `preview_api`, `member_restricted`) answer for `BytecodeTypeDecl` and
  keep defaults on source providers, where consumers read the file's
  `ItemTree` or `vlie-name-resolution` directly (`REQ-9772`).
  `member_throws` preserves generic thrown type variables as
  `TypeRef::TypeVariable` for call-site instantiation.
- `TypeDecl::kotlin_sealed_subtypes` resolves the direct sealed subclass
  names of a decoded Kotlin class file in its declaration's class view.
  The JVM `PermittedSubclasses` attribute continues to serve Java's
  permits semantics independently.
- The JVM reader's bytecode declaration view excludes
  `MemberStub::kotlin_only` members from enumeration and name lookup. It
  shares the underlying stub and preserves member indices, so a
  Kotlin-only declaration remains available for Kotlin import existence
  and API-version selection. The pooled declaration's Java name lookup
  also excludes these members.
- `BytecodeTypeDecl` reads Kotlin facts from the stub's Kotlin model: a
  class type parameter takes the declaration-site variance its metadata
  states (`out` as `Variance::Covariant`, `in` as
  `Variance::Contravariant`); a stub `Visibility::Internal` maps to
  `Visibility::Internal`; and `member_type_ref` and
  `member_param_type_refs` give a type its own outermost nullability
  from the member's `nullability` and `param_nullability` when the stub
  states one (from Kotlin metadata or a nullability annotation), and the
  class's `nullability_default` otherwise. An enum constant has the
  non-null type of its declaring enum, including metadata-only
  constants; Java nullability enhancement does not change that type.
- Kotlin's JVM compiler erases generic signature arguments containing
  `Nothing`, including arguments at nested positions. In the Kotlin
  declaration view, `supertype_type_args` and
  `supertype_enclosing_type_args` restore arguments from
  `KotlinClassInfo::supertypes` wherever the corresponding JVM signature
  has erased them. The merge preserves the remaining signature, descends
  through generic arguments, wildcard bounds, arrays and enclosing
  types, and reads their nullness and function-type shapes through the
  same declaration view as the rest of the hierarchy. Metadata that
  describes a raw Java type retains that raw form. The JVM declaration
  view retains the erased signature at every depth for Java readers.
  Archive copies with different Kotlin supertype metadata cannot share a
  supertype walk; restored type references also participate in workspace
  shadowing checks (`REQ-3011`).
- For Kotlin bytecode declarations, `annotations` and each member's
  `MemberDecl::annotations` return the qualified annotation names and
  decoded enum, class-literal, string, and boolean argument facts from
  the stub's Kotlin annotation model. `resolve_binary_class` reads the
  requesting class view and constructs the same nested declaration
  identity as a qualified source reference. The same provider supplies
  source annotations through the item tree.
- `member_kotlin_value_params` reads parameter names, default flags, and
  vararg flags from Kotlin function and constructor metadata. It
  excludes extension receivers.
- Callable availability uses `KotlinApiAvailability::hidden_since`,
  which holds the first API version that hides a source or binary
  callable for every use site:
  `@Deprecated(level = DeprecationLevel.HIDDEN)` hides it at every
  version, and with `@DeprecatedSinceKotlin` it is hidden starting at
  `hiddenSince`, while the warning and error stages remain candidates.
  Classifier shadowing checks `@Deprecated(HIDDEN)` and
  `@DeprecatedSinceKotlin` on classes and type aliases via
  `class_gives_way` and `type_alias_gives_way`. An annotation written in
  source counts when its name resolves to the `kotlin` package's class
  through the file's imports, so an alias import counts and a class of
  the same name that the file sees first doesn't. Package, member, and
  extension lookup apply the same predicate before overload selection
  using the reader's API version, which defaults to the language version
  (`SPC-0180`). The declaration and its JVM member identity retain their
  annotation facts independently of the caller's version.
- `DirectSupertypes::complete` holds when every written supertype
  resolves. An implicit superclass doesn't account for an unresolved
  interface. For a class file the superclass and the interface list are
  checked separately against the stub. For a local or anonymous class,
  `vlie-inference-bodies::supertypes::resolve_direct_supertypes`
  combines `vlie-name-resolution::resolved_supertypes_complete` with
  diamond-argument settlement and inference-layer completeness for
  qualified anonymous creations and body classes lexically enclosed by
  them.
- `member_polymorphic_signature` reads
  `MemberStub::polymorphic_signature` for bytecode or evaluates the
  shared `vlie_binary_declarations::is_signature_polymorphic` predicate
  for source declarations (declared directly in
  `java.lang.invoke.MethodHandle` or `java.lang.invoke.VarHandle`,
  `native`, with a sole `java.lang.Object[]` parameter, without checking
  `@PolymorphicSignature` or `VARARGS`). Other providers return false.
- `TypeDecl::members_named_in` reads `MemberIndex::by_java_name`
  (excluding `MemberStub::kotlin_only` members) and falls back to
  `members_by_name` (class-file JVM names) for Java callers, and uses
  `MemberIndex::by_kotlin_name` (and `kotlin_entries` for Java enum
  synthetic `entries`) for Kotlin callers. For a compiled Kotlin class,
  Kotlin lookup resolves functions and properties by their metadata
  names and excludes JVM-only property getters, setters, and backing
  fields (`PropertyPart`), `$default` bridges (`DefaultBridge`), and
  JVM-only names of renamed functions (`@JvmName`, value-class mangling,
  internal `$module` suffixes).
- `TypeDecl::eq` compares `type_index` and the declaration kind
  structurally, leaving out only the member cache the kind determines,
  so Salsa never backdates `type_decl` past a real declaration edit
  (`REQ-7927`).

## Behaviour

The Java source declaration view classifies written declaration and
type-use nullability annotations against the declaring file's imports
and visible types (`SPC-0500`), including Java 25 `ImportItem::Module`
(`import module M;`) imports consulted after star imports and
`java.lang`. `normalized_java_declarations` reads the raw ItemTree,
source type index and classpath before plugin augmentation;
`SourceTypeDecl` and direct member readers share the resulting types,
including class and method type-parameter bounds. The view scans each
raw class for candidate annotations before copying it, and normalizes
enum constant bodies in their own member scope. The normalized component
type supplies a record's implicit field, accessor and canonical
constructor parameter. The raw ItemTree remains independent of the
annotation declarations it names.

`TypeRef::Annotated` carries type-use annotations into JVM projection
for `@JvmWildcard` and `@JvmSuppressWildcards` policy evaluation; those
annotations are consumed and stripped from the projected Java types. In
parameter, setter, and contravariant positions, JVM projection emits
declaration-site variance wildcards matching kotlinc: covariant (`out`)
type parameters on built-in collections (`List`, `Set`, `Collection`,
`Iterable`, `Iterator`, `ListIterator`, `Sequence`, `Map` value, and
both `Map.Entry` key and value) and user-defined Kotlin declarations
project to `? extends T` unless the argument is a primitive, array, or
final class (enums, interfaces, open, abstract, sealed classes, and type
parameters keep `? extends`), while contravariant (`in`) type parameters
(such as `Comparable<T>` and user-defined `in` parameters) project to
`? super T` even for final classes. Function types project parameter
positions contravariantly and the return type covariantly. Return types,
getters, fields, supertypes, type parameter bounds, and arguments nested
inside invariant type parameters (such as `MutableList<List<T>>` and
`Array<T>`) suppress wildcards by default. `@JvmWildcard` forces a
wildcard on a variant type argument, and `@JvmSuppressWildcards` carries
an explicit three-state policy (`Default`, `Suppress`, `Enable`) across
files, classes, members, parameters, and annotated type arguments so an
explicit `@JvmSuppressWildcards(false)` on an enclosing scope enables
wildcards in nested return, getter, and field positions unless
overridden by an inner `@JvmSuppressWildcards(true)`. Explicit Kotlin
use-site variance remains part of the type.

Only files marked `@file:JvmMultifileClass` share a source facade in the
same package and compilation, and facade filenames starting with an
ASCII digit prefix `_`. Plain Kotlin `class` declarations (not `open`,
`abstract`, or `sealed`) and non-interface class methods (unless `open`,
`abstract`, or non-`final` `override`) carry `Modifiers::FINAL`, and
`final override` properties keep `Modifiers::FINAL`. Top-level `private`
classes (not top-level `private` functions or properties) project to
package-private JVM visibility. Parameters of resolved value classes,
including nested, imported and library classes, project to their
underlying JVM types in unboxed positions. A source representation
resolves in its declaring file. A type parameter erases to its first
bound or Object. A `kotlin.Result` parameter alone unboxes without
triggering name mangling, so `resumeWith` keeps its name. A member
returning `Result` or taking another value class uses the complete
descriptor, including `Result`, for its suffix. The Kotlin ABI suffix
uses the first five MD5 digest bytes of the Kotlin signature encoded in
URL-safe Base64 without padding. Methods and property accessors use the
signature before erasure, including the receiver, context parameters and
any setter value. `@JvmOverloads` recomputes value-class ABI hashes per
generated overload. An internal member's module suffix follows the
value-class hash; an empty Kotlin module name produces no `$` suffix. An
explicit `@JvmName` fixes the name without either suffix. `@Throws` and
`@JvmSynthetic` apply to constructors and property accessors as well as
functions. Companion `lateinit var` fields lift onto the enclosing class
as static fields. `@JvmRecord` primary constructor components use the
return/field wildcard policy and retain their component accessor names
alongside data-class `componentN` names.

Type projection maps `suspend` function types to a trailing
`kotlin.coroutines.Continuation<...>` parameter and a `java.lang.Object`
return type, maps function arities >= 23 to
`kotlin.jvm.functions.FunctionN`, retains `kotlin.Unit` for nullable
`Unit?` return types rather than `void`, erases `Array<*>` and
`Array<in T>` to `java.lang.Object[]`, and projects `qualifier_args` on
nested named types. In-scope type parameters shadow Kotlin
default-imported built-ins during JVM type projection, leaving
unqualified references to them unmapped (including in `suspend`
continuation arguments). Class checks include value classes and
interface checks include fun interfaces. Kotlin annotation classes
implement `kotlin.Annotation` as an interface. `jvm_projection` supplies
`java.lang.Object` for Kotlin classes, while `SourceTypeDecl` supplies
`java.lang.Enum` and `java.lang.Record`.

`TypeDecl::kotlin_member` exposes the Kotlin record associated with a
bytecode member, and `TypeDecl::kotlin_class_info` exposes class-level
metadata. The signature renderer uses the declaration model’s conversion
functions for JVM and Kotlin metadata types. The metadata type adapter
recovers suspend-function results from lowered continuation parameters
and omits the continuation from the source-level function type.
`jvm_member_is_vararg` exposes the bytecode member’s JVM variadic flag
independently of Kotlin value parameters. `kotlin_return_type`,
`kotlin_receiver_type`, `kotlin_context_parameter_types`,
`kotlin_value_parameters` and `kotlin_type_parameters` adapt the source
signature for Kotlin calls while Java reads the JVM descriptor. The
declaration adapter uses metadata for parameter names, defaults, vararg
positions, modifiers and property relationships. Kotlin constructor
metadata supplies the same value-parameter records as function metadata.
`kotlin_member_constant` reads a compiled constant through its property
metadata and linked JVM field so Kotlin consumers retain unsigned
widths. `member_constant` reads the JVM field value. A class view
carries its compilation platform. Non-JVM views exclude JDK classes and
cannot fall back to a class copy found only on a JVM classpath. JVM
projection accounts for internal module suffixes, accessor JVM names,
extension and context parameters, synthetic visibility and declared
exceptions.

### Provider implementations

| Provider                       | Backing data                                                                                                                                                                                                                                      | `DeclOrigin`                                |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- |
| `SourceTypeDecl`               | Extended/projected `ItemTree` + `ItemLoc`                                                                                                                                                                                                         | `DeclOrigin::Source(FileId)`                |
| `BytecodeTypeDecl`             | `ClassStub` (`vlie-binary-declarations`) + `ClassCopy` + optional `CompilationId`                                                                                                                                                                 | `DeclOrigin::Bytecode` (`REQ-8667`)         |
| `SourceFacadeDecl`             | Kotlin file `ItemTree` top-level functions and properties (declared view only)                                                                                                                                                                    | `DeclOrigin::Source(FileId)`                |
| `KotlinBuiltinDecl`            | Synthetic Kotlin builtin metadata (`kotlin.Int`, `kotlin.collections.List`, `kotlin.sequences.Sequence`, etc.), open/abstract modalities, `kotlin.Any`'s three methods, `kotlin.Unit`'s Java-visible `INSTANCE` field, + optional `CompilationId` | `DeclOrigin::Error` (the builtin's package) |
| `MethodTypeParamsDecl`         | Source function, method, constructor, and generic property `TypeParam`s in `source_declarations`                                                                                                                                                  | `DeclOrigin::MethodTypeParams`              |
| `BytecodeMethodTypeParamsDecl` | Bytecode method `Signature` type parameters                                                                                                                                                                                                       | `DeclOrigin::BytecodeMethodTypeParams`      |
| `SchemaDecl`                   | Ordered compiler-plugin schema column declarations and body-relative call address                                                                                                                                                                 | `DeclOrigin::Schema`                        |
| `ErrorDecl`                    | Empty sentinel (zero members, empty FQN)                                                                                                                                                                                                          | `DeclOrigin::Error` (and unhandled origins) |

Notes on specific providers:

- A class-file method type-parameter declaration exposes its declaring
  class identity and type parameters from the same class-file copy, so
  generic signature bounds resolve both class and method variables.

- **`SourceFacadeDecl` vs. JVM facades:** `SourceFacadeDecl` serves only
  the declared view (Kotlin names, indexed by top-level item position in
  `ItemTree`, used by Kotlin resolution and `declared_member`). Java
  reads the synthetic facade class with JVM names from `jvm_projection`
  via `jvm_type_decl`.
- **`DeclOrigin::BytecodeMethodTypeParams` and `Option<TypeId>`
  owners:** Unlike `DeclOrigin::Bytecode` (which carries no archive
  identity), `BytecodeMethodTypeParams` retains
  `(jar_index, class_path, member_index)` because `member_index` indexes
  a single archive copy's member list; `method_type_param_owner_in_view`
  mints it from the copy that listed the method in the reading class
  view. Both `method_type_param_owner_in_view` and
  `method_type_param_owner` return `Option<TypeId>`—mapping Kotlin
  source file facades uniformly across `Declared` and `Jvm` views to
  `DeclOrigin::MethodTypeParams` at `(ItemLoc::top_level(index), 0)`,
  and returning `None` when a declaring class cannot be located rather
  than synthesizing a `DeclOrigin::Error` owner.

### Declaration and visibility queries

| Query or helper                                                                                                                              | Kind            | Role                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------------------------------------------------------------------------------------------------------------------------------------------- | --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `workspace_type_index(db)`                                                                                                                   | Tracked query   | Indexes workspace source top-level classes (two-pass so real modules beat catch-all roots, each file once under its `declaring_file`) plus Kotlin source facades (`source_facade_classes`) into `TypeIndex`                                                                                                                                                                                                                                                                                                                                                                                       |
| `module_visibility(db, assignments)`                                                                                                         | Tracked query   | Computes per-module dependency visibility ranks                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `class_views(db, compilations, classpath)` / `compilation_class_view`                                                                        | Tracked queries | Maps each compilation to its ordered `ClassView` over classpath archives and its `--release` JDK `ct.sym` view                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `type_decl(db, type_id)`                                                                                                                     | Tracked query   | Resolves `TypeId` to `Arc<TypeDecl>` in the pool/declared view; reads Java source via `java_declarations` and bytecode via `class_copies`/`lookup_class_stub`                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `jvm_type_decl(db, tid)`                                                                                                                     | Tracked query   | Resolves a Kotlin source `TypeId` through `jvm_projection`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `class_copies(db, tid)` / `class_copy_decl(db, tid, jar, path)`                                                                              | Tracked queries | Lists all classpath copies of a binary name and memoizes a `BytecodeTypeDecl` per archive copy                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `copies_differ(db, tid)`                                                                                                                     | Helper          | Reports whether a class differs across views: `class_copies(db, tid).len > 1`, `bytecode_refs_shadowed_by_workspace(db, tid)`, or `source_refs_depend_on_reader(db, tid)`                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `type_decl_in(db, key, tid)` / `type_decl_from(db, from, tid)`                                                                               | Helpers         | View-scoped declaration lookup combining `SourceView` (`Declared` vs. `Jvm`) and compilation `ClassView`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `declaring_language(db, key, tid)`                                                                                                           | Helper          | A class's language: its file's in source, else Kotlin when the copy `key` reads has `@kotlin.Metadata` (`is_kotlin_class`) and Java otherwise; `None` for an error type                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `declarations_in(db, key, file)`                                                                                                             | Helper          | Returns `jvm_projection` for Kotlin read in `SourceView::Jvm`, else `source_declarations` (`java_declarations` for Java, `kotlin_declarations` for Kotlin)                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `resolve_type_id` / `resolve_type_id_from` / `resolve_type_id_in_view`                                                                       | Helpers         | Checks `workspace_type_index` (filtered and ranked via `visible_types` for module/compilation visibility and facade hiding in Kotlin) then falls back lazily to `classpath_type_id` (`REQ-8666`)                                                                                                                                                                                                                                                                                                                                                                                                  |
| `companion_type_id(db, tid)` / `companion_type_id_in(db, view, tid)`                                                                         | Helpers         | Reads `companion_object_name` and resolves the companion as a nested type in the pool or in a `ClassViewKey` (`REQ-3009`, `REQ-3010`)                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `enclosing_class_type_id` / `enclosing_class_type_id_in` / `enclosing_instance_class` / `enclosing_instance_class_in`                        | Helpers         | Resolves the declaring or enclosing instance class of a member type in the pool or in a `ClassViewKey`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `declared_nested_type_id` / `declared_nested_type_id_in`                                                                                     | Helpers         | Looks up a member type a class itself declares, in the pool or in a `ClassViewKey`. `NestedLookup` tells it from an inherited one, which `vlie-name-resolution` finds. A class-file member resolves by its own class file and, in a Java reader's view, also when the enclosing class file declares it and no class file supplies it.                                                                                                                                                                                                                                                             |
| `classpath_package_member` / `classpath_package_members`                                                                                     | Helpers         | Selects matching static Kotlin facade members from the sorted package table, reading single-file facades (`k = 2`), multi-file parts (`k = 5`), and built-ins while skipping multi-file facade dispatchers (`k = 4`) whose JVM static methods duplicate their parts without Kotlin metadata, selecting metadata-declared functions and properties and exact ambiguous reconciliation candidates from decoded facades and retaining structural recovery for undecodable ones, checking whether the classpath can hold a facade in that package before creating query keys (`SPC-0700`, `SPC-0740`) |
| `classpath_class_unloadable` / `classpath_class_missing_dependency`                                                                          | Helpers         | Probes stub loadability (`J04005`) and immediate bytecode supertype presence (`K06014`), parameterized supertypes and member classes of source included, of the copy the reading file's compilation reads                                                                                                                                                                                                                                                                                                                                                                                         |
| `method_type_param_owner` / `method_type_param_owner_in_view` / `source_method_type_param_owner` / `declared_member` / `declared_member_loc` | Helpers         | Builds location-keyed `TypeId` owners (`Option<TypeId>` for class-based lookup, returning `None` for unresolvable declarations) across source, bytecode, Kotlin source facades, and body-local classes and maps projected JVM member indices back to Kotlin declarations                                                                                                                                                                                                                                                                                                                          |

Key query invariants and contracts:

- **`actual` identity across compilations.**
  `canonical_in_view(db, view, tid)` maps an `expect` class, or a class
  nested in one, to the nearest `actual` of the same name that the
  view's compilation sees and that a source set refining the `expect`'s
  declares (`REQ-2547`). The classifier may be an actual class or an
  actual typealias. The latter resolves its expanded target in its
  declaring scope through the Kotlin declaration port. A non-null class
  target with invariant type arguments passed through unchanged and in
  order supplies the class identity, preserving applied type arguments.
  The substitution applies wherever the platform one does, so a common
  signature naming the `expect` and a platform signature naming the
  implementing class agree. Nested classes resolve on that target. A
  common compilation sees no `actual` and keeps the `expect` class.
  `expect_class_files`, private to `vlie-declaration-index`, lists the
  shared source sets' files that declare an `expect` class. It reads no
  item tree in a workspace without refinement edges.
- **Platform identity across compilations.** javac searches the platform
  before the class path, which holds the output of other compilations.
  `canonical_in_view(db, view, tid)` maps a source declaration from
  another compilation to the bytecode identity of the same binary name
  in the reader's platform. It joins nested class names with a dollar
  sign for lookup. The identity comes from the selected class file's
  binary name and its actual `InnerClasses` member entry, also for
  `ct.sym` signatures. Metadata-only entries are identified by their
  library-index sentinel path. Each member name and enclosing class
  comes from that entry, so a literal dollar sign stays within the
  identifier, and a top-level class remains top-level even when its
  binary name has the prefix of another class. The recorded outer name
  remains available when its class file is absent. Java can resolve a
  member declared in the enclosing class before completing its own class
  file. Kotlin requires the member's own class file. The selected
  archive must be the reader's module patch or a visible JDK archive. An
  ordinary dependency cannot replace source. At `--release N` for Java
  readers, or `-Xjdk-release=N` for Kotlin readers (independent of
  `javac`'s `--release`), a class absent from the reader's platform at
  `N` keeps its source identity (`REQ-7931`, `REQ-7932`).
- **Source precedence.** The compiling source set keeps its own
  declarations. A patched source file and a module that declares
  `java.lang.Object` also keep their source identities.
  `compilation_of_file` uses the file's explicit compilation. Without
  one, it falls back to the assigned module's `main` compilation when
  the workspace records no compilations or the recorded table holds that
  `main`, and otherwise gives no compilation. A source path file reads
  as a compilation whose source path holds it. `ClassViewKey::of_file`
  and `visible_types` both read it, so a file's lookups and its class
  view agree. A pooled read has no compilation and keeps source
  identities.
- **Reading declarations.** `SourceTypeDecl::with_compilation` (and the
  other `DeclProvider::with_compilation` implementations) stores a
  `CompilationView` pairing the compilation id with whether the reader
  uses the Kotlin platform, sharing the file header and class item. The
  `CompilationView` participates in structural equality, while the
  shared derived member index does not (`REQ-7927`). Both the declared
  and JVM views resolve supertypes, class and method bounds, and
  concrete supertype arguments in their lexical scope and apply the
  reader's platform identity without downgrading a Kotlin reader to the
  Java platform view. Supertype argument lookup compares the resolved
  supertype in that same view.
- **Signature types.** Inference resolves written types with the
  declaring file's imports and class path. A common declaration's
  signature therefore names only what the common source set's class path
  holds, in a platform compilation too. Where only the platform source
  set depends on a library, a common signature that names one of its
  classes has an unknown type in every compilation, and a member access
  on it reports nothing. The platform source set's own signatures
  resolve the library. `canonicalize_type_in_view` applies the reader's
  platform identities throughout the resulting type, including type
  arguments, enclosing types, array elements, function types, and
  intersection bounds. It reuses unchanged types. This applies to
  constructor and method parameters, results, throws clauses, field and
  record component types, and override checks.
  `vlie_inference_bodies::inferred_member_return_type` canonicalizes the
  class identities of a Kotlin inferred function result with
  `canonicalize_identities_in_view`, after any projection to the JVM
  view. An inferred result or written member type of a Java declaration
  uses `canonicalize_type_in_view`. A written member type of a Kotlin
  declaration also canonicalizes identities, preserving its spelling of
  Java classes. Another compilation's `fun echo(x: MessageInfo) = x`
  returns the reader's platform `MessageInfo` as its parameter does. The
  Kotlin and Java analysis checks that compare a written type of another
  declaration, such as an overridden result, an overridden property's
  type, a type parameter's bound or an opt-in marker, read it with
  `resolve_type_ref_in_class_in` and the checked file's view, so an
  `expect` class in a common signature is the `actual` the file sees.
- **Kotlin builtin identity across compilations.** When compilations
  disagree on whether a Kotlin builtin (`kotlin.Int`, `kotlin.String`,
  `kotlin.collections.List`, …) comes from a workspace source, a
  platform standard library, or the classpath-less `KotlinBuiltinDecl`
  model, `canonical_in_view(db, view, tid)` — gated on
  `has_divergent_kotlin_builtins(db)` so uniform-classpath workspaces
  skip the lookup — maps a builtin `TypeId` whose origin is
  `DeclOrigin::Error` or `DeclOrigin::Bytecode` to the identity
  `kotlin_builtin_type_id_in_view(db, view.declared(), ...)` gives the
  reading compilation. For a member nested in a builtin (such as
  `Int.Companion` or `Map.Entry`), `canonical_in_view` maps to the
  reading compilation's nested declaration when that compilation
  declares it; a reader without a standard library has no nested
  declarations on `KotlinBuiltinDecl` and keeps the incoming identity.
  `KotlinBuiltinDecl::with_compilation` threads the reader's compilation
  into `supertypes` and `supertype_type_args` so modeled supertypes stay
  consistent with the reader's view.
  `BytecodeTypeDecl::resolve_type_ref`,
  `vlie_resolve::direct_supertypes_in` (covering Kotlin implicit
  `Any`/`Enum`/`Annotation` supertypes), and
  `vlie_resolve::type_imports` (unqualified and qualified Kotlin builtin
  lookup) likewise resolve and canonicalize builtins in the reader's
  view. `has_divergent_kotlin_builtins` tracks whether workspace sources
  declare a builtin or two unique compilation `ClassView`s disagree on a
  classpath builtin's visibility; it joins `platform_shadowable_files`
  and `expect_class_files` in `has_reader_dependent_sources` and marks
  Kotlin source classes reader-dependent in
  `source_refs_depend_on_reader`.
- **Cost.** `platform_shadowable_files`, private to
  `vlie-declaration-index`, indexes files declaring a top-level class
  also present in a JDK or patch archive, and files declaring a member
  class whose binary name a patch archive holds, even without its
  top-level class. Every matching source file participates, including
  copies of the same declaration name in different compilations.
  Candidate member names are matched against the declaration tree,
  including literal dollar signs in simple names. A JDK holds every
  class enclosing a class it holds, so its member classes need no
  separate scan. When it, `expect_class_files`, and
  `has_divergent_kotlin_builtins` are all empty/false,
  `has_reader_dependent_sources` is false, which skips type traversal
  and per-compilation substitution queries. Only classes from candidate
  files need a memoized platform lookup.

- `compilation_sees` shares the file-to-file compilation visibility
  predicate with editor consumers. The asking file sees as the
  compilation its class view reads through: its own, else its module's
  `main`, else the whole workspace. `class_copy_decl_of` reads a
  bytecode provider from a specific archive copy, preferring that
  archive for its enclosing class files. Pool, compilation and projected
  readers resolve the canonical member identity in their selected owner
  view, even when the member has only one copy. Method type-parameter
  providers preserve the same identity; an unscoped method owner uses
  its recorded class-file archive. The selected providers share
  content-only caches. `source_package_members` finds the functions and
  properties, extensions included, that Kotlin source declares in a
  package under a name and that the requesting file's compilation sees.
  `source_facade` reads the per-file `indexed_file_types` projection
  (`SPC-0120`), so a body edit leaves the tables that join many files'
  facades valid.
- **Lazy classpath and JDK resolution:** `workspace_type_index` holds
  source types and Kotlin source facades only, while JDK (`lib/modules`,
  `rt.jar`, or per-compilation `lib/ct.sym` at `--release N`) and
  dependency JAR types from `.vlie/project.json` are interned on demand
  via `classpath_type_id` (`REQ-8666`, `REQ-8667`, `REQ-9773`,
  `REQ-9775`). Pool and reader-scoped classpath lookups resolve the
  binary name through `resolve_binary_class`, so the selected class
  file's member entries supply the same identity as the platform and
  patch lookup.
- **Archive view keys:**
  `vlie-declaration-visibility/src/archive_views.rs` owns archive
  ranking, compilation and projected selections, and `ClassViewKey`. A
  projected selection normalizes its scope to unique, sorted positions
  in the current classpath pool before constructing a rank table.
  Missing or out-of-range positions acquire no rank. A repeated patch
  archive retains its first search rank. Name lookup with a projected
  key consults the workspace index and then only the classpath copies
  the key admits, as declaration lookup does.
- **Source index filtering:** `decl_queries/source_index.rs` owns source
  indexing and view-scoped name lookup; `decl_queries/visibility.rs`
  owns module and compilation ranking. `decl_queries/facades.rs` owns
  source and classpath Kotlin facades, `decl_queries/method_owners.rs`
  owns method type-parameter owners, and `decl_queries/nested_types.rs`
  owns declared nested, enclosing and companion class navigation. Kotlin
  excludes JVM-only source facades using the raw indexed class and
  facade names. Internal visibility filtering uses the written class
  visibility from the raw item tree. Neither filter reads augmented
  declarations, so declaration-stage annotation lookup can use the same
  compilation and module ranking.
- **Package enumeration:** `ScopedTypeIndex::types_in_package` merges
  source names with top-level classpath names in the package, then
  resolves each name from the requesting file's view. The same source
  precedence and release selection apply to enumeration and individual
  lookups.
- **Shared index with memoized module visibility:**
  `workspace_type_index` stores all module declarations under
  `(package, name)`. For disk scans, a missing entry in
  `ModuleAssignments` identifies catch-all files, whose declarations
  only fill vacant slots. Module declarations participate even with an
  incomplete dependency classpath. Filtering a single-winner global map
  loses shadow candidates from dependent modules, while per-module
  indexes duplicate shared dependencies; storing each declaration once
  in `workspace_type_index` and filtering/ranking via memoized
  `module_visibility(db, assignments)` keeps lookup to one hash probe
  per candidate. Package and name lookup retain repeated declarations,
  including invalid repeated declarations in a single file. The ordinal
  list retains each type identity once in first-occurrence order using a
  construction-local hash set, even when many files declare the same
  name.
- **Ranking and non-transitivity:** A module's own declarations rank
  `0`, followed by direct `module_deps` in project-model/classpath order
  without closing transitively over a dependency's private
  `implementation` edges (Maven and Gradle resolved classpaths already
  include exported transitive dependencies). Modules with unknown edges
  rank last (`u32::MAX`) and preserve two-pass catch-all ordering from
  `workspace_type_index`. Within a module, compilation dependencies,
  refinement and friend edges are traversed in breadth-first order by
  the shared graph walk, reading each reachable adjacency row once, with
  each compilation enqueued once. A source multifile facade collects its
  parts in path order, appending each to its group once.
- **View-scoped member indices:** A member index belongs to the
  `SourceView` that produced it. Cross-view readers (editor services and
  `DeclOrigin::MethodTypeParams`) map projected JVM member indices back
  to Kotlin declarations via `JvmProjection::kotlin_decl` through
  `declared_member` and `declared_member_loc`.
- **Facade-only classpath package lookup:** `classpath_package_member`
  and `classpath_package_members` restrict matches to Kotlin single-file
  facades (`k = 2`), multi-file parts (`k = 5`, including
  `-Xmultifile-parts-inherit` parts where `kotlin-stdlib` places
  `apply`, `let`, and `run`), and built-in or klib fragments, skipping
  `@Metadata(k = 4)` multi-file facade dispatchers through
  `is_kotlin_multifile_facade` while `is_kotlin_file_facade` itself
  stays true for `{2, 4, 5}`, so ordinary Java `public static` methods
  in star-imported or implicitly imported packages never answer
  unqualified Kotlin calls (`REQ-2516`).
  `is_shadowed_by_own_source_facade` in `decl_queries/facades.rs`
  shadows compiled single-file facades and multifile parts (`k = 5`,
  matched via `multifile_facade`) when their archive is an output of a
  compilation containing the visible source declaration. The tracked
  output-owner index reads Java and modeled Kotlin class output paths
  and an explicit kotlinc `-d`; a producer also compiles its refined
  source sets. The source declaration supplies the callable once, even
  when the reader also has the output on its classpath. Independent
  archives retain their declarations.
- The facade index retains overloads in classpath order within each
  name. `classpath_package_member` returns the first match.
  `classpath_package_members` returns the whole range, whatever the API
  availability of its members, for named-import existence checks and for
  use sites, which filter it (`SPC-0600`).
- **Transitive supertype closure:** Parameterized supertype closure is
  provided by
  `vlie_inference_bodies::supertypes::parameterized_supertypes` /
  `supertypes_in_view` (Salsa-tracked, view-scoped via `ClassViewKey`
  with `view_matters` pooling and cycle recovery).

### JVM name projection (`jvm_names.rs`)

Alongside `jvm_projection.rs`,
`crates/frontend/vlie-item-tree/src/jvm_names.rs` computes the JVM names
under which Java code sees Kotlin declarations (`JvmName`,
`JvmNameKind`, `Container`, `facade_class`, `property`, `function`,
`class`, and `library_property`) and maps Java accessor names back to
Kotlin property names (`kotlin_property_of_java_getter`,
`kotlin_properties_of_java_setter`), and a getter to its setter
(`setter_of_java_getter`):

- **Design rationale:** JVM names are projected from source `ItemTree`s
  and bytecode `@Metadata` rather than indexing compiled workspace
  bytecode (which requires a build and goes stale between builds) or
  computing names only inside find references (which prevents
  word-filter pre-screening).
- **Invariants:** `jvm_names` normalizes the owning compilation's Kotlin
  module name and applies its `$module` suffix to eligible internal
  member functions and property accessors in `jvm_projection`. Missing
  or empty module names leave the suffix absent and are recorded as
  unknown in the projection. Top-level Kotlin `private` classes (not
  top-level `private` functions or properties) project to
  package-private JVM visibility so same-package Java callers access
  them while cross-package callers and nested `private` classes remain
  inaccessible. `JvmProjection` records the computed member names for
  the spelling collection and exact word-index lookup. Names fixed by
  `@JvmName` or `@file:JvmName` carry `pinned = true` so cross-language
  rename leaves them unchanged.
- **Bytecode and source nullness scope defaults:** `BytecodeTypeDecl`
  composes `@NullMarked`, `@NullUnmarked`, and parameter-default
  annotations outermost-to-innermost within the declaring archive
  (`module-info` -> `<pkg>.package-info` -> lexical `enclosing_class`
  chain with cycle guard -> class) so inner `@NullUnmarked` overrides
  outer `@NullMarked` while top-level classes containing `$` in their
  simple name do not inherit unrelated outer defaults. Default
  nullability stamps named types, type arguments, and every nested array
  dimension (`stub_type_ref_to_def_type_ref_with`). For Java source
  classes, `ItemTree::file_annotations` captures annotations on
  `package-info.java` and `module-info.java`, resolved via
  `owning_module_info_file` and `package_info_file` (restricted to the
  owning compilation so split packages never leak across compilations)
  before enclosing classes and the class itself.

### Companion objects

When a call or property read follows a bare Kotlin class name (such as
`Result.success(x)`), lookup hops to the companion first via
`vlie_declaration_index::companion_type_id_in` using the reader's
`ClassViewKey` (with `vlie_declaration_index::companion_type_id`
delegating to `ClassViewKey::POOL`), which reads
`DeclProvider::companion_object_name` (from the `ItemTree`'s nested
`CompanionObject` for source or `@Metadata`'s
`ProtoBuf.Class.companion_object_name` field 4 for bytecode) from the
view's copy and resolves the ordinary nested type under that name via
`declared_nested_type_id_in` (`REQ-3009`). When a bytecode owner has no
visible copy in the reader's view, `companion_type_id_in` returns `None`
instead of falling back to the pool.

- **Uniform name-based lookup rationale:** Resolving a companion by
  simple name works uniformly across source and bytecode, whereas an
  `ItemTree`-only `u32` index accessor cannot answer for bytecode
  classes. Because a companion's members live on the companion type (JVM
  `Outer$Companion`) rather than on `Outer`—including `@InlineOnly`
  companion members like `kotlin.Result.Companion.success` emitted
  `private` on `Outer$Companion` and reconciled by metadata
  enrichment—name-based nested-type lookup handles both uniformly.
- **Serialization companions:** A serializable source class's generated
  companion is a nested declaration in the declared view. Its generated
  `serializer` is an ordinary generic method of that companion,
  including when the source declares a named companion. Member lookup
  and method type-parameter ownership use the same declaration slots.
- **Unnamed companions:** Recording an unnamed source `companion object`
  as `Companion` (never `None`) during extraction (`REQ-3010`) matches
  Kotlin's implicit source name (`Outer.Companion`) and compiled JVM
  nested class (`Outer$Companion`), keeping it reachable by nested-type
  lookup and `TypeId` minting.
- **Classifier scope:** `companion_classifier_scope` reads the companion
  in the caller's class view. It excludes the companion whose own
  declaration header is being resolved. `TypeScope` carries the header
  declaration identity alongside the enclosing classes so the
  declaration resolver and alias queries use the same visibility rule.
- **Companion facts:** `DeclProvider::companion_fact` returns
  `CompanionFact::Declared(name)`, `CompanionFact::Absent`, or
  `CompanionFact::Unknown`. A source declaration (item tree) and a
  bytecode declaration with Kotlin metadata answer `Declared` or
  `Absent`; a builtin answers from its table (`Byte`, `Short`, `Int`,
  `Long`, `UByte`, `UShort`, `UInt`, `ULong`, `Float`, `Double`, `Char`,
  `Boolean`, `String`, and `Enum` have a `Companion`). A readable class
  file with no `@Metadata` is a Java class and answers `Absent`; a class
  file javac cannot read, a class whose `@Metadata` failed to decode
  (`KotlinClassInfo::metadata_undecoded`), and every declaration that
  cannot carry Kotlin facts answer `Unknown`, so a caller concludes a
  missing companion only from `Absent` (`REQ-9947`).
- **Cost and metadata dependency:** Each companion hop pays a
  `companion_object_name` read plus nested-type resolution rather than a
  stored link, and bytecode companion lookup depends on `@Metadata`
  carrying `ProtoBuf.Class.companion_object_name` matching the compiled
  nested class name.

### Supporting declaration modules

- **Kotlin argument mapping (`kotlin_args.rs`):** `map_kotlin_arguments`
  maps call arguments to `MappedParam` (`Regular` or `Vararg`) across
  positional, named, defaulted, and `vararg` parameters, enforcing
  Kotlin 1.4+ mixed positional-and-named rules (positional arguments may
  follow named arguments that remain in their own parameter positions),
  trailing-lambda or indexed-assignment binding via
  `LastArgument::ToLastParameter`, and `vararg` absorption, returning
  structured `ArgumentMappingError` variants on shape violations.
  `map_kotlin_call_args` wraps it and collapses `Vararg` slots to `None`
  for single-parameter consumers such as contract analysis.
- **Inherited override visibility (`override_visibility.rs`,
  `override_visibility/signature.rs`):** Resolves the visibility of a
  Kotlin override that writes no visibility modifier via an acyclic
  `Declared`-view supertype walk (so one file's JVM projection never
  depends on another's). Diamond overrides merge to the widest
  visibility; property getters and setters inherit visibility
  independently; candidate matching compares erased parameter signatures
  and `suspend` flags while ignoring `private` and `static` members.
  `OverrideVisibilityIndex` maps CST declaration nodes to their owning
  `ItemLoc` and member slot once per CST consumer without storing syntax
  nodes in Salsa.
- **Extension and script declaration model (`api_model.rs`,
  `api_declarations.rs`):** Converts `ItemTree` and library declarations
  into owned `vlie-extension-abi` records shared by annotation-processor
  plugins and Starlark scripts. `FileContext::qualify` resolves written
  annotation names against file imports and visible types.
  `class_declaration`, `declared_member_declaration`, and
  `alias_declaration` produce owned `ClassDecl`, `Declaration`, and
  `TypeAliasDecl` values in the caller's `ClassViewKey`, with library
  `nested_classes` enumerated in view-scoped sorted name order (omitting
  digit-leading anonymous/local binary names).
- **Multiplatform `expect`/`actual` index (`expect_actual.rs`,
  `actuals.rs`):** `workspace_expect_actual_index` collects workspace
  `expect` and `actual` declarations with written and normalized
  signatures and refinement ancestors; `ExpectActualDecl::fulfills`
  matches an `actual` against an `expect` by `(package, name, kind)`,
  enclosing owners, refinement ancestry, and signature compatibility.
  Top-level callable lookup owns a separate resolved pairing query in
  the declaration index. It uses the shared
  `ExpectActualDecl::fulfills_with` shape and refinement rules with the
  Kotlin typealias expansion and classifier resolver. Every parameter,
  context, receiver and return type resolves in its own declaring scope.
  Expanded types compare by class identity in the actual's view, actual
  typealias targets included, and by lexical type parameter name and
  position, retaining nullability and type arguments. Declaration
  visibility selects one representative per uniquely accessible pair
  (`SPC-0600`). `expected_constructor_defaults` supplies primary
  constructor default flags from the matching `expect` class for an
  `actual` class.
- **Compilation scope (`compilation_scope.rs`):** `CompilationScope`
  classifies a file into `Compilation(CompilationId)`,
  `BuildModule(SmolStr)`, or `Workspace` from the project model, and
  `same_compilation` tests whether two files share the same scope.
- **Unified Kotlin contracts (`contracts.rs`):** Defines
  `ContractEffect` (`CallsInPlace`, `ReturnsImplies`), `ContractCond`
  (`IsNull`, `IsType`, `BoolParam`, `Not`, `And`, `Or`),
  `ContractParam`, and `ContractReturn` shared by decoded
  `@kotlin.Metadata` contracts and source `contract { ... }` blocks,
  capping recursive condition decoding at `MAX_CONTRACT_DEPTH = 64`.
- **Typealias expansion for `Unit`/`Nothing` (`expanded_type.rs`):**
  `expand_kotlin_type` expands a written Kotlin `TypeRef` through source
  and classpath typealiases in its enclosing class scope (respecting
  type-parameter shadowing) and classifies non-null results into
  `ExpandedType::{Unit, Nothing, Other}`.
- **Internal overload annotations (`kotlin_internal_annotations.rs`):**
  Recognizes `@kotlin.internal.LowPriorityInOverloadResolution`,
  `@kotlin.internal.OnlyInputTypes`, and
  `@kotlin.OverloadResolutionByLambdaReturnType` by qualified bytecode
  name or by resolving source annotations through file imports, aliases,
  and package shadowing. An alias import takes the class's own name out
  of its package, its star imports and the default imports.

### Local and anonymous classes

Because `vlie-declaration-index` sits below `vlie-hir-queries` and
`vlie-name-resolution` in the crate DAG (`ItemTree` never descends into
function bodies, and `DeclProvider` has no `FileImportMap`), `type_decl`
returns `ErrorDecl` for `DeclOrigin::Local`, `DeclOrigin::Anonymous`,
and `DeclOrigin::InnerMethodTypeParams`. Lowering (`vlie-hir-queries`)
records `LocalClassInfo` and `AnonymousClassInfo` on `Body` using
unresolved `TypeRef`s—never storing resolved `Type<'db>` values across
Salsa query boundaries (`REQ-3015`). Direct supertype and inherited
nested-type resolution for both Java and Kotlin local and anonymous
classes routes through `vlie-name-resolution`'s tracked hierarchy
queries (`resolved_superclass`, `resolved_interfaces`,
`resolved_nested_type`, `resolved_nested_types`, and
`resolved_supertypes_complete`, `SPC-0600`), while member extraction
routes through `vlie_hir_queries::local_anon_lookup` and parameterized
supertype argument substitution plus qualified anonymous creation
supertype lookup route through `vlie_inference_bodies::supertypes`:

- **Whole-class and body member extraction (`REQ-3014`, `REQ-5721`):**
  Java local-class member lookup uses whole-class re-extraction
  (`local_class_item` ->
  `vlie_item_tree::collector::class_item_from_node` ->
  `java::class::collect_class`) rather than per-method `CstPtr` lookup
  (`LocalClassInfo::methods`), a `CstPtr`-with-fallback split, or
  duplicating `synthesize_record_members`/`synthesize_enum_members` in
  `vlie-hir-queries`. Synthesized members (record component accessors,
  canonical constructor, enum `values`/`valueOf`) have no `METHOD_DECL`
  CST node for a `CstPtr` list to hold; a fallback split entrenches two
  disagreeing mechanisms; and whole-class extraction keeps synthesis in
  one collector while exposing real parameter types for overload
  resolution. `anonymous_class_members` extracts the body of a Java
  anonymous class via
  `vlie_item_tree::collector::java_anonymous_class_members` and the body
  of a Kotlin object expression via
  `vlie_item_tree::collector::kotlin_object_literal_members`, which
  reads it as an `object` declaration's body, and
  `local_or_anon_members`, `local_or_anon_methods`,
  `local_or_anon_member_method`, and `local_or_anon_member_field` expose
  members in collector index order. `local_class_item` and
  `local_or_anon_members` are plain helpers (not standalone Salsa
  queries) that re-run the collector over one class body behind the
  already-memoized `full_cst` and `function_body` queries (cost
  proportional to one class body per lookup), and no second
  `CstPtr`-based lookup mechanism exists beside them.
- **Inner-member type parameters and helper alignment:**
  `vlie_hir_queries::local_anon_lookup` exposes `body_class_type_id`,
  `inner_method_owner_class`, `inner_method_type_params`,
  `inner_method_member`, `method_type_param_owner`, and
  `method_type_param_owner_in_view` for
  `DeclOrigin::InnerMethodTypeParams`. `method_type_param_owner` and
  `method_type_param_owner_in_view` validate local and anonymous member
  slots against `local_or_anon_members` (requiring `Method`,
  `Constructor`, or `Property` and deriving the member's canonical name
  before calling
  `vlie_declaration_index::inner_method_type_param_owner`), and delegate
  source and bytecode classes to `vlie_def`. `inner_method_member` maps
  HIR's `InnerMember::Method`, `InnerMember::Property`, and
  `InnerMember::Accessor` positions to the collector slot in
  `local_or_anon_members` by document-order ordinal (matching
  `(name, is_constructor)` for methods/constructors and `name` for
  properties, counting Kotlin primary-constructor `val`/`var` properties
  through
  `vlie_item_tree::collector::kotlin_primary_constructor_property_names`
  from the collector's `KtClassDecl` name extraction, and relying on
  synthesized members being appended after declared ones).
  `inner_method_type_params` reads declared `TypeParam`s for inner
  methods, constructors, and generic properties.
- **Type parameters and supertype substitution (`REQ-3011`, `REQ-3016`,
  `REQ-3017`):** `LocalClassInfo::type_params` stores full
  `Box<[TypeParam]>` (not bare names) so declared bounds are available
  for `check_type_param_against` and the declared-bound fallback,
  avoiding CST re-parsing on every supertype step inside
  `parameterized_supertypes`. Consumers read class and inner-method type
  parameters uniformly through
  `vlie_hir_queries::class_type_params(db, view, tid)`.
  `supertypes::local_supertypes` and
  `supertypes::anonymous_clause_supertypes` anchor non-qualified direct
  superclass and interface identities on `vlie-name-resolution`'s
  tracked hierarchy queries (`resolved_superclass` and
  `resolved_interfaces`) while resolving written clause arguments in the
  declaration's own header scope (`header_scope_name`, with
  `lexically_enclosing_class` as the enclosing class so member classes
  of body-local classes see their enclosing local class and its member
  types). When a written clause's base matches a tracked edge by simple
  name without resolving through the inference base lookup,
  `applied_for_edge` resolves the clause's type arguments and enclosing
  qualifier directly against that tracked edge instead of falling back
  to a raw type. For Java qualified anonymous creations and body classes
  lexically enclosed by them
  (`qualified_anonymous::depends_on_qualified_anonymous`), direct
  supertypes and completeness come from the inference-layer header
  resolution so receiver-dependent supertypes and inherited nested types
  are preserved. Completeness for all local and anonymous classes is
  assembled in `supertypes::resolve_direct_supertypes`, combining
  `vlie-name-resolution::resolved_supertypes_complete` with diamond
  settlement and qualified-parent-dependent completeness. Written
  clauses bind the local class's own parameters to
  `TypeKind::TypeParam { owner: tid, index }` first and substitute
  afterward via
  `substitute_owner_type_params(db, owner, ty, solved, on_missing = None)`
  rather than substituting eagerly during resolution, preserving
  unsubstituted `TypeParam` identity where needed (completion,
  `this`-typing) without duplicating resolver entry points and leaving
  unsupplied parameters in place for raw local types (`REQ-3016`).
  `substitute_owner_type_params` in
  `crates/infer/vlie-inference-context/src/lib.rs` is the single
  `db`-level substitution walk shared across method type parameters
  (`Some(Error)`), class type parameters (`Some(Object)`), and
  local-class supertypes (`None`) (`REQ-3017`).
- **Member types of local and anonymous classes (`REQ-3012`,
  `REQ-3013`):** Member types declared inside a local or anonymous class
  are stored as sibling `LocalClassInfo` entries carrying
  `parent_local_index` or `parent_anonymous_index`. Keeping them as
  sibling entries preserves `vlie-salsa`'s `DeclOrigin::Local` shape
  without introducing a separate `DeclOrigin::LocalNested` variant
  across every matching crate, letting `class_item_from_node`,
  `local_class_item`, `local_or_anon_members`, and `local_class_type_id`
  key directly on `declaration_site` and `local_index`.
- `vlie_inference_bodies::lexically_enclosing_class` reads the immediate
  lexical owner of a body class from its parent class indexes or its
  declaring body.
  `vlie_inference_bodies::resolve_body_class_member_type` resolves a
  type written in a member signature in that class's scope, shared by
  inference and HIR diagnostic checks that read local or anonymous class
  declarations.
- **Mandatory filter invariant:** Because parent linkage is data rather
  than tree structure, every consumer scanning `Body::local_classes` by
  simple name in a method body must filter
  `parent_local_index.is_none && parent_anonymous_index.is_none` (JLS
  8.1.3), and member-type lookup must go through
  `local_or_anon_member_type` (for direct declarations) or
  `vlie_resolve::resolved_nested_type` / `resolved_nested_types` (for
  declared and inherited member types).
- **Canonical `TypeId` invariant:** Every `DeclOrigin::Local` `TypeId`
  producer must mint through `vlie_hir_queries::local_class_type_id` so
  `(origin, FqName)` agrees everywhere (`Outer.Inner`).
- **Invalidation cost:** Adding or removing a nested local class shifts
  `local_index` values in that body, invalidating downstream queries
  keyed by `DeclOrigin::Local`.
- **Diamond and qualified anonymous creations (`REQ-5723`):**
  `AnonymousClassInfo` records `diamond` (`new Out<> {}`, inferred
  supertype arguments vs. raw `new Out {}`) and `qualified`
  (`outer.new Inner {}`). For a qualified creation, the creating body's
  inference stores the resolved supertype in
  `InferenceResult::anonymous_supertypes` with nullness stripped
  (`with_nullability_stripped`), matching how written supertype clauses
  resolve. When `AnonymousClassInfo::qualified` is set,
  `anonymous_clause_supertypes` reads only
  `InferenceResult::anonymous_supertypes` (falling back to `Object` when
  unrecorded) and never resolves `base_type` in the lexical scope where
  the creation is written. A qualified `Expr::NewAnonymous` types as the
  resolved member class type rather than the anonymous class `TypeId`
  because the creation's own walk reads supertypes before the creating
  body records them. A diamond's type arguments in it are unknown until
  inferred, and an unchecked creation's type is raw.
- **Lexical signature scope chain:** Types in signatures of local or
  anonymous class members resolve innermost-first
  (`supertypes::body_class_lexical_name` /
  `resolve_body_class_type_with_params`) across the local class itself,
  enclosing local/anonymous classes and their inherited member types,
  enclosing method type parameters, and enclosing named classes via
  `LocalTypeLookup`. The lexical lookup leaves import and Kotlin alias
  expansion to the written-type resolver, preserving alias arguments and
  function types. Kotlin's `TypeParameterScope` stops outer type
  variables at non-inner classes while retaining member classifiers.
  Fields, methods, constructors and method bounds use the member scope,
  and local class type-parameter bounds use the header scope. Both pass
  the appropriate lexical class to enclosing-instance type resolution,
  retaining the nearest enclosing instance's arguments (JLS 8.1.3,
  6.5.5.1). A name written in a body names a local class from its
  declaration to the end of the innermost block that holds the
  declaration (`BodySites::local_class_scope_in_body`), in both
  languages.
- **Layering trade-off:** Direct supertype edges and inherited nested
  types for local and anonymous classes live in `vlie-name-resolution`'s
  tracked hierarchy queries alongside top-level and nested classes,
  while parameterized supertype arguments and qualified Java anonymous
  creation supertypes (`outer.new Inner() {}`) live in
  `vlie-inference-bodies`, and body member extraction lives in
  `vlie-hir-queries::local_anon_lookup` because `vlie-declaration-index`
  sits below `vlie-hir-queries` and lacks `FileImportMap`.
  `LocalClassInfo` records the local classes of Java and Kotlin bodies.

### Unified local and anonymous class call resolution

While `type_decl` returns `ErrorDecl` for `DeclOrigin::Local` and
`DeclOrigin::Anonymous`, Java calls on local and anonymous classes
participate in the same single-pass `CallSelection`:
`receiver_call_candidates` (`walk/call.rs`) gathers methods from
`vlie_hir_queries::local_or_anon_methods` followed by non-overridden
supertype methods and selects via `select_through_receiver`. Kotlin
calls use `kotlin_call::receiver_members` and `type_selected_member`.
Java member signatures re-extracted from local and anonymous class
bodies receive the same declaring-file annotation normalization as
item-tree declarations (SPC-0500).

## Failure paths

- Any `TypeId` with an unhandled `DeclOrigin` (including `Local`,
  `Anonymous`, `InnerMethodTypeParams`), a missing `FileId`, a missing
  class path, a missing classpath stub, or a stub carrying
  `UnreadableClass::ParseFailed` resolves to `TypeDecl::error(0)`
  (`ErrorDecl`). The classpath index retains its binary identity for
  class-load diagnostics.
- Override checking (`vlie-analysis/src/semantic/java/inheritance.rs`,
  `vlie-inference-bodies/src/abstract_members.rs`), field access
  (`vlie-inference-bodies/src/walk/resolve.rs`), deprecation, name
  resolution, and `vlie_ide_symbol_queries::implementation` route
  through `vlie_hir_queries::local_or_anon_members` and
  `local_or_anon_methods`; IDE callers that consult only `type_decl` see
  zero declared members on local and anonymous classes. Navigation,
  references, implementation, and rename read anonymous methods and
  properties through the HIR body member collector and map member
  indices to their source declarations.
- A program that links `vlie-declaration-index` without
  `vlie-name-resolution` has no `DeclarationResolver` entry. It reads
  written supertype references and class-file supertypes, and resolves
  no source supertype.
