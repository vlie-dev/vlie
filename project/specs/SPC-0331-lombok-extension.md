---
id: SPC-0331
artifact: spec
status: live
revised: 2026-12-31
states: [REQ-1443, REQ-1446, REQ-1449, REQ-5869, REQ-6218]
---

# Lombok extension (`extensions/lombok/`)

## Status

| Aspect         | Current state                                                                                                                                                                                                          |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented** — Bundled in `vlie-extension-starlark::BUNDLED` at version `1.5.0` (extension API `>=1.5, <2.0`), running on Java compilations where Lombok's annotation processor is active.                          |
| Owning files   | `extensions/lombok/vlie-extension.toml`, `extensions/lombok/lombok.star`; listed by `StarlarkHost`, installed by `vlie-workspace`, and evaluated through `ExtensionHost` by `vlie-declaration-index/src/extensions.rs` |

## Scope

This specification defines the bundled Lombok 1.18 processor plugin:
what synthetic members, modifier and type changes, inference facts,
diagnostics, and `lombok.config` semantics it produces for a Java class
to match `javac` with Lombok on the processor path (`REQ-1443`,
`REQ-5869`). The Starlark runtime, manifest parser, sandbox, and Salsa
query pipeline that execute it live in `SPC-0330`.

## Boundary

| Reads                                                                    | Produces                                                  | Feeds                                                                     |
| ------------------------------------------------------------------------ | --------------------------------------------------------- | ------------------------------------------------------------------------- |
| One Java class's `cls` struct and its `lombok.config` chain (`SPC-0330`) | Synthetic members, `modify` changes, facts, and `report`s | `vlie_extension_declarations::java_declarations`, and every Java consumer |

The extension lives in `extensions/lombok/` and is compiled into the
`vlie` binary via `vlie_extension_starlark::BUNDLED`. Its manifest
(`extensions/lombok/vlie-extension.toml`) declares:

- `id = "lombok"`, `version = "1.5.0"`, `api = ">=1.5, <2.0"`,
  `kinds = ["plugin"]`
- `entry = "lombok.star"`, `config = ["lombok.config"]`,
  `config_import = "import"`
- `processor = "lombok.launch.AnnotationProcessorHider$AnnotationProcessor"`
- `library = "org.projectlombok:lombok"`,
  `library_versions = ">=1.18.0, <1.19.0"` (parsed and validated by
  `Manifest::parse`; activation checks `processor`)

Activation follows `SPC-0330` (`REQ-1446`). A trusted project can
override the bundled extension by placing its own extension with
`id = "lombok"` under `.vlie/extensions/`.

## Behaviour

### Annotation recognition and participating fields

An annotation matches Lombok only when its `qualified_name` resolves to
`lombok.<Name>`, `lombok.experimental.<Name>`,
`lombok.extern.<library>.<Name>`, or a nested annotation such as
`lombok.Builder.Default` or `lombok.Locked.Read` (via explicit
qualification, single-type import, or wildcard import). An unqualified,
unimported simple name is never treated as Lombok's.

A class field participates in member generation when it is non-`static`
and its name does not start with `$`. Only `lombok.NonNull` marks a
field required. For a `record`, record components stand in for fields
for `@Builder`, `@With`, and `@WithBy` (each treated as `private final`
with `has_initializer = false`).

Accessor naming upper-cases the first character of the field name (after
any `@Accessors` prefix stripping). A primitive `boolean` field whose
name starts with `is` followed by an upper-case letter drops the `is`
prefix for setters and withers (`isOpen` yields `isOpen`,
`setOpen(...)`, `withOpen(...)`), while a boxed `Boolean` field keeps it
(`getIsBoxed`).

### Configuration (`lombok.config`)

The plugin reads `cls.config` nearest directory first, flattening each
file's `imports` before the file's own lines (`REQ-1498`), and stops
after the first file setting `config.stopBubbling = true`. Remaining
files are applied farthest-first so nearer files win. Keys are matched
case-insensitively and support `=`, `+=`, `-=`, `clear <key>`,
`import <path>`, `#` comments, and blank lines. In `vlie lsp`, changes
to `lombok.config` or imported files reload live without restart
(`REQ-1497`).

