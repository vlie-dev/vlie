---
id: SPC-1843
artifact: spec
status: live
revised: 2026-12-31
states: [REQ-8962, REQ-8963, REQ-8964, REQ-8965, REQ-8966, REQ-8967]
---

# Java collections, arrays and optionals diagnostics (theme 43)

## Status

| Field                         | Value                                                                                                                                                                                                                                                                                                                                                                                           |
| ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme metadata                | Theme `43` (`Category::CollectionsArraysAndOptionals`), slug `collections-arrays-and-optionals`, directory `43-collections-arrays-and-optionals`, kind `ThemeKind::Advisory` (`crates/base/vlie-diagnostics/src/diagnostics/category.rs`), languages `[Java, Kotlin]`                                                                                                                           |
| Implemented codes (`kind.rs`) | `6` (`J43001 OptionalAsFieldOrParameterType`: `REQ-8962`; `J43002 ReturnsNullInsteadOfEmpty`: `REQ-8963`; `J43003 OptionalOfCollection`: `REQ-8964`; `J43004 NestedOptionalType`: `REQ-8965`; `J43005 OptionalAsCollectionElement`: `REQ-8966`; `J43006 MutableStaticFinalCollection`: `REQ-8967`), `6` gold fixtures for `J43001`, `5` for `J43002` and `3` each for `J43003` through `J43006` |
| Emitting crates               | `vlie-analysis-types-java` (`declared_types.rs`)                                                                                                                                                                                                                                                                                                                                                |

## Scope

Theme `43` (`Category::CollectionsArraysAndOptionals`,
`ThemeKind::Advisory`) holds Java advice about the declared types of
`java.util.Optional` and of collections and maps. Every code reads
declared types and the file's syntax only, so no flow analysis runs. The
whole-catalog contract lives in `SPC-1000`, and configurable lint
mechanics live in `SPC-0250`.

## Boundary

- `Category::CollectionsArraysAndOptionals` maps to theme number `43`,
  slug `collections-arrays-and-optionals`, directory name
  `43-collections-arrays-and-optionals`, and `ThemeKind::Advisory`.
- A user disables or re-levels the whole theme in `.vlie.toml` under
  `[lint.categories]` using its slug `collections-arrays-and-optionals`
  (`SPC-0770`). A `[lint.rules]` level for a code (`J43001` to `J43006`)
  or a matching `[lint.groups]` level (`correctness`,
  `java/correctness`, `java/advisories`, or `all-advisories`) turns it
  on, and a code turned on via `[lint.rules]` keeps its own level over
  its category's and group's; a category level turns none of them on
  (`SPC-0250`).
- Individual codes can be suppressed inline with
  `@SuppressWarnings("J43001")` or `// noinspection J43001`
  (`SPC-0240`).

## Behaviour

### Kind and defaults

Every diagnostic in theme `43` is an advisory (`ThemeKind::Advisory`,
`Counterpart::VlieOnly`) with no `javac` counterpart, is configurable,
and is off by default (`default = off`), because each convention flags
legitimate designs often (`REQ-3429`). The check gates itself on
`cx.check_enabled` for each of its six codes and walks the file only
when at least one is enabled, recording one execution per enabled code
(`REQ-3915`).

### Declared types

The check resolves each type as written at its position
(`SemanticContext::resolve_type_ref_at`) and classifies it as
`java.util.Optional`, an array, a collection or map, or anything else. A
type is a collection or map when it is `java.util.Collection` or
`java.util.Map` or inherits from either through its declared supertypes.
A type that does not resolve is of the last kind, so no code fires on
it.

### J43001 OptionalAsFieldOrParameterType

- **Rule**: A field, or a method or constructor parameter, whose
  declared type is `java.util.Optional` fires on the declared type
  (`REQ-8962`).
- **Exclusions**: A parameter of a method annotated `@Override`, or of
  one in a class or enum body that overrides a method of a supertype by
  name and parameter count, stays silent, because the method it
  overrides decides its type. `private` and `static` methods never
  override (JLS 8.4.8.1), including inside anonymous classes and
  enum-constant bodies. The supertype walk reads local classes' methods
  through HIR. These methods also count as source declarations for
  `J43002`. A parameter written with `...` or with dimensions after its
  name, and a field with dimensions after its name, is an array of
  `Optional`, which no code of the theme reads as `Optional`. A lambda
  parameter, a local variable, a catch parameter, a record component and
  an `Optional` return type never fire.
