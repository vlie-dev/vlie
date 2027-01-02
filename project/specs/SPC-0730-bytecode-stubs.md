---
id: SPC-0730
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1175,
    REQ-3100,
    REQ-3101,
    REQ-3102,
    REQ-3103,
    REQ-3104,
    REQ-3105,
    REQ-3106,
    REQ-3122,
    REQ-3123,
    REQ-8705,
    REQ-8662,
    REQ-8663,
    REQ-8664,
    REQ-8939,
    REQ-6036,
    REQ-6037,
    REQ-6040,
    REQ-6042,
    REQ-9890,
    REQ-9716,
  ]
---

# Bytecode stubs and Kotlin metadata

## Status

| Aspect                    | State           | Details                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ------------------------- | --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation            | **Implemented** | Core `.class` parsing, JVM `Signature` parsing, jimage 1.0/1.1 reading, nullability annotations, full `@kotlin.Metadata` decoding into the Kotlin model, `.kotlin_builtins`, `.kotlin_module`, metadata `.klib` and composite metadata archive reading                                                                                                                                                                                                                                                                                      |
| Owning crates and modules | **Current**     | `vlie-binary-declarations` (`class_stub.rs`, `kotlin_model.rs`), `vlie-metadata-kotlin` (`kotlin_proto.rs`, `kotlin_metadata/`, `kotlin_builtins.rs`, `kotlin_module.rs`, `kotlin_names.rs`), `vlie-class-file` (`class_parser.rs`, `signature.rs`, `nullability.rs`, `class_references.rs`), `vlie-binary-archives` (`jar.rs`, `jimage.rs`, `jdk.rs`, `klib.rs`, `kotlin_project_structure.rs`, `kotlin_stdlib.rs`, `module_descriptor/`, `automatic_module.rs`, `verified.rs`), `vlie-library-index` (`jdk_modules.rs`, `proprietary.rs`) |

## Scope

This specification defines `vlie-binary-declarations`'s representation
of a compiled class (`ClassStub` and `MemberStub`), how
`vlie-class-file::parse_class_from_bytes` extracts JVM class-file facts
and generic signatures, and how `vlie-metadata-kotlin` and
`vlie-binary-archives` decode Kotlin `@kotlin.Metadata`,
`.kotlin_builtins` resources, `.kotlin_module` files, metadata `.klib`
archives and Kotlin Multiplatform composite metadata archives at the
stub boundary, including which source sets of a composite archive a
metadata compilation sees. Archive indexing, multi-release selection,
persistent caching, prefetching, and Salsa stub queries belong to
`SPC-0740`; presenting stubs through `DeclProvider` (`BytecodeTypeDecl`)
belongs to `SPC-0720`.

## Boundary

| Input                             | Current extraction in `vlie-library-index`                                                                                                                                                                                                                                                                                                                                             |
| --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `.class` / `.sig` file            | Class header and version, `InnerClasses`, `Signature`, `Exceptions`, `PermittedSubclasses`, `Record`, `ConstantValue`, `Deprecated` / `@Deprecated`, `@PreviewFeature`, `@ValueBased`, `@Documented`, `@Target`, `@SafeVarargs`, `@Restricted`, `@RequiresIdentity`, `jdk.Profile+Annotation`, `@Supported*`, annotation enum/type/retention read notes, fields, methods, constructors |
| JAR / multi-release JAR           | Archive entries, manifest `Class-Path` and `Multi-Release` version selection, `module-info.class` / `Automatic-Module-Name`, `META-INF/services/*` (`SPC-0740`)                                                                                                                                                                                                                        |
| JDK runtime image (`lib/modules`) | Direct in-tree jimage 1.0 and 1.1 reader (`jimage.rs`) excluding `/<module>/META-INF/preview/` and preview-flagged resources (`REQ-6036, REQ-6037`), JDK `Module` descriptors (`jdk_modules.rs`), and proprietary package table (`proprietary.rs`)                                                                                                                                     |
| JDK `lib/ct.sym` and `rt.jar`     | Release-scoped `.sig` stubs for `--release` builds (zeroing host `read_notes.major`/`minor`) and JDK 8 `rt.jar`                                                                                                                                                                                                                                                                        |
| Class directory                   | Unpacked `.class` directory tree on the classpath (`SPC-0740`)                                                                                                                                                                                                                                                                                                                         |
| Kotlin `@kotlin.Metadata`         | `mv`, `k`, `d1`, `d2`, `xs`, `pn`, `xi`; the `JvmNameResolver` string table; the full class or package declaration model (`kotlin_model.rs`) decoded by `kotlin_proto.rs`; member reconciliation by JVM signature (`kotlin_metadata/`)                                                                                                                                                 |
| Kotlin `.kotlin_builtins`         | `ProtoBuf.PackageFragment` classes as metadata-typed stubs, plus synthesized ordinary, suspend, and reflective function interfaces (`kotlin_builtins.rs`, `SPC-0530`)                                                                                                                                                                                                                  |
| Kotlin `META-INF/*.kotlin_module` | `JvmModuleProtoBuf.Module` package parts: each package's single-file facades and multi-file parts with their facades (`kotlin_module.rs`)                                                                                                                                                                                                                                              |
| Kotlin metadata `.klib`           | `<component>/manifest` `unique_name` and every `linkdata/package_*/*.knm` or `linkdata/root_package/*.knm` `ProtoBuf.PackageFragment`, with the klib extensions (`klib.rs`)                                                                                                                                                                                                            |
| Composite metadata archive        | `META-INF/kotlin-project-structure-metadata.json` variants and source sets (`kotlin_project_structure.rs`), and each `<source set>/<component>/` klib component (`klib.rs`)                                                                                                                                                                                                            |

`lookup_class_stub` supplies no stub for a class file that holds another
class than its path names, as javac rejects it
(`class.file.wrong.class`). The entry's path without its extension must
be the class's binary name exactly, after the directories its kind of
archive puts before a package: none in a JAR or class directory,
`META-INF/versions/<N>/` in a multi-release JAR, `/<module>/` in a
runtime image, and `<releases>/` with an optional `<module>/` in
`ct.sym`.

Stubs carry declaration facts only (`REQ-3100`), with three narrow
bytecode-inspection exceptions: the parameter names of
`LocalVariableTable` (below) and two used for javac parity:
`class_parser::constant_name` inspects a two-instruction `ldc` +
`areturn` body on `String getName` for javac `Plugin` discovery, and
`proprietary.rs` reads `ldc` string pairs from
`com.sun.tools.javac.resources.ct.getContents` in `lib/modules`. The
bundle must have a single `getContents()[[Ljava/lang/Object;`
implementation with a straight-line array initializer, resolved `ldc` or
`ldc_w` pairs and a final `areturn`. An unsupported or truncated
initializer supplies no packages and no cached answer.

