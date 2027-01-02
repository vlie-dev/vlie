---
id: SPC-0510
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-2050,
    REQ-2051,
    REQ-2052,
    REQ-2053,
    REQ-2054,
    REQ-2055,
    REQ-2056,
    REQ-2057,
    REQ-2058,
    REQ-2060,
    REQ-2061,
    REQ-2062,
    REQ-2063,
    REQ-2064,
    REQ-2065,
    REQ-7902,
    REQ-8376,
    REQ-8465,
    REQ-8473,
    REQ-8476,
    REQ-8478,
    REQ-8486,
    REQ-8487,
    REQ-9309,
    REQ-9737,
    REQ-9755,
    REQ-6910,
  ]
---

# The subtype checker and assignability

## Status

| Field                    | Value                                                                                                                                                                                                                                                                                                                    |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| State                    | Implemented                                                                                                                                                                                                                                                                                                              |
| Owning crate and modules | `vlie-inference-bodies`: `subtype_checker` (`mod.rs`, `functional.rs`, `functions.rs`, `integer_literal.rs`, `lub.rs`, `primitives.rs`), `supertypes.rs`, `castability.rs`, `declared_bounds.rs`, `override_return.rs`; conversion and lint callers in `walk/flow.rs`, `walk/resolve.rs`, `walk/func.rs`, `walk/lint.rs` |
| Parent specification     | `SPC-0500` (type representation)                                                                                                                                                                                                                                                                                         |
| Related specifications   | `SPC-0530` (Kotlin core and JVM mapped types), `SPC-0570` (constraint inference engine), `SPC-0580` (applicability, capture, and target typing)                                                                                                                                                                          |

Core subtyping, rigid type variables, strict containment, JLS §4.10.4
`jls_lub` with intersections and `lcta` merging, assignability
conversions (including JLS §5.2/§15.28 constant narrowing and `J09011`
unchecked-assignment warnings), functional-interface detection,
reference castability, and wildcard capture are implemented.

## Scope

This specification defines `SubtypeChecker`'s subtyping relation,
assignability conversions, least upper bound (`common_supertype` and
`jls_lub`), parameterized supertype closure
(`parameterized_supertypes`), functional-interface classification,
reference castability, and wildcard capture of multi-bounded type
parameters.

It is a child of `SPC-0500`. Kotlin/JVM mapped-type identity
(`vlie_def::same_mapped_type`) is specified in `SPC-0530`, and call-site
constraint solving and overload applicability policies live in
`SPC-0570` and `SPC-0580`.

