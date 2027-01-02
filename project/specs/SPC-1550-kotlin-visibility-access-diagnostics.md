---
id: SPC-1550
artifact: spec
status: live
revised: 2026-12-30
states: [REQ-5751, REQ-5752, REQ-5753, REQ-5754]
---

# Kotlin visibility and access diagnostics (theme 04)

## Status

| Field                | Value                                                                                                                                                                                                                                                                                                                               |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                                                                                                                                                                                                                                                                     |
| Implemented codes    | **4** (`4 Error`, `0 Warning`, `0 Information`, `0 Hint`): `K04001`–`K04004`                                                                                                                                                                                                                                                        |
| Reserved codes       | **0**                                                                                                                                                                                                                                                                                                                               |
| Emitting crates      | `vlie-analysis-declarations-kotlin` (`semantic/visibility.rs`), `vlie-inference-receiver-lookup` (`lib.rs`), `vlie-inference-member-attribution` (`call.rs`), `vlie-inference-expression-disambiguation` (`callable_ref_mod.rs`), `vlie-inference-candidate-mapping` (`setter_access.rs`), `vlie-name-resolution` (`import_map.rs`) |

All 4 descriptors are declared in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs` with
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

- Every Kotlin visibility stage (`vlie-inference-bodies` for `K04002`,
  `K04003` and `K04004`, and `vlie-analysis` for `K04004`) follows a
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
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/visibility.rs`),
  as `K04004` does for the types a declaration writes. `K04002` and
  `K04003` need the receiver's type, so inference reports them.
- `K04002` emits from two stages:
- `vlie-inference-bodies`
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`, `lib.rs`):
  `check_member_visible` (shared with Java `J04001`) reports
  inaccessible members of source top-level owners at resolved field
  accesses and calls (skipping `protected`), and the bare-name fallback
  reports private top-level functions and properties from other files.
- `vlie-formatter` (`kotlin/mod.rs`): `resolve_kotlin_named_import`
  reports named imports targeting inaccessible source or compiled
  top-level declarations (`private`, non-friend `internal`, and
  cross-package Java `package-private`), and Java static members the
  file can't import.
- `K04004` runs in the `vlie-inference-bodies` walk
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`, `lib.rs`)
  for bare and qualified type references; it is the Kotlin counterpart
  of Java `J04006`.

## Behaviour

Every code in this theme has `Error` severity and is non-configurable.

### K04001 ExposedVisibility