`vlie-binary-archives::jimage` is owned directly in Vlie with no
external jimage crate and no JVM `jrt-fs.jar`. It reads jimage 1.0 and
1.1 headers and tables in either little-endian or big-endian byte order,
caches the sorted index per path, `StampSource` provider, and
`FileStamp` in a process-global cache of the 16 most recently read
images, and excludes preview-flagged locations
(`ATTRIBUTE_PREVIEW_FLAGS` bits `0x2 | 0x4`) as well as
`/<module>/META-INF/preview/` entries from both listing and lookup
(`REQ-6036, REQ-6037`). Both jimage entry listing and `ct.sym` release
indexing share the same anonymous and local inner-class filter,
excluding any class whose simple name segment starts with an ASCII digit
(including nested classes such as `Outer$1$Inner`). The index is limited
to 64 MiB and 1,048,576 table slots. The reader allows 64 MiB of
expanded name components and 64 MiB per resource. An unused offset-table
slot is skipped, the count of used slots must match the header, and
repeated location attributes or duplicate resource names are malformed.
Section and resource offsets are checked before reading. The image
retains its open file handle and verified whole-file content identity. A
JImage magic in either byte order takes precedence over a ZIP-like
footer. Positional reads check the open file's stamp before and after
the read. When its reliable change time was unsettled at open, or the
platform supplies no reliable change time, the identity stream also
produces at most 1,048,576 block hashes, using blocks of at least 64
KiB. Header, index and resource reads verify the intersecting blocks and
copy bytes from those same reads. A caller without a requested digest
must reopen and hash the current pathname if the cached stamp was
unreliable or unsettled. Replacing the pathname cannot redirect an
existing image to the replacement file.

A ZIP identity belongs to the open file supplying its directory. A
settled, reliable status stamp must match across parsing. Otherwise the
reader computes the identity and block hashes in a single pass. The
identity covers the central directory for ordinary ZIP archives. The
block checks include its end records and comment. ZIP64 and unrecognized
layouts use whole-file coverage for both. The fixed-length reader
verifies the end record's directory range and supplies protected bytes
from the reads that verified their blocks. The reader uses at most
1,048,576 hashes with blocks of at least 64 KiB. Entry reads check the
directory CRC. A repaired archive uses its in-memory bytes for the
identity before retagging.

ZIP class files and module signature files are bounded to 64 MiB per
read. Manifest and service-provider files are bounded to 4 MiB each, and
the in-memory malformed extra-field repair is bounded to 256 MiB. Repair
locates a ZIP end record that matches the actual comment length,
resolves local offsets against the archive prefix, and changes only
complete Unicode extra fields within their declared header bounds. ZIP64
archives do not take this compatibility repair path. Duplicate raw ZIP
entry names select the last central-directory entry and appear once in
class indexes. Reads exceeding a bound fail without returning partial
input. Class index discovery reads names from the central directory and
opens only metadata entries that it consumes. A malformed unrelated
local header does not discard the class names of the rest of the
archive.

## Behaviour

```mermaid
flowchart LR
 A[".class / .sig bytes (JAR, dir, ct.sym, jimage)"] --> B["class_parser.rs (cafebabe + signature.rs)"]
 B --> C{"@kotlin.Metadata present?"}
 C -- "Yes" --> D["kotlin_metadata/ (JvmNameResolver + kotlin_proto.rs)"]
 C -- "No" --> E["ClassStub"]
 D --> E
 F[".kotlin_builtins resource / .klib .knm fragment"] --> G["kotlin_builtins.rs::parse_fragment (kotlin_proto.rs)"]
 G --> E
 E --> H["vlie-declaration-index BytecodeTypeDecl (SPC-0720)"]
```

### `ClassStub` and `MemberStub` model

`crates/frontend/vlie-binary-declarations/src/class_stub.rs` defines the
serialized stub model (persisted in `vlie-store`'s `stubs` table via
`rkyv`, `CACHE_FORMAT_VERSION = 95`):

