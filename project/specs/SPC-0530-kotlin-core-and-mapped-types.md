---
id: SPC-0530
artifact: spec
status: live
revised: 2026-12-19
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
  ]
---

# Kotlin core types and JVM mapped types

## Status

| Field                     | Value                                                                                                                                                                                                                                                                             |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State                     | Partially implemented                                                                                                                                                                                                                                                             |
| Owning crates and modules | `vlie-stubs` (`kotlin_builtins.rs`), `vlie-def` (`decl_provider.rs`: `KotlinBuiltinDecl`, `kotlin_builtin_type_id`, `jvm_mapped_name`, `kotlin_mapped_name`, `same_mapped_type`; `jvm_projection.rs`), `vlie-infer` (`kotlin_view.rs`, `subtype_checker/mod.rs`, `infer/java.rs`) |
| Parent specification      | `SPC-0500` (type representation)                                                                                                                                                                                                                                                  |
| Related specifications    | `SPC-0510` (subtype checker and assignability), `SPC-0520` (type printer), `SPC-0570` (constraint inference engine), `SPC-0730` (bytecode stubs and Kotlin metadata)                                                                                                              |

Classpath `.kotlin_builtins` class decoding (FQN, kind, visibility, modality, type-parameter names, parameterized supertypes, functions, and properties), the classpath-less `KotlinBuiltinDecl` fallback, `jvm_mapped_name` / `same_mapped_type` for 16 core and collection rows, and `kotlin_view::kotlin_class_of_primitive` are implemented.

## Scope

This specification defines how Kotlin's core types (`kotlin.Any`, `kotlin.String`, `kotlin.Int`, `kotlin.collections.List`, and siblings) resolve from `kotlin-stdlib` `.kotlin_builtins` resources or the classpath-less fallback, how Kotlin core types correspond to JVM mapped types across language boundaries, and how Kotlin reads JVM primitive receivers.

It is a child of `SPC-0500`. General Kotlin-to-Java source projection (`vlie_def::jvm_projection`) is covered in `SPC-0500`, and read-only vs. mutable collection mutability diagnostics are out of scope here.

## Boundary

- **`vlie-stubs::kotlin_builtins`**: Decodes `ProtoBuf.PackageFragment` resources (`kotlin/*.kotlin_builtins` inside `kotlin-stdlib.jar`) into `ClassStub` values with `nullability_default: Nullability::NonNull`.
- **`vlie-def::decl_provider`**: Owns `kotlin_builtin_type_id`, `is_kotlin_builtin`, `KotlinBuiltinDecl` (classpath-less fallback), `jvm_mapped_name`, `kotlin_mapped_name`, and `same_mapped_type`.
- **`vlie-def::jvm_projection`** and **`vlie-infer::java_view`**: Consume `jvm_mapped_name` when projecting Kotlin declarations and inferred types to Java callers.
- **`vlie-infer::subtype_checker`** and **`vlie-infer::infer::java::reduce_with`**: Consume `same_mapped_type` for nominal identity and generic constraint decomposition.
- **`vlie-infer::kotlin_view`**: Maps JVM `TypeKind::Primitive` receivers to their `kotlin.*` built-in classes when Kotlin code invokes members on Java primitives.

## Behaviour

`jvm_mapped_name(fqn, platform)` and `same_mapped_type(db, platform, a, b)` use JVM aliases only for JVM and Android. A Common, JS or Native view keeps Kotlin identities distinct from Java names.

### Resolution of core types