- **Trigger**: `KotlinExposedVisibilityCheck`
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/visibility.rs`)
  inspects the types written in the header of every `KT_FUN_DECL`,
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
- Annotated declaration types and function-type parameters are also
  covered by `AnnotatedTypeVisibilityInLocalClass.kt`,
  `AnnotatedTypeRef_exposed_parameter.kt`, and
  `AnnotatedTypeRef_inaccessible_parameter.kt`.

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
- **Type inference (`vlie-inference-bodies`)**: a member of any
  receiver, inferred, safe-called or implicit, is checked where its name
  is typed. `private` allows the declaring class and the classes inside
  it, `protected` those of its subclasses too, and `internal` the module
  and those that may read it: each source set it refines and the direct
  friends of each. A member function or property of a companion and a
  constructor are checked alike — a direct creation call to a
  `protected` constructor outside its declaring class and subclasses
  reports `K04002`, while a supertype constructor call in a subclass or
  object expression is allowed — and a private top-level declaration of
  another file is reported with that file's name, such as `'One.kt'`.
- A callable reference to a class constructor keeps its inaccessible
  declarations for access reporting when no visible callable candidate
  answers. This applies to unqualified references, nested constructors
  and bound inner constructors. A protected Kotlin constructor can be
  referenced from its declaring class or a subclass.
- **Import map (`vlie-name-resolution`)**: `resolve_kotlin_named_import`
  rejects a named import when every matched source or compiled
  (class-file) top-level declaration is `private` outside its declaring
  file, `internal` to a non-friend module or archive, or a cross-package
  Java `package-private` class (checked through `visible_by_origin` and
  `is_visible`). It also rejects a named import through a Java class,
  from source or a class file, when every static member it binds is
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
  property alike. The call of a value whose class has an inaccessible
  `invoke` follows the same rule: an accessible function of the name or
  an extension `invoke` takes the call, and otherwise `K04002` names
  `invoke`. An accessible declaration on one intersection bound also
  takes precedence over an inaccessible declaration of the same
  signature on another bound. (`REQ-5752`)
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
- **Emission**: Type inference (`vlie-inference-bodies`) and import map
  (`vlie-name-resolution`).
- **Compiler ref**: `kotlinc` `INVISIBLE_REFERENCE`.

### K04003 InvisibleSetter

- **Trigger**: `setter_access::check`
  (`crates/infer/vlie-inference-candidate-mapping/src/setter_access.rs`)
  runs on the target of every write that calls a setter: `=`, a compound
  assignment that writes back, `++` and `--`, through any receiver, a
  safe call's included, and of a top-level property named directly or
  through its package qualifier. It reports a readable property whose
  `private`, `protected` or `internal` setter is not visible there
  (`REQ-5753`). The private setter of a top-level property is visible in
  its own file, in every compilation that reads the file. An unreadable
  property reports `K04002` instead, so the two never double-report.
  `plusAssign` leaves the property as it is and isn't checked. A write
  to the property of a Java getter checks the setter paired with it,
  whose `private`, `protected` or package-private access, in source or
  in a class file, may hide it (`REQ-9971`). Where the getter is hidden
  too, the write reports `K04002` for it and no `K04003`.
- **Compiler release**: The write of a compound assignment, `++` or `--`
  is reported for a compiler from 2.0.10 on, and `=` for every one
  (SPC-0180).
- **Message**:
  `"Cannot assign to '{0}': its setter is {1} in '{2}'. Widen the setter visibility, or assign where the setter is visible."`
- **Emission**: Type inference (`vlie-inference-bodies`).
- **Compiler ref**: `kotlinc` `INVISIBLE_SETTER`.

### K04004 InaccessibleType

- **Trigger**: A type reference resolves to a declaration whose own
  `Visibility` is rejected by `vlie_resolve::visible_by_origin`
  (`REQ-5754`). The visibility of a class-file declaration is read
  through the referencing file's compilation view, including private
  member types, package-private types outside their package, and
  internal types outside friend archives. Two sites call
  `report_inaccessible_type`
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`):
  `resolve_name_as_type_id` for a bare single-segment name, and
  `kotlin_classify_qualifier` for each non-leading segment of a dotted
  qualifier, reporting at most once per reference. Semantic analysis
  (`KotlinInaccessibleTypeCheck`) checks the types a declaration writes
  using their named shapes under type-use annotations, including a
  qualified type within a function type, and checks written annotation
  classifiers. The visibility of a typealias applies to the alias
  itself, including one of a function type or annotation class, in both
  source and compiled declarations. A private top-level type is visible
  in its own file, in every compilation that reads the file.
  Inaccessible annotated types use the final identifier of the written
  qualified head, even inside local classes.
  `AnnotatedTypeVisibilityInLocalClass.kt` exercises these cases.
- **Message**:
  `"'{0}' has {1} access and cannot be used here. Widen its visibility, or reference it from within its declaring file."`
- **Emission**: Type inference (`vlie-inference-bodies`, surfaced via
  `type_diagnostics`) and semantic analysis (`vlie-analysis`) for
  declaration type positions.
- **Compiler ref**: `kotlinc` `INVISIBLE_REFERENCE` (type position).

### `quickfix` code actions

No diagnostic in this theme has a single evident edit: the correct
visibility or access site depends on the declaration's intended API.

### Conditions

Each named condition has a fixture that targets it (`REQ-9433`). The
kind states the branch, valid boundary, missing fact, classpath case,
recovery path, or language gate that the fixture checks (`REQ-3435`).