| Type                  | Key fields and variants                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `ClassStub`           | `fqn`, `kind` (`ClassKind`), `visibility` (`Visibility`: `Public`, `Internal`, `Protected`, `Package`, `Private`, ordered from widest to narrowest), `modality` (`Modality`: `Concrete`, `Final`, `Open`, `Abstract`, `Sealed`), `type_params`, `superclass`, `interfaces`, `permitted_subclasses`, `field_constants`, `unreadable`, `record_components`, `is_inner`, `is_anonymous`, `members`, `ambiguous_kotlin_function_members` (sorted unclaimed JVM candidate indices for ambiguous Kotlin function reconciliation), `nullability_default`, `nullability_scope_annotations` (the names of the class's annotations that default the nullability of the types in it, such as `org.jspecify.annotations.NullMarked`), `kotlin_info`, `source_file` (the class file's `SourceFile` attribute, `None` without one), `deprecation`, `value_based`, `preview`, `profile`, `documented`, `annotation_targets`, `safe_varargs_members`, `requires_identity`, `read_notes`, `processor_support`, `constant_name`, `member_class_name` (the simple name in the class's own nonsynthetic member `InnerClasses` entry), `member_classes` (the simple names of the member classes the class file's `InnerClasses` declares, synthetic ones left out), `class_annotations` (the JVM binary names of the class file's annotations, with dotted packages and nested `$` preserved) |
| `MemberStub`          | `name`, `kind` (`MemberKind`), `visibility`, `modality`, `signature` (`MemberSignature`: `type_params`, `param_types`, `return_type`, `throws`), `nullability` (`MemberNullability`), `param_nullability` (one `MemberNullability` per parameter, empty when none is stated), `type_annotations` (`Vec<JavaTypeAnnotation>`), `param_type_annotations` (one `Vec<JavaTypeAnnotation>` per parameter, empty when none has one), `jvm_descriptor` (the class file's own descriptor, empty for a metadata-only member), `kotlin_only` (absent from the JVM source member view), `kotlin_info` (`Option<KotlinMemberInfo>`), `deprecation`, `preview`, `restricted`, `polymorphic_signature`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `JavaTypeAnnotation`  | `fqn` (the name of an annotation that states a nullability or mutability), `when` (the constant `javax.annotation.Nonnull` states)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `MemberKind`          | `Method { is_static, is_default, is_vararg }`, `Constructor { is_vararg }`, `Field { is_static, is_volatile }`, `EnumConstant`, `Property { is_static, is_var, is_const, is_lateinit, getter, setter, backing_field }`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `TypeRef` / `TypeArg` | `Single(SmolStr)`, `Array { inner, dims }`, `Generic { base, args, outer }` (preserving enclosing generic class arguments for inner classes), `TypeVariable(SmolStr)`; `TypeArg::{Type, Wildcard { bound }, SuperWildcard { bound }}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `ReadNotes`           | `major`, `minor`, `future_attributes`, `invalid_utf8`, `annotation_enum_constants`, `annotation_types`, `retention`; `ClassStub::rejected_at(&TargetVersions)` judges class-file version against the compiling JDK and rejects `invalid_utf8` at Java 22+                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `KotlinClassInfo`     | `kind` (`KotlinClassKind`), `container` (`k`), `metadata_version` (`mv`), `extra_int` (`xi`), `package_name` (`pn`), `module_name`, `visibility`, `modality`, `type_parameters`, `supertypes`, `context_receivers`, `nested_classes`, `enum_entries`, `sealed_subclasses`, `metadata_undecoded` (the class's `@Metadata` carried no class payload or failed to decode, so its class-level facts are missing rather than empty), `value_class` (underlying property and type), `annotations`, `hidden_api_since` (minimum `(major, minor, patch)` from hidden `API_VERSION` `VersionRequirement` entries), `type_aliases`, `multifile_parts`, `multifile_facade`, `is_data`, `is_inner`, `is_value`, `is_fun`, `is_expect`, `is_external`, `has_enum_entries`, `companion_object_name`, `is_file_facade`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `KotlinMemberInfo`    | `Function(KotlinFunction)`, `Property(KotlinProperty)`, `Constructor(KotlinConstructor)`, `PropertyPart { property, role }` (a getter, setter or backing field of a property), `DefaultBridge { of }` (a `$default` bridge)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

Kotlin class, function, constructor, and property annotations combine
decoded metadata with visible and invisible JVM declaration annotations.
The class reader matches member annotations by each declaration's
reconciled `JvmMemberSignature`, including the synthetic annotation
method, getter, setter, and backing field of a property. Each annotated
JVM member supplies its annotations to one declaration, even if metadata
repeats a signature. The reader keeps JVM getter and setter annotations
on `KotlinAccessor::annotations` alongside metadata getter/setter
annotations decoded across JVM (fields 15/16), built-ins (fields
152/153), and klib (fields 177/178) flavors. Hidden `API_VERSION`
entries in `VersionRequirementTable` are decoded as
`(major, minor, patch)` into `hidden_api_since` on classes, functions,
properties, constructors, and type aliases. Enum entries, strings, and
booleans are retained as decoded argument values.

The Kotlin model in `kotlin_model.rs` is the persisted form of Kotlin
metadata, independent of the protobuf schema:

| Type                                   | Content                                                                                                                                                                                                                                                                                                                                                                     |
| -------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `KotlinType`                           | `classifier` (`Class`, `TypeParameter { id, name }`, `TypeAlias`, `Unresolved`), `arguments` (`KotlinTypeProjection::{Star, Type { variance, ty }}`), `nullable`, `definitely_non_null`, `suspend`, `flexible_upper_bound`, `outer`, `abbreviation`, `annotations`, `is_raw`, `raw_class_id` (raw metadata `ClassId` preserved when a class segment contains a literal `$`) |
| `KotlinTypeParameter`                  | `id`, `name`, `variance` (`Invariant`, `In`, `Out`), `reified`, `upper_bounds`, `annotations`                                                                                                                                                                                                                                                                               |
| `KotlinValueParameter`                 | `name`, `ty`, `vararg_element_type`, `declares_default`, `crossinline`, `noinline`, `annotations`                                                                                                                                                                                                                                                                           |
| `KotlinFunction`                       | `name`, `visibility`, `modality`, `member_kind`, `modifiers` (`suspend`, `operator`, `infix`, `inline`, `tailrec`, `external`, `expect`, …), `type_parameters`, `receiver`, `context_receivers`, `context_parameters`, `value_parameters`, `return_type`, `contract`, `jvm_signature`, `annotations`, `hidden_api_since`                                                    |
| `KotlinProperty`                       | as a function, plus `getter`/`setter` (`KotlinAccessor`, carrying accessor `annotations`), `getter_contract`, `setter_parameter`, and `jvm` (`JvmPropertySignature`: `field`, `getter`, `setter`, `synthetic_method`, `delegate_method`)                                                                                                                                    |
| `KotlinConstructor`, `KotlinTypeAlias` | visibility, flags, value parameters, `annotations`, and `hidden_api_since`; a type alias's `type_parameters`, `underlying_type` and `expanded_type`                                                                                                                                                                                                                         |
| `KotlinAnnotation`                     | `class` and typed `arguments` (`Byte`, `Char`, `Short`, `Int`, `Long`, `Float`, `Double`, `Boolean`, `String`, `Class`, `Enum`, `Annotation`, `Array`, `Unsigned`)                                                                                                                                                                                                          |
| `KotlinContract`                       | The `effects` list carries `returns`, `returns not null`, `callsInPlace(kind)` and `implies` conditions over parameter references, constants, `is` checks, conjunctions and disjunctions; any effect with a non-zero `condition_kind` decodes as `KotlinEffectKind::Other`.                                                                                                 |

Class names in the Kotlin model follow the stub convention: dotted
package, nested classes joined by `$` (`kotlin.collections.Map$Entry`).

Design invariants for the stub model:

- `MemberStub::polymorphic_signature` is set by the shared
  `vlie_binary_declarations::is_signature_polymorphic` predicate
  (matching javac 25's `Types.isSignaturePolymorphic`, used in both
  `ClassReader` and `MemberEnter`): a `native` method declared directly
  in `java.lang.invoke.MethodHandle` or `java.lang.invoke.VarHandle`
  whose erased descriptor takes a single `java.lang.Object[]` parameter,
  checking neither `@PolymorphicSignature` nor `ACC_VARARGS` (which also
  handles JDK `ct.sym` release signatures uniformly without
  special-casing). The declared result and thrown types stay intact.

- **Enclosing generic arguments (`outer`):** `TypeRef::Generic.outer`
  (and `TypeKind::Applied.outer` in `vlie-type-model`) stores
  enclosing-class generic arguments separately rather than flattening
  them into the inner class's `args` list, preventing silent
  parameter-to-argument index misalignment across inference sites.
- **Single-pass decoding:** All type-checking attributes are decoded in
  a single `lookup_class_stub` pass rather than split into a lazy second
  query, avoiding decoding class bytes twice and splitting disk-cache
  entry kinds (guarded by `<= 10%` cold-check overhead on the five
  projects `bench daemon` measures).

### Class-file and generic signature parsing

`parse_class_from_bytes` in
`crates/frontend/vlie-class-file/src/class_parser.rs` parses raw class
bytes with `cafebabe`:

- **Attribute resilience (`REQ-8662`):** Unknown attributes are
  tolerated by ignoring them in the attribute match loop, whatever their
  payload, and the class reads as it does without them. Two `cafebabe`
  strictness workarounds match javac's `ClassReader`: reserved
  `MethodParameters` access-flag bits (present in JDK `ct.sym`) are
  masked before re-parsing, and invalid modified UTF-8 bytes in
  `CONSTANT_Utf8` entries are replaced with `?` while setting
  `read_notes.invalid_utf8 = true` so Java 21- compilations read
  leniently and Java 22+ rejects the class. One retry applies both
  repairs and handles every pool entry spelling `MethodParameters`.
- **One guarded read:** every class file is read through `read_class`.
  It refuses a constant pool entry that refers to any kind of entry but
  the one JVM Spec 4.4 names for it, because `cafebabe` links entries by
  reference count before it checks their kinds and would never free
  entries that name each other. It leaves method code undecoded, as
  javac's `ClassReader` does, so a switch's stated size allocates
  nothing and faulty code does not reject a class. The readers that need
  a method's string constants walk its instructions themselves. A
  length-bounded walk checks both slots of every long and double before
  decoding. It checks that every `NameAndType` descriptor decodes as
  text, even when only `EnclosingMethod` references it. Pool references,
  descriptor and signature expansion and selected attribute tables share
  a 64 MiB allowance. The reader charges for each type separately from
  its name bytes. It also charges one byte per class attribute scanned
  for each `Dynamic` or `InvokeDynamic` entry. Annotations and array
  values can nest up to 32 containers. Code and Record attributes cannot
  occur inside other attributes. Unknown attribute bytes stay opaque.
  Members use decoded descriptor trees, preserving binary names that
  contain closing parentheses.
- `MethodParameters` supplies optional names in signature order. The
  reader drops synthetic and mandated slots if doing so aligns the list
  with a shorter signature. It discards an unalignable list.
- **Debug parameter names (`REQ-8705`):** a method with no usable
  `MethodParameters` takes its names from the `LocalVariableTable` of
  its `Code` attribute (`debug_parameter_names`). Each descriptor
  parameter is the entry live from instruction 0 in the parameter's
  slot, counted from 1 after `this` for an instance method, with a
  `long` or `double` taking two slots. A name a compiler makes (javac's
  `this$0`, kotlinc's `$this$ext`, `$receiver`, `$completion` and
  `<set-?>`) is no name. An inner class constructor's leading
  enclosing-instance slot is dropped as the signature drops it. The
  names are kept only when they align with the signature's parameters,
  and a method with no body, no table or no parameter entry keeps none.
- **Version-agnostic caching and use-time rejection:**
  `parse_class_from_bytes` records `read_notes.major` and
  `read_notes.minor` without making a version verdict, so the stub cache
  (`Table::Stubs`) stores a single stub per class file regardless of
  which compiling JDK reads it. At use time, `ClassStub::rejected_at`
  compares `read_notes.major` and `read_notes.minor` against the
  compiling JDK feature version `N` (`REQ-6040`): `major == 0` (`ct.sym`
  synthetic stubs) skips version rejection; versions from `(45, 3)`
  through major `N + 44` are accepted; major `N + 45` is accepted with
  `J33048` only when `minor != 0xFFFF` (not preview); and versions
  `< (45, 3)`, `> N + 45`, or `(N + 45, 0xFFFF)` are rejected.
- **Default methods (JVMS 4.6):** `class_parser.rs` marks a method
  `is_default` when its owner is an interface and the method is neither
  `ACC_ABSTRACT`, `ACC_STATIC` nor `ACC_PRIVATE`, so library views
  render `default` for it.
- **Malformed class files (`REQ-6040`, `REQ-6042`):** When present bytes
  fail to parse, the classpath reader keeps a minimal `ClassStub` named
  from the entry's binary name, with `unreadable` recording
  `UnreadableClass::ParseFailed` and the decoding error. No declaration
  facts are supplied for that stub. Binary-name extraction removes
  multi-release JAR, jimage module, and `ct.sym` release and module
  prefixes while preserving nested-class `$` separators. Readers
  distinguish the stub from an absent entry and from a decoded
  declaration whose `unreadable` reason is `Rejected`. Other entries in
  the archive remain independently readable.
- **Interface method readability check:** `ClassStub::unreadable` also
  checks javac `ClassReader.readMethod`'s rule rejecting interface class
  files older than major version `52.0` that contain a non-abstract,
  non-`<clinit>` method (`default` or `static`), sharing one reader
  between classpath uses (`J06009`) and annotation-processor-generated
  class roots (`J33047`).
- **Generic signatures (`REQ-8663`):**
  `crates/frontend/vlie-class-file/src/signature.rs` parses JVM
  `Signature` attributes (JVMS 4.7.9.1) for classes, methods, and
  fields, preserving bounded/multi-bounded type parameters,
  `TypeRef::TypeVariable`, `?` / `? extends` / `? super` wildcards,
  array dimensions, generic `throws` clauses (overriding erased
  `Exceptions`), and enclosing class type arguments on inner-class
  suffixes (`Lp/Outer<TT;>.Inner<TU;>;`). Descriptors serve as the
  fallback when no `Signature` attribute is present or when its
  signature fails to parse. The reader rejects an array with more than
  255 dimensions (JVMS 4.3.2), type structure nested 128 levels deep, a
  missing method result or delimiter, and trailing field-signature data.
  A superclass and its interfaces must be class types. Fields, bounds
  and concrete type arguments require reference types. Only a method
  result may be void. Throws signatures name classes or type variables.
  Empty identifiers, name segments and argument lists fail decoding.
- **Member filtering and access:** `ACC_SYNTHETIC` fields and methods,
  `ACC_BRIDGE` methods, and `<clinit>` initializers are dropped during
  parsing. `ACC_ENUM` fields become `MemberKind::EnumConstant`.
  Member-type visibility, `is_inner`, and `is_anonymous` come from the
  class's own `InnerClasses` entry. Constructors keep their declared
  visibility and `ACC_VARARGS`.
- **Nullability and mutability annotations (`REQ-3101`):**
  `crates/frontend/vlie-class-file/src/nullability.rs` recognizes
  `@Nullable`/`@NonNull` descriptors of `org.jetbrains.annotations`
  (including collection-mutability `@Unmodifiable` and
  `@UnmodifiableView`), JSR-305 (`javax.annotation`, including
  `@CheckForNull` and `@Nonnull(when = ...)`), Jakarta, JSpecify
  (`org.jspecify.annotations`, `org.jspecify.nullness`), Android
  (including `@RecentlyNullable` and `@RecentlyNonNull`),
  `org.eclipse.jdt.annotation`, Checker Framework, FindBugs, RxJava 2
  and 3, Vert.x, Spring (`org.springframework.lang`), and Lombok.
  `vlie_core::java_nullness_annotation` holds the list.
  `class_parser.rs` keeps every such annotation of a type, each once, in
  a `JavaTypeAnnotation`: `MemberStub::type_annotations` has a field's
  or method's declaration annotations, then the top-level type-use
  annotations (target `Empty` with an empty type path), and
  `MemberStub::param_type_annotations` has the same for each parameter
  (declaration annotations placed by the slot mapping that
  `@RequiresIdentity` uses, then `FormalParameter { index }`). A
  declaration annotation that the type has too, at the element of an
  array, is about the element and is left out.
  `ClassStub::nullability_scope_annotations` names the class's default
  annotations: JSpecify `@NullMarked` and `@NullUnmarked`,
  `@ParametersAreNonnullByDefault`, `@ParametersAreNullableByDefault`
  and those of Spring. A consuming Kotlin compilation decides which of
  them count and what they come to under its own
  `JavaNullabilitySettings` (SPC-0530). `MemberStub::nullability`,
  `MemberStub::param_nullability` and `ClassStub::nullability_default`
  hold the answer for the default settings: contradicting annotations
  state nothing, `@NullMarked` makes the class's default `NonNull`, and
  `@NullUnmarked` makes it `Unknown`, also beside `@NullMarked`. A
  parameter whose annotations state nothing, among them one with only a
  mutability annotation, takes the class's parameter default, and is
  `Unknown` where the prevailing one is JSpecify's, which
  `nullability_default` holds. An explicit
  `@Nonnull(when = When.UNKNOWN)` of JSR-305 or JSpecify's
  `@NullnessUnspecified` is a statement too
  (`is_explicitly_unspecified`): it overrides the defaults of its scopes
  and leaves the type flexible. `ClassStub::enclosing_class` records the
  lexical enclosing class's dotted binary FQN from
  `InnerClasses.outer_class_info` (for static and non-static member
  classes) or `EnclosingMethod` (for local/anonymous classes), remaining
  `None` for top-level classes even when their simple name contains `$`.
- **Integration coverage (`REQ-8939`):**
  `tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs`
  tests committed hermetic `java-fixtures.jar` and `kotlin-fixtures.jar`
  alongside JDK `jimage`/`ct.sym` and three real Kotlin JARs
  (`kotlin-stdlib`, `kotlinx-coroutines-core-jvm`,
  `kotlinx-serialization-core-jvm`), each parsing at least ten classes.
  A real JAR absent locally skips its tests, and one absent under `CI`
  fails them.
- **Module descriptors (`jdk_modules/descriptor.rs`):**
  `module_descriptor_from_class_bytes` decodes a `module-info.class` or
  `module-info.sig` `Module` attribute into a serializable
  `ModuleDescriptor` holding `name`, `requires` (`ModuleRequires`:
  `name`, `transitive` from `ACC_TRANSITIVE`, and `is_static` from
  `ACC_STATIC_PHASE`), `exports` (`ModuleExports`: `package` and
  `targets`), `opens` (`ModuleOpens` with a package and zero or more
  target modules), `uses` (service names), `provides` (`ModuleProvides`
  with a service and its implementations), `packages` (`ModulePackages`,
  supplemented from `ct.sym` entry paths when absent), `deprecation`,
  and `not_resolved_by_default` (`ModuleResolution`). The decoder
  preserves directive order and converts internal package and class
  names to dotted names. The class must be named `module-info` and set
  `ACC_MODULE`. `Module`, `ModulePackages` and `ModuleResolution` cannot
  repeat, and `ModuleResolution` must have two bytes. Expanded owned
  names and their slots share a 64 MiB limit within a descriptor. Empty
  export or open targets denote an unqualified directive. Caching and
  per-compilation archive selection live in `SPC-0740`.

### Kotlin `@Metadata` decoding and enrichment

Kotlin metadata is decoded at the stub boundary (`REQ-3123`) right after
structural parsing: `class_parser.rs::extract_kotlin_metadata` reads
`@kotlin.Metadata`'s `k` (default `1`), `mv` (an `IntArray`,
`[major, minor, patch]`), `d1`, `d2`, `xs`, `pn` and `xi` into a
`MetadataAnnotation`, and `kotlin_metadata/mod.rs` decodes it.