- `kotlin_builtin_type_id(db, name)` (`crates/vlie-def/src/decl_provider.rs`) checks `is_kotlin_builtin(name)`, then searches the classpath in package order `["kotlin", "kotlin.collections"]` via `classpath_type_id` so real `.kotlin_builtins` declarations from `kotlin-stdlib` win whenever present (REQ-2154).
- Core type members are decoded from `kotlin-stdlib`'s `.kotlin_builtins` rather than hand-written in `KotlinBuiltinDecl`, because `kotlin.collections` alone declares hundreds of generic members that would drift across stdlib releases.
- The classpath-first lookup lives inside `kotlin_builtin_type_id` rather than only at name-resolution call sites, because literal typing mints string and numeric literal types directly through `kotlin_builtin_type_id`; bypassing it leaves member accesses on literals (such as `"abc".length`) unresolved.
- When `kotlin-stdlib` is absent from the classpath (or for names outside `["kotlin", "kotlin.collections"]`, such as `Sequence`), `kotlin_builtin_type_id` mints a stable `TypeId` with `(DeclOrigin::Error, kotlin.<name>)` backed by `KotlinBuiltinDecl` (REQ-2150, REQ-9108).
- `KotlinBuiltinDecl` models 27 core names (`Any`, `Unit`, `Nothing`, `Number`, `Int`, `Long`, `Short`, `Byte`, `Double`, `Float`, `Char`, `Boolean`, `CharSequence`, `Comparable`, `String`, `Iterable`, `MutableIterable`, `Collection`, `MutableCollection`, `List`, `MutableList`, `Set`, `MutableSet`, `Sequence`, `Array`, `Map`, `MutableMap`) under package `"kotlin"` with their `DeclKind`, shallow supertype chain, exact type-parameter arity (with `Variance::Invariant`), and an empty `members` list.

### Decoding `.kotlin_builtins`

`parse_builtins_classes` (`crates/vlie-stubs/src/kotlin_builtins.rs`) strips the big-endian `BinaryVersion` header and decodes `ProtoBuf.PackageFragment` fields `1` (`strings`), `2` (`qualifiedNames`), and `4` (`class_`). Malformed input degrades to an empty vector without panicking.

For each `ProtoBuf.Class`, the decoder extracts:

- FQN (via `QualifiedNameTable`), kind, visibility, and modality from `flags` (field 1).
- Type-parameter IDs and names (`type_parameter`, field 5), retaining declaration order for positional substitution.
- The class's `type_table` (field 30) and parameterized supertypes from `supertype_id` (field 2, packed or repeated varint) and inline `supertype` (field 6), stored in `ClassStub::interfaces` with type arguments preserved (REQ-2158).
- Member functions (`function`, field 9) with parameter types and return type, and properties (`property`, field 10) emitted as both a `Field` entry and a synthetic `get<Name>` `Method` entry.

Verified protobuf field numbers decoded against `kotlin-stdlib` (REQ-2155):

| Message           | Decoded field numbers                                                                                                                     |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `PackageFragment` | `strings = 1`, `qualifiedNames = 2`, `class_ = 4`                                                                                         |
| `Class`           | `flags = 1`, `supertype_id = 2`, `fq_name = 3`, `type_parameter = 5`, `supertype = 6`, `function = 9`, `property = 10`, `type_table = 30` |
| `TypeParameter`   | `id = 1`, `name = 2`                                                                                                                      |
| `Function`        | `name = 2`, `value_parameter = 6`, `return_type_id = 7`, `flags = 9`                                                                      |
| `Property`        | `name = 2`, `return_type_id = 9`, `flags = 11`                                                                                            |
| `ValueParameter`  | `type_id = 5`                                                                                                                             |
| `Type`            | `argument = 2`, `class_name = 6`, `type_parameter = 7`                                                                                    |
| `Argument`        | `type_id = 3`                                                                                                                             |

Every `.kotlin_builtins` `ClassStub` sets `nullability_default: Nullability::NonNull`, which `BytecodeTypeDecl` stamps on all member and record signatures read from that stub so Kotlin core members do not surface as Java platform types (REQ-2159). Only the protobuf fields listed in the table above are decoded (`ProtoBuf.Type.nullable`, `TypeParameter.variance` and upper bounds, `Argument.projection`, method-level type parameters, extension receivers, and `PackageFragment.package_` top-level members are ignored, and `parse_builtin_property` emits `MemberKind::Field` plus a synthetic `get<Name>` `Method`). Re-verify the field-number table against a real `kotlin-stdlib` JAR whenever Kotlin's metadata version changes the `.kotlin_builtins` wire format (REQ-2155).

### JVM mapped types

