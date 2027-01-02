---
id: SPC-0530
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-2150,
    REQ-2151,
    REQ-2153,
    REQ-2154,
    REQ-2155,
    REQ-2156,
    REQ-2157,
    REQ-2158,
    REQ-2159,
    REQ-9108,
    REQ-6910,
  ]
---

# Kotlin core types and JVM mapped types

## Status

| Field                     | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State                     | Partially implemented                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Owning crates and modules | `vlie-core` (`java_nullability.rs`), `vlie-salsa` (`kotlinc_options.rs`), `vlie-metadata-kotlin` (`kotlin_builtins.rs`), `vlie-class-file` (`nullability.rs`), `vlie-declaration-index` (`decl_provider/kotlin_builtins.rs`: `kotlin_builtin_type_id`; `decl_provider.rs`: `java_member_nullability_info`), `vlie-declarations-kotlin` (`jvm_projection.rs`), `vlie-declaration-types` (`mapped_types.rs`: `jvm_mapped_name`, `same_mapped_type`), `vlie-metadata-kotlin` (`kotlin_names.rs`: `kotlin_mapped_name`, `kotlin_inherited_name`), `vlie-declaration-resolution` (`hierarchy.rs`: `kotlin_side`), `vlie-type-views` (`kotlin_view.rs`), `vlie-type-nullability-java`, `vlie-type-relations` (`subtype_checker/mod.rs`), `vlie-inference-constraints` (`constraints/mod.rs`) |
| Parent specification      | `SPC-0500` (type representation)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Related specifications    | `SPC-0510` (subtype checker and assignability), `SPC-0520` (type printer), `SPC-0570` (constraint inference engine), `SPC-0730` (bytecode stubs and Kotlin metadata)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |

Classpath `.kotlin_builtins` decoding, the synthesized function classes,
the classpath-less `KotlinBuiltinDecl` fallback, the `jvm_mapped_name`
and `same_mapped_type` relations, and the Kotlin reading of a Java type
are implemented.

## Scope

This specification defines how Kotlin's core types (`kotlin.Any`,
`kotlin.String`, `kotlin.Int`, `kotlin.collections.List`, and siblings)
resolve from `kotlin-stdlib` `.kotlin_builtins` resources or the
classpath-less fallback, how Kotlin core types correspond to JVM mapped
types across language boundaries, and how Kotlin reads a Java
declaration's types.

It is a child of `SPC-0500`. General Kotlin-to-Java source projection
(`vlie_declarations_kotlin::jvm_projection`) is covered in `SPC-0500`.

## Boundary

- **`vlie-metadata-kotlin::kotlin_builtins`**: Decodes
  `ProtoBuf.PackageFragment` resources (`kotlin/*.kotlin_builtins`
  inside `kotlin-stdlib.jar`) into `ClassStub` values with
  `nullability_default: Nullability::NonNull`, and synthesizes the
  function classes no resource declares.
- **`vlie-declaration-index::decl_provider`**: Owns
  `kotlin_builtin_type_id` and the private classpath-less
  `KotlinBuiltinDecl` implementation.
- **`vlie-declaration-types::mapped_types`**: Owns `jvm_mapped_name`,
  and `same_mapped_type`.
- **`vlie-metadata-kotlin`**: Owns `kotlin_mapped_name` and
  `kotlin_inherited_name`.
- **`vlie-declarations-kotlin::jvm_projection`** and
  **`vlie-type-views::java_view`**: Consume `jvm_mapped_name` when
  projecting Kotlin declarations and inferred types to Java callers.
- **`vlie-type-relations::subtype_checker`** and
  **`vlie-inference-constraints::constraints::reduce_structural`**:
  Consume `same_mapped_type` for nominal identity and generic constraint
  decomposition.
- **`vlie-type-views::kotlin_view`**: Builds each language's value types
  and reads a Java type as the Kotlin type it stands for.

## Behaviour

`jvm_mapped_name(fqn, platform)` and
`same_mapped_type(db, platform, a, b)` use JVM aliases only for JVM and
Android. A Common, JS or Native view keeps Kotlin identities distinct
from Java names.