- **Bounded protobuf reader:** `kotlin_proto.rs` checks lengths,
  offsets, indices and wire types for JVM, built-ins and klib metadata
  (`REQ-3103`). When a JVM function omits an explicit
  `JvmProtoBuf.methodSignature`, `default_method_desc` synthesizes its
  descriptor from Kotlin parameter and return types: `kotlin.Unit` maps
  to `V` in return position and `Lkotlin/Unit;` in parameter position,
  nullable primitives map to their `java.lang` boxes, and `Unit` fields
  use `Lkotlin/Unit;`. Generic arrays box primitive elements. Star and
  `in` projections use `Object[]`. Primitive arrays retain primitive
  elements. For function types, `kotlin.coroutines.SuspendFunctionN`
  maps to `Lkotlin/jvm/functions/Function{N+1};`, and `suspend`
  functions append `Lkotlin/coroutines/Continuation;` with return
  descriptor `Ljava/lang/Object;`. It rejects varints longer than ten
  bytes or carrying more than 64 payload bits, and nesting deeper than
  64 levels. Field numbers range from 1 through 2²⁹ − 1. A message
  contains at most 1,048,576 fields. Each repeated index list has the
  same limit, including packed indices. A class, package or fragment can
  expand at most 65,536 types and 64 MiB of type-message bytes across
  declarations and nested type tables. Inner scopes share inherited
  tables and bindings, with inner bindings taking precedence. Repeated
  references count each time the decoder materializes a type, which
  bounds expansion even for shallow graphs with shared children. An
  annotation value with an omitted type tag uses the protobuf default
  `BYTE`.
