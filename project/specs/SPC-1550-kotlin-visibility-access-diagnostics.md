---
id: SPC-1550
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-5751, REQ-5752, REQ-5753, REQ-5754]
---

# Kotlin visibility and access diagnostics (theme 04)

## Status

| Field                | Value                                                                                                                                                          |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                                                                                                |
| Implemented codes    | **4** (`4 Error`, `0 Warning`, `0 Information`, `0 Hint`): `K04001`–`K04004`                                                                                   |
| Reserved codes       | **0**                                                                                                                                                          |
| Emitting crates      | `vlie-analysis` (`semantic/kotlin/visibility.rs`), `vlie-infer` (`walk/resolve.rs`, `walk/call.rs`, `walk/setter_access.rs`), `vlie-resolve` (`import_map.rs`) |

All 4 descriptors are declared in
`crates/vlie-common/src/diagnostics/kind.rs` with
`LevelRule::Fixed(Severity::Error)` and `Counterpart::Kotlinc`. Every
code has gold fixtures under
`tests/diagnostics/kotlin/04-visibility-and-access/`.

## Scope

Theme `04` (`visibility-and-access`) covers Kotlin access-control
violations detected after a symbol resolves: declarations exposing a
less-visible type (the `EXPOSED_*` family), inaccessible member or
top-level references, writes to a property with an inaccessible setter,
and references to an inaccessible type. The whole-catalog contract lives
in `SPC-1500`.

## Boundary

- Every Kotlin visibility stage (`vlie-infer` for `K04002`, `K04003` and
  `K04004`, and `vlie-analysis` for `K04004`) follows a
  resolve-then-flag policy matching Java's `REQ-4306`: invisible members
  and types remain bound and unpoisoned rather than falling through to
  unresolved-reference errors, so hover and go-to-definition keep
  working at rejected sites. This policy holds unless keeping invisible
  candidates bound causes Kotlin overload resolution to pick an
  inaccessible overload over a visible candidate that `kotlinc` selects
  (producing wrong downstream types — compare Java's JLS §15.12.2.1 /
  `REQ-2326` accessibility filtering in `SPC-1100`), or `kotlinc` drops
  invisible candidates before resolution so its diagnostics diverge from
  `K04002`.