### Resolution of core types

- `kotlin_builtin_type_id(db, name)`
  (`crates/frontend/vlie-declaration-index/src/decl_provider/kotlin_builtins.rs`)
  finds the builtin's package among `kotlin`, `kotlin.collections` and
  `kotlin.sequences` and searches the classpath there, so
  `kotlin-stdlib`'s own declaration wins whenever present (REQ-2154).
  `kotlin_builtin_type_id_from` and `kotlin_builtin_type_id_in_view`
  look first at the workspace declarations a file or a class view sees,
  because the sources of the standard library declare the builtins
  themselves.
- Core type members are decoded from `kotlin-stdlib`'s
  `.kotlin_builtins` rather than hand-written in `KotlinBuiltinDecl`,
  because `kotlin.collections` alone declares hundreds of generic
  members that would drift across stdlib releases.
- `kotlin_builtin_type_id`, `kotlin_builtin_type_id_from` and
  `kotlin_builtin_type_id_in_view` share the declared-first,
  modeled-otherwise lookup order. Kotlin string and numeric literal
  typing uses `kotlin_builtin_type_id_in_view` with the body's
  `ClassViewKey`, so literals and Java primitive conversions use the
  same builtin class identity as the reader's declarations.
- When no library declares the builtin, the lookup mints a stable
  `TypeId` with `DeclOrigin::Error` and the builtin's own name,
  `kotlin.collections.List` for `List`, backed by `KotlinBuiltinDecl`
  (REQ-2150, REQ-9108). `KotlinBuiltinDecl` carries the reading
  compilation (`with_compilation`) so its supertypes resolve in that
  compilation's class view. Across compilations with differing standard
  library visibility (such as a common source set without
  `.kotlin_builtins` read from a refining JVM, JS, or Wasm view),
  `vlie_declaration_index::canonical_in_view` and
  `vlie_type_views::platform_reading::canonicalize_type_in_view` map
  Kotlin builtin identities to the identity the consuming compilation
  sees (`SPC-0720`); for nested builtin members such as `Int.Companion`
  and `Map.Entry`, the mapping applies when the reading compilation
  declares that nested member, while a reader without a standard library
  keeps the incoming identity.
- `KotlinBuiltinDecl` models each builtin's package, `DeclKind`,
  open/abstract modality (`open` on `Any` and `Throwable`, `abstract` on
  `Number` and `Enum`), supertypes with their type arguments, and type
  parameters with their variance and declared bounds. `Enum<E>` models
  its recursive bound `E : Enum<E>`. Each unsigned array implements
  `Collection` of its corresponding unsigned element type. `kotlin.Any`
  also declares its three universal methods (`equals`, `hashCode`,
  `toString`); other stand-ins declare no members:
  - `kotlin`: `Any`, `Unit`, `Nothing`, `Number`, the signed and
    unsigned integers, `Float`, `Double`, `Char`, `Boolean`,
    `CharSequence`, `Comparable`, `String`, `Enum`, `Throwable`,
    `Annotation`, `Function`, `Array`, and the array class of each
    primitive and unsigned type.
  - `kotlin.collections`: the read-only and mutable `Iterable`,
    `Collection`, `List`, `Set`, `Map`, `Iterator` and `ListIterator`.
    `kotlin.sequences`: `Sequence`.
  - `kotlin.Function0` to `Function22` and
    `kotlin.coroutines.SuspendFunction0` to `SuspendFunction22`. A
    completion doesn't offer these.