- **`d1` wire format:** `d1` decodes in two modes selected by its first
  character. UTF-8 mode (Kotlin 2.x) starts with `U+0000`; the marker is
  stripped and each remaining `char` is a byte. 8-to-7 mode (Kotlin 1.x)
  has an optional `U+FFFF` marker; each `char` is a byte decremented mod
  128 and the stream is unpacked 7-to-8 bits (`decode_7to8`). The
  decoded bytes are a delimited `JvmProtoBuf.StringTableTypes` followed
  by the raw payload.
- **`JvmNameResolver`:** `StringTableTypes` records (`range`,
  `predefined_index` into the 44 predefined strings, `string`,
  `operation` `INTERNAL_TO_CLASS_ID` or `DESC_TO_CLASS_ID`,
  `substring_index` and `replace_char`) map each string index onto `d2`.
  When a record supplies a `predefined_index` outside the 44 predefined
  strings, name resolution falls back to the corresponding `d2[i]` entry
  before applying any substring or replacement operations, preserving
  forward compatibility with newer compiler tables. Class names convert
  from Kotlin's `ClassId` form (`kotlin/collections/Map.Entry`) to the
  stub convention (`kotlin.collections.Map$Entry`). A record range past
  `2^20` entries is rejected. Substring positions count UTF-16 code
  units. A zero-length range contributes no records. Each string and
  class name projection is resolved once per index. A 64 MiB allowance
  per payload covers the source length before substring selection, any
  growth from character replacement, each class name conversion, and any
  copy needed to strip a local class marker from a raw class ID.
  Substrings borrow the source text. Overflow leaves structural members
  intact.
- **Container dispatch (`REQ-3104`, `REQ-3105`):** `k = 1` decodes
  `ProtoBuf.Class`; `k = 2` (file facade) and `k = 5` (multi-file part)
  decode `ProtoBuf.Package` (`function = 3`, `property = 4`,
  `type_alias = 5`, `REQ-3106`); `k = 4` (multi-file facade) reads `d1`
  as the list of its parts' internal names into
  `KotlinClassInfo::multifile_parts`, and a part's `xs` names its facade
  (`multifile_facade`); `k = 3` and any other kind decode no payload.
  `KotlinClassInfo.kind` keeps its default for every `k != 1`.
  `KotlinClassInfo.is_file_facade` is `true` for `k` in `{2, 4, 5}`,
  which distinguishes Kotlin facade classes from Java classes with
  `public static` methods; naming heuristics (`*Kt`) fail under
  `@JvmName` and `@JvmMultifileClass`.