| Key                                                                        | Effect                                                                                                                                                              |
| -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lombok.accessors.fluent`, `.chain`, `.makeFinal`, `.prefix`               | Default `@Accessors` settings (`fluent` implies `chain` unless `chain` is explicitly set; `makeFinal` marks getters, setters, and withers `final`)                  |
| `lombok.accessors.capitalization`                                          | `"beanspec"` leaves the first letter lower-case when the second letter is upper-case (`uRL` -> `getuRL`)                                                            |
| `lombok.getter.noIsPrefix`                                                 | Generates `getX` instead of `isX` for `boolean` fields                                                                                                              |
| `lombok.log.fieldName`, `lombok.log.fieldIsStatic`                         | Logger field name (default `"log"`) and whether it is `static` (default `true`)                                                                                     |
| `lombok.log.custom.declaration`                                            | Logger type for `@CustomLog` (first space-delimited word); unset emits `J33059`                                                                                     |
| `lombok.fieldDefaults.defaultPrivate`, `lombok.fieldDefaults.defaultFinal` | Applies default `private` access to package-private fields and `final` to non-`@NonFinal` fields                                                                    |
| `lombok.builder.className`                                                 | Builder class name pattern for `@Builder` (`*` replaced by target name; default `"*Builder"`)                                                                       |
| `lombok.singular.auto`                                                     | `"false"` disables automatic English plural-to-singular stripping on `@Singular` and warns (`J33060`)                                                               |
| `lombok.noArgsConstructor.extraPrivate`                                    | Adds a `private` no-arg constructor to `@Data`/`@Value` classes with no explicit superclass and no no-arg constructor                                               |
| `lombok.fieldNameConstants.innerTypeName`, `.uppercase`                    | Default nested type name (default `"Fields"`) and `UPPER_SNAKE_CASE` constant names                                                                                 |
| `lombok.equalsAndHashCode.callSuper`, `lombok.toString.callSuper`          | `"warn"` (default for `equalsAndHashCode`; `"skip"` for `toString`) warns when a subclass omits `callSuper`                                                         |
| `lombok.jacksonized.jacksonVersion`                                        | `"2"`, `"3"`, or both; selects Jackson 2 (`com.fasterxml.jackson.*`) or Jackson 3 (`tools.jackson.*`) annotations; unset warns (`J33060`) and defaults to Jackson 2 |
| `lombok.<feature>.flagUsage`                                               | `"ERROR"` emits `J33059` and `"WARNING"` emits `J33060` at each use via `report` and `report_uses` (`REQ-1490`)                                                     |

General `flagUsage` keys (`lombok.anyConstructor`, `lombok.log`,
`lombok.experimental`) combine with each feature's own key, reporting
once at the higher severity (preferring the feature's own message on a
tie). `@Getter(lazy = true)` and `onMethod`/`onParam`/`onConstructor`
additionally check `lombok.getter.lazy.flagUsage` and
`lombok.onX.flagUsage`.

### Accessors and `onX` annotations

| Annotation                           | Generated member per participating field                                                                                                                                                                                                      |
| ------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `@Getter` (class or field)           | `T getX`, or `boolean isX` for primitive `boolean`; skipped on records                                                                                                                                                                        |
| `@Getter(lazy = true)` (field)       | `T getX`, and `modify` changes the field's type to `java.util.concurrent.atomic.AtomicReference<Object>`; emits `J33059` if the field is not `private final`                                                                                  |
| `@Setter` (class or field)           | `void setX(T x)` (or returns `C` when `chain = true`) for non-final fields; skipped on records                                                                                                                                                |
| `@With` / `@Wither` (class or field) | `C withX(T x)` on classes and records; skips initialized `final` fields (warning `J33060` on field-level `@With`)                                                                                                                             |
| `@WithBy` (class or field)           | `C withXBy(F transformer)` where `F` is `IntUnaryOperator` (`int`/`char`/`byte`/`short`), `LongUnaryOperator` (`long`), `DoubleUnaryOperator` (`double`/`float`), `UnaryOperator<Boolean>` (`boolean`), or `Function<? super T, ? extends T>` |

- Field-level access (`AccessLevel.PUBLIC`, `PROTECTED`,
  `PACKAGE`/`MODULE`, `PRIVATE`, or `NONE` to suppress) overrides
  class-level access; default is `public`.
- `@Accessors` resolves field -> class -> `lombok.config`.
  `fluent = true` uses bare field names and enables `chain` unless
  explicitly disabled. `prefix` strips the first matching prefix
  (requiring a non-lowercase next char when the prefix ends in a letter)
  and warns (`J33060`) when no prefix matches.
- `onMethod_`, `onParam_`, and `onConstructor_` (as well as legacy
  `onMethod = @__({...})`) copy annotations onto the generated method,
  parameter, or constructor;
  `stripped_elements = ["onMethod_", "onParam_", "onConstructor_"]`
  suppresses annotation-element checks on those attributes.

### Class-level bundles and modifier changes

| Annotation                                    | Effects                                                                                                                                                                                                                                                                                                                                     |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `@Value`                                      | `modify`: class `final` (unless `@NonFinal`), participating fields `private` (if package-private and not `@PackagePrivate`) and `final` (unless `@NonFinal`). Members: getters, all-args constructor (unless a constructor or `@*ArgsConstructor` exists; package-private if `@Builder` is also present), `equals`, `hashCode`, `toString`. |
| `@Data`                                       | Members: getters, setters for non-final fields, required-args constructor (unless a constructor or `@*ArgsConstructor` exists), `equals`, `protected canEqual` (on non-final classes), `hashCode`, `toString`.                                                                                                                              |
| `@UtilityClass`                               | `modify`: class `final`, all fields, methods, and nested types `static`. Members: `private` no-arg constructor (if none declared).                                                                                                                                                                                                          |
| `@FieldDefaults(level = X, makeFinal = true)` | `modify`: participating package-private fields get access `X` (unless `@PackagePrivate`), and `final` (unless `@NonFinal`).                                                                                                                                                                                                                 |
| `@ToString` / `@EqualsAndHashCode`            | Adds `toString` / `equals(Object)`, `hashCode`, and `protected canEqual(Object)` (omitted on `final` classes). Skipped on records, enums, interfaces, and annotations.                                                                                                                                                                      |

### Constructors and field-initialization tracking

| Annotation                 | Parameters (in field order)                                                                                                   | Default access |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | -------------- |
| `@NoArgsConstructor`       | None                                                                                                                          | `public`       |
| `@AllArgsConstructor`      | Every participating assignable field                                                                                          | `public`       |
| `@RequiredArgsConstructor` | Every participating uninitialized field that is `final` (including via `@Value`/`@FieldDefaults`) or carries `lombok.NonNull` | `public`       |
| `@StandardException`       | ``, `(String)`, `(Throwable)`, `(String, Throwable)` for each signature not already declared                                  | `public`       |

Initialized `final` fields are excluded from constructor parameters and
builder setters unless annotated with `@Builder.Default`. `access` sets
visibility (`NONE` suppresses), and `staticName = "of"` makes the
constructor `private` and adds a `public static` factory method carrying
the class's type parameters.

Constructors added by `@NoArgsConstructor`, `@AllArgsConstructor`,
`@RequiredArgsConstructor`, `@Builder`, `@Value`, and `@Data` pass
`assigns` and `origin` (API 1.3) so `vlie-cfg-queries` checks blank
`final` field assignment (`J21001`/`J21002`) at the originating
annotation: `@NoArgsConstructor` assigns no fields unless `force = true`
(which assigns all non-static fields), and the other constructors assign
their parameter fields. `@UtilityClass`, `@StandardException`,
`@SuperBuilder`, and `extraPrivate` constructors leave `assigns = None`.

### Builders and `@Jacksonized`

- **`@Builder`** (on a class, record, constructor, or `static` method):
  adds `builder` (renamed by `builderMethodName`), nested
  `public static class <Name>Builder` with package-private no-arg
  constructor, per-field/parameter setters (supporting `setterPrefix`),
  `build` (renamed by `buildMethodName`), and `toString`; optional
  `toBuilder` when `toBuilder = true`; package-private all-args
  constructor on a class with no declared/annotated constructors; and
  `private static T $default$x` for `@Builder.Default` fields.
- **`@Singular`**: replaces a collection or map setter with singular
  adder, bulk collection/map adder (using `? extends` wildcards), and
  `clear<Name>` for standard JDK and Guava `Immutable*` list/set/map
  types. Automatic singularization strips `ies -> y` or trailing `s`
  unless `lombok.singular.auto = false`.
- **`@SuperBuilder`**: adds `protected C(CBuilder<?, ?> b)` and nested
  `public static abstract class CBuilder<..., C extends CType, B extends CBuilder<..., C, B>>`
  (extending `Super.SuperBuilder<..., C, B>` when `cls.superclass` is
  present; type variable names `C` and `B` avoid collisions with
  `cls.name`, type parameters, and field type names via numeric suffixes
  `C2`, `B2`, ...), with public no-arg constructor, setters, optional
  `$fillValuesFrom` / `$fillValuesFromInstanceIntoBuilder` for
  `toBuilder = true`, `protected abstract B self`,
  `public abstract C build`, and `toString`. Non-abstract classes
  additionally gain `private static final class CBuilderImpl` (or
  package-private with `@Jacksonized`), `builder`, and optional
  `toBuilder`.
- **`@Jacksonized`** (with class-level `@Builder` or concrete
  `@SuperBuilder`): appends
  `@JsonDeserialize(builder = C.<Builder>.class)` to the class via
  `modify`, `@JsonPOJOBuilder` plus copied Jackson class annotations to
  the builder class, and copied Jackson field annotations to each
  builder setter.

### Other generated members and facts

| Feature                                                                                                | Output                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `@Log`, `@Slf4j`, `@XSlf4j`, `@Log4j`, `@Log4j2`, `@CommonsLog`, `@JBossLog`, `@Flogger`, `@CustomLog` | `private static final <Logger> log` (name and `static` configurable via `lombok.config`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `@FieldNameConstants`                                                                                  | Nested `public static final class Fields` (or `enum` when `asEnum = true`) with `public static final String` constant variables (`constant = field.name`, `REQ-5869`) or enum constants; respects `Exclude`, `Include`, `onlyExplicitlyIncluded`, `innerTypeName`, `level`, and `lombok.fieldNameConstants.uppercase`. When `lombok.fieldNameConstants.uppercase = true` maps two fields to the same constant name (`extensions/lombok/lombok.star:910-919`), only the first field generates the constant (holding that first field's name as its `constant` value), matching Lombok 1.18.48 |
| `@Synchronized`, `@Locked`, `@Locked.Read`, `@Locked.Write`                                            | Private final `$lock` / static `$LOCK` field of type `Object`, `Lock`, or `ReadWriteLock` when no explicit lock field name is given                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `@Tolerate`                                                                                            | Excludes the annotated method from the class's existing-method clash check (case-insensitive name + arity)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `lombok.val`, `lombok.var`, `lombok.experimental.var`                                                  | Registered in `local_types` as `"final"` (`val`) and `"mutable"` (`var`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `@Helper`                                                                                              | Registered in `helpers` (`["lombok.experimental.Helper"]`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `@SneakyThrows`                                                                                        | `sneaky_throws(slot, types)` per annotated method/constructor                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `@ExtensionMethod`                                                                                     | `extension_methods(types, suppress_base_methods)`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `@Delegate` (`lombok.Delegate` and `lombok.experimental.Delegate`)                                     | `delegate(field, types, excludes)`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `@Cleanup`, `@NonNull` (on parameters)                                                                 | No synthetic members; checked only by `flagUsage` (`report_uses`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |

Lombok's `@Generated` and similar marker annotations on generated
members are omitted because no Vlie stage reads them.

### Skipping, causes, and verification

- **Existing-member clash**: generated methods are skipped when the
  class already declares a non-`@Tolerate` method with the same name
  (case-insensitive) and parameter count. Explicit constructor
  annotations (`@NoArgsConstructor`, `@AllArgsConstructor`,
  `@RequiredArgsConstructor`) always generate their constructor.
- **Causes (`REQ-1449`)**: getters, setters, withers, `@WithBy` methods,
  builder setters, `@Singular` adders/clearers, `$default$` methods, and
  `@FieldNameConstants` fields/constants set `cause = field.name`; all
  other members set `cause = None` (class declaration).
- **Verification**: covered by `javac 27.0.1.1` + Lombok `1.18.48`, and
  `javac 25.0.5` + Lombok `1.18.46` at release 25, recorded-verdict gold
  fixtures (`//! processors: lombok`, across `J04001`, `J06005`,
  `J07001`, `J08001`, `J11001`, `J13007`, `J13008`, `J13011`, `J14008`,
  `J15028`, `J21001`, `J21002`, `J21004`, `J21006`, `J23001`, `J30002`,
  `J33059`, `J33060`) and the `vlie-lsp` session test
  `a_changed_lombok_config_applies_without_a_restart`.

### Static-field accessors, record-component `@Delegate`, and body-class `@SneakyThrows`

- **Static-field accessors:** Field-level `@Getter` and `@Setter` on a
  `static` field generate static accessors that are never `final` and
  never return `this` regardless of `@Accessors`; `@Getter(lazy = true)`
  on a static field generates a static getter and rewrites the field
  type to `AtomicReference<Object>` (suppressing the field initializer).
- **Record-component `@Delegate`:** `@Delegate` on a record component
  delegates the component type's methods onto the record as on a regular
  field.
- **Anonymous and local class `@SneakyThrows`:** The Lombok extension
  registers `sneaky_throws_annotations = ["lombok.SneakyThrows"]` (API
  1.5.0) so `@SneakyThrows` (simple or qualified, with single or array
  class literals) exempts methods and constructors inside anonymous and
  local classes from `J23001`.

## Failure paths

- Any Starlark runtime error, budget overrun, or invalid output follows
  `SPC-0330`: the class receives no Lombok members, modifier changes, or
  facts and reports `J33058 ExtensionFailed`.
- Unreadable or over-limit `lombok.config` or imported configuration
  files are skipped and logged by `vlie-workspace`, leaving the
  remaining configuration files in effect.