Kotlin numeric value types are nominal classes. Each of `Byte`, `Short`,
`Int`, `Long`, `Float`, and `Double` has `Comparable` of itself as a
supertype, including in the classpath-less fallback.
`vlie-type-views::kotlin_view::value_type` constructs these Kotlin class
types in the Kotlin view and JVM primitives in the Java view. Likewise,
`vlie-type-views::kotlin_view::is_unit` treats both JVM `void`
(`TypeKind::Unit`) and non-null `kotlin.Unit` as unit in the Kotlin
view, while in the Java view only JVM `void` counts as unit so
`kotlin.Unit` stays a regular reference class (such as the return type
argument of `kotlin.jvm.functions.Function1<T, Unit>`). When Kotlin
reads a Java primitive, the conversion uses the reader's `ClassViewKey`
through `kotlin_builtin_type_id_in_view`, selecting the visible
declaration of the corresponding Kotlin class. If the view has no
declaration, the conversion uses the modeled builtin identity, so the
primitive has the same type as references to that builtin in the Kotlin
file. The reverse primitive classification uses the class's qualified
Kotlin name, including for the modeled builtin.

### Decoding `.kotlin_builtins`

`parse_builtins_classes`
(`crates/frontend/vlie-metadata-kotlin/src/kotlin_builtins.rs`) strips
the big-endian `BinaryVersion` header and decodes a
`ProtoBuf.PackageFragment`. A metadata `.klib`'s `.knm` files hold the
same messages without the header. Malformed input degrades to an empty
vector without panicking, and a class that doesn't decode is left out
alone.

| `PackageFragment` field | Content                                                                     |
| ----------------------- | --------------------------------------------------------------------------- |
| `1`                     | `strings`                                                                   |
| `2`                     | `qualifiedNames`                                                            |
| `3`                     | `package_`, whose functions, properties and aliases make a file facade stub |
| `4`                     | `class_`, repeated                                                          |

The messages inside are those of `@kotlin.Metadata`, and one reader
decodes both (`kotlin_proto`, `SPC-0730`; REQ-2155). Each class becomes
a `ClassStub` with:

- Its FQN, kind, visibility and modality.
- Its type parameters with their variance and bounds, in declaration
  order for positional substitution, and its parameterized supertypes in
  `ClassStub::interfaces` (REQ-2158).
- Its constructors, functions and properties. A property adds a
  `Property` member and the getter, and for a `var` the setter, a Java
  caller names. A Kotlin `object` (including `kotlin.Unit`) also adds a
  JVM `public static final INSTANCE` field of the object's own type
  (modeled on both `.kotlin_builtins` stubs and stdlib-less
  `KotlinBuiltinDecl` for `kotlin.Unit`), which Java callers resolve and
  Kotlin member lookup hides (`hide_kotlin_fields`).
- The decoded metadata in `ClassStub::kotlin_info`, which Kotlin callers
  read types and nullability from.

Every such stub sets `nullability_default: Nullability::NonNull`, which
`BytecodeTypeDecl` stamps on the signatures it reads from the stub, so
Kotlin core members don't surface as Java platform types (REQ-2159).

### Function classes

kotlinc synthesizes the classes of function types rather than reading
them, and so does `synthetic_function_classes`, for arities 0 to 32:

| Class                                | Supertypes                                                                           |
| ------------------------------------ | ------------------------------------------------------------------------------------ |
| `kotlin.FunctionN`                   | `kotlin.Function<R>`                                                                 |
| `kotlin.coroutines.SuspendFunctionN` | `kotlin.Function<R>`                                                                 |
| `kotlin.reflect.KFunctionN`          | `kotlin.reflect.KFunction<R>` and `kotlin.FunctionN<P1, …, PN, R>`                   |
| `kotlin.reflect.KSuspendFunctionN`   | `kotlin.reflect.KFunction<R>` and `kotlin.coroutines.SuspendFunctionN<P1, …, PN, R>` |

All four families have contravariant parameters `P1, …, PN` and a
covariant result `R`. The ordinary and suspend function classes declare
abstract `operator fun invoke`. The suspend class marks it as `suspend`.
The two reflection families inherit `invoke` from the function interface
of the same arity. Kotlin source resolves these reflection classifiers
in imports and type positions through the classpath, and a callable
reference can have the corresponding reflection type.

A Kotlin class that lists a function type among its supertypes, directly
or through a type alias, implements that type's class. Function types
against these classes are covered in `SPC-0510`.

### JVM mapped types