- **Level and message**: `Warning`.
  `"This declaration has type 'Optional', which is meant for return types only. Declare the contained type and handle absence at the boundary."`.

### J43002 ReturnsNullInsteadOfEmpty

- **Rule**: A `null` literal that a `return` statement yields in a
  method whose declared return type is an array, a collection or a map
  fires on the literal (`REQ-8963`). A return type written with
  dimensions after the parameter list is an array. The literal counts
  through parentheses and casts, either branch of a conditional, and
  each arrow result and `yield` of a switch expression.
- **Exclusions**: A method annotated `@Nullable`, `@CheckForNull` or
  `@NullableDecl`, whether the annotation names the method or the return
  type itself (`String @Nullable []`,
  `java.util.@Nullable List<String>`), stays silent, and so does one
  that overrides a method only a library declares or that is annotated
  `@Override` with no supertype method found. Anonymous classes,
  enum-constant bodies, and named types nested inside them resolve their
  own HIR class identities and override closures: `private`, `static`,
  and non-overriding instance methods never count as overrides,
  overrides of methods declared in this workspace's sources still report
  `J43002`, and only genuine overrides of library-declared methods stay
  silent. A `return null;` inside a lambda or a class declared in the
  body belongs to that lambda or class and is read for its own method
  only. A return type of any other kind never fires.
- **Level and message**: `Warning`.
  `"Returning null here makes callers of this {0}-returning method check for it. Return an empty {0} instead."`,
  where `{0}` is `array`, `collection` or `map`.

### J43003 OptionalOfCollection

- **Rule**: A type that names `java.util.Optional` with a type argument
  that is an array, a collection or a map fires on the type argument,
  and so does an explicit type argument of a call to an `Optional`
  method, as in `Optional.<List<String>>empty()` (`REQ-8964`).
- **Exclusions**: A type argument that inference supplies, as in
  `Optional.of(names)`, is not written in the file and is not read.
- **Level and message**: `Warning`.
  `"An 'Optional' of {0} adds a second way to say nothing, because the {0} can be empty. Drop the 'Optional'."`,
  where `{0}` is `array`, `collection` or `map`.

### J43004 NestedOptionalType

- **Rule**: A type that names `java.util.Optional` with a type argument
  that is `java.util.Optional` fires on that type argument (`REQ-8965`).
- **Level and message**: `Warning`.
  `"This 'Optional' holds another 'Optional', which is hard to reason about. Flatten it to one 'Optional'."`.

### J43005 OptionalAsCollectionElement

- **Rule**: A type that names a collection or map with a type argument
  that is `java.util.Optional` fires on the type argument, whether it is
  the element, key or value type (`REQ-8966`).
- **Exclusions**: A generic type that is neither a collection nor a map
  never fires.
- **Level and message**: `Warning`.
  `"'Optional' is a type argument of '{0}', where filtering absent values or a missing key expresses absence. Store the contained type."`,
  where `{0}` is the collection's simple name.

### J43006 MutableStaticFinalCollection

- **Rule**: A `static final` field, or a field of an interface or an
  annotation interface, which is implicitly `static final`, of a
  collection or map type whose declarator is initialized with a `new`
  expression of a collection or map class, and whose name the file uses
  only as the receiver of a call to `contains`, `containsAll`,
  `containsKey`, `containsValue`, `equals`, `forEach`, `get`,
  `getOrDefault`, `hashCode`, `indexOf`, `isEmpty`, `lastIndexOf`,
  `size`, `stream` or `toString`, or as the iterable of an enhanced
  `for` statement, fires on the initializer (`REQ-8967`). A qualified
  field access and parentheses around the receiver or iterable preserve
  its read-only use.
- **Exclusions**: Any other use of the name in the file, such as a
  mutating call, an argument, a return or a same-named local, keeps the
  field silent. So does an initializer that is not a `new` expression,
  such as `Collections.unmodifiableList(...)` or `List.of(...)`, and a
  `new` expression with an anonymous class body. Other files are not
  read.
- **Level and message**: `Hint`.
  `"The collection in '{0}' is never mutated in this file. Wrap it as unmodifiable, or build it with an immutable factory."`,
  where `{0}` is the field's name.

### Conditions