- **Types:** every type position reads either an inline `ProtoBuf.Type`
  or an index into the message's `TypeTable`, applying `first_nullable`.
  A type keeps its classifier (class, type parameter by id, or type
  alias), its projections with their variance, nullability, the
  definitely-non-null and `suspend` flags, its flexible upper bound, its
  outer type, its abbreviation, its type annotations
  (`ExtensionFunctionType`, `ContextFunctionTypeParams`, `Composable`,
  …) and `is_raw`. Type parameters resolve by id against the scope of
  the declarations enclosing them, innermost first, so a bound can name
  a parameter declared after it. `KotlinType::is_function_type` requires
  a canonical non-negative decimal arity (`"0"` or ASCII digits without
  a leading `'0'` or sign) whose argument count equals `arity + 1`. A
  JVM `suspend` function type keeps the lowered form kotlinc writes,
  `kotlin.Function{N+1}<..., Continuation<T>, Any?>` with the `suspend`
  flag; `KotlinType::function_arguments` unwraps that trailing
  `Continuation<T>` (requiring a single continuation argument) only for
  lowered `suspend` `kotlin.FunctionN` types, leaving direct
  `kotlin.coroutines.SuspendFunctionN` and non-function types untouched.
  The declaration model (`decl_provider/kotlin_types.rs`) and the
  receiver keys of `SPC-0270` read it as `suspend () -> T`.
- **Flags:** `ProtoBuf.Class.flags` carries `hasAnnotations` (bit 0),
  visibility (bits 1–3: `INTERNAL`, `PRIVATE`, `PROTECTED`, `PUBLIC`,
  `PRIVATE_TO_THIS`, `LOCAL`), modality (bits 4–5), class kind (bits
  6–8), `isInner` (9), `isData` (10), `isExternal` (11), `isExpect`
  (12), `isValue` (13), `isFun` (14) and `hasEnumEntries` (15). Function
  flags add member kind (6–7), `operator` (8), `infix` (9), `inline`
  (10), `tailrec` (11), `external` (12), `suspend` (13), `expect` (14)
  and `hasNonStableParameterNames` (15); property flags add `var` (8),
  `hasGetter` (9), `hasSetter` (10), `const` (11), `lateinit` (12),
  `hasConstant` (13), `external` (14), `delegated` (15) and `expect`
  (16); constructor flags carry visibility (bits 1–3) and `isSecondary`
  (bit 4); accessor flags add `isNotDefault` (6), `external` (7) and
  `inline` (8). A member with only `old_flags` (field 1) converts them
  as kotlinc does, `(old & 0x3f) + ((old >> 8) << 6)`, and a missing
  flags field takes proto2's defaults (`6` for a function and `518` for
  a property: public, final, declaration, with a getter).
- **Declarations:** a class decodes its FQ name, companion object name,
  type parameters, supertypes, nested class names, context receivers,
  constructors, functions, properties, type aliases, enum entries,
  sealed subclasses, value-class underlying property and type,
  annotations and JVM module name. A function decodes its type
  parameters, extension receiver, context receivers and context
  parameters, value parameters (name, type, `vararg` element type,
  `declaresDefault`, `crossinline`, `noinline`), return type, contract
  and `JvmMethodSignature`; a property its accessors, getter contract
  (field 40), setter parameter and `JvmPropertySignature`. kotlinc
  writes each context parameter's type a second time as a context
  receiver, so a function or property with context parameters keeps no
  context receivers. A JVM signature without a descriptor takes the
  descriptor kotlinc's `ClassMapperLite` computes from the Kotlin types.
  A malformed declaration can be dropped independently. Exhausting a
  field, depth, type or type-table byte limit returns a `ProtoError` for
  the enclosing class, package or fragment.
- **Member reconciliation (`REQ-3102`):** reconciliation runs in two
  passes so exact matches claim their bytecode members before fallback
  matching runs. Each distinct method descriptor is parsed once per
  class. The reader indexes structural and discarded methods by name and
  arity and by name and the descriptor parts that relocation preserves.
  In Pass 1, a function that exactly matches a deprecated JVM method
  discarded during structural parsing as `ACC_SYNTHETIC` or `ACC_BRIDGE`
  is set apart, and every remaining function or constructor whose
  `JvmMemberSignature` matches an unclaimed bytecode member by name and
  descriptor claims that slot and seeds the class's package-relocation
  map with identity mappings. In Pass 2, any function that missed Pass 1
  is set apart if it matches a deprecated discarded JVM method under the
  class's package-relocation map; otherwise, when an explicit full-arity
  JVM descriptor missed — as in a relocated JAR whose bytecode
  descriptors moved packages while compound `JvmMethodSignature`
  descriptors stayed unrelocated — fallback matching pairs the metadata
  descriptor slot by slot with a unique unclaimed bytecode member whose
  descriptor differs only by consistent non-`java.*` package relocation
  (both prefix-prepend and prefix-replacement) with identical
  primitives, array dimensions, and simple or nested class names.
  Without an explicit full-arity descriptor, fallback matches the sole
  unclaimed member of its name and JVM arity (context receivers, context
  parameters, receiver, value parameters, and a `suspend` function's
  `Continuation`, plus an inner class constructor's leading
  enclosing-instance parameter); an ambiguous match claims nothing. A
  unique match records the structural JVM signature even if metadata
  omits the descriptor. For functions, reconciliation retains the exact
  structural candidates of ambiguous matches in the class stub,
  excluding any member that a later function, property or bridge claims.
  Kotlin member and package lookup and the top-level library callable
  index admit these structural JVM signatures as recovery candidates. A
  discarded method retains its JVM signature and annotation facts: if
  Kotlin deprecation annotations identify its declaration, the function
  set apart is kept as a `kotlin_only` member with those facts, without
  claiming a structural sibling, and one with no Kotlin deprecation
  annotation is not restored from a bare JVM `Deprecated` attribute. A
  function carrying `@kotlin.Deprecated(..., level = HIDDEN)` can claim
  only an exact structural method; otherwise its metadata-only
  declaration is retained. The reader applies Kotlin API-version
  availability before call selection (`SPC-0720`). Non-deprecated
  synthetic methods (such as `reified inline` functions like
  `toTypedArray`) stay available to Kotlin callers through metadata.
  Each claimed method or constructor writes its bytecode
  `(name, descriptor)` back into `jvm_signature` and takes the Kotlin
  visibility (`internal` becomes `Visibility::Internal`), modality,
  return nullability, per-parameter nullability, and `KotlinMemberInfo`.
  A function with no class-file method, such as an `@InlineOnly` one, is
  added as a member typed from its metadata and marked `kotlin_only` in
  a class-file stub. Kotlin-only members are excluded from Java source
  lookup while retaining their stable indices in the declaration.
  Package members in file facades and multifile parts are static. A
  `name$default` method of a function declaring defaults becomes
  `KotlinMemberInfo::DefaultBridge`. Constructors are added from
  metadata only when the class file has none.