Kotlin core types keep distinct `TypeId`s rather than mapping to JVM
`TypeId`s at resolution time, because resolution-time mapping erases the
read-only/mutable distinction where it is recoverable, leaks
`java.util.List` into Kotlin diagnostics and hover, and drops
Kotlin-specific nullability and variance. The Kotlin-to-JVM
correspondence is therefore modeled as a relation (`jvm_mapped_name` /
`same_mapped_type`), not a representation identity.

`vlie_declaration_types::mapped_types::jvm_mapped_name`
(`crates/frontend/vlie-declaration-types/src/mapped_types.rs`)
canonicalizes Kotlin core and collection FQNs to their JVM counterparts,
returning unmapped names unchanged (REQ-2151):

| Kotlin FQN                                                                   | JVM FQN                           |
| ---------------------------------------------------------------------------- | --------------------------------- |
| `kotlin.Any`                                                                 | `java.lang.Object`                |
| `kotlin.String`                                                              | `java.lang.String`                |
| `kotlin.CharSequence`                                                        | `java.lang.CharSequence`          |
| `kotlin.Comparable`                                                          | `java.lang.Comparable`            |
| `kotlin.Number`                                                              | `java.lang.Number`                |
| `kotlin.Throwable`                                                           | `java.lang.Throwable`             |
| `kotlin.Cloneable`                                                           | `java.lang.Cloneable`             |
| `kotlin.Annotation`                                                          | `java.lang.annotation.Annotation` |
| `kotlin.Enum`                                                                | `java.lang.Enum`                  |
| `kotlin.collections.Iterable`, `kotlin.collections.MutableIterable`          | `java.lang.Iterable`              |
| `kotlin.collections.Collection`, `kotlin.collections.MutableCollection`      | `java.util.Collection`            |
| `kotlin.collections.List`, `kotlin.collections.MutableList`                  | `java.util.List`                  |
| `kotlin.collections.Set`, `kotlin.collections.MutableSet`                    | `java.util.Set`                   |
| `kotlin.collections.Map`, `kotlin.collections.MutableMap`                    | `java.util.Map`                   |
| `kotlin.collections.Map.Entry`, `kotlin.collections.MutableMap.MutableEntry` | `java.util.Map.Entry`             |
| `kotlin.collections.Iterator`, `kotlin.collections.MutableIterator`          | `java.util.Iterator`              |
| `kotlin.collections.ListIterator`, `kotlin.collections.MutableListIterator`  | `java.util.ListIterator`          |

`vlie_metadata_kotlin::kotlin_mapped_name` gives the inverse, a
collection's read-only form, with `java.util.Map.Entry` as
`kotlin.collections.Map.Entry`.
`vlie_metadata_kotlin::kotlin_names::kotlin_inherited_name`
(`crates/frontend/vlie-metadata-kotlin/src/kotlin_names.rs`) gives a
collection's mutable form, which is the type a Java class that
implements `java.util.Collection` has the members and supertypes of.

A table test in `vlie-declaration-tests`
(`declaration_types_api/mapped_types.rs`) holds each of the 17 rows. It
covers `jvm_mapped_name` on JVM and non-JVM targets, the read-only and
mutable Kotlin names that share one JVM name, and the
`kotlin_mapped_name` inverse. Every pair of names from two rows is
checked to be two types.

`vlie_declaration_types::mapped_types::same_mapped_type(db, platform, a, b)`
returns `true` when `a == b` or when one is a Kotlin name for the JVM
class the other is:

- a row of the table above, so a `java.util.List` is both a `List` and a
  `MutableList`,
- `kotlin.Int` and `java.lang.Integer`, and the other primitives'
  wrappers,
- `kotlin.FunctionN` and `kotlin.jvm.functions.FunctionN`.

Two Kotlin names are never one type, so a `List` is no `MutableList`
although both denote `java.util.List`. Only JVM and Android compilations
map these names. Other targets require identical type IDs.

Current consumers:

- **`SubtypeChecker`**
  (`crates/infer/vlie-type-relations/src/subtype_checker/mod.rs`): Uses
  `same_mapped_type` in `check_nominal_subtype_impl` and `raw_subtype`
  so `java.util.List<String>` and `kotlin.collections.List<String>`
  share base identity and compare type arguments positionally (REQ-2151,
  REQ-2153).
- **Constraint reduction**
  (`crates/infer/vlie-inference-constraints/src/constraints/mod.rs::reduce_structural`):
  Decomposes type arguments positionally when `lb != rb`,
  `la.len == ra.len`, and `same_mapped_type(db, lb, rb)` holds
  (REQ-2153, REQ-2157).
- **`TypePrinter`**
  (`crates/infer/vlie-type-display/src/type_printer.rs`): Spells a
  mapped class in the requesting file's language, with
  `kotlin_mapped_name` in Kotlin style and `jvm_mapped_name` in Java
  style (REQ-2152).
- **Kotlin-to-Java projection**
  (`vlie_declarations_kotlin::jvm_projection`,
  `vlie_type_views::java_view`): Uses `jvm_mapped_name` alongside
  separate rules for primitives, boxed wrappers, `Array`, `IntArray`,
  `Unit`, `Nothing`, and `FunctionN`.

A Java class that Kotlin reads has its mapped Kotlin class as a
supertype as well
(`vlie_declaration_resolution::hierarchy::kotlin_side`), with the same
type arguments. A collection's is the mutable form, and a nested class
has a nested one: `java.util.Map.Entry` is `MutableMap.MutableEntry`.
`java.lang.Object` has none, since every type is an `Any`.
`parameterized_supertypes` follows it, so a Java class that implements
`java.util.List<String>` is a `MutableList<String>`, a `List<String>`
and a `Collection<String>`. The member lookup of name resolution follows
it too, so a source subclass reads the mapped class's members by their
bare names: `message` in a subclass of `RuntimeException`, directly or
through Kotlin classes, `size` in a subclass of `ArrayList` and `key` in
a subclass of `AbstractMap.SimpleEntry`. Member completion for a Kotlin
reader offers them (`reference_types::member_supertypes`); a Java reader
has no mapped class.

### Java members of mapped types

A mapped Kotlin type shows Kotlin some members of its Java class that it
doesn't declare itself. The function
`vlie_declaration_types::mapped_types::shown_java_members` lists them
(REQ-6910):

| Kotlin type                            | Java members                                                                                                                                  |
| -------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `kotlin.CharSequence`                  | `chars`, `codePoints`                                                                                                                         |
| `kotlin.Throwable`                     | `addSuppressed`, `fillInStackTrace`, `getLocalizedMessage`, `getStackTrace`, `getSuppressed`, `initCause`, `printStackTrace`, `setStackTrace` |
| `kotlin.collections.Iterable`          | `forEach`, `spliterator`                                                                                                                      |
| `kotlin.collections.Iterator`          | `forEachRemaining`                                                                                                                            |
| `kotlin.collections.Collection`        | `parallelStream`, `spliterator`, `stream`                                                                                                     |
| `kotlin.collections.MutableCollection` | `removeIf`                                                                                                                                    |
| `kotlin.collections.MutableList`       | `addFirst`, `addLast`, `removeFirst`, `removeLast`, `replaceAll`                                                                              |
| `kotlin.collections.Map`               | `forEach`, `getOrDefault`                                                                                                                     |
| `kotlin.collections.MutableMap`        | `compute`, `computeIfAbsent`, `computeIfPresent`, `merge`, `putIfAbsent`, `remove`, `replace`, `replaceAll`                                   |

A subtype inherits them. Any other member of the Java class is hidden,
so `"a".getBytes()` is unresolved, and a read-only collection shows no
member that writes. `walk/mapped_members.rs` asks for them after the
type's own members and after the extensions whose shape the call has, so
`map.forEach { (k, v) -> }` calls the standard library's extension and
`map.forEach { k, v -> }` calls `java.util.Map.forEach`. The extension
call shape accounts for omitted default arguments in Kotlin extensions
(SPC-0550). A getter among the Java members reads as a property,
`error.localizedMessage`.