Each condition the code's rule has, and so each fixture the theme needs
(`REQ-9433`, `REQ-8916`). A near miss is a condition the rule accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.
The `off-by-default` fixture of each code is its positive source with
the code left at its default.

| Code     | Condition                           | What the fixture shows                                                                                                                                                                                                                  |
| -------- | ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J43001` | `optional-field-or-parameter`       | an `Optional` field, constructor parameter and method parameter, including enum and local base methods whose overrides (including with explicit `this` receiver parameters) stay silent                                                 |
| `J43001` | `optional-as-return-type`           | near miss: an `Optional` return type, overriding parameters with and without `@Override`, arrays of `Optional` by `...`, brackets and `[]` after the name, a record component, a catch parameter, a lambda parameter and a local        |
| `J43001` | `off-by-default`                    | near miss: the positive source with nothing enabled                                                                                                                                                                                     |
| `J43002` | `returns-null-for-container`        | `return null` from an array, a `List` and a `Map` method, a null through a conditional, a parenthesis, a cast and a switch expression, a `String f()[]` method, and an override of a source-declared method                             |
| `J43002` | `nullable-or-nested-return`         | near miss: methods annotated `@Nullable`, `@CheckForNull` and `@NullableDecl`, type-use `@Nullable` on an array and on a qualified `List`, a `String` method, a lambda, an anonymous class and an override of a library method          |
| `J43002` | `off-by-default`                    | near miss: the positive source with nothing enabled                                                                                                                                                                                     |
| `J43003` | `optional-of-container`             | an `Optional` of a `List`, of an array and of a `Map`, and `Optional.<List<String>>empty()`                                                                                                                                             |
| `J43003` | `optional-of-other-type`            | near miss: an `Optional` of a `String`, of a `StringBuilder` and of an `Object`, and a `List` of `Optional`, `Optional.<String>empty()` and an inferred `Optional.of(names)`                                                            |
| `J43003` | `off-by-default`                    | near miss: the positive source with nothing enabled                                                                                                                                                                                     |
| `J43004` | `optional-of-optional`              | an `Optional<Optional<...>>` field and return type                                                                                                                                                                                      |
| `J43004` | `optional-of-other-type`            | near miss: an `Optional` of a `String`, of an `Integer` and of a holder whose argument is an `Optional`                                                                                                                                 |
| `J43004` | `off-by-default`                    | near miss: the positive source with nothing enabled                                                                                                                                                                                     |
| `J43005` | `optional-collection-element`       | a `List`, a `Map` value and a `Set` of `Optional`                                                                                                                                                                                       |
| `J43005` | `optional-outside-collection`       | near miss: collections of other types, a bare `Optional` and a non-collection generic holding an `Optional`                                                                                                                             |
| `J43005` | `off-by-default`                    | near miss: the positive source with nothing enabled                                                                                                                                                                                     |
| `J43006` | `unmutated-static-final-collection` | a `static final` `List` and `Map` built with `new`, read only through `size` and `get`, one read by a `for` loop and one by `forEach`, and an interface constant                                                                        |
| `J43006` | `qualified-and-parenthesized-reads` | a qualified field read as the iterable of an enhanced for statement                                                                                                                                                                     |
| `J43006` | `mutated-or-immutable`              | near miss: a field filled in a static initializer, mutated by a qualified call or handed out, an unmodifiable wrapper, an instance field, a non-final field, a same-named local, a double-brace initializer and a `List.of` initializer |
| `J43006` | `off-by-default`                    | near miss: the positive source with nothing enabled                                                                                                                                                                                     |
| `J43001` | `suppressed-by-foreign-names`       | `@SuppressWarnings` with preferred Vlie name `optional` silences `J43001`                                                                                                                                                               |
| `J43002` | `suppressed-by-foreign-names`       | `@SuppressWarnings` with preferred Vlie name `return-empty-collection` and foreign aliases (`PZLA`, `java:S1168`) silences `J43002` while keeping unrelated enabled diagnostics (`J32002`) visible                                      |

## Failure paths

- **Unresolved types**: A type that does not resolve classifies as none
  of the three kinds, so a file missing its imports reports nothing from
  theme `43`; the unresolved name reports `J06007` instead.
- **Parse errors**: The check reads the recovered tree, and a
  declaration the parser dropped has no type to classify.
- **Conservative name matching**: `J43006` reads identifier names rather
  than resolved symbols, so a local or parameter sharing the field's
  name keeps the field silent and errs toward no report.