| Code     | Condition                                                             | Kind         | What the fixture shows                                                                                                                           |
| -------- | --------------------------------------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `K04001` | `companion-container`                                                 | `fires`      | A protected function in a companion exposes a type protected in the enclosing class.                                                             |
| `K04001` | `internal-type-in-a-protected-member`                                 | `fires`      | A protected member returns an internal type that callers of the protected member may not see.                                                    |
| `K04001` | `private-type-in-a-protected-member`                                  | `fires`      | A protected member returns a private top-level type.                                                                                             |
| `K04001` | `protected-type-in-a-public-member`                                   | `fires`      | A public member exposes a protected nested class in its parameter.                                                                               |
| `K04001` | `protected-type-in-an-internal-member`                                | `fires`      | An internal function exposes a protected nested class to unrelated classes in the module.                                                        |
| `K04001` | `unrelated-container`                                                 | `fires`      | A protected member in a different enclosing class exposes the first class's protected nested type.                                               |
| `K04001` | `class-in-a-private-class`                                            | `fires`      | A public function exposes a public nested class of a private enclosing class.                                                                    |
| `K04001` | `superclass`                                                          | `fires`      | A class extends a less visible class.                                                                                                            |
| `K04001` | `superinterface`                                                      | `fires`      | An interface extends a less visible interface.                                                                                                   |
| `K04001` | `enum-property`                                                       | `fires`      | A public property of an enum exposes an internal type even though its constructor is private.                                                    |
| `K04001` | `public-constructor`                                                  | `fires`      | A public primary constructor takes a private parameter type.                                                                                     |
| `K04001` | `secondary-constructor`                                               | `fires`      | A public secondary constructor takes a private parameter type.                                                                                   |
| `K04001` | `the-parameter-is-public`                                             | `fires`      | A public constructor parameter exposes a private type even if the corresponding property is private.                                             |
| `K04001` | `the-property-is-public`                                              | `fires`      | A private constructor takes a private type through a public property parameter; the property exposes it.                                         |
| `K04001` | `exposed-by-constructor`                                              | `recovery`   | Constructor and property visibility are checked independently across declarations in one file.                                                   |
| `K04001` | `nested-type-argument`                                                | `fires`      | A type argument inside an exposed type is less visible than the declaration.                                                                     |
| `K04001` | `property-and-parameter`                                              | `fires`      | A public property or parameter exposes a less visible type.                                                                                      |
| `K04001` | `return-and-parameter`                                                | `fires`      | A public function exposes a private type in both its parameter and return positions.                                                             |
| `K04001` | `internal-type-and-supertype`                                         | `fires`      | A public class extends a private class, and a public function exposes an internal parameter and return type.                                     |
| `K04001` | `exposure-in-namesake-nest`                                           | `near-miss`  | A protected function in a nested class exposes its own protected type even when another nested classifier has the outer class's name.            |
| `K04001` | `local-declarations-expose-nothing`                                   | `near-miss`  | Declarations inside function, accessor, initializer, lambda, and constructor bodies expose no type outside their local context.                  |
| `K04001` | `protected-exposure`                                                  | `near-miss`  | A protected member of the declaring class or a subclass exposes a protected type accessible to the same callers.                                 |
| `K04001` | `protected-overload-exposure`                                         | `near-miss`  | Overrides inherit the protected visibility of the selected overload, including vararg and generic signatures.                                    |
| `K04001` | `matching-visibility`                                                 | `near-miss`  | A declaration with equal or narrower visibility than the types in its header is legal.                                                           |
| `K04001` | `public-binary-type`                                                  | `binary`     | A public Kotlin signature returns the public JDK type `java.time.Instant`.                                                                       |
| `K04001` | `unknown-signature-type`                                              | `unknown`    | The signature type cannot resolve; only the underlying missing name or type is reported.                                                         |
| `K04001` | `extension-receiver`                                                  | `fires`      | A public extension declares a private receiver type.                                                                                             |
| `K04001` | `typealias-expansion`                                                 | `fires`      | A public typealias expands to a private type.                                                                                                    |
| `K04001` | `type-parameter-bound`                                                | `fires`      | A public type parameter has a private upper bound.                                                                                               |
| `K04001` | -                                                                     | `gate`       | The rule has no language-level or feature check.                                                                                                 |
| `K04002` | `private-top-level-function-call`                                     | `fires`      | A private top-level function is called from another file of its package.                                                                         |
| `K04002` | `private-top-level-import`                                            | `fires`      | A named import targets a private top-level declaration in another file.                                                                          |
| `K04002` | `java-package-private-class-import`                                   | `fires`      | A named import targets a package-private Java class from another package.                                                                        |
| `K04002` | `private-top-level-property-read`                                     | `fires`      | A private top-level property is read from another file of its package.                                                                           |
| `K04002` | `object-literal`                                                      | `fires`      | The name resolves in the object literal case, but the resolved declaration is inaccessible.                                                      |
| `K04002` | `private-callable-constructor`                                        | `fires`      | An unqualified constructor reference resolves only to private constructors outside their declaring class.                                        |
| `K04002` | `private-nested-callable-constructor`                                 | `fires`      | An unbound nested constructor reference resolves only to inaccessible private constructors.                                                      |
| `K04002` | `private-inner-callable-constructor`                                  | `fires`      | A bound inner constructor reference resolves only to inaccessible private constructors.                                                          |
| `K04002` | `protected-callable-constructor`                                      | `fires`      | A constructor reference outside a protected constructor's class and subclasses cannot access it.                                                 |
| `K04002` | `accessible-callable-constructor`                                     | `near-miss`  | A visible overload, a reference inside the declaring class, or a protected constructor reference in a subclass resolves cleanly.                 |
| `K04002` | `only-constructor`                                                    | `fires`      | The name resolves in the only constructor case, but the resolved declaration is inaccessible.                                                    |
| `K04002` | `supertype-call`                                                      | `fires`      | The name resolves in the supertype call case, but the resolved declaration is inaccessible.                                                      |
| `K04002` | `the-one-that-takes-the-argument`                                     | `fires`      | The name resolves in the the one that takes the argument case, but the resolved declaration is inaccessible.                                     |
| `K04002` | `private-extension-of-another-file`                                   | `fires`      | The name resolves in the private extension of another file case, but the resolved declaration is inaccessible.                                   |
| `K04002` | `internal-extension-of-another-module`                                | `fires`      | The name resolves in the internal extension of another module case, but the resolved declaration is inaccessible.                                |
| `K04002` | `not-a-kotlinc-name-of-the-error`                                     | `fires`      | The name resolves in the not a kotlinc name of the error case, but the resolved declaration is inaccessible.                                     |
| `K04002` | `extension-beside-hidden-member`                                      | `near-miss`  | The extension beside hidden member access finds an accessible declaration.                                                                       |
| `K04002` | `extension-beside-inaccessible-member`                                | `near-miss`  | The extension beside inaccessible member access finds an accessible declaration.                                                                 |
| `K04002` | `extension-beside-private-property`                                   | `near-miss`  | The extension beside private property access finds an accessible declaration.                                                                    |
| `K04002` | `inaccessible-function-typed-property-call`                           | `fires`      | The name resolves in the inaccessible function typed property call case, but the resolved declaration is inaccessible.                           |
| `K04002` | `inaccessible-type-bare-reference`                                    | `fires`      | The name resolves in the inaccessible type bare reference case, but the resolved declaration is inaccessible.                                    |
| `K04002` | `inaccessible-type-recovery-continues`                                | `fires`      | The name resolves in the inaccessible type recovery continues case, but the resolved declaration is inaccessible.                                |
| `K04002` | `internal-across-modules`                                             | `fires`      | The name resolves in the internal across modules case, but the resolved declaration is inaccessible.                                             |
| `K04002` | `internal-from-friend`                                                | `near-miss`  | The internal from friend access finds an accessible declaration.                                                                                 |
| `K04002` | `internal-from-friends-ancestor`                                      | `near-miss`  | The internal from friends ancestor access finds an accessible declaration.                                                                       |
| `K04002` | `internal-members-across-modules`                                     | `fires`      | The name resolves in the internal members across modules case, but the resolved declaration is inaccessible.                                     |
| `K04002` | `internal-through-refined-friend`                                     | `near-miss`  | The internal through refined friend access finds an accessible declaration.                                                                      |
| `K04002` | `invisible-getter-of-java-property`                                   | `fires`      | The name resolves in the invisible getter of java property case, but the resolved declaration is inaccessible.                                   |
| `K04002` | `invisible-internal-across-compilations`                              | `fires`      | The name resolves in the invisible internal across compilations case, but the resolved declaration is inaccessible.                              |
| `K04002` | `record-component-accessor`                                           | `near-miss`  | The public component accessor answers a record property read in source and bytecode.                                                             |
| `K04002` | `invisible-java-field-without-getter`                                 | `fires`      | The name resolves in the invisible java field without getter case, but the resolved declaration is inaccessible.                                 |
| `K04002` | `invisible-private-from-other-class`                                  | `fires`      | The name resolves in the invisible private from other class case, but the resolved declaration is inaccessible.                                  |
| `K04002` | `invisible-private-through-inferred-receiver`                         | `fires`      | The name resolves in the invisible private through inferred receiver case, but the resolved declaration is inaccessible.                         |
| `K04002` | `invisible-private-via-param`                                         | `fires`      | The name resolves in the invisible private via param case, but the resolved declaration is inaccessible.                                         |
| `K04002` | `invisible-protected-from-unrelated`                                  | `fires`      | The name resolves in the invisible protected from unrelated case, but the resolved declaration is inaccessible.                                  |
| `K04002` | `intersection-visible`                                                | near-miss    | The visible declaration of the same method signature on an intersection bound answers before the inaccessible declaration.                       |
| `K04002` | `suppressed-by-file`                                                  | `suppressed` | Invisible reference suppressed by file is silent within the suppression scope.                                                                   |
| `K04002` | `java-protected-member-from-same-package`                             | `near-miss`  | The java protected member from same package access finds an accessible declaration.                                                              |
| `K04002` | `unknown-receiver`                                                    | `unknown`    | Private extension is no candidate for an unknown receiver does not add a diagnostic for an unresolved input.                                     |
| `K04002` | `private-java-field-access-siblings`                                  | `fires`      | The name resolves in the private java field access siblings case, but the resolved declaration is inaccessible.                                  |
| `K04002` | `private-java-field-does-not-hide-kotlin-property`                    | `fires`      | The name resolves in the private java field does not hide kotlin property case, but the resolved declaration is inaccessible.                    |
| `K04002` | `private-java-field-hides-inherited-java-field`                       | `fires`      | The name resolves in the private java field hides inherited java field case, but the resolved declaration is inaccessible.                       |
| `K04002` | `private-java-field-multi-bound-receiver`                             | `fires`      | The name resolves in the private java field multi bound receiver case, but the resolved declaration is inaccessible.                             |
| `K04002` | `private-java-field-on-inner-receiver-does-not-shadow-outer-property` | `fires`      | The name resolves in the private java field on inner receiver does not shadow outer property case, but the resolved declaration is inaccessible. |
| `K04002` | `private-member-on-inner-receiver-siblings`                           | `fires`      | The name resolves in the private member on inner receiver siblings case, but the resolved declaration is inaccessible.                           |
| `K04002` | `private-members`                                                     | `fires`      | The name resolves in the private members case, but the resolved declaration is inaccessible.                                                     |
| `K04002` | `protected-and-companion-access`                                      | `near-miss`  | The protected and companion access access finds an accessible declaration.                                                                       |
| `K04002` | `rejected-constructor-lambda-targets`                                 | `recovery`   | Rejected constructor lambda targets preserves analysis of the other sites.                                                                       |
| `K04002` | `same-compilation-internal-member`                                    | `near-miss`  | The same compilation internal member access finds an accessible declaration.                                                                     |
| `K04002` | `syntax-error-after-receiver`                                         | `recovery`   | Syntax error after receiver preserves analysis of the other sites.                                                                               |
| `K04002` | `visible-private-within-class`                                        | `near-miss`  | The visible private within class access finds an accessible declaration.                                                                         |
| `K04002` | `visible-protected-from-subclass`                                     | `near-miss`  | The visible protected from subclass access finds an accessible declaration.                                                                      |
| `K04002` | `visible-public-member`                                               | `near-miss`  | The visible public member access finds an accessible declaration.                                                                                |
| `K04002` | `public-binary-import`                                                | `binary`     | A named import of a public JDK static field is visible.                                                                                          |
| `K04002` | `private-binary-import`                                               | `binary`     | A named import of a private JDK static field resolves but is inaccessible.                                                                       |
| `K04002` | -                                                                     | `gate`       | The rule has no language-level or feature check.                                                                                                 |
| `K04003` | `suppression-ends-with-its-declaration`                               | `fires`      | The suppression ends with its declaration write requires a setter that the use site cannot access.                                               |
| `K04003` | `bare-name-in-a-subclass`                                             | `fires`      | The bare name in a subclass write requires a setter that the use site cannot access.                                                             |
| `K04003` | `compound`                                                            | `fires`      | A compound assignment writes back through a private setter.                                                                                      |
| `K04003` | `increment`                                                           | `fires`      | A postfix increment writes through a private setter.                                                                                             |
| `K04003` | `inferred-receiver`                                                   | `fires`      | The inferred receiver write requires a setter that the use site cannot access.                                                                   |
| `K04003` | `prefix-decrement`                                                    | `fires`      | A prefix decrement writes through a private setter.                                                                                              |
| `K04003` | `protected`                                                           | `fires`      | The protected write requires a setter that the use site cannot access.                                                                           |
| `K04003` | `safe-call`                                                           | `fires`      | A safe-call assignment still requires access to the setter.                                                                                      |
| `K04003` | `internal-members-across-modules`                                     | `fires`      | The internal members across modules write requires a setter that the use site cannot access.                                                     |
| `K04003` | `invisible-getter-of-java-property`                                   | `fires`      | The invisible getter of java property write requires a setter that the use site cannot access.                                                   |
| `K04003` | `from-other-class`                                                    | `fires`      | The from other class write requires a setter that the use site cannot access.                                                                    |
| `K04003` | `class-file-setter`                                                   | `binary`     | Invisible setter of class file property reads a declaration from the class path.                                                                 |
| `K04003` | `of-java-property`                                                    | `fires`      | The of java property write requires a setter that the use site cannot access.                                                                    |
| `K04003` | `of-package-qualified-property`                                       | `fires`      | The of package qualified property write requires a setter that the use site cannot access.                                                       |
| `K04003` | `via-param`                                                           | `fires`      | The via param write requires a setter that the use site cannot access.                                                                           |
| `K04003` | `via-this-subclass`                                                   | `fires`      | The via this subclass write requires a setter that the use site cannot access.                                                                   |
| `K04003` | `syntax-error-after-receiver`                                         | `recovery`   | Syntax error after receiver preserves analysis of the other sites.                                                                               |
| `K04003` | `write-inside-owner`                                                  | `near-miss`  | A readable property with a private setter can be written within its declaring class, and read outside.                                           |
| `K04003` | `unknown-receiver`                                                    | `unknown`    | The receiver cannot resolve; only the underlying missing name or type is reported.                                                               |
| `K04003` | `suppression-in-declaration`                                          | `suppressed` | The invisible setter is suppressed in the annotated function, and reported once outside it.                                                      |
| `K04003` | -                                                                     | `gate`       | The rule has no language-level or feature check.                                                                                                 |
| `K04004` | `bare-reference`                                                      | `fires`      | The bare reference type reference resolves to an inaccessible declaration.                                                                       |
| `K04004` | `recovery-continues`                                                  | `recovery`   | Inaccessible type recovery continues preserves analysis of the other sites.                                                                      |
| `K04004` | `via-qualified-chain`                                                 | `fires`      | The via qualified chain type reference resolves to an inaccessible declaration.                                                                  |
| `K04004` | `via-star-import`                                                     | `fires`      | The via star import type reference resolves to an inaccessible declaration.                                                                      |
| `K04004` | `internal-across-modules`                                             | `fires`      | The internal across modules type reference resolves to an inaccessible declaration.                                                              |
| `K04004` | `internal-members-across-modules`                                     | `fires`      | The internal members across modules type reference resolves to an inaccessible declaration.                                                      |
| `K04004` | `accessible-typealias`                                                | `near-miss`  | Accessible local, enclosing and imported aliases retain their own visibility.                                                                    |
| `K04004` | `binary-typealias`                                                    | `binary`     | Inaccessible metadata typealiases report on their written names.                                                                                 |
| `K04004` | `private-typealias`                                                   | `fires`      | Private aliases report in written types, annotation names and expression references.                                                             |
| `K04004` | `suppressed-in-declaration`                                           | `suppressed` | The declaring scope's suppression applies to inaccessible alias references.                                                                      |
| `K04004` | `private-in-own-file`                                                 | `near-miss`  | A private top-level type resolves inside its declaring file.                                                                                     |
| `K04004` | `public-binary-type`                                                  | `binary`     | A public class-file type resolves through a qualified name.                                                                                      |
| `K04004` | `unknown-type`                                                        | `unknown`    | The type cannot resolve; only the underlying missing name or type is reported.                                                                   |
| `K04004` | `private-binary-type`                                                 | `binary`     | A qualified type position names a private nested class from the JDK.                                                                             |
| `K04004` | `private-binary-value`                                                | `binary`     | A class reference in an expression names a private nested class from the JDK.                                                                    |
| `K04004` | `suppressed-by-file`                                                  | `suppressed` | File-level `INVISIBLE_REFERENCE` suppression covers an inaccessible internal type in a declaration.                                              |
| `K04004` | -                                                                     | `gate`       | The rule has no language-level or feature check.                                                                                                 |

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
  `vlie-ide-tests` tests in
  `tests/crates/vlie-ide-tests/tests/it/invisible_reference.rs` cover
  hover and go to definition on a `K04002`-flagged call to a `private`
  member of another class and on an `internal` member from another
  module, each answering with the declaration. They cover member
  accesses through a receiver.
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