Kotlin override and direct-supertype scopes also project eligible
non-static public and protected methods declared by the mapped Java
class. They keep their Java declaration identities and ancestor
relations, so `Collection`'s `spliterator` overrides `Iterable`'s
declaration. Following kotlinc's `JvmMappedScope`, the projection
excludes dropped JVM signatures, signatures Kotlin already declares or
renames, and signatures with incompatible collection mutability.
Non-mutating additions enter the read-only scope and the mutable scope
inherits them. Ordinary Kotlin calls continue to use their own member
visibility policy, including the deprecated `sort` extension. Predefined
JVM nullability enhancement retains the `V & Any` requirement in mapped
`Map.computeIfPresent` and `Map.merge` override signatures, including
occurrences in a `BiFunction` argument.

A Kotlin source declaration that names `java.lang.Object`, including a
value inferred from its constructor, retains that classifier when read
from Kotlin. Such values expose its Java instance methods, including
`wait` and `notifyAll`. A JVM signature that names `java.lang.Object`
projects to `kotlin.Any` when read from Kotlin.

A Java record's component accessor and a Java annotation's element
method are read-only Kotlin properties with the accessor's own name. The
ordinary field or extension lookup rules apply to the property. An
accessible record accessor takes precedence over its private backing
field. Source and class-file declarations use the same lookup.
Annotation values are non-null, and a class-valued annotation element is
read as `KClass` (including elements of class-valued arrays).

A concrete Java implementation of a mapped property accessor remains a
value-read candidate even when its override replaces the mapped
ancestor's method in member lookup.
`java_property::is_direct_read_accessor` checks the declaring Java class
and its supertype closure for a mapped class that declares a
zero-argument instance method of that name and whose Kotlin counterpart
declares the property. A method named like a property with a different
JVM getter name does not qualify as its accessor (REQ-9716).

Java member signature enhancement takes nullability from overridden
Kotlin declarations, including the mapped Kotlin supertypes found via
`kotlin_side`. The override table identifies matching inherited member
signatures with the type arguments the overriding owner supplies to each
supertype. Enhancement expands aliases and reads a vararg element as an
element of its non-null array. A fixed-array Java override inherits the
element qualifier through both flexible reference-array projections and
applies a rigid outer nullability qualifier to both bounds. Explicit
source and class-file array qualifiers use the same enhancement, so a
strictly nullable array has two nullable bounds and a strictly non-null
array has two non-null bounds. Warning mode retains the platform
interval as the inference type and applies the qualifier to the warning
interval. A plain type-variable occurrence in an ordinary Kotlin
declaration supplies no rigid non-null qualifier to an unannotated Java
override, even when the Kotlin variable has a non-null bound. An
explicit nullable occurrence or a definitely non-null intersection
supplies its qualifier. The mapped Kotlin declarations and predefined
JDK signatures model the Java API directly; their plain type variables
keep the nullability of their replacements, so `ArrayList<String>.add`
rejects null while `ArrayList<String?>.add` accepts it. A Java subclass
that specializes a supertype with an unannotated Java reference type
retains that platform argument. Explicit Java non-null qualifiers use
`T & Any`.

Enhancement merges inherited qualifiers at each signature position
before applying them. A non-null qualifier prevails over a nullable one
at the covariant return root. Conflicting rigid qualifiers on parameters
or nested arguments leave that position flexible. Existing explicit
nullability and warning-mode enhancements retain precedence. Both
candidate and return-only member reads use signature enhancement.

`member_parameters::java_enhancements` supplies predefined JDK
qualifiers to source and class-file declarations, including the
additional mapped collection methods and their functional interface
signatures, such as `Map.computeIfAbsent`, `computeIfPresent`,
`compute`, `merge`, `replaceAll`, and `removeIf`. Overrides inherit
their qualifiers through the owning class's substitution of the
predefined signature. The return of `computeIfAbsent` takes the map
value argument's nullability. Qualifiers apply to nested SAM arguments
as well as outer parameter and return types. Ordinary unannotated Java
occurrences retain platform nullability (SPC-0510).