- `K04001` runs in semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/visibility.rs`), as
  `K04004` does for the types a declaration writes. `K04002` and
  `K04003` need the receiver's type, so inference reports them.
- `K04002` emits from two stages:
- `vlie-infer` (`crates/vlie-infer/src/walk/resolve.rs`, `lib.rs`):
  `check_member_visible` (shared with Java `J04001`) reports
  inaccessible members of source top-level owners at resolved field
  accesses and calls (skipping `protected`), and the bare-name fallback
  reports private top-level functions and properties from other files.
- `vlie-resolve` (`crates/vlie-resolve/src/import_map.rs`):
  `resolve_kotlin_named_import` reports named imports targeting private
  top-level declarations in another file or internal ones of a
  non-friend module, and Java static members the file can't import.
- `K04004` runs in the `vlie-infer` walk
  (`crates/vlie-infer/src/walk/resolve.rs`, `lib.rs`) for bare and
  qualified type references; it is the Kotlin counterpart of Java
  `J04006`.

## Behaviour

Every code in this theme has `Error` severity and is non-configurable.

### K04001 ExposedVisibility

- **Trigger**: `KotlinExposedVisibilityCheck`
  (`crates/vlie-analysis/src/semantic/kotlin/visibility.rs`) inspects
  the types written in the header of every `KT_FUN_DECL`,
  `KT_PROPERTY_DECL`, `KT_CLASS_DECL`, `KT_OBJECT_DECL`,
  `KT_TYPEALIAS_DECL` and secondary constructor: return, parameter,
  property, receiver, supertype, type-parameter bound and `typealias`
  expansion, with the type arguments inside each. An iterative type walk
  includes annotated type heads, qualified type arguments, and function
  type components, excluding annotation and default-value expressions.
  It resolves each named head with `cx.resolve_type_ref_at` and reports
  when some code that can use the declaration can't use the type. Both
  sides combine the visibility of the declaration with those of the
  declarations around it, so `Container.Nested` of a private `Container`
  is private. A private type is exposed by any declaration that isn't
  private, an internal type by one that isn't internal, and a type
  `protected` in class `C` by one that is not `protected` in `C` or in a
  subclass of `C`. A private declaration exposes nothing. (`REQ-5751`)
- **Overrides**: an override that writes no visibility has the
  visibility of the member it overrides, found by name and signature as
  `SPC-1100` describes (`vlie_def::OverrideVisibilityIndex`), with
  `internal` kept. One visitor-local index maps declaration syntax to
  its source member location for the entire file.
- **Constructors**: a primary constructor's parameter is compared with
  the constructor's visibility, which is private for an enum or a sealed
  class. A `val` or `var` parameter that passes there is also compared
  with its property's visibility.
- **Supertypes**: a class is compared with the class it extends and an
  interface with the interfaces it extends. A class that implements a
  less visible interface exposes nothing.
- **Local declarations**: a function body, a lambda, an accessor, an
  initializer block, an object literal and a secondary constructor's
  body are local contexts, whose declarations, local classes included,
  expose nothing.
- **Containers**: the classes around a declaration are identified by
  their file and class path, so a member class named like an outer class
  doesn't stand for it.
- **Conditions and fixtures**, under
  `tests/diagnostics/kotlin/04-visibility-and-access/`:

  | Condition                                   | Fixtures                                                                         |
  | ------------------------------------------- | -------------------------------------------------------------------------------- |
  | Return, parameter, property, type argument  | `ExposedReturnType.kt`, `ExposedPropertyAndParam.kt`, `ExposedInTypeArgument.kt` |
  | Supertype of the same kind                  | `ExposedSupertypeKind.kt`                                                        |
  | Protected types and containers              | `ExposedProtectedType.kt`, `ProtectedExposureIsClean.kt`                         |
  | Namesake of an outer class among containers | `ExposureInNamesakeNestIsClean.kt`                                               |
  | Visibility inherited by overloads           | `ProtectedOverloadExposureIsClean.kt`, `OverrideVisibilityIndexIsClean.kt`       |
  | Annotated declaration types                 | `AnnotatedTypeVisibilityInLocalClass.kt`                                         |
  | Constructor parameters                      | `ExposedByConstructor.kt`                                                        |
  | Local declarations                          | `LocalDeclarationsExposeNothingIsClean.kt`                                       |

- **Message**:
  `"'{0}' exposes the {1} type '{2}', which is less visible than '{0}' itself. Widen '{2}', or reduce the visibility of '{0}'."`
- **Emission**: Semantic analysis (`vlie-analysis`).
- **Compiler ref**: `kotlinc` `EXPOSED_FUNCTION_RETURN_TYPE`,
  `EXPOSED_PROPERTY_TYPE`, `EXPOSED_PROPERTY_TYPE_IN_CONSTRUCTOR_ERROR`,
  `EXPOSED_PARAMETER_TYPE`, `EXPOSED_RECEIVER_TYPE`,
  `EXPOSED_SUPER_CLASS`, `EXPOSED_SUPER_INTERFACE`,
  `EXPOSED_TYPEALIAS_EXPANDED_TYPE`, `EXPOSED_TYPE_PARAMETER_BOUND`.

### K04002 InvisibleReference

- **Trigger**: A resolved member or top-level declaration is
  inaccessible from the use site (`REQ-5752`):
- **Type inference (`vlie-infer`)**: a member of any receiver, inferred,
  safe-called or implicit, is checked where its name is typed. `private`
  allows the declaring class and the classes inside it, `protected`
  those of its subclasses too, and `internal` the module and those that
  may read it: each source set it refines and the direct friends of
  each. A member function or property of a companion and a constructor
  are checked alike, and a private top-level declaration of another file
  is reported with that file's name, such as `'One.kt'`.
- **Import map (`vlie-resolve`)**: `resolve_kotlin_named_import` rejects
  a named import when every matched source top-level declaration is
  `private` in another file or `internal` to a module the file is no
  friend of. It also rejects a named import through a Java class, from
  source or a class file, when every static member it binds is
  `private`, or package-private in another package (an interface's
  members count only when private). One accessible overload makes the
  import legal, and a `protected` member imports. The import keeps its
  bindings, so later uses resolve. Uses of class-file members, and of
  `protected` Java source statics, get no access check.
- A call `x.p(…)` whose own member `p` is inaccessible takes an
  extension `p` in scope instead, including a member extension an
  enclosing class declares or inherits, and reports nothing. A private
  member is accessible in its declaring class and the classes nested
  there, and a companion object's in the class around it. `K04002`
  remains where no extension answers, for a function and for an invoked
  property alike. (`REQ-5752`)
- A field `x.name` that is inaccessible (private or package-private from
  another package, in source or in a class file) never hides an
  accessible inherited Kotlin property of the same name on a supertype
  or on another bound of a multi-bound type parameter or smart-cast
  intersection, while a declared Java instance field still hides an
  inherited Java field of its name. When no accessible member property
  exists across the receiver's member classes, `x.name` takes the
  property of a Java getter `getName()` the code can access, then an
  extension property, and reports nothing (`REQ-9917`, `REQ-9716`).
  Likewise, an inaccessible member or Java getter on an inner implicit
  receiver never shadows an accessible property, Java getter, or
  extension on an outer receiver or in lexical scope. When no accessible
  member property, getter, extension, or outer value answers, the access
  falls back to the nearest inaccessible candidate and reports `K04002`
  for source members (uses of class-file members get no Kotlin access
  check). The search includes declared extension receivers, enclosing
  classes and their inherited members, and local or anonymous class
  receivers. A Java `protected` member is accessible in its package too.
- **Message**:
  `"Cannot access '{0}': it is {1} in '{2}'. Widen its visibility, or move the access into scope."`
- **Emission**: Type inference (`vlie-infer`) and import map
  (`vlie-resolve`).
- **Compiler ref**: `kotlinc` `INVISIBLE_REFERENCE`.

### K04003 InvisibleSetter

- **Trigger**: `setter_access::check`
  (`crates/vlie-infer/src/walk/setter_access.rs`) runs on the target of
  every write that calls a setter: `=`, a compound assignment that
  writes back, `++` and `--`, through any receiver, a safe call's
  included, and of a top-level property named directly or through its
  package qualifier. It reports a readable property whose `private`,
  `protected` or `internal` setter is not visible there (`REQ-5753`).
  The private setter of a top-level property is visible in its own file,
  in every compilation that reads the file. An unreadable property
  reports `K04002` instead, so the two never double-report. `plusAssign`
  leaves the property as it is and isn't checked. A write to the
  property of a Java getter checks the setter paired with it, whose
  `private`, `protected` or package-private access, in source or in a
  class file, may hide it (`REQ-9971`). Where the getter is hidden too,
  the write reports `K04002` for it and no `K04003`.
- **Message**:
  `"Cannot assign to '{0}': its setter is {1} in '{2}'. Widen the setter visibility, or assign where the setter is visible."`
- **Emission**: Type inference (`vlie-infer`).
- **Compiler ref**: `kotlinc` `INVISIBLE_SETTER`.

### K04004 InaccessibleType

- **Trigger**: A type reference resolves to a declaration whose own
  `Visibility` is rejected by `vlie_resolve::is_visible` (`REQ-5754`).
  Two sites call `report_inaccessible_type`
  (`crates/vlie-infer/src/walk/resolve.rs`): `resolve_name_as_type_id`
  for a bare single-segment name, and `kotlin_classify_qualifier` for
  each non-leading segment of a dotted qualifier, reporting at most once
  per reference. Semantic analysis (`KotlinInaccessibleTypeCheck`)
  checks the types a declaration writes, and an `internal` typealias of
  a module this one can't read is hidden as a class is. A private
  top-level type is visible in its own file, in every compilation that
  reads the file. Inaccessible annotated types use the final identifier
  of the written qualified head, even inside local classes.
  `AnnotatedTypeVisibilityInLocalClass.kt` exercises these cases.
- **Message**:
  `"'{0}' has {1} access and cannot be used here. Widen its visibility, or reference it from within its declaring file."`
- **Emission**: Type inference (`vlie-infer`, surfaced via
  `type_diagnostics`) and semantic analysis (`vlie-analysis`) for
  written type references.
- **Compiler ref**: `kotlinc` `INVISIBLE_REFERENCE` (type position).

## Source suppression

A Kotlin `@Suppress("INVISIBLE_REFERENCE")` silences `K04002` and
`K04004` in its scope, and `@Suppress("INVISIBLE_SETTER")` silences
`K04003`; with `@file:` the scope is the whole file, imports included.
Resolution is unchanged: the reference binds the same declaration.
`SPC-0240` owns the matching rules (`REQ-3427`).

## Failure paths

- `K04001`: the declaration remains usable and analysis continues across
  all header positions.
- `K04002`: the resolved symbol binding is preserved without poisoning,
  so navigation and hover continue working at rejected sites. The
  `vlie-service` tests in
  `crates/vlie-service/tests/invisible_reference.rs` cover hover and go
  to definition on a `K04002`-flagged call to a `private` member of
  another class and on an `internal` member from another module, each
  answering with the declaration. They cover member accesses through a
  receiver.
- `K04003`: property reads remain valid and only the assignment is
  flagged.
- `K04004`: the reference keeps its resolved type without poisoning, so
  hover, navigation, and further member lookups continue.
- Following `SPC-1500`'s sound-subset policy, every check in this theme
  prefers under-reporting over false positives on compiling Kotlin code:
  whenever a receiver type, member lookup, subtype relationship, or
  cross-module `internal` boundary is undecidable, the check skips the
  access. Widening coverage to skipped cases requires decidable backing
  models (classpath member tables, workspace module identity, constant
  evaluation, and HIR-level inference) that introduce zero false
  positives against `kotlinc`.
