---
id: SPC-0500
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-2000,
    REQ-2001,
    REQ-2002,
    REQ-2003,
    REQ-2004,
    REQ-2005,
    REQ-2006,
    REQ-2007,
    REQ-2008,
    REQ-2009,
    REQ-2010,
    REQ-2011,
    REQ-2012,
    REQ-2013,
    REQ-2014,
    REQ-7460,
    REQ-7461,
    REQ-7464,
    REQ-8368,
    REQ-8463,
    REQ-9914,
  ]
---

# The type system's type representation

## Status

| Field                           | Value                                                                                                                                                                                                                                                                           |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State                           | Implemented                                                                                                                                                                                                                                                                     |
| Owning crates                   | `vlie-type-model` (`kind`, `nullability`, `type_arg`, `primitive`, `infer_ty`, `mapping`, `constant`), `vlie-salsa` (`TypeId`, `DeclOrigin`)                                                                                                                                    |
| Consuming cross-language layers | `vlie-declaration-index` (`jvm_projection`, `jvm_names`, `collector::types`, `source_nullability`, `decl_provider`), `vlie-inference-bodies` (`java_view`, `kotlin_view`, `java_nullability`, `subtype_checker`, `table`, `type_printer`), `vlie-library-index` (`nullability`) |
| Child specifications            | `SPC-0510` (subtype checker and assignability), `SPC-0520` (type printer), `SPC-0530` (Kotlin core and JVM mapped types), `SPC-0570` (constraint inference engine)                                                                                                              |

Core interned types, three-state nullability, wildcards and projections,
capture conversion, transient `InferTy`, Java constant folding, and
Kotlin-to-Java JVM projection are implemented.

## Scope

This specification defines Vlie's unified semantic representation of
Java and Kotlin types — `Type`, `TypeKind`, `Nullability`, `TypeArg`,
`PrimitiveType`, `InferTy`, and `TypeId` — together with cross-language
type mapping and Java compile-time operator typing and constant folding.

Subtyping, assignability, and least upper bound rules live in `SPC-0510`
(implemented by a dedicated algorithmic `SubtypeChecker` over nominal
declared supertypes and variance rather than a logic solver or
structural comparison), user-facing rendering in `SPC-0520`, Kotlin core
and JVM-mapped class relationships in `SPC-0530`, body inference in
`SPC-0540`, and the constraint solver in `SPC-0570` and `SPC-0580`.
Prerequisites are declarations (`SPC-0700`–`SPC-0720`) and HIR lowering
(`SPC-0610`).

## Boundary

```mermaid
flowchart LR
 Salsa["vlie-salsa (TypeId, DeclOrigin)"] --> Types["vlie-type-model (Type, TypeKind, Nullability, TypeArg, InferTy, mapping, constant)"]
 Types --> Def["vlie-declaration-index (jvm_projection, jvm_names, collector::types, source_nullability)"]
 Types --> Infer["vlie-inference-bodies (java_view, kotlin_view, table, subtype_checker, type_printer)"]
 Def --> Infer
```

- **`vlie-salsa`**: Owns `TypeId<'db>`, an interned
  `(DeclOrigin, FqName)` declaration identity sitting below
  `vlie-type-model` so declaration providers can produce identities
  without depending on the full type model. `DeclOrigin` distinguishes
  `Source(FileId)`, `Bytecode`, `Anonymous`, `Local`,
  `MethodTypeParams`, `BytecodeMethodTypeParams`,
  `InnerMethodTypeParams`, `Schema`, and `Error`.
- **`vlie-type-model`**: Owns `Type<'db>`, `TypeKind<'db>`,
  `CaptureSite`, `InferVarId`, `InferVarFlavour`, `Nullability`,
  `TypeArg<'db>`, `PrimitiveType`, `InferTy<'db>`, `InferenceVarId`,
  `mapping` (nullability-annotation family classification), and
  `constant` (pure database-free Java operator promotion and constant
  folding).
- **`vlie-declaration-index`**: Depends on `vlie-type-model` and
  re-exports `vlie_type_model::Nullability`. Owns `jvm_projection`
  (projecting Kotlin source declarations to JVM signatures for Java
  callers), `jvm_names` (`jvm_mapped_name` and builtin mappings),
  `collector::types` (extracting written annotations and Kotlin
  nullability), and `source_nullability` (normalizing Java source types
  in the declaration view).