`String`, `Number`, `Enum`, `Throwable`, the primitives' classes and the
array classes are subtypes of `java.io.Serializable` to Kotlin, and an
array is a `java.lang.Cloneable` and a `kotlin.Cloneable`
(`vlie_inference_bodies::undeclared_jvm_interfaces`), although no
declaration of theirs says so. Both rules hold for JVM and Android
compilations.

### Java types in Kotlin

Only Java has `int`, `void` and array types.
`kotlin_view::java_type_for_kotlin` reads such a type as the Kotlin
class that stands for it, for a value, a parameter, a receiver and a
type argument alike: `int` and `Integer` as `kotlin.Int`, `void` as
`kotlin.Unit`, `int[]` as `kotlin.IntArray`, reference `T[]` as a
flexible array type `(kotlin.Array<T!>..kotlin.Array<out T!>?)` (so
covariant Java array assignments and invariant Kotlin array parameters
both match without losing element nullability), and a mapped class of
`java.lang` as its Kotlin name. `counter.count.plus(1)` on a Java `int`
field therefore resolves against `kotlin.Int`. A mapped collection
interface keeps its Java name, since it stands for the read-only and the
mutable interface at once.

### Java nullability and mutability annotation modes

When Kotlin reads a Java source or bytecode declaration,
`vlie_salsa::java_nullability_settings_of` computes the compilation's
per-annotation report mode (`strict`, `warn`, or `ignore`) from
`-Xjsr305`, `-Xjspecify-annotations`, `-Xnullability-annotations`, and
the compilation's Kotlin language version
(`vlie-core::java_nullability`):

- Direct nullability annotations (`org.jetbrains.annotations.*`,
  `javax.annotation.{Nonnull,Nullable,CheckForNull}`, `androidx.*`,
  `android.annotation.{NonNull,Nullable}`, `org.eclipse.jdt.*`,
  `org.checkerframework.*`, `edu.umd.cs.findbugs.*`, `lombok.NonNull`,
  `io.reactivex.rxjava3.annotations.*`, `io.reactivex.annotations.*`,
  `com.android.annotations.*`) default to `strict` and accept overrides
  via `-Xnullability-annotations`. An override names one annotation or
  the package that declares it, and the annotation's own entry wins; an
  entry for an outer package has no effect.
- JSR-305 qualifiers (`@ParametersAreNonnullByDefault`,
  `@ParametersAreNullableByDefault`, custom `@TypeQualifierNickname` and
  `@TypeQualifierDefault` annotations, Spring `@NonNullApi` and
  `@NonNullFields`) default to `warn` and follow `-Xjsr305` alone. An
  `@<fqn>:` entry wins. An annotation marked `@UnderMigration` then
  takes the `under-migration:` level, else a global `strict` or
  `ignore`, else its own status, and any other the global level.
  `enable` is an old spelling of the global `strict`.
- JSpecify (`org.jspecify.annotations.*`, `org.jspecify.nullness.*`) has
  one level: `-Xjspecify-annotations`, else the
  `-Xnullability-annotations` entry of `org.jspecify.annotations`, else
  `warn` before Kotlin 2.1 and `strict` from Kotlin 2.1 onward.
- Jakarta (`jakarta.annotation.*`) defaults to `warn` before Kotlin 2.4
  and `strict` from Kotlin 2.4 onward, with overrides like a direct
  annotation's.
- `io.vertx.codegen.annotations.Nullable` defaults to `warn` before
  Kotlin 2.5 and `strict` from Kotlin 2.5 onward. A compiler before
  2.3.20 doesn't read it (`KotlincChange::VertxAnnotations`).
- `androidx.annotation.{RecentlyNullable,RecentlyNonNull}` default to
  `warn`.
- `android.annotation.{RecentlyNullable,RecentlyNonNull}`,
  `com.google.errorprone.annotations.*`,
  `org.jetbrains.annotations.NonNull` and
  `org.jspecify.nullness.NonNull` state nothing under any option,
  because kotlinc reads none of them.