### Kotlin properties

Each decoded property produces one `MemberKind::Property` member
(`REQ-9890`) carrying `is_static`, `is_var`, `is_const`, `is_lateinit`,
and the JVM names of its `getter`, `setter` and `backing_field`:

- **Linkage:** the getter, setter, and field are the members its
  `JvmPropertySignature` names (using exact matching first and the same
  class-consistent slot-by-slot package-relocation fallback when a
  relocated JAR leaves a property descriptor unrelocated), otherwise
  Kotlin's default accessor names (`isX`/`setX` for `is[A-Z]…`,
  `getX`/`setX` otherwise) and the property's own field name. Extension
  properties do not claim a backing field unless `JvmPropertySignature`
  explicitly names one. Each matched getter, setter, field, and
  synthetic annotation method (`getX$annotations`, matched against
  discarded synthetic methods or structural members) writes its bytecode
  `(name, descriptor)` back into `JvmPropertySignature`.
- The property copies its `signature.return_type` and `deprecation` from
  the getter, or from the field when there is no getter (`const val`);
  its nullability is its Kotlin type's.
- The structural accessors and field stay in `ClassStub::members`, so
  Java callers resolve `getName`; each carries
  `KotlinMemberInfo::PropertyPart` naming the property and its role.
  Both the getter and setter record leading context-parameter,
  context-receiver, and extension-receiver parameter nullabilities from
  the property metadata (in class reconciliation and in decoded package
  fragments), alongside the getter's return nullability and the setter's
  trailing value-parameter nullability.
- **Rationale:** properties come from metadata rather than `getX`/`setX`
  naming, which misclassifies Java beans, `isX` methods and `@JvmName`
  accessors.
- `vlie-declaration-index`'s `map_stub_member` maps
  `MemberKind::Property` to `MemberDeclKind::Property`.
- A Kotlin JVM enum class also has a generated static, public, final
  `val entries: kotlin.enums.EnumEntries<Owner>` property. The compiler
  omits it from the serialized property list, so reconciliation builds
  its Kotlin type from the enum's identity and links any generated JVM
  `getEntries()` method with the matching descriptor. The property has
  no JVM field signature. Metadata-only enum classes supply this
  property when their `has_enum_entries` flag is set. (REQ-9716)

### Kotlin `.kotlin_builtins`, `.kotlin_module` and `.klib` decoding

- **Fragments:** `kotlin_builtins.rs::parse_fragment` decodes one
  `ProtoBuf.PackageFragment` (`strings = 1`, `qualified_names = 2`,
  `package = 3`, `class = 4`). Its name table joins package segments
  with `.` and class segments with `$`, and fails on a qualified-name
  chain that loops. Only parent index −1 ends a chain. The iterative
  resolver caches prefixes and limits expanded names to 64 MiB per
  fragment, including the raw class IDs kept for names containing a
  literal `$`. Each class becomes a `ClassStub` typed from metadata
  alone: kind, visibility, modality, type parameters with bounds,
  supertypes with their arguments (in `interfaces`), sealed subclasses
  (in `permitted_subclasses`), enum entries, constructors, functions,
  and properties as `MemberKind::Property` members with their JVM getter
  and, for a `var`, setter. Fragment functions, constructors, and
  properties annotated `@kotlin.Deprecated(..., level = HIDDEN)` are
  omitted before member construction, including synthesized property
  accessors. The annotation predicate is shared with JVM function
  reconciliation; declarations deprecated at `WARNING` or `ERROR` level
  remain in the member set. This applies to standalone klibs, composite
  metadata archives, and `.kotlin_builtins` resources. Every builtin
  stub has `nullability_default = Nullability::NonNull`, because a
  Kotlin type is non-null unless written `T?`. A Kotlin type reaches a
  stub `TypeRef` with `out T` as `? extends T`, `in T` as `? super T`
  and `*` as `?`.
- **`.kotlin_builtins`:** The reader strips the big-endian
  `BinaryVersion` header and decodes a package fragment with the
  built-ins extensions. When the package declares functions, properties
  or type aliases, its name from field 151 determines the `__BuiltinsKt`
  facade that holds them. An archive with any `.kotlin_builtins`
  resource, or a klib component that declares `kotlin.Function`, such as
  the `commonMain` source set of the standard library's composite
  metadata archive, also serves `kotlin.FunctionN`,
  `kotlin.coroutines.SuspendFunctionN`, `kotlin.reflect.KFunctionN`, and
  `kotlin.reflect.KSuspendFunctionN` stubs for arities 0 through 32.
  Their generic signatures and invocation members follow `SPC-0530`.
  Builtin and synthesized stubs are embedded into `JarClassIndex` and
  served by `lookup_class_stub` under the builtins sentinel path
  (`SPC-0740`). The archive reader limits each built-ins fragment and
  `.kotlin_module` entry to 64 MiB.
- **`.kotlin_module`:** `kotlin_module.rs::parse_kotlin_module` reads
  the version header (a word count, the version words, and from version
  1.4 a flags word) and `JvmModuleProtoBuf.Module`: each `PackageParts`
  entry's part classes and the multi-file facade each belongs to,
  including parts whose JVM package differs. Package segments and short
  names must be nonempty, NUL-free UTF-8 JVM names. A dot or slash
  separates segments. The empty root package is valid. Readers accept
  older metadata. Class files, `@Metadata` annotations and
  `.kotlin_module` files of any Kotlin release from 1.0 are read, older
  than the oldest supported language version included (`REQ-1175`).
  `KotlinModuleMapping::facade_classes` answers, per package, the
  classes that hold its top-level declarations. Every
  `META-INF/*.kotlin_module` file of an archive is merged into the
  archive's index (`SPC-0740`) in archive order, retaining the first
  occurrence of each package part and facade. Explicit nonzero facade
  indexes and relocated JVM package indexes must reference existing
  names. A relocated part can reuse the last JVM package index when its
  index is omitted. Expanded package and class names and package-part
  storage share a 256 MiB budget across the module files of an archive.
- **`.klib`:** `klib.rs::read_klib` requires a `<component>/manifest`,
  takes its trimmed non-empty `unique_name` as the module name (an empty
  or whitespace-only `unique_name=` leaves the module name as `None`),
  and parses every `<component>/linkdata/package_<fq name>/<file>.knm`
  and `linkdata/root_package/*.knm` as a fragment with the klib
  extensions. Only direct children with nonempty filename stems qualify.
  Discovery opens local headers only for the selected entries. An
  unreadable project structure propagates a read error. An absent
  structure permits ordinary archive discovery. Each fragment's package
  declarations become a file facade stub
  `<package>.__<module>__[<source set>__[<component>__]]<file>` with
  static members, where `<module>` is the component's `unique_name`,
  `<source set>` the source set directory of a component of a composite
  metadata archive, and `<component>` that component's directory when it
  isn't `default`, each with every character other than an ASCII letter
  or digit replaced by `_`. Components with fragments of the same
  package and file name keep apart facades, including the source sets of
  one composite archive that share a `unique_name`, as the standard
  library's all name theirs `kotlin-stdlib-common`. A fragment that
  fails to decode is skipped, and a fragment is read at most 64 MiB.