- **`vlie-inference-bodies`**: Owns `java_view::kotlin_type_for_java`
  (mapping Kotlin-inferred types for Java callers), `kotlin_view` (each
  language's value types, and a Java type as Kotlin reads it),
  `type_node_for_java_source` and `type_node_for_kotlin_source` (the
  outermost type as source of either language names it, for edits that
  walk a type under their own depth bound, `SPC-0370`), `InferenceTable`
  (`InferTy` resolution), `SubtypeChecker`, `supertypes`, and
  `TypePrinter`.

## Behaviour

### Core types

| Type            | Crate             | Purpose                                                                                                                                                                                             |
| --------------- | ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Type<'db>`     | `vlie-type-model` | Salsa-interned `(TypeKind<'db>, Nullability, Option<WarningEnhancement<'db>>)` with cached `TypeFlags` and `O(1)` equality and hashing (REQ-2000, REQ-7461, REQ-7464).                              |
| `TypeKind<'db>` | `vlie-type-model` | Structural type shape across 13 variants (nominal, integer literal, array, primitive, function, type parameter, intersection, flexible, inference variable, captured variable, error, never, unit). |
| `Nullability`   | `vlie-type-model` | Three-state enum: `NotNull`, `Nullable`, `Unknown` (platform type) (REQ-2001).                                                                                                                      |
| `TypeArg<'db>`  | `vlie-type-model` | Use-site type argument: `Invariant(Type)`, `Covariant(Type)`, `Contravariant(Type)`, `Star`.                                                                                                        |
| `PrimitiveType` | `vlie-type-model` | Eight JVM primitives (`Boolean`, `Byte`, `Short`, `Int`, `Long`, `Char`, `Float`, `Double`) with widening, boxing FQN, and Kotlin array class helpers.                                              |
| `InferTy<'db>`  | `vlie-type-model` | Body-local inference-only type (`Resolved`, `Var`, and four numeric literal kinds), never stored in Salsa outputs (REQ-2007).                                                                       |
| `TypeId<'db>`   | `vlie-salsa`      | Interned declaration identity `(DeclOrigin, FqName)`.                                                                                                                                               |

Every resolved `Type<'db>` is Salsa-interned
(`#[salsa::interned(debug, constructor = new_raw)]`) over a flat
`enum TypeKind<'db>`, with `#[returns(ref)] pub kind: TypeKind<'db>` and
`#[returns(clone)] pub nullability: Nullability`. Its cached `TypeFlags`
is returned by copy. Returning `kind` by reference avoids cloning boxed
slices on hot paths.

**Interned flat-enum rationale, trade-offs, and revisit conditions**:
Vlie uses a Chalk-style Salsa-interned handle over a flat `TypeKind`
enum rather than a Kotlin-FIR-style sealed heap-object hierarchy with
lazy `WrappedType` or package-cached abstract class hierarchies (deep
class and trait hierarchies are unidiomatic and costly in Rust) or a
TypeScript-style interface-plus-bit-flags layout (Rust enum matching
gives `O(1)` tag dispatch and Salsa interning gives unique `Copy` IDs).
Every `TypeKind<'db>` variant holds only owned `'static` values or
interned handles (enforced via `#[derive(salsa::SalsaValue)]`), never
borrowed syntax nodes. This representation gives up lazy `WrappedType`
evaluation, requires touching every exhaustive `match` across
`vlie-type-model`, `vlie-inference-bodies`, and analyses when adding a
variant, and pays a Salsa interner hash-table lookup per construction.
Salsa reuses the slot of a type that only queries of low durability
interned once no query of the current revision reads it. A type interned
outside a query or by one of a higher durability stays for the
database's lifetime. Revisit if profiling shows interner lookups or
memory growth of retained types dominating inference beyond what
hot-path `TypeKind` reads amortize, or if Salsa's `#[salsa::interned]`
stops providing stable `Copy` handles with `O(1)` equality across
revisions.

```rust
#[salsa::interned(debug, constructor = new_raw)]
pub struct Type<'db> {
 #[returns(ref)]
 pub kind: TypeKind<'db>,
 #[returns(clone)]
 pub nullability: Nullability,
 #[returns(copy)]
 pub flags: TypeFlags,
 #[returns(copy)]
 pub warning_enhancement: Option<WarningEnhancement<'db>>,
}

pub enum TypeKind<'db> {
 Error,
 Never,
 Unit,
 Primitive(PrimitiveType),
 Applied {
 base: TypeId<'db>,
 args: Box<[TypeArg<'db>]>,
 outer: Option<Type<'db>>,
 },
 IntegerLiteral(IntegerConstant),
 Array(Type<'db>),
 Function {
 receiver: Option<Type<'db>>,
 params: Box<[Type<'db>]>,
 ret: Type<'db>,
 suspend: bool,
 },
 TypeParam {
 owner: TypeId<'db>,
 index: u16,
 },
 Intersection(Box<[Type<'db>]>),
 Flexible {
 lower: Type<'db>,
 upper: Type<'db>,
 },
 InferVar {
 id: InferVarId,
 flavour: InferVarFlavour,
 },
 Captured {
 owner: TypeId<'db>,
 index: u16,
 upper: Type<'db>,
 lower: Option<Type<'db>>,
 site: CaptureSite,
 siblings: Box<[CaptureBounds<'db>]>,
 },
}
```

Key structural invariants in
`crates/frontend/vlie-type-model/src/kind.rs` and its submodules
`kind/capture.rs` (captures), `kind/nullability.rs` (nullability
operations), `kind/structure.rs` (walks over a type's parts) and
`kind/warning.rs` (warning enhancements):

- **Canonical nullability**: `Type::new` debug-asserts
  `Nullability::NotNull` for `Error`, `Unit` and `Primitive(_)`. An
  `InferVar` is `NotNull` for the variable `α` itself, `Nullable` for
  `α?` and `Unknown` for a platform `α!`. The deep nullability helpers
  never make a variable platform; `with_top_nullability` and `Type::new`
  do.
- **One representation per language**: `Primitive(_)` and `Unit`
  (`void`) are types only Java has. Kotlin's value types and `Unit` are
  class types, `Applied(kotlin.Int)` and `Applied(kotlin.Unit)`, which
  take any nullability and have members and supertypes.
  `vlie_inference_bodies::kotlin_view::{value_type, unit_type}` build
  the form a class view's language reads. The compilation's
  `ClassViewKey` says which language that is.
- **Integer constants**: `TypeKind::IntegerLiteral(constant)` is the
  type of a Kotlin integer constant that has no type yet.
  `IntegerConstant` holds its `value`, or `None` for the result of an
  operator on such constants, and whether it is `unsigned`, as `1u` is.
  It appears in one call's arguments and one initializer's check.
  Solving settles it, and a stored type never holds it.
- **Definitely non-null types**: Kotlin's `T & Any` is
  `Intersection([T, kotlin.Any])` for a type variable `T`. `Type::new`
  interns that shape for any other first component as the component with
  the intersection's own nullability, so substituting `String?` for `T`
  gives `String`. A nullable `T & Any` is `T?` whatever `T` is. A
  warning enhancement given with the shape goes to the type it becomes.
- **Type aliases**: No type kind stands for an alias. Kotlin typealiases
  expand in `vlie-declaration-index`, before a type is made, into an
  `Arc`-shared `ExpandedAliasType` DAG (`SPC-0600`) retaining resolved
  `TypeId` class and inner-class enclosing identities (`outer`),
  `ExpandedTypeArg` slices, three-state `Nullability`, remaining lexical
  parameters (`AliasParam`, `EnclosingTypeParam`), function types, and
  explicit `AliasError` recovery nodes; `vlie_def::expand_type_alias`
  and its sibling entry points project that resolved shape to `TypeRef`
  (preserving `qualifier_args` from `outer`) so two spellings of one
  type become one interned `Type`.
- **Null literal types**: `Type::null_type` constructs
  `Never + Nullable` (Kotlin `Nothing?`), while `Type::java_null_type`
  constructs `Never + Unknown` (Java `null`, JLS 4.1/4.10.2). Using
  `Never + Unknown` for Java `null` (alongside unannotated Java arrays
  carrying `Nullability::Unknown` per `REQ-2461`) lets `null` convert to
  every Java reference type regardless of nullness annotations while
  failing against primitives and `void`.
- **Enclosing generic types**: `Applied.outer` holds the parameterized
  enclosing class of a non-static member class (for example
  `Outer<String>.Inner<Integer>` stores `args = [Integer]` and
  `outer = Some(Outer<String>)`), or the erased raw enclosing class for
  a raw inner class (JLS 4.8). Strict `outer: None` invariant:
  `outer: None` never means a raw enclosing type—it means only that the
  class is not inner, every enclosing level is non-generic, or no
  enclosing type is set. Every consumer (`is_raw_class_type`,
  `has_raw_enclosing`, `member_of_raw_type`, reifiability,
  `TypePrinter`) reads `outer` as-is with no `None`-means-raw default;
  raw inner classes carry the erased enclosing chain produced by
  `vlie_inference_bodies::supertypes::erased_enclosing` (so
  `Outer.Inner` for `class Outer<T> { class Inner {} }` is
  `Applied { base: Inner, args: [], outer: Some(Applied { base: Outer, args: [], outer: None }) }`).
- **Arrays**: Lowering, inference, and `jvm_projection` construct
  `TypeKind::Array(Primitive(Int))` for Java primitive arrays. Kotlin's
  arrays are classes, `Applied(kotlin.IntArray)` and
  `Applied(kotlin.Array, [T])`. `kotlin_view::java_type_for_kotlin`
  reads a Java primitive array as `Applied(kotlin.<Prim>Array)` and a
  Java reference array `T[]` as
  `TypeKind::Flexible { lower: Applied(kotlin.Array, [Invariant(T)]), upper: Applied(kotlin.Array, [Covariant(T)]) }`
  carrying the array's nullability so both invariant and covariant
  Kotlin arrays convert cleanly while reads remain invariant.
- **Intersection types**. `TypeKind::Intersection` represents the joint
  bounds produced by `instanceof` narrowing, declared bounds and casts,
  wildcard capture (`star_capture_bound_in_mode` and
  `meet_with_declared_bound`), and least upper bounds. `SubtypeChecker`
  accepts `A & B <: T` when either component suffices and requires both
  components for `T <: A & B`. Member lookup searches components in
  order. `parameterized_supertypes` includes each applied component and
  its parameterized ancestors in first-visit order (SPC-0510).
- **Flexible types**: Vlie uses two complementary representations for
  Java-to-Kotlin platform flexibility (`REQ-7460`):
  - **Ordinary declared Java platform types** (`String!`, `Integer!`,
    `List<T!>!`) carry `Nullability::Unknown` on their ordinary
    `TypeKind` (alongside optional `Type::warning_enhancement` for
    warn-mode annotations), avoiding dual-bound wrappers on every
    unannotated Java reference.
  - **`TypeKind::Flexible { lower, upper }`** represents intervals whose
    lower and upper bounds differ in more than top-level nullability,
    and is produced in two places: (1)
    `kotlin_view::java_type_for_kotlin` constructs
    `(Array<T!>..Array<out T!>?)` (preserving explicit
    `@NonNull`/`@Nullable` outer nullability when present) whenever
    Kotlin reads a Java reference array `T[]`, and (2) Kotlin constraint
    reduction (`infer/kotlin.rs`) constructs temporary
    `(non_null(S?)..S?)` lower and equality bounds on a platform
    inference variable `α!` (`SPC-0570`). `SubtypeChecker`,
    `TypePrinter`, `java_nullability`, and Kotlin or language-neutral
    structural walkers handle `TypeKind::Flexible` for both producers;
    `java_view::kotlin_type_for_java` unwraps it back to its JVM array
    type so Java-only analyses (such as `castability.rs` and
    `Type::is_reifiable`) never see `TypeKind::Flexible`.
- **Warning-mode enhancements**: `Type::warning_enhancement` carries an
  optional `WarningEnhancement<'db>` (`ty: Type<'db>` plus
  `origin: WarningEnhancementOrigin`, distinguishing `JavaAnnotation`
  from `ExplicitTypeArgument`) alongside a flexible Java type. Inference
  and constraint solving read `kind` and `nullability` unchanged, while
  Kotlin warning checks (`K12013`–`K12016`, `SPC-1630`) test
  `Type::enhanced_for_warning`, which recursively substitutes each
  attached enhancement in `O(1)` time when
  `TypeFlags::HAS_ENHANCED_FOR_WARNING` is unset.
  `canonicalize_type_in_view` and `substitute_owner_type_params`
  propagate and transform `warning_enhancement` alongside the base type.
  A platform type-variable occurrence changes the base flexibility
  without narrowing its independent warning projection. Owner and
  inference substitution use `Type::with_platform_occurrence` for that
  operation.
- **Inference variables in `Type`**:
  `TypeKind::InferVar { id: InferVarId, flavour: InferVarFlavour }`
  (`Invocation` or `BuilderReceiver`) allows unsolved inference
  variables to appear inside compound types during call inference
  (`SPC-0570`). Fixup maps any unresolved `InferVar` to `Error` so none
  escapes into a Salsa query result.
- The shared graph algorithms in `vlie_type_model::graph` index sibling
  parameter bounds by name in linear work and traverse reachability by
  shortest distance, reading each reachable adjacency row and edge once.
- **Captured type variables**: `TypeKind::Captured` represents JLS
  §5.1.10 wildcard capture conversion and Kotlin projection capture
  conversion (`*`, `out`, `in`) during inference (`SPC-0580`).
  `CaptureSite` differentiates expression-level captures
  (`Expression(u32)`, retained in `InferenceResult`) from
  invocation-local captures (`Receiver`, `ExtensionReceiver(u32)` keyed
  by a Kotlin call's expression index, `Argument(u16)`,
  `JoinedArgument(u32)` allocated sequentially per joined nested-call
  argument within a joint inference session, `MethodReference(u16)`, and
  `Resolution(InferVarId)`). For F-bounded type parameters
  (`<T, S extends Self<T, S>>`), `upper` stores a self-placeholder
  (`TypeParam` with the matching owner and `CAPTURE_SELF = 0x8000` flag
  on the index) so the interned value stays acyclic; callers read the
  effective bound through `Type::captured_upper`. Parameters that bound
  each other (`<S extends Shape<S, P>, P extends Para<S, P>>`) make
  captures that do too. Each of them stores the `CaptureBounds` of the
  others in `siblings`, in parameter order, and every stored bound names
  the captures of the cycle by placeholder. All captures of one cycle so
  hold the same bounds, and one read through another, at any depth, is
  the interned type it is on its own. `siblings` is empty for a capture
  that is in no such cycle. `Type::capture_group` makes the captures of
  one conversion from their bounds: it puts a capture outside the cycle
  in place of its placeholder and leaves those of the cycle to
  `siblings`. It makes captures by the strongly connected components of
  the bounds (`vlie_type_model::graph`), each component after the ones
  it names, and rewrites each bound once. `Type::captured_upper`
  replaces the placeholders with the capture itself and its siblings, so
  every capture it returns is the one the conversion made, with its
  whole cycle. A bound that leads back to its capture unfolds without
  end. A walk through a type's structure (upward projection, closing a
  solution, least containing arguments, wildcard rewriting, and
  printing) therefore keeps the captures it is inside of and stops where
  it meets one again: at `?` for a type argument and at `Object`
  elsewhere when it projects (JLS §4.10.5), and at the capture's number
  when it prints. A type variable that is its own bound, directly or
  through others (`<A extends B, B extends A>`), is an error at its
  declaration. `Type::capture_group` gives its capture the error type
  for a bound, as javac's `Check.checkNonCyclic` does, and
  `Type::capture_upper_bound` returns the error type for any chain of
  bounds that leads back into itself. Code outside inference expecting a
  class type (semantic checks, switch selectors, `instanceof` operands,
  version gates, and LSP `class_of` and member completion) reads
  top-level captures through `Type::capture_upper_bound` (JLS §4.9).
- **Structural traversal**: Session and final fixup inference-variable
  substitution, owner type parameter substitution, occurrence checks,
  and deep nullability operations visit every compound kind, including
  enclosing applied types, function receivers, parameters and results,
  intersection components, and both flexible and captured bounds. These
  operations inspect the stored capture bounds, those of the siblings
  included, through `TypeKind::capture_bounds` and
  `TypeKind::map_capture_bounds`, so self-references remain acyclic and
  the captures of one cycle stay one group. Owner substitution preserves
  capture self-placeholders. A platform type parameter occurrence
  retains its flexibility when substituted with a non-null type or an
  inference variable. When the proper replacement is nullable, both
  bounds coincide and the result is nullable (SPC-0510). Java signatures
  that inherit Kotlin nullability or have predefined JDK qualifiers
  receive those qualifiers before substitution (SPC-0530). A type can
  hold one part many times (`Pair<X, X>`) and nest as deep as a chain of
  inferred declarations is long. The walks in `kind/structure.rs`
  (`mentions_type_param_where`, warning enhancement substitution, deep
  nullability changes and placeholder replacement) therefore visit each
  distinct part once and keep their own stack (REQ-9889). Placeholder
  replacement also rewrites and keeps the warning enhancements in a
  bound, and deep nullability changes drop them. Declaration-variable
  renaming uses the same structural walk and preserves the nullability
  of each occurrence, including occurrences nested in bounds and warning
  enhancements. Variables with no corresponding destination position
  retain their owner. The placeholder replacement used by
  `Type::captured_upper` traverses the bounds of captures of other
  classes, and leaves a nested capture of the same class intact, since
  its placeholders name its own group.
- **Type flags**: `Type::new` computes `TypeFlags` by combining a kind's
  own flags with the flags of every direct child. `Type::has_infer_var`
  and `Type::has_error` answer structural presence without walking the
  type again.
- **Reifiability and nullability helpers**: `Type` provides
  `is_reifiable`, `with_nullability_stripped`, and
  `contains_platform_nullability`. The latter reads the type flags to
  detect `Nullability::Unknown` at any level outside a warning
  enhancement. Stripping nullability preserves canonical nullability and
  the nullability of `TypeKind::Never`, so `null` still fails against
  primitives and Kotlin `Nothing?` keeps its null semantics. It also
  preserves an inference variable's occurrence nullability.

### Nullability

`Nullability` is a three-state enum (`NotNull`, `Nullable`, `Unknown`)
carried directly on every `Type` (REQ-2001, REQ-7461).

| From          | To            | Subtyping (`check_subtype`) | Assignability (`check_assignable`)                                  |
| ------------- | ------------- | --------------------------- | ------------------------------------------------------------------- |
| `NotNull(T)`  | `NotNull(T)`  | Yes                         | Yes                                                                 |
| `NotNull(T)`  | `Nullable(T)` | Yes                         | Yes                                                                 |
| `NotNull(T)`  | `Unknown(T)`  | Yes                         | Yes                                                                 |
| `Nullable(T)` | `NotNull(T)`  | No (REQ-2002)               | No (REQ-2002)                                                       |
| `Unknown(T)`  | `NotNull(T)`  | No (REQ-2003)               | Yes, except `Never` (Java `null`), via platform coercion (REQ-2003) |
| `Unknown(T)`  | `Nullable(T)` | Yes                         | Yes                                                                 |

- **Three-state rationale and trade-off**: Keeping `Unknown` as a
  distinct third state rather than a two-state boolean preserves
  Java/Kotlin interop warnings by distinguishing hard
  `Nullable -> NotNull` errors from configurable `Unknown -> NotNull`
  platform coercion warnings. Using a three-state enum instead of
  `isMarkedNullable` plus `TypeKind::Flexible { lower, upper }` keeps
  unannotated Java references uniform without dual-bound wrapper types
  everywhere, at the trade-off that platform types carry no separate
  lower and upper type bounds and cannot express mutability-flexible
  platform types such as `(Mutable)List<T!>` through `Nullability`
  alone. Revisit three-state `Nullability` (in favor of constructing
  `TypeKind::Flexible { lower, upper }` or dropping `Unknown`) if Kotlin
  interop in the corpus requires platform types whose lower and upper
  bounds differ in more than nullability, or if Java nullability
  annotations (such as JSpecify) become universal enough in the corpus
  that `Unknown` stops producing actionable interop warnings.
- **Subtyping vs. assignability**: `Nullability::is_subtype_of`
  (`crates/frontend/vlie-type-model/src/nullability.rs`) and
  `SubtypeChecker::check_subtype` reject `Unknown(T) -> NotNull(T)`.
  `SubtypeChecker::check_assignable`
  (`crates/infer/vlie-type-relations/src/subtype_checker/mod.rs`)
  permits `Unknown(T) -> NotNull(T)` as platform coercion when the
  non-null forms are subtypes, excluding `TypeKind::Never`. Because
  subtyping and assignability intentionally disagree on
  `Unknown(T) -> NotNull(T)`, every caller selects the appropriate
  layer.
- **Platform coercion warnings**: The checker itself does not emit
  diagnostics. In Kotlin, inference emits configurable warning
  `K46001 KPlatformTypeCoercion` (`SPC-1946`) at five non-null positions
  when a platform-typed value is coerced to non-null: member-call
  receiver (`walk/call.rs` via `walk/overload.rs`), field or
  property-access receiver (`walk/expr.rs` via `walk/overload.rs`),
  initializing a non-null local (`walk/flow.rs`), assigning to a
  non-null `var` (`walk/expr.rs`), and returning a value or
  expression-body result from a function with an explicit non-null
  return type (`walk/entry.rs`, also called from `walk/expr.rs`).
  Passing a platform argument to a non-null parameter does not emit
  `K46001`. Java never emits platform coercion warnings (REQ-9743).
- **`TypeRef` nullability in `vlie-declaration-index`**:
  `TypeRef::Named`, `TypeRef::Function`, `TypeRef::TypeVariable`, and
  `TypeRef::Array` carry three-state `vlie_type_model::Nullability`
  directly. Each array dimension carries its own state, with unannotated
  Java arrays defaulting to `Nullability::Unknown`. Three-state
  `Nullability` on `TypeRef` is required only while platform types
  (`Nullability::Unknown`) exist in the type system.
- **Nullability annotations**:
  `vlie_type_model::mapping::classify_nullability_annotation` recognizes
  nine annotation families by fully qualified name (REQ-2004, REQ-8368,
  REQ-8463): `org.jetbrains.annotations`, JSR-305 (`javax.annotation`),
  AndroidX (`androidx.annotation`, `android.support.annotation`),
  `org.eclipse.jdt.annotation`, Checker Framework
  (`org.checkerframework.checker.nullness.qual`), SpotBugs
  (`edu.umd.cs.findbugs.annotations`), Lombok (`lombok.NonNull`), Spring
  (`org.springframework.lang`), and JSpecify
  (`org.jspecify.annotations`). JSR-305 and SpotBugs include
  `CheckForNull`. The Java ItemTree preserves written annotations and
  leaves written Java reference types at `Unknown`. The source
  declaration view resolves annotation names against qualified names,
  explicit imports, the declaring package, and on-demand imports in the
  file's visible workspace and classpath. Unresolved or ambiguous names
  and annotations outside the recognized families leave nullability
  unknown. Annotations written on a type take precedence over
  declaration annotations and classify each annotated type argument,
  bound, and array dimension. Source class and method bounds resolve
  from the normalized declaration view, including bounds read during
  Kotlin inference. Single-static-imports name class members and cannot
  name the top-level annotation classes the families recognize. Leading
  JSR-305 annotations qualify the outer array, while leading JSpecify
  and `org.jetbrains.annotations` annotations qualify the base element,
  including for varargs. Kotlin source nullability follows its type
  syntax. For class-file descriptors (`SPC-0730`),
  `vlie-library-index/src/nullability.rs` extracts bytecode nullability
  and mutability annotations with their originating annotation FQNs into
  `ClassStub` and `MemberStub`, and
  `vlie-declaration-index::DeclProvider::java_member_nullability_info`
  exposes that provenance to `vlie-inference-bodies::java_nullability`
  (`SPC-0530`).

### Type arguments

Java wildcards and Kotlin use-site projections share `TypeArg<'db>`
(REQ-2006):

| Java           | Kotlin                | `TypeArg`             |
| -------------- | --------------------- | --------------------- |
| `List<String>` | `MutableList<String>` | `Invariant(Type)`     |
| `? extends T`  | `out T`               | `Covariant(Type)`     |
| `? super T`    | `in T`                | `Contravariant(Type)` |
| `?`            | `*`                   | `Star`                |

Declaration-site variance (such as Kotlin `class List<out T>`) is stored
on `TypeParamDecl.variance`, not on `TypeArg` (REQ-2005).
`TypeArg::is_unbounded_wildcard` matches both `Star` and
`Covariant(java.lang.Object)`.

### Type flags

`Type::new` computes a type's `TypeFlags` from its own kind and its
direct children's flags, so whether a type contains an inference
variable (`has_infer_var`), solver state of one call
(`has_solver_state`), an unresolved type (`has_error`) or a type
parameter (`has_type_param`) is one bit test. The children are a class
type's arguments and enclosing type, an array's element, a function
type's receiver, parameters and return, an intersection's parts, a
flexible type's bounds and a capture's bounds. `HAS_JAVA_TYPE` marks a
type that contains a Java-only kind or a `java.lang` class, which is
what Kotlin reads as a class of its own. `HAS_ENHANCED_FOR_WARNING`
marks a type that carries a `WarningEnhancement` directly or in any
descendant, and a type with an enhancement also has the enhancement's
own flags, except `HAS_PLATFORM_NULLABILITY`. That flag marks a type
with the platform nullability at any level. A class type whose class has
`DeclOrigin::Error` counts as unresolved. Every type is interned through
`Type::new`: Clippy rejects a call to Salsa's generated `new_raw`, which
would store flags that disagree with the kind.

### Error absorption

`TypeKind::Error` serves as a total placeholder type (rather than
returning `Option<Type>` or panicking) so incomplete code never crashes
subtyping and one root error produces one diagnostic without cascading
into dependent expressions (REQ-2012, REQ-2013, REQ-2014):

- **Stateless deduplication**: `TypeKind::Error` carries no
  `TypeErrorReason` payload and no `is_already_reported` flag; the
  diagnostic emitted at the root cause is the sole error reason, and
  bidirectional subtyping/assignability absorption plus `Error` checks
  before mismatch reporting are the sole deduplication mechanism.
  Downstream stages cannot tell a resolution failure from an unsolved
  inference variable from `TypeKind::Error` alone without re-deriving
  it.
- **Total operations and consumer guards**: `is_subtype` and
  `is_assignable` treat `Error <: T` and `T <: Error` as `true`;
  `unify`, `is_subtype`, and `is_assignable` return `bool` and never
  panic. Every type operation in `vlie-type-model` and
  `vlie-inference-bodies` handles `TypeKind::Error` explicitly, and
  every mismatch check inspects both sides (including nested `Error` via
  `Type::has_error`) before reporting a mismatch—omitting the guard
  causes diagnostic cascades, while over-eager nested-`Error` checks can
  mask an unrelated real mismatch.
- **Revisit and tightening conditions**: If a corpus project shows
  `TypeKind::Error` masking real diagnostics because an unrelated
  failure turns a checkable expression into `Error`, narrow the
  error-producing site rather than disabling absorption. Revisit
  stateless `Error` absorption if a corpus project shows a real type
  mismatch silenced by nested `Error` absorption, or if a consumer such
  as hover or a `quickfix` code action needs the specific reason a type
  became `Error`.

### Cross-language mapping

#### Java types in Vlie

| Java source / bytecode       | Current Vlie `Type`                                                              |
| ---------------------------- | -------------------------------------------------------------------------------- |
| `T` (unannotated reference)  | `Applied(T, args, outer)` with `Nullability::Unknown` (REQ-2010)                 |
| `@NonNull T`                 | `Nullability::NotNull` (REQ-8463)                                                |
| `@Nullable T`                | `Nullability::Nullable` (REQ-8463)                                               |
| `void`                       | `Unit` (`NotNull`)                                                               |
| `int` (and other primitives) | `Primitive(Int)` (`NotNull`)                                                     |
| `Integer`                    | `Applied(java.lang.Integer, [], None)` with `Nullability::Unknown`               |
| `int[]` (unannotated)        | `Array(Primitive(Int))` with `Unknown` for type refs, `NotNull` for `new int[n]` |
| `T[]` (unannotated)          | `Array(T!)` with `Unknown` for type refs, `NotNull` for `new T[n]`               |
| `@Nullable T[]` (JSR-305)    | `Array(T!)` with `Nullability::Nullable` on the array                            |
| `@Nullable T[]` (JSpecify)   | `Array(T?)` with `Nullability::Unknown` on the array                             |
| `? extends T`                | `TypeArg::Covariant(T!)`                                                         |
| `? super T`                  | `TypeArg::Contravariant(T!)`                                                     |
| Raw `List`                   | `Applied(List, [], None)`                                                        |

A Kotlin body reads a Java declaration's type through `platform_reading`
and `kotlin_view::java_type_for_kotlin`:

| Java type                                     | Kotlin reads                                                                                                              |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `int`, `void`                                 | `kotlin.Int`, `kotlin.Unit`                                                                                               |
| `Integer`                                     | `kotlin.Int!`                                                                                                             |
| `String`, `Object`, `Number`, `Comparable<T>` | `kotlin.String!`, `kotlin.Any!`, `kotlin.Number!`, `kotlin.Comparable<T>!`                                                |
| `int[]`, `T[]`                                | `kotlin.IntArray!`, `TypeKind::Flexible { lower: kotlin.Array<T!>, upper: kotlin.Array<out T!>? }`                        |
| `java.util.List<T>` and its siblings          | `java.util.List<T>!`, which is both a `kotlin.collections.List<T>` and a `kotlin.collections.MutableList<T>` (`SPC-0530`) |

`kotlin.collections.List` and `kotlin.collections.MutableList` are
distinct classes related only by the declared
`MutableList<E> : List<E>`.

#### Kotlin source declarations read from Java

Java reads a Kotlin source declaration using the JVM types `kotlinc`
emits to bytecode (REQ-9914). Two layers cooperate:

1. **`vlie_def::jvm_projection`** (`jvm_projection` Salsa query):
   Projects a Kotlin file's `ItemTree` into JVM-shaped declarations —
   mapping Kotlin types, expanding `vararg` parameters to array types,
   appending a continuation parameter and setting the return type to
   `java.lang.Object` for `suspend` functions. A written Kotlin
   `Nothing` result projects to `Continuation<?>`, while `Nothing?`
   projects to raw `Continuation`, matching kotlinc. Other written
   result types use `kotlin.coroutines.Continuation<? super R>` with
   their mapped reference type as the lower bound. The query also
   synthesizes `@JvmOverloads`, `@JvmStatic`, `@JvmField`, `INSTANCE`,
   companion statics, `*Kt` file facades, and the parameterless
   constructor of a class whose primary constructor parameters all have
   defaults. That constructor takes the primary constructor's JVM
   visibility and is added to a class that is not inner, sealed, a value
   class, an enum, an object or an annotation class, unless the primary
   constructor is private or the class already has a parameterless one.
   An `internal` constructor is public. A sealed class is abstract and
   its constructors are private, a parameterless one where it declares
   none. An `actual` class's primary constructor has the parameter
   defaults its `expect` class writes. Java call resolution
   (`vlie_inference_bodies::walk::candidate::Candidate`) reads every
   candidate uniformly through `declarations_in` and `type_decl_in`.
2. **`vlie_inference_bodies::java_view::kotlin_type_for_java`**:
   Converts Kotlin-inferred types (such as expression-bodied function
   return types from `inferred_member_return_type`) into JVM types when
   read from a Java expression. A Java primitive array keeps its
   element, and a Kotlin `TypeKind::Flexible` Java reference array
   unwraps through its lower bound back to `TypeKind::Array` with its
   outer nullability.

| Kotlin declaration type                                         | Java sees                                                                        |
| --------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| `Int`, `Long`, `Boolean`, and other primitives (value position) | `Primitive(Int)` and corresponding JVM primitives                                |
| `Int?`, or `Int` as a type argument or bound                    | `Applied(java.lang.Integer, [], None)` and corresponding wrappers                |
| `IntArray`, `LongArray`, and other primitive arrays             | `Array(Primitive(Int))` and corresponding primitive arrays                       |
| `Array<T>`                                                      | `Array(T)`, with `T` mapped recursively                                          |
| `vlie_def::jvm_mapped_name` types (e.g. `List<String>`, `Any`)  | Mapped JVM class (`java.util.List<String>`, `java.lang.Object`) (REQ-2011)       |
| `Unit` (return type)                                            | `Unit` (Java `void`) (REQ-2011)                                                  |
| `Nothing`                                                       | `Applied(java.lang.Void, [], None)` (REQ-2011)                                   |
| `(A) -> B`                                                      | `Applied(kotlin.jvm.functions.Function1, [A, B], None)` (REQ-2011)               |
| `vararg names: String`                                          | `Array(java.lang.String)`                                                        |
| `suspend fun f(x: T): R`                                        | `java.lang.Object f(T, kotlin.coroutines.Continuation<? super R>)` (fixed arity) |
| `suspend fun f(x: T): Nothing`                                  | `java.lang.Object f(T, kotlin.coroutines.Continuation<?>)`                       |
| `suspend fun f(x: T): Nothing?`                                 | `java.lang.Object f(T, kotlin.coroutines.Continuation)`                          |

### Java operator typing and constant folding

`vlie_type_model::constant`
(`crates/frontend/vlie-type-model/src/constant.rs`) provides
database-free JLS §5.6 numeric promotion, JLS §15 operator typing
(`unary_promotion`, `binary_promotion`, `unary_result`,
`binary_result`), and JLS §15.29 compile-time constant representation
and folding (`Constant`, `fold_unary`, `fold_binary`, `Constant::cast`,
`Constant::fits`, `Constant::java_string`). The inference crates use
these same promotion functions for primitive operands, including the
promoted numeric operands of Kotlin arithmetic. Kotlin-specific
character arithmetic and unsigned widths are handled separately.

`Constant` equality and hashing compare floating-point values as
`Double.equals` does: every `NaN` is one value and `0.0` differs from
`-0.0`. Java's numeric `==` on constants follows IEEE 754 instead. `==`
and `!=` of two constant strings compare their contents, because equal
constant strings are one object at run time (JLS §3.10.5), as javac
folds them.

`Constant::String` holds a `ConstantString` (`constant/text.rs`), which
is a constant at any length. It keeps the text of a string of up to 2^20
UTF-16 units. A longer one keeps its length, its first units and a
fingerprint of all its units, so a chain of constants that each double
the one before stays bounded in memory. The fingerprint of a
concatenation follows from those of its parts, and two strings are equal
when their lengths and fingerprints are, however each was put together.
`ConstantString::text` gives no text for a long string: a Kotlin
intrinsic that reads the characters then has no constant value, while
length, concatenation and equality do. Both languages' evaluators build
concatenations with it. `J08040` reports a constant string of any length
a class file can't hold.

### Kotlin unsigned constant values

`Constant::Unsigned` retains the source width and value of a Kotlin
`UByte`, `UShort`, `UInt`, or `ULong`. Arithmetic uses unsigned operands
and wraps at the result width, promoting byte and short operands to at
least `UInt`. Comparisons use unsigned magnitudes, and equality requires
matching widths. Bitwise functions preserve the receiver width, and
`UInt` and `ULong` right shifts fill with zeros. Explicit conversions to
signed integers keep the low bits and zero-extend when widening.
Converting a `ULong` to `Float` rounds through `Double`. The Java
operator table reads JVM-projected field values, which reinterpret the
stored bits at their signed width.

### InferTy (inference only)

```rust
pub enum InferTy<'db> {
 Resolved(Type<'db>),
 Var(InferenceVarId),
 IntLiteral,
 LongLiteral,
 FloatLiteral,
 DoubleLiteral,
}
```

- `InferTy` lives strictly inside body inference
  (`vlie-inference-bodies/src/table.rs`) and never appears in a Salsa
  query output (REQ-2007). It does not derive `salsa::SalsaValue`, so
  the compiler rejects storing it in any Salsa query output.
- `InferenceTable::resolve_completely` resolves every `InferTy` to a
  ground `Type<'db>` at fixup:
- `LongLiteral` and `FloatLiteral` always resolve to `Primitive(Long)`
  and `Primitive(Float)` (REQ-2008).
- `IntLiteral` resolves to the expected type when it is an integral
  primitive (`byte`, `short`, `int`, `long`, `char`), otherwise to
  `Primitive(Int)` (REQ-2009).
- `DoubleLiteral` resolves to the expected type when it is a
  floating-point primitive (`float`, `double`), otherwise to
  `Primitive(Double)` (REQ-2009).
- Unsolved `Var` resolves to the LUB of its lower bounds when present,
  or `TypeKind::Error` otherwise.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