- JetBrains `@Unmodifiable` and `@UnmodifiableView` default to `warn`
  before Kotlin 2.5 and `strict` from Kotlin 2.5 onward, and map a Java
  collection to its read-only Kotlin interface when in `warn` or
  `strict` mode (overridable to `ignore` or `strict` via
  `-Xnullability-annotations`).

`JavaNullabilitySettings::nullness_of` reads one annotation as non-null,
nullable or unspecified (`@NullnessUnspecified` and
`@Nonnull(when = UNKNOWN)`). An annotation that the compilation ignores
or its compiler doesn't read states nothing, so it hides neither another
annotation of the type nor the default of the scope. Java source and
class files share the rules that follow:

- **One type** (`JavaQualifier::agreed`): the annotations of the
  declaration count first, then the type-use annotations. A `strict`
  statement prevails over a `warn` one. Two statements of one strength
  that contradict each other leave the type without a statement. An
  annotation before an array type is about the element when it is a
  type-use annotation, also when it is a declaration annotation too, and
  about the array otherwise.
- **Scope defaults** (`JavaScopeDefaults`): a type without a statement
  takes the default of its position: a parameter, a method's return
  type, a field, or a type argument or array element. `@NullMarked` and
  `@NullUnmarked` cover all four, and a custom `@TypeQualifierDefault`
  covers those it names. The scopes are the module, the package and each
  enclosing class, and in Java source also the member and each parameter
  by itself. The innermost scope with a default for the position
  decides, and the defaults of one scope have to agree as the
  annotations of one type do. A compiler before 2.0.20
  (`KotlincChange::JavaScopeDefaults`) takes the last default of one
  scope and doesn't read `@NullUnmarked`.
- **Defaults that are off**: a compilation that ignores JSpecify, or
  JSR-305 with no `under-migration:` or `@<fqn>:` entry that says
  otherwise, has no scope defaults at all, of either family.
- **No default**: `jakarta.annotation.ParametersAreNonnullByDefault` and
  `org.jetbrains.annotations.ParametersAreNonnullByDefault` give none,
  because kotlinc reads neither.
- **Overrides**: a position that a `strict` statement or default leaves
  unspecified stays a platform type. Any other position without a
  nullability takes the one of the declaration it overrides. Each type
  argument and array element is a position of its own, whatever the type
  around it states.

`vlie_inference_bodies::java_nullability` applies the resulting mode to
both Java source signatures (`enhance_java_member_signature`,
`enhance_java_field_type`) and bytecode stubs
(`DeclProvider::java_member_nullability_info`): `strict` updates the
type directly, `ignore` leaves it flexible, and `warn` keeps the
flexible type for inference while attaching a `WarningEnhancement`
(`SPC-0500`) checked for `K12013`–`K12017` (`SPC-1630`). In a strict
`@NullMarked` scope an unannotated type variable is as null as its type
argument, so `identity<String>(null)` is rejected where a platform
variable would accept it. A written Java source bound that excludes null
requires `T & Any`, as do explicit `@NonNull` and non-null JSR-305
defaults. A bare `T` stays `T` when no bound is written or all written
bounds are nullable. In warning mode, an explicit non-null qualifier
applies to the warning projection alone.

`vlie_inference_bodies::java_null_marked` says whether a Java class in
source or a class file is in a `@NullMarked` scope, whatever the mode,
for the code that writes an override of its members (`SPC-0300`).

Direct `@Nonnull(when = When.UNKNOWN)` and JSpecify
`@NullnessUnspecified` keep Java parameters, fields and method results
flexible under non-null defaults in both source and bytecode. In Java
source a `@TypeQualifierNickname` carries the same nullability as its
qualifier. A `@TypeQualifierDefault` can name that nickname or the
qualifier itself. Defaults apply from the module and package through
enclosing classes to the member and then each parameter separately. An
unknown default clears the enclosing default for its declared targets
only. A qualifier on the type takes precedence over those defaults.

Java's primitive-member diagnostic (`J08003`) runs on Java files only.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