- **Composite metadata archives:** a JAR holding
  `META-INF/kotlin-project-structure-metadata.json` is the common
  metadata artifact of a Kotlin Multiplatform library, which Gradle
  resolves as `<artifact>-metadata-<version>.jar`.
  `kotlin_project_structure.rs::ProjectStructure` reads the document, at
  most 16 MiB: each published variant with the source sets it includes,
  and each source set with the source sets it depends on.
  `klib.rs::read_composite` reads every `<source set>/<component>/` as a
  klib component, with its manifest and fragments, and keeps the
  components of each source set together under that source set.
  `CompositeArchive::open` names the source sets an archive holds a
  component of, most specific first. That order is a depth-first walk of
  the `dependsOn` edges in reverse post-order, so a source set comes
  before every source set it depends on. A `dependsOn` cycle ends the
  walk.
- **Visible source sets:** `ProjectStructure::visible_source_sets_for`
  gives the source sets of a library that a metadata compilation sees,
  most specific first, from the per-platform resolutions
  (`PlatformResolution`) and the consuming plugin's visibility rule
  (SPC-0160). The intersection rules follow the Kotlin Gradle plugin:
  - A platform compilation with `PlatformResolution::Variants` sees the
    union of the source sets of its variants, with a `-published` suffix
    stripped from each variant name.
  - A platform whose variants name no published variant is left out, and
    so is a platform compilation with `PlatformResolution::Unrecorded`.
  - A platform with `PlatformResolution::ConcreteArtifact` (such as a
    JVM compilation resolving a plain Java POM JAR whose Gradle variant
    carries no Kotlin platform attribute) contributes the source sets
    every standalone published variant includes.
  - Under `resolved-platforms`, a recorded platform that resolves the
    library to no variant (`PlatformResolution::Variants(&[])`) is left
    out of the intersection. Under `all-platforms`, that platform hides
    the whole library. When records exist but none resolves a listed
    variant or concrete artifact, both rules return no visible source
    sets.
  - The consumer sees the intersection over the remaining platforms.
  - When no platform compilation recorded its variants, the consumer
    sees the source sets that every published variant a consumer
    resolves on its own includes. A capability variant, whose target
    name (the variant name without `-published` and its `ApiElements`,
    `RuntimeElements` or `SourcesElements` usage) extends another
    variant's target name and whose source sets are a strict subset of
    that variant's, such as `jvmJUnitApiElements` beside
    `jvmApiElements`, is resolved only beside its base variant and
    doesn't narrow the intersection. When the build compiles the source
    set for platforms that each resolve a base variant of the library,
    the fallback sees no source set the build itself doesn't transform
    for it. The fallback can expose source sets when variant records are
    unavailable and the build transforms none of the library.
- The archive reader limits metadata to 16,384 entries and 256 MiB in
  total, with a 64 MiB limit on each entry. Built-ins and module
  mappings in a JAR share the budget. A klib manifest and its fragments
  share one budget.
- **Unpacked size of an entry.** Class files and module descriptors have
  a 64 MiB limit and JAR manifests have a 4 MiB limit. The reader checks
  decompressed bytes regardless of the size the archive states. An
  oversized class fails to load. An unreadable descriptor or manifest
  prevents module identification and filename fallback.

## Failure paths

- **Absent return type (`REQ-3122`):** Every class-file method and field
  carries `signature.return_type = Some(...)`, `"void"` included, and a
  function appended from `@Metadata` alone is typed from its metadata. A
  member without a return type is a `@Metadata` property that links no
  JVM getter or backing field: `add_property` leaves its `return_type`
  as `None`, while `TypeDecl::kotlin_return_type` still gives its Kotlin
  type. The generated enum `entries` property also has no JVM return
  type of its own, even when it links a JVM getter. A value class's
  member `f` compiles to a static `f-impl`, which `enrich_members` does
  not link to `f`; it appends `f` from its metadata, so a Kotlin call
  finds it by its Kotlin name. An override, such as `toString`, also has
  an instance method that boxed values call. Its signature is `f-impl`'s
  without the leading unboxed value, and `enrich_members` links the
  metadata function to that method, so the class declares one `f`.
  `vlie-inference-bodies` reads an absent type per reader:
  - A Kotlin read answers the type from `kotlin_return_type` first, and
    `Error`, never `Unit`, when that and the member's type reference are
    both absent: `Declared::member`
    (`crates/infer/vlie-inference-overload-applicability/src/candidate_constraints.rs`),
    `member_type_from_index` and `lookup_field_in_type`
    (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`), and
    `member_signature_direct`, which types a bytecode method reference
    (`crates/infer/vlie-inference-functional/src/reference_targets.rs`).
  - A Java read of a property with no type reference finds no field, as
    javac sees only the class file's own fields: `lookup_field_in_type`
    answers `None` and the read reports `J06006`.
  - `declared_return`
    (`crates/infer/vlie-type-relations/src/member_parameters/overrides.rs`)
    answers `None`, "unknown", for a class-file method whose return type
    is absent, so an override check compares nothing against it.
- **jimage reader errors (`jimage.rs`):** Header I/O failures other than
  `UnexpectedEof` (such as opening a directory or unreadable file)
  return `JImageError::Io`; truncated `< 28`-byte headers or mismatched
  magic return `JImageError::NotAnImage`; unsupported format versions
  fail with `JImageError::UnsupportedVersion { major, minor }`;
  malformed tables or truncated resources fail with
  `JImageError::Malformed`; and `jlink --compress` compressed resources
  fail with `JImageError::Compressed(name)` naming the resource.
- **Malformed metadata (`REQ-3103`):** A wire-type mismatch, truncation,
  overlong varint, out-of-range index or over-deep nesting fails the
  payload with `ProtoError`; `enrich_class_stub_with_kotlin_metadata`
  still records the annotation's container kind and version and keeps
  the class's structural members intact.
- **Unenumerated container kinds:** Any `@kotlin.Metadata` container
  kind `k` outside `{1, 2, 4, 5}` skips payload decoding and preserves
  structural members.
- **Corrupt Kotlin resources:** Truncated or malformed
  `.kotlin_builtins` bytes yield no classes, a malformed
  `.kotlin_module` makes the archive's module mapping unavailable (its
  facades are then found by reading its classes, even when another
  module file decodes), a `.klib` without a manifest fails to index, and
  a composite metadata archive whose project structure document is
  malformed fails to index, all without panicking.
