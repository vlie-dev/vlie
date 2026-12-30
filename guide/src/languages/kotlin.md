# Kotlin support

Vlie parses, analyzes, formats, and navigates Kotlin 2.0 to 2.5
(including `.kts` scripts), with version checks, smart casts, opt-in
checks on resolved calls and properties, and analysis of classpath
declarations and extension defaults. An older declared version is
analyzed as 2.0 (see
[Supported platforms and versions](../supported-platforms.md)). See the
[project record](https://github.com/vlie-dev/vlie/blob/main/project/README.md)
for compiler-oracle coverage against `kotlinc`.

## Type analysis and resolution

- **Receivers and properties:** bare property reads search accessible
  members of the implicit receiver tower, including Java synthetic
  getter properties. Call resolution includes member extension
  properties from implicit dispatch receivers, checking generic receiver
  arguments and applicability before `invoke` calls.
- **Overloads and Java SAM conversion:** overload resolution follows
  applicable receiver and import scopes, including default and `vararg`
  parameters. A Kotlin function-type overload takes precedence over a
  Kotlin declaration requiring Java SAM conversion at the same scope
  level, except for overrides of Java methods. A lambda takes its
  parameter types from an agreed functional overload target when a
  competing overload accepts `Object` or `Any`.
- **Java nullability:** Kotlin analysis honors Java source nullability
  annotations from recognized packages (resolved through Java imports
  and the declaring package), including record accessors returning a
  varargs component array.
- **Smart casts and contracts:** `when` branches resolve bare singleton
  object names through sealed hierarchies in sources and libraries, and
  a `when` that leaves a case of its subject without a branch is
  reported, counting the cases earlier checks ruled out as `kotlinc`
  does. Smart casts refine guarded values from proven non-null safe
  casts, safe calls, and equality checks against non-null properties or
  parameters; captured local smart casts stay valid when escaping writes
  before the read preserve the narrowed type; and property getter
  contracts refine receivers on the matching result branch.
- **Definite assignment:** local `lateinit var` declarations are honored
  (checked at runtime), while ordinary uninitialized local reads report
  diagnostics.
- **`kotlinx.serialization`:** analysis recognizes generated companion
  `serializer` functions for `@Serializable` and `@MetaSerializable`
  classes, including generic serializers and named companions.

## Editor features and navigation

- **Shared declaration formatting:** hover, signature help, and
  generated library documents display platform nullability, mutable
  properties, extension receivers, modifiers, default-value markers,
  variadic parameters, and primitive arrays.
- **Documentation, overloads, and constructors:** hover and signature
  help display KDoc and Javadoc from attached library sources (including
  the JDK source archive). When a Kotlin call is ambiguous or has no
  applicable overload, go to definition offers the candidate overloads.
  Go to definition, find references, and signature help follow the
  selected constructor overload (including Java and library classes),
  and implicit default constructor calls lead to their class
  declarations.
- **Inlay hints:** show inferred types for locals, properties (including
  expression-bodied getters; a getter-only property can also declare its
  type on the getter), and expression-bodied functions, plus lambda
  receiver types (`this`) and multi-line lambda return labels (such as
  `^let`). Each kind has its own `vlie.inlayHints.*` setting.
- **Code lenses and color previews:** declarations show reference and
  implementation counts, and constant Android and Compose color calls
  (including unsigned Kotlin palettes) show color previews.
- **Java interop:** find references, rename, and call hierarchy span
  Java and Kotlin across property overrides, Java getters and setters,
  `internal` JVM names, and shared library archives.