- **Single shared algorithmic checker**: Subtyping, assignability, and
  LUB are centralized in one shared algorithmic `SubtypeChecker`
  (modeled on Kotlin's `AbstractTypeChecker`) rather than implemented
  per consumer (which invites inconsistent compatibility rules across
  `vlie-inference-bodies`, `vlie-analysis`, and `vlie-cfg-queries`), a
  Prolog/SLG logic solver (unneeded for JVM/Kotlin type systems without
  Rust-style trait obligations), or structural member-by-member
  comparison (Java and Kotlin subtyping is nominal via declared
  supertypes and variance, so structural comparison accepts types
  `javac` and `kotlinc` reject).
- **Trade-offs**: Every subtyping rule (platform/flexible types,
  wildcards/projections, intersections, captures, type parameters,
  inference variables) is hand-written in `SubtypeChecker`, so a missing
  case yields a false diagnostic rather than a solver refusal. Because
  `SubtypeChecker` is a hot shared path across diagnostics, inference,
  overload selection, and exhaustiveness, rule changes affect every
  consumer at once (requiring full gold and corpus verification) and
  generic-heavy call sites rely on Salsa-memoized, view-pooled
  `parameterized_supertypes` (`supertypes_in_view`).

## Boundary

- `SubtypeChecker`, `is_functional_interface`,
  `parameterized_supertypes`, and `castability` live in
  `vlie-inference-bodies`.
- Kotlin overload specificity for declared and converted functional
  signatures and the receiver check of an extension
  (`walk/delegate.rs::solve_receiver`) use the checker's
  `with_flexible_platform` mode. The receiver check uses it for a
  non-generic extension, and for a generic one whose receiver type names
  none of the extension's own type parameters. A platform subtype can
  satisfy a non-null target in those comparisons, including the
  parameter and return components of a function type.
- **SAM rule (`subtype_checker/functional.rs`)**:
  `SamRule::{Java, Kotlin, KotlinUnsealed}` names the language whose
  rule decides which interfaces a lambda or method reference converts
  to. `SamRule::of(language, versions)` gives `KotlinUnsealed` for a
  Kotlin source or script whose compiler is 2.5.0 or newer (SPC-0180),
  `Kotlin` for an older one and `Java` otherwise. `functional_shape` and
  `sam_target` take the rule. `SamRule::Java` admits every
  `DeclKind::Interface` and `DeclKind::FunInterface` (JLS 9.8) that Java
  doesn't declare `sealed`, and `KotlinUnsealed` leaves that one out as
  well. The Kotlin rules select the applicability rule using
  `vlie_def::declaring_language`. A Kotlin target must have
  `DeclKind::FunInterface` (`admits_kotlin_fun_interface`). A Java
  target (Java source, or a class file without `@kotlin.Metadata`) is
  eligible as an interface (`admits_java_sam`), as is a target of
  unknown or non-Kotlin origin. The rules share abstract-method
  classification. Every superinterface that
  `vlie_resolve::resolved_interfaces_in` gives contributes abstract
  methods, which for a Kotlin source interface includes the first
  supertype it writes. Member parameter erasure on the JVM maps a Kotlin
  non-null primitive to its JVM primitive, a nullable primitive to its
  boxed class, and a specialized array to the JVM primitive array.
  Erasure preserves the substituted nullability of a type variable,
  applies a nullable occurrence or definitely non-null intersection to
  its argument or bound, and expands Kotlin aliases before choosing the
  canonical name. A Kotlin declaration can also override a Java platform
  wrapper parameter with its non-null primitive type. That comparison
  applies to a declaration and the method it overrides; distinct
  inherited JVM signatures remain distinct. Kotlin also admits its
  function-type classes `kotlin.FunctionN` and
  `kotlin.jvm.functions.FunctionN`, which Kotlin reads as function
  types. Any other Kotlin-declared interface has the shape
  `FunctionalShape::NotFunInterface`. `is_functional_interface` and the
  `overloads` lint's `descriptor_arity` use `SamRule::Java`. A
  `SubtypeChecker` uses `SamRule::Java` until `with_sam_rule` sets
  another. When deduplicating or filtering override-equivalent methods
  of the same name and arity across superinterfaces or declared
  overrides, `abstract_signatures` walks the full superinterface
  closure, rejects cyclic superinterface graphs as `None` (unknown),
  excludes `static`, `private`, and `Object` methods, eliminates
  abstract methods overridden by any abstract or default declaration in
  a strict subinterface, merges surviving override-equivalent abstract
  methods, and propagates `None` whenever either method's parameter
  erasures or distinct substituted signatures of one interface cannot be
  read. The latter comparison reads source declarations through their
  own imports and class-file declarations directly in the class view.
  `functional_shape` and `is_functional_interface` return `None` for
  that unknown state, `sam_target` distinguishes `SamTarget::Unknown`
  from `SamTarget::NotFunctional` (and carries the abstract method's
  `suspend` modifier alongside its arity) so
  `SubtypeChecker::is_assignable` avoids false-positive mismatches on
  broken overrides and rejects `suspend` functions against non-suspend
  SAM targets, and `descriptor_arity` also checks that the surviving
  abstract method's parameter erasures are readable so `J11009` skips
  interfaces with an unreadable lone abstract method.
- **Per-compilation class view**: Every `SubtypeChecker` and
  `parameterized_supertypes` call is parameterized by the compilation's
  `ClassViewKey` so library class hierarchies, type parameters, and
  bounds come from the classpath copy that compilation reads.
  `InferenceSession`, `InferenceTable`, `InferenceFlow`,
  `MemberParameters`, `castability`,
  `implementation_return_substitutable`, `override_return`, `identity`,
  `direct_supertypes`, erasure helpers, and enclosing-type helpers also
  carry or take the body's `ClassViewKey` so reductions, LUBs,
  narrowings, casts, and overrides read the same library copies as the
  walk.
- **Memoization boundaries**:
- **Supertype memoization.** `parameterized_supertypes` calls the
  tracked `supertypes_in_view` with the type and the key selected by
  `ClassViewKey::for_walk`. The cycle-safe `view_matters` query joins
  `ViewDependence` across the class and its ancestors, including parents
  unique to later copies. `None` shares a pooled walk, `Copies` shares a
  walk by the relevant archives and their visible search order, and
  `Compilation` retains the caller's compilation when workspace
  visibility affects resolution. Each key preserves the Kotlin source
  view (SPC-0720, SPC-0740).
- **Cycles and edits.** `supertypes_in_view` starts with an empty result
  in cycles involving diamond anonymous classes. Tracking
  `supertypes_in_view` avoids untracked evaluation running 1,676–3,855x
  per generic call site and ~16.5x per subtype check (yielding 1.97x
  speedup on `vavr` and 1.42x on `jackson-databind`). Editing an
  `extends` or `implements` clause preserves the type's identity.
  Structural equality on `TypeDecl` makes the changed declaration
  invalidate the walk (`editing_a_supertype_invalidates_the_memo`,
  REQ-7404).
- **`is_subtype` (intentionally untracked)**:
  `SubtypeChecker::is_subtype` is never memoized as a Salsa tracked
  query on `(sub, sup)`. Most top-level checks are cheap repeats, so
  Salsa key interning, hashing, and lookup on every call would cost more
  than the checks they save. Moreover, nested recursive `check_subtype`
  calls depend on the active `visited` path set and checker mode flags
  (`view`, `rigid`, `distinct_rigid`, `all_type_params_rigid`, `strict`,
  `flexible_platform`, `sam_rule`), making cross-path sharing of nested
  results unsound (parallel to `lub_memo` bypassing active
  `lub_in_progress`).
- Diagnostics are not emitted inside `SubtypeChecker`; body inference
  (`walk/flow.rs`, `walk/expr.rs`, `walk/overload.rs`) and the post-pass
  lint checker (`walk/lint.rs`) emit type-mismatch, lossy-conversion,
  platform-coercion, and unchecked-conversion diagnostics.

```rust
pub struct SubtypeChecker<'db> {
 db: &'db dyn Db,
 view: vlie_def::ClassViewKey<'db>,
 visited: FxHashSet<(Type<'db>, Type<'db>)>,
 subtype_memo: FxHashMap<(Type<'db>, Type<'db>, u8), bool>,
 invariant_memo: FxHashMap<(Type<'db>, Type<'db>, u8), bool>,
 rigid: Arc<FxHashSet<vlie_salsa::TypeId<'db>>>,
 lub_in_progress: Vec<Box<[Type<'db>]>>,
 lub_memo: FxHashMap<Box<[Type<'db>]>, Type<'db>>,
 distinct_rigid: bool,
 all_type_params_rigid: bool,
 strict: bool,
 flexible_platform: bool,
 sam_rule: SamRule,
}

impl<'db> SubtypeChecker<'db> {
 pub fn new(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Self;
 pub fn with_rigid(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>, rigid: impl Into<Arc<FxHashSet<TypeId<'db>>>>) -> Self;
 pub fn with_distinct_rigid(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>, rigid: impl Into<Arc<FxHashSet<TypeId<'db>>>>) -> Self;
 pub fn view(&self) -> vlie_def::ClassViewKey<'db>;
 pub fn strict(self) -> Self;
 pub fn with_flexible_platform(self) -> Self;
 pub fn with_sam_rule(self, rule: SamRule) -> Self;

 pub fn kotlin_override_parameter_matches(&mut self, kotlin: Type<'db>, java: Type<'db>) -> bool;
 pub fn is_subtype(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool;
 pub fn is_subtype_or_primitive_widening(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool;
 pub fn is_assignable(&mut self, source: Type<'db>, target: Type<'db>) -> bool;
 pub fn common_supertype(&mut self, a: Type<'db>, b: Type<'db>) -> Type<'db>;
 pub fn jls_lub(&mut self, types: &[Type<'db>]) -> Type<'db>;
}
```

## Behaviour

### Subtyping rules

`SubtypeChecker::is_subtype` guards against recursive cycles via
`visited` and depth bounds (`MAX_SUBTYPE_DEPTH = 64`,
`MAX_ENCLOSING_TYPE_ARG_DEPTH = 16`, returning `false` on a cycle or
depth cap), memoizes non-cycle-dependent top-level and nested results in
`subtype_memo` (evicting and clearing the cache on reaching
`MAX_SUBTYPE_MEMO = 2048` so active comparisons on reused checkers stay
memoized without unbounded growth), and checks rules in order, returning
on the first match (REQ-2050). `is_subtype`, `is_assignable`, and
`unify` return `bool` and never panic (REQ-2013).

1. **Identity**: `sub == sup` in `O(1)` via Salsa interned IDs.
2. **Error and inference-variable absorption**: `Error` and `InferVar`
   absorb on either side (`Error <: T`, `T <: Error`, `InferVar <: T`,
   `T <: InferVar`).
3. **Bottom (`Never`)**:

- Java `null` (`Never + Unknown`, JLS §4.1/§4.10.2) is a subtype of
  every non-primitive, non-`Unit` type regardless of target nullability.
  Together with Assignability Step 5, this uniformly enforces
  null-to-primitive rejection (`REQ-2460`) across both non-generic
  overload applicability (`walk/overload.rs`) and
  `JavaPolicy::reduce_ground` (`infer/java.rs`), relying on
  `Type::with_nullability_stripped` preserving `TypeKind::Never`'s
  nullability when stripping to `Nullability::Unknown` (`SPC-0500`).
- Kotlin `Nothing` (`Never + NotNull`) and `Nothing?`
  (`Never + Nullable`) check `sub_null.is_subtype_of(sup_null)`,
  rejecting `Nothing? <: String` and `Nothing? <: Primitive`.
- **Rule 3a (`Nothing` bridge)**: `Applied(kotlin.Nothing)`, the type a
  declaration writes, is a subtype of every type under the same
  nullability check.

- **Integer constants (Rule 3b)**: `IntegerLiteral(constant) <: T` holds
  for each of `Byte`, `Short`, `Int` and `Long` that holds the value,
  nullable or not. An operator's result, which has no value, is an `Int`
  or a `Long`. For any other `T` the constant is what `Int` is, so `1`
  is a `Number` and a `Comparable<Int>` and no `Comparable<Long>`. An
  unsigned constant is the same among `UByte`, `UShort`, `UInt` and
  `ULong`, with `UInt` as its default, and shares no integer type with a
  signed one.

1. **Top (`java.lang.Object` and `kotlin.Any`)**:

- **Rule 4 (`java.lang.Object`)**: Every non-primitive, non-`Unit` type
  is a subtype of `Object` regardless of nullability.
- **Rule 4b (`kotlin.Any`)**: Every type is a subtype of `kotlin.Any`
  when `sub_null.is_subtype_of(sup_null)` holds (`String? <: Any?`, not
  `Any`). A type variable, captured type, or intersection whose bounds
  or components all hold null—such as an unbounded `T`,
  `Captured(upper = Any?)`, or `I1? & I2?`—is no `Any`, whereas
  `T & Any` and mixed `I1? & I2` are (`kotlin_view::holds_null`).

1. **Nullability**: Rejects immediately if
   `!sub_null.is_subtype_of(sup_null)` (`NotNull <: Nullable`,
   `NotNull <: Unknown`, `Unknown <: Nullable`; rejects
   `Nullable <: NotNull` and `Unknown <: NotNull`).

1. **Nominal (`Applied <: Applied`)**: Checks enclosing-type
   (`Applied.outer`) compatibility for inner classes, then checks
   `a_base == b_base`, `vlie_def::same_mapped_type`, or membership in
   `parameterized_supertypes` (REQ-8465), comparing type arguments via
   Rule 7. `same_mapped_type` relates a Kotlin name to a JVM name and
   never two Kotlin names, so a `kotlin.collections.List` is no
   `MutableList` while a `java.util.List` is both (`SPC-0530`). An
   invariant type argument is compared the same way, so a Java
   `Map<String, List<String>>` is a `MutableMap<String, List<String>>`
   and a `MutableMap<String, MutableList<String>>`.
1. **Variance and type-argument containment**:

- **Declaration-site variance (`REQ-9309`, `REQ-2005`)**:
  Declaration-site variance belongs to the base class declaration
  (`TypeParamDecl.variance`) rather than `TypeArg` at type construction.
  `check_type_args_compatible` takes the subtype's and the supertype's
  classes, looks up `class_type_params` of `variance_owner`'s class, and
  promotes bare `TypeArg::Invariant` arguments (`out` -> `Covariant`,
  `in` -> `Contravariant`) before pairwise checks without ever
  overriding explicit use-site projections (`Covariant`,
  `Contravariant`, `Star`). `variance_owner` names the supertype's
  class, or the subtype's when the supertype is the JVM class of a
  mapped pair (`vlie_def::is_kotlin_mapped_type` is false for it):
  `MutableList<Cat>` and `java.util.List<Cat>` are each a `List<Animal>`
  under `kotlin.collections.List<out E>`, a Kotlin `List<Cat>` is a
  `java.util.List<Animal>`, and `MutableList<Cat>` is no
  `MutableList<Animal>`. The checker reads the declared variance
  whatever the language of the checked code; a type parameter declared
  in Java is always `Variance::Invariant`, and the constraint reducer
  applies declared variance only when
  `ReductionOptions::declaration_site_variance` is enabled
  (`KotlinPolicy`, `SPC-0570`).
- **Wildcards and platform nullability (`REQ-8473`)**: Checks
  `List<String> <: List<? extends CharSequence>` and wildcard
  containment; `bounded_arg_subtype` strips nullability deeply to
  `Nullability::Unknown` via `with_nullability_stripped` only when at
  least one side carries platform nullability
  (`contains_platform_nullability`), including platform nullability
  within intersection components and captured or flexible bounds.
  Pure-Kotlin comparisons retain their nullability.
  `star_within_upper_bound` checks whether a `*` / `?` argument's
  declared upper bounds from the reader's declaration provider
  (including modeled Kotlin builtins) reach a covariant target bound,
  walking `TypeKind::Intersection` supertypes iteratively so `?`
  satisfies `? extends (A & B)` only when declared bounds reach every
  component. An unbounded parameter does not establish containment in a
  narrower classifier. A modeled `Enum<E>` carries its recursive bound
  `E : Enum<E>` in the same declaration provider, so its star projection
  is contained by an appropriate covariant Enum bound.
- **Strict mode**: Under `strict`, rejects raw-to-parameterized
  unchecked conversion (`raw_subtype`) and enforces JLS §4.5.1/§5.1.10
  capture-first containment (`strictly_contained`), so
  `ArrayList<? extends Number>` is not a `List<Number>` and raw
  `ArrayList` is not a `List<?>`.
- **Invariant argument compatibility**: `invariant_arg_compatible`
  accepts unresolved markers (`Error`, `InferVar`, non-rigid
  `TypeParam`), tolerates platform nullability, recurses argument-wise
  for same-base non-empty `Applied` types and `Array` elements (with
  canonicalized symmetric pair memoization in `invariant_memo`, cleared
  on reaching `MAX_SUBTYPE_MEMO = 2048` so fresh deep comparisons on a
  reused checker stay linear rather than exponential in depth), and
  checks exact `TypeKind` equality otherwise. Type resolution expands
  aliases before comparison. The rigid type-variable guard applies at
  each invariant position, including nested array elements and enclosing
  types, and rejects every concrete type kind against a rigid variable.
  A platform variable matches a definitely non-null occurrence of that
  same variable, including in an invariant argument. Under
  `distinct_rigid`, distinct rigid variables also fail to match. A
  `Captured` type is distinct from a rigid `TypeParam` in invariant
  type-argument positions (`rigid_mismatch`, making `(List<T>) some` on
  `List<? extends T>` unchecked `J09012`).

1. **Arrays (JLS §4.10.3)**: `Array(A) <: Array(B)` iff `A <: B`
   (REQ-2052; distinct primitives are not subtypes, so primitive arrays
   stay invariant against one another). Kotlin's `Array<T>` is an
   invariant class and takes no part in this rule. Every `Array(_)` is
   also a subtype of `java.lang.Cloneable` and `java.io.Serializable`.
   Kotlin's builtin classes that implement these on the JVM are subtypes
   of them too (`SPC-0530`, REQ-6910).

- **Rule 8b (Captured type variables, JLS §4.10.2)**: `Captured <: sup`
  holds if `captured_upper(db) <: sup` (or `sub <: sup.lower` when `sup`
  is `Captured`); `sub <: Captured` holds only when `Captured` has a
  `lower` bound with `sub <: lower`.

1. **Type parameters (JLS §4.10.2)**:

- `TypeParam <: Intersection` decomposes the right-hand intersection
  universally.
- `TypeParam <: T` checks declared upper bounds (`declared_bound_types`
  with arguments, falling back to `type_param_bound_classes`, transitive
  sibling bounds, and cross-owner bounds); in a non-null Kotlin
  intersection (`T & Any`), type-parameter bounds are also checked with
  top-level nullability stripped.
- `type_parameter_upper_bounds` exposes resolved source and binary
  bounds with their type arguments and variable identities. If the
  declaration cannot be read, it uses the available nominal and
  sibling-variable bounds. Kotlin `when` coverage walks these bounds
  with a cycle guard (`SPC-0620`).
- A Java variable whose bound leads back into itself
  (`<A extends B, B extends A>`) is a subtype of every type
  (`declared_bounds::bound_is_cyclic`): its declaration carries `J13001`
  and its bound is unknown, as javac gives it an error type. A call on
  the variable, or on its capture, reports no missing member.
- Mirror `T <: TypeParam`: rejects `Primitive` on the left, and in Java
  `Function` too (those require loose boxing/SAM conversion). A Kotlin
  function type is a class type, so a value of one is a `T`. If `owner`
  is in `self.rigid` (REQ-9755), accepts only `Never`, `Error`, the same
  `(owner, index)` variable, or an intersection containing it —
  rejecting `return "x"` from `<S> S make`. Non-rigid variables (method
  overload applicability, and Kotlin inference) check
  `T <: every bound`.
- Under `with_distinct_rigid`, two distinct rigid type variables fail
  invariant argument compatibility (`List<T>` is not `List<U>`).

- **Intersection (JLS §4.9, §4.10.2)**: Right-hand intersections
  decompose first (`T <: A & B` iff `T <: A` and `T <: B`); left-hand
  intersections succeed existentially (`A & B <: T` iff any component
  proves it) (REQ-2051). In Kotlin, when a left-hand intersection is
  non-null (`!kotlin_view::holds_null`), each nullable component also
  proves its non-null counterpart (`I1? & I2 <: I1`), and any
  `TypeParam` component checks its declared upper bounds with top-level
  nullability stripped (`T & Any <: Named` when `T : Named?`).
- **Function types** (`subtype_checker/functions.rs`): Requires equal
  `suspend` flags (REQ-8486, REQ-8487), contravariant parameters of
  matching arity, and a covariant return type (REQ-2053). An extension
  function type's receiver is its first parameter, so `A.(B) -> C` and
  `(A, B) -> C` are subtypes of each other, and inference reduction
  relates their parts in the same order (SPC-0570). In Kotlin a function
  type is the class `kotlin.FunctionN`, or
  `kotlin.coroutines.SuspendFunctionN` when it is `suspend`, with its
  parameter types and result as type arguments. Compared with a class
  type on either side it is read as that class, so a class that
  implements `(Int) -> String` is a value of the type and
  `(Int) -> String` is a `Function<String>`. A Java lambda's function
  type is a subtype of no class.
- **Flexible types**: `Flexible(L, U) <: T` iff `L <: T`;
  `T <: Flexible(L, U)` iff `T <: U`. Constraint reduction constructs
  these intervals for Kotlin's platform inference variables (SPC-0570).
  The checker expands the appropriate end before the nullability,
  bottom, rigid type parameter and capture rules.

`is_subtype_or_primitive_widening` adds JLS §5.1.2 primitive widening on
top of `is_subtype` for overload most-specific selection (JLS
§15.12.2.5).

### Nullability under substitution

When inference replaces an occurrence of a variable, by a proper
equality (`InferenceSession::replace_var`) or by the variable's
instantiation (`InferenceSession::substitute`), in Java and in Kotlin:

| Occurrence | Result                                        |
| ---------- | --------------------------------------------- |
| `α?`       | The substituted type, nullable                |
| `α!`       | The substituted type, platform                |
| `α`        | The substituted type with its own nullability |

A type with one canonical nullability, such as a Java primitive or
`Error`, stays as it is, and the `null` type stays nullable. A type
parameter occurrence `T?` of a declared signature is nullable for every
type argument (`substitute_owner_type_params`). Substitution of a
platform occurrence `T!` preserves both bounds. A non-null proper
replacement `S` yields `S!`, and a nullable replacement `S?` yields `S?`
because the bounds coincide. An inference variable retains its platform
occurrence. A platform occurrence preserves the replacement's warning
projection and its origin independently of base nullability. This rule
applies recursively, including invariant type arguments in Java member
signatures read through Kotlin receivers. Java signature enhancement
first incorporates overridden Kotlin member qualifiers and predefined
JDK qualifiers (SPC-0530), substituted through the overriding owner's
supertype arguments. A plain type-variable occurrence in an ordinary
Kotlin declaration leaves an unannotated Java override flexible, even
with a non-null declared bound. In mapped Kotlin and predefined JDK
signatures, a plain type variable takes the replacement's own
nullability, including nullable or platform replacements. A non-null
inherited return qualifier prevails over a nullable qualifier;
conflicting parameter and nested qualifiers leave a platform type.
Explicit Java non-null annotations use a definitely non-null
intersection. Alpha-renaming one declaration's type parameters to
another's (`rename_owner_type_params`) preserves each occurrence's
nullability (`T`, `T?`, and `T!`), warning enhancements, and capture
self-placeholders.

### Parameterized supertypes and raw types

`parameterized_supertypes`
(`crates/infer/vlie-type-hierarchy/src/supertypes/mod.rs`) walks the
superclass and interfaces of an applied type depth first, substituting
declared supertype arguments and enclosing types. Kotlin source
interface delegation contributes the declared interface with its
substituted type arguments, just as ordinary inheritance does. An
intersection contributes each applied component followed by its
ancestors. Other type forms return an empty slice.

- **Intersection closure (REQ-2064)**. The walk flattens nested
  intersections in declaration order. It reads each component in the
  selected class view with top-level `NotNull` nullability and keeps the
  first occurrence of each complete type, so distinct parameterizations
  remain distinct. If any component or its ancestors can differ between
  archives, the entire walk uses the caller's `ClassViewKey`. Otherwise
  it uses the pooled view. Types containing invocation-local captures
  use the same walk without entering the `supertypes_in_view` memo.

- **Raw types and erased enclosing chains (JLS §4.8)**: A generic class
  named without arguments, a supertype clause written without arguments
  (`extends ArrayList`), or an inner class with a raw enclosing type
  (`Outer.Inner`) is raw. To a Java reader every supertype of a raw type
  is erased, one above a class without type parameters included, as in
  `javac`'s `Types.supertype`: for `class Fixed extends Scale<String>`,
  `class Between<X> extends Fixed` and `class Child extends Between`,
  both a raw `Between` and `Child` reach raw `Scale`. A caller that
  needs the arguments a class's own clauses state starts the walk from
  the class applied to its own type variables. Kotlin has no raw type,
  so to a Kotlin reader (`erases_raw_supertypes`) `Child` is a
  `Scale<String!>`, and a clause of a raw class keeps its arguments when
  none of them names a type variable of that class.
- `vlie_inference_bodies::supertypes::erased_enclosing` and
  `erased_class_type` are the single constructors of raw and erased
  class types across name resolution (`context::enclosing_type_of`),
  supertype walks, erasures, and bytecode signatures.
- `SupertypeTypeArg::Stated` says whether a type a Kotlin clause writes,
  at any depth, holds `null`: `String?` in `: Cell<String?>`. A source
  clause states it as written and a compiled class through its Kotlin
  metadata, since its class-file signature has none. A Java clause's
  argument has unknown nullness.
- `SupertypeTypeArg::Concrete` carries a third field for a written
  enclosing type (used by `build_applied_with_substitution` via
  `type_arg_from_supertype_arg(..., Some(current_base), ...)` so clause
  arguments like `Holder.Inner` build raw while bare `Inner` inherits
  the clause's enclosing type), whereas `supertype_view` passes
  `class: None` and builds no enclosing type for clause arguments to
  avoid infinite recursion with `enclosing_type_of`.
- **Local and anonymous classes**: For non-qualified local and anonymous
  classes, direct supertype identities come from
  `vlie-name-resolution`'s tracked hierarchy queries
  (`resolved_superclass` and `resolved_interfaces`), while
  `local_supertypes` and `anonymous_clause_supertypes` resolve written
  clause arguments in the declaration's own header scope
  (`header_scope_name`, with `lexically_enclosing_class` as the
  enclosing class) and attach resolved arguments directly to each
  tracked edge, substituting the local class's own type arguments.
  `resolve_direct_supertypes` assembles direct supertypes and
  completeness by combining
  `vlie-name-resolution::resolved_supertypes_complete` with three
  inference cases: (1) a qualified Java anonymous creation
  (`outer.new Inner() {}`) reads its inferred supertype from the
  creating body's `inference`, falling back to the implicit root with
  `complete = false` until resolved (and requiring settled diamond
  arguments when also a diamond); (2) a local or anonymous class
  lexically enclosed by a qualified creation
  (`depends_on_qualified_anonymous`) resolves its direct supertypes and
  completeness through its inference-layer header scope so member types
  inherited from the qualified parent stay visible; and (3) a
  non-qualified diamond anonymous creation requires both
  `resolved_supertypes_complete` and settled, error-free inferred
  arguments whenever its direct supertype declares type parameters. A
  recorded supertype without arguments is settled and raw (JLS 4.8),
  which the diamond of an unchecked creation gives. One that isn't
  inferred, or whose inference failed, has an unknown argument for each
  type parameter (`unsettled_diamond`), so it is never read as raw.
- A diamond anonymous class creation retains its own
  `DeclOrigin::Anonymous` `TypeId` (never substituted with the inferred
  superclass type, so anonymous-only members such as
  `var b = new Box<>(1) { int twice {} }; b.twice` resolve).
- The creating body's `inference` records each inferred diamond and
  qualified anonymous supertype in
  `InferenceResult::anonymous_supertypes` keyed by `anon_index`;
  `supertypes_in_view` reads it across the Salsa query boundary so edits
  to the creating body invalidate the anonymous class's member bodies.
- Because the creating body's `inference` can query the anonymous
  class's supertypes in turn, Salsa fixpoint iteration settles the
  cycle: `inference` starts from an empty result and
  `supertypes_in_view` starts from `Arc::from([])`
  (`supertypes_in_view_cycle_initial`), converging in two passes; the
  creation itself reads the clause as written (diamond arguments
  unknown) while solving.

### Assignability and conversions

`SubtypeChecker::is_assignable` (`check_assignable`, REQ-2054) checks
subtyping first, then applies conversion rules in order. Steps 2 to 4
convert Java's primitives. A Kotlin number is a class type that none of
them applies to, so `Int` isn't assignable to `Long`. When a Kotlin
reader uses a Java primitive in a member signature, the type is
converted to the Kotlin class selected by the reader's class view,
including the modeled builtin when the view lacks the standard library
(`SPC-0530`).

| Step        | Conversion                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Diagnostic behavior                                                                                                                                               |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1           | Subtyping (`check_subtype`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | None.                                                                                                                                                             |
| 2           | Primitive widening (`byte -> short -> int -> long -> float -> double`, `char -> int`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | None.                                                                                                                                                             |
| 3 / 3b / 3c | Boxing (`int -> Integer`), boxing + widening reference conversion (`int -> Number`/`Object`/`Intersection`), boxing to `TypeParam` or `Captured`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | None.                                                                                                                                                             |
| 4 / 4a      | Unboxing (`Integer -> int`), capture unboxing (via `capture_upper_bound`), type-variable unboxing through wrapper bounds and transitive variable bounds, unboxing + primitive widening (`Integer -> long`/`float`/`double`, JLS §5.3)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Accepts regardless of source nullability; no possible-NPE warning is emitted.                                                                                     |
| 5           | Platform coercion (`Unknown(T) -> NotNull(T)`, excluding `Never`), including nested platform positions inside compound types (`Array`, `Applied`, `Function`, `Flexible`) when checking Kotlin assignability                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Kotlin emits configurable `K46001 KPlatformTypeCoercion` in inference (`walk/flow.rs`, `walk/expr.rs`, `walk/overload.rs`); Java emits none (REQ-2003, REQ-9743). |
| 6           | Raw type coercion (JLS §5.1.9): parameterized -> raw supertype (`ArrayList<String> -> List`) and raw -> parameterized in non-strict subtyping                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Java emits configurable `J09011 UncheckedAssignment` (and `J09012`–`J09021` unchecked lints) in `walk/lint.rs` (REQ-2056, REQ-8478).                              |
| 7           | SAM conversion: native `TypeKind::Function` or Kotlin applied `kotlin.FunctionN` / `SuspendFunctionN` / `KFunctionN` / `KSuspendFunctionN` (`function_value_signature`, arity validated via `checked_sub(1)`) -> `Interface`/`FunInterface` with one abstract method matching `params.len` (`functional_shape`; in Kotlin views or under `SamRule::Kotlin`, `kotlin.FunctionN` classes are compared by subtyping and never structurally SAM-converted, while Java callers SAM-convert lambdas to `kotlin.jvm.functions.FunctionN`, JLS §9.8/§9.9, excluding `Object` methods `equals(Object)`/`hashCode`/`toString`, static and private interface methods, and abstract methods overridden by a declaration in a strict subinterface, merging override-equivalent signatures, and returning unknown for cyclic superinterface hierarchies), admitted by `SamRule` (REQ-2058) | None.                                                                                                                                                             |

**Constant expression narrowing (JLS §5.2, §15.28)**: Checked in Java
assignment contexts (`walk/flow.rs::check_java_conversion`, REQ-2057,
REQ-8476) because `SubtypeChecker` sees only `Type`s and not expression
values. Both direct/negated integer literals (`narrowing_literal_fits`)
and general compile-time constant expressions of type `byte`, `short`,
`char`, or `int` evaluated via `vlie_resolve::constant::constant_value`
narrow to `byte`, `short`, or `char` (and box to `Byte`, `Short`, or
`Character`) when `Constant::fits(target)` holds; out-of-range values
report `LossyConversion` (`J08002`).

**Casting conversion (JLS §5.5, §5.1.6)**:
`vlie_inference_bodies::castability`
(`crates/infer/vlie-type-relations/src/castability/{mod,patterns,helpers}.rs`,
mirroring `javac`'s `Types.isCastable`) is the single relation returning
`Castability::{Never, Checked, Unchecked, Unknown}` for `J08007`,
`J09012`, and `J09020` (`InstanceofReifiableNotSafe`):

- A `void` (`TypeKind::Unit`) operand returns `Never` for any primitive
  or judgeable target type (a `void` invocation has no value to
  convert). Among primitive types, numeric primitives cast to one
  another (`Checked`), `boolean` casts only to `boolean` (`Checked`),
  and casting between `boolean` and a numeric primitive returns `Never`.
- Between primitive and reference types, a primitive casts to a
  reference only by boxing followed by widening (`boxed(p) <: target`),
  and a reference (including type variables, captures, and
  intersections) casts to a primitive only by unboxing a wrapper
  followed by primitive widening or when the target wrapper is a subtype
  of the reference type (`boxed(p) <: from`).
- Intersections on either side cast as each of their component types
  does (`all_of`, mirroring `javac`'s `visitCompoundType`): `Never` if
  any component fails, `Unknown` if any component is unjudgeable,
  `Unchecked` if any component is unchecked, and `Checked` otherwise.
- Callers treat `Unknown` as `Checked` so unjudgeable cases (sealed
  hierarchies without complete information, unreadable local, anonymous,
  source, or bytecode origins, `Error`, `InferVar`, function types)
  never false-positive.
- Subclass-related class types meet at the superclass and return `Never`
  when any argument pair (including enclosing types' arguments) is
  disjoint (`disjoint_params`); an allowed cast returns `Unchecked` when
  `give_warning`/`as_sub` finds the target's arguments not contained in
  what the operand implies, or when casting to a type variable.
- Two unrelated classes return `Never`; a `final` class, record, or enum
  (including local declarations) casts to an interface only if it
  implements it with non-disjoint arguments (`sideCastFinal`); non-final
  classes and anonymous classes (which `javac` does not mark `FINAL` for
  interface sidecasts) meet at common superinterfaces via
  `super_closure`.
- `is_unconditional_pattern_match` expands readable compound types
  (`TypeParam`, `Captured`, `Intersection`, `Flexible`) through the
  shared `vlie_type_hierarchy::expand_java_upper_bounds` helper.
- Subtyping inside `castability` treats every type variable in either
  type as a distinct unknown type of its own, rewrites captures in
  type-argument positions to their underlying wildcards (`as_wildcard` /
  `rewrite_captures`, `javac`'s `Types.rewriteQuantifiers`), strips
  nullness inside capture bounds for both casts and reference `==`
  (`J08005`, `REQ-4505`), and bounds recursion over F-bounded type
  variables at `MAX_DEPTH = 8`.

### Least upper bound

`SubtypeChecker` exposes two LUB entry points in
`crates/infer/vlie-type-relations/src/subtype_checker/lub.rs` (with
memoization and recursion bounding keeping probe-set latency regression
below 10%):

- **`jls_lub(&mut self, types: &[Type])`** (REQ-9737, `SPC-0570`
  REQ-5846/REQ-5847): Order-independent JLS §4.10.4 LUB for Java
  reference types.
- **Whole-set computation (`REQ-5846`)**: `jls_lub` operates on the
  entire operand set at once rather than folding pairwise because an
  intermediate pairwise LUB can widen a type argument to `?` or lose a
  containing argument that a later operand preserves, making the result
  order-dependent.
- **Closure and intersection**: Filters transparent operands (`Error`,
  `Never`, `InferVar`), handles shared type-variable chains and
  captures, builds breadth-first supertype closures (expanding
  `Intersection` components), computes the minimal shared erased
  supertypes, merges each parameterization via
  `merge_parameterizations`, and returns either a single type or a
  deterministically sorted `TypeKind::Intersection` (class before
  interfaces, sorted by FQN). Nullable bottom operands (`Nothing?` /
  `null`) mark the result `Nullable` except when the LUB remains an
  untyped `IntegerLiteral`, so the constraint solver can approximate the
  literal against upper bounds before applying lower-bound nullability.
  A Kotlin type argument `Nothing?` does the same for its position:
  `Pair<Int, Int>` and `Pair<Int, Nothing?>` give `Pair<Int, Int?>`.
  Class kinds come from the active `ClassViewKey` via
  `vlie_def::type_decl_in`.
- **A common supertype among the operands**: An operand that every other
  one is a subtype of is the LUB (`supertype_of_all`). The check is
  `strict` with all type variables treated as distinct rigid variables
  (`all_type_params_rigid` and `distinct_rigid`), because unchecked
  conversion is no part of subtyping (JLS §4.10.2) and an unrelated type
  is not a subtype of an arbitrary type variable: a raw `List` and a
  `List<String>` give raw `List` in either order, and among mutual
  subtypes (such as `String?` and `String!`) the widest nullability wins
  deterministically. Top classes (`java.lang.Object`, `kotlin.Any`) are
  excluded from the minimal shared ancestor set whenever a more specific
  shared ancestor exists.
- **`merge_parameterizations` raw/enclosing rule**: Any raw
  parameterization yields a raw result, and enclosing `outer`
  parameterizations merge recursively. A Java operand that is raw, or
  extends a raw class, contributes its erased supertypes.
- **`merge_type_arguments` (`lcta`) precedence (`REQ-5847`)**: Matches
  `javac`'s `Types.merge`: filters transparent invariant arguments
  (`Error`, `Never`, `InferVar`). When merging distinct Java captures,
  each contributes its lower-bounded wildcard or upper-bounded wildcard,
  preserving a common lower bound. In Java, `? extends Object` at any
  depth of an argument is read as the `?` it is equivalent to
  (`with_unbounded_wildcards`, JLS §4.5.1), so `List<?>` and
  `List<? extends Object>` are one argument. The merge returns an
  argument containing all others per JLS §4.5.1 under `strict`,
  `all_type_params_rigid`, and `distinct_rigid` (subsuming full
  agreement and preferring widest nullability with deterministic type-ID
  ordering on ties), otherwise forms `? extends jls_lub(upper_bounds)`
  preserving intersection bounds (so
  `pick(List.of("a"), List.of(1)).get(0)` assigns to `Serializable` and
  `Comparable<?>`), and falls back to `?` only when an argument is `?`
  or `? super ...` without containing the rest, the recursive LUB is
  `Object`/`Error`, the parameterization set is already on
  `lub_in_progress` (breaking F-bound cycles like `Comparable<...>` as
  `javac` does), or `MAX_MERGE_DEPTH = 8` is hit (bounding non-repeating
  growing hierarchies where `javac` overflows).
- **`lub_memo` keying invariant**: Top-level results are keyed on the
  deduplicated, non-transparent operand set sorted by interned `Type`
  ID, and `lub_memo` is bypassed whenever `lub_in_progress` or `visited`
  is non-empty.
- **`common_supertype(&mut self, a: Type, b: Type)`**: Pairwise LUB used
  by Kotlin and 2-argument callers, handling identity,
  `Error`/`InferVar` absorption (REQ-7902), bottom (`Never` /
  `kotlin.Nothing`) absorption preserving nullable bottom (`Nothing?` /
  `null`) as `Nullable` on the result (materializing an untyped
  `IntegerLiteral` to its default `Int`/`UInt` before marking it
  nullable), integer-constant joins
  (`subtype_checker/integer_literal.rs`, absorbing an untyped constant
  only into an integer type that holds it), and routing nominal,
  intersection, type-variable, capture, and reference-array pairs
  through the order-independent `compute_jls_lub` so shared ancestor
  selection, intersection formation, and type-argument merging are
  commutative regardless of operand order. Non-nominal fallback pairs
  (primitives, function types, primitive arrays, `Unit`, mixed pairs)
  use `compute_fallback_supertype`, which applies Java primitive
  widening (`common_primitive_widening`) only outside Kotlin views,
  joins resolved Kotlin function types with equal suspend flag and
  parameters covariantly on their return type, and falls back to the
  reading language's top class: `java.lang.Object` for Java and
  `kotlin.Any` for Kotlin (REQ-8376), propagating `Nullable` from
  nullable operands and from Kotlin operands that hold null
  (`kotlin_view::holds_null`, such as unbounded type variables). Shared
  type-variable chains and `class_bound_of` propagate `Nullable` from
  nullable type-variable operands. In `walk/flow.rs`, `lub_infer`
  delegates resolved branch pairs directly to `common_supertype`,
  reserving `Error` for Kotlin function branches that carry unresolved
  lambda types.
- **Declared variance in merging**: For a Kotlin class,
  `merge_type_arguments` reads a bare argument with the variance its
  parameter declares, so `List<Int>` and `List<String>` merge to a
  `List` of the elements' common supertype, while a `MutableList`'s
  argument becomes an `out` projection. A Kotlin built-in whose JVM
  class is serializable has `java.io.Serializable` among its supertypes
  on the JVM.
- For reference arrays, both pairwise and n-ary joins produce an array
  of the JLS least upper bound of all component types. This preserves
  array indexing and `length` even when sibling component classes have
  multiple common supertypes. Arrays of primitive components do not
  participate in this covariant merge.

### Capture of multi-bounded type parameters

Wildcard capture uses `capture_java_type`, `star_capture_bound_in_mode`,
and `meet_wildcard_bounds` in `vlie-inference-context`, receiver capture
in `vlie-inference-member-attribution`, and `upward_projection` in
`vlie-inference-type-lookup`:

- `star_capture_bound_in_mode` resolves every declared upper bound of a
  type parameter, substituting the receiver's arguments, including a
  capture of another type parameter named directly as a bound
  (REQ-2062).
- Multiple resolved bounds produce `TypeKind::Intersection` (preserving
  all-nullable intersection nullability in `CaptureMode::Kotlin`); a
  single bound retains its own type rather than a one-element
  `Intersection` (avoiding printing and equality churn); an absent bound
  yields `java.lang.Object` under `CaptureMode::Java` (or for a
  Java-declared owner) and nullable `kotlin.Any?` under
  `CaptureMode::Kotlin` for a Kotlin-declared owner (REQ-2060,
  REQ-2061).
- `capture_java_type` mints `TypeKind::Captured` per `CaptureSite`,
  meeting `? extends B` with declared bounds via `meet_wildcard_bounds`.
  It reads every declared bound with `Type::capture_self_placeholder`
  for each wildcard argument, which `Type::capture_group` resolves to
  the captures, for F-bounded and mutually bounded parameters too.
- Ordinary member lookup on an intersection receiver searches each
  component in declaration order (REQ-2065). Java method calls combine
  candidates from all components, retaining distinct declarations with
  equal parameter erasures for most-specific selection.
- For `T::m` inside a method declaring `<T extends A & B>`, inference
  resolves the symbolic `T` and searches every declared bound with its
  type arguments (REQ-2063). The unbound instance receiver remains `T`.
  A value of type `T`, a captured result, and its projected intersection
  supply the receiver directly for a bound reference (SPC-0550).
- `upward_projection` projects captures out for Java `var` declarations
  (JLS §4.10.5, §14.4.1).

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