Kotlin core types keep distinct `TypeId`s rather than mapping to JVM `TypeId`s at resolution time, because resolution-time mapping erases the read-only/mutable distinction where it is recoverable, leaks `java.util.List` into Kotlin diagnostics and hover, and drops Kotlin-specific nullability and variance. The Kotlin-to-JVM correspondence is therefore modeled as a relation (`jvm_mapped_name` / `same_mapped_type`), not a representation identity.

`vlie_def::jvm_mapped_name` (`crates/vlie-def/src/decl_provider.rs`) canonicalizes Kotlin core and collection FQNs to their JVM counterparts, returning unmapped names unchanged (REQ-2151):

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
| `kotlin.collections.Iterable`, `kotlin.collections.MutableIterable`          | `java.lang.Iterable`              |
| `kotlin.collections.Collection`, `kotlin.collections.MutableCollection`      | `java.util.Collection`            |
| `kotlin.collections.List`, `kotlin.collections.MutableList`                  | `java.util.List`                  |
| `kotlin.collections.Set`, `kotlin.collections.MutableSet`                    | `java.util.Set`                   |
| `kotlin.collections.Map`, `kotlin.collections.MutableMap`                    | `java.util.Map`                   |
| `kotlin.collections.Map.Entry`, `kotlin.collections.MutableMap.MutableEntry` | `java.util.Map.Entry`             |
| `kotlin.collections.Iterator`, `kotlin.collections.MutableIterator`          | `java.util.Iterator`              |
| `kotlin.collections.ListIterator`, `kotlin.collections.MutableListIterator`  | `java.util.ListIterator`          |

`vlie_def::kotlin_mapped_name` provides the inverse mapping from JVM names to read-only Kotlin names, including `java.util.Map.Entry` as `kotlin.collections.Map.Entry`.

Each of the 16 rows has its own test in the `mapped_types` module of `decl_provider.rs`. It covers `jvm_mapped_name` on JVM and non-JVM targets, the read-only and mutable Kotlin names that share one JVM name, and the `kotlin_mapped_name` inverse.

`vlie_def::same_mapped_type(db, platform, a, b)` returns `true` when `a == b` or when `a` and `b` have distinct dotted FQNs that canonicalize to the same `jvm_mapped_name` (which includes read-only/mutable Kotlin collection pairs that share a JVM FQN). Only JVM and Android compilations map these names. Other targets require identical type IDs.

Current consumers:

- **`SubtypeChecker`** (`crates/vlie-infer/src/subtype_checker/mod.rs`): Uses `same_mapped_type` in `check_nominal_subtype_impl` and `raw_subtype` so `java.util.List<String>` and `kotlin.collections.List<String>` share base identity and compare type arguments positionally (REQ-2151, REQ-2153).
- **Constraint reduction** (`crates/vlie-infer/src/infer/java.rs::reduce_with`): Decomposes type arguments positionally when `lb != rb`, `la.len == ra.len`, and `same_mapped_type(db, lb, rb)` holds (REQ-2153, REQ-2157).
- **`TypePrinter`** (`crates/vlie-infer/src/type_printer.rs`): Spells a mapped class in the requesting file's language, with `kotlin_mapped_name` in Kotlin style and `jvm_mapped_name` in Java style (REQ-2152).
- **Kotlin-to-Java projection** (`vlie_def::jvm_projection`, `vlie_infer::java_view`): Uses `jvm_mapped_name` alongside separate rules for primitives, boxed wrappers, `Array`, `IntArray`, `Unit`, `Nothing`, and `FunctionN`.

`parameterized_supertypes` does not synthesize mapped-type edges; it walks the stdlib's own supertype chain.

### Java primitive receivers in Kotlin

When Kotlin code invokes a member on a JVM primitive value (such as an `int` returned by a Java method), `vlie_infer::kotlin_view::kotlin_class_of_primitive` maps `TypeKind::Primitive` to `Applied(kotlin.<Name>, [], None)` via pooled `vlie_def::resolve_type_id(db, "kotlin", name)` so calls like `counter.count.plus(1)` resolve against `kotlin.Int` (returning `None` when `kotlin-stdlib` is absent from the classpath). Java's primitive-member diagnostic (`J08003`) runs on Java files only.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading type-mismatch diagnostics while preserving downstream inference progress. Recursive type traversal and constraint solving enforce bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
