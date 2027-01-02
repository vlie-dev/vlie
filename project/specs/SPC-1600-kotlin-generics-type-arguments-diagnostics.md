---
id: SPC-1600
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-6001,
    REQ-6002,
    REQ-6003,
    REQ-6004,
    REQ-6005,
    REQ-6006,
    REQ-6007,
    REQ-6008,
    REQ-6009,
    REQ-6010,
    REQ-6011,
    REQ-6012,
    REQ-6013,
    REQ-6014,
    REQ-6015,
    REQ-6016,
    REQ-6017,
    REQ-6041,
  ]
---

# Kotlin generics and type-argument diagnostics (K09)

## Status

- **Descriptors in `kind.rs`:** 18 (`K09001`–`K09018`), all actively
  emitted with `Counterpart::Kotlinc`, with source and class-file
  fixtures under the theme directory:
- **17 errors (`K09001`–`K09017`):** all `Error`.
- **1 warning (`K09018`):** `Warning` with `tag = Unnecessary` and
  `Counterpart::Kotlinc(&["REDUNDANT_PROJECTION"])` with suppression and
  configured-off fixtures.
- **Emitting crates:**
- `vlie-syntax-check-kotlin` (`function.rs`): `K09001`, `K09004`,
  `K09005`.
- `vlie-analysis-declarations-kotlin` (`semantic/generics.rs`,
  `semantic/generics/bounds.rs`, `semantic/generics/parameter_uses.rs`):
  `K09002`, `K09003`, `K09006`–`K09015`, `K09018`.
- `vlie-analysis-inheritance-kotlin`
  (`semantic/expansive_inheritance.rs`): `K09017`.
- `vlie-inference-bodies` (`lib.rs`,
  `type_parameter_misuse_diagnostics`): `K09016`.

## Scope

Theme `09` covers Kotlin type parameters and type arguments: arity,
bounds, variance and projections, `reified` rules, type-parameter
placement and misuse, and non-terminating (expansive) generic
inheritance. It defines 18 descriptors: 17 errors (`K09001` through
`K09017`) and 1 warning (`K09018`). `DYNAMIC_UPPER_BOUND` is permanently
out of scope because Vlie's JVM-only front end has no `dynamic` grammar
production.

## Boundary

- `K09001`, `K09004`, and `K09005` are structural syntax-analysis checks
  in `vlie-syntax-check-kotlin` (`function.rs`) over type-parameter
  placement.
- `K09002`, `K09003`, `K09006`, `K09007`, `K09013`, `K09014`, `K09015`,
  and `K09018` are semantic-analysis checks in
  `vlie-analysis-declarations-kotlin` (`semantic/generics.rs`) over the
  declaration model, resolving each written type's head against the
  classpath-independent Kotlin builtin type provider plus workspace and
  classpath. `K09008` through `K09012` inspect a declaration's own
  type-parameter list and `where` clause, resolving only each bound's
  head. `K09017`
  (`vlie-analysis-inheritance-kotlin/src/semantic/expansive_inheritance.rs`)
  inspects a class's written supertype clauses and resolves nested
  classifier identities. Shape checks read the type beneath type-use
  annotation wrappers. An annotation on a generic reference preserves
  its arity, its bound classification, and the nesting of its type
  arguments.
- Declaration-site checks live in `vlie-analysis` rather than
  `vlie-inference-bodies` because a written type is not a call: checking
  it on the declaration reports once per written type regardless of how
  many calls reach it. Bound violations that arise only through
  call-site type inference belong to theme `10`.
- Kotlin generics checks stay separate from Java's
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`
  versus
  `crates/analysis/vlie-analysis-declarations-java/src/generics.rs`)
  because projections, `where` clauses, and `KClass` signatures are
  Kotlin-only rules; sharing one checker with Java would branch on
  language at most steps, at the cost of maintaining shared arity and
  bound logic separately. New declaration-site Kotlin generics rules
  belong in
  `crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`.
- When a written type's head fails to resolve, theme `09` stays silent
  so only the unresolved-type diagnostic fires. A rule moves from
  `vlie-analysis` to `vlie-inference-bodies` only if it requires an
  expression type to be sound or if a false positive traces to resolving
  a written head without its enclosing walk scope.
- `K09016` is emitted by `type_parameter_misuse_diagnostics` in
  `vlie-inference-bodies` (`lib.rs`) over Kotlin HIR lowering and body
  scopes without running full expression-type inference.
- Theme `09` has no catch-all type-parameter placement code because
  placement rules are split across theme `09` (`K09004` for variance on
  functions and properties, `K09005` for local variables) and theme `14`
  (`K14014` for `object` declarations, `K14008` for `enum`
  declarations), and anonymous objects have no grammar slot for a
  type-parameter list. A dedicated placement code in theme `09` is
  warranted only if the Kotlin grammar gains an illegal type-parameter
  slot not owned by `K09004`, `K09005`, `K14014`, or `K14008`, or if
  `K14014` or `K14008` is retired or narrowed.
- Failure recovery uses `TypeKind::Error` or the declared bound where
  typing adjusts a node, while read-only semantic checks emit
  diagnostics without altering types so downstream analysis continues.

## Behaviour

Codes `K09001` through `K09017` have severity `Error`, and `K09018` has
severity `Warning` with `DiagnosticTag::Unnecessary`. All 18 descriptors
carry `Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Descriptor                                    | Level   | Counterpart                                                                                                   | Stage             | Status  |
| -------- | --------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------- | ----------------- | ------- |
| `K09001` | `KReifiedWithoutInline`                       | Error   | `kotlinc["REIFIED_TYPE_PARAMETER_NO_INLINE"]`                                                                 | Syntax analysis   | Emitted |
| `K09002` | `KWrongNumberOfTypeArguments`                 | Error   | `kotlinc["WRONG_NUMBER_OF_TYPE_ARGUMENTS"]`                                                                   | Semantic analysis | Emitted |
| `K09003` | `KTypeArgumentsNotAllowed`                    | Error   | `kotlinc["TYPE_ARGUMENTS_NOT_ALLOWED", "TYPE_ARGUMENTS_FOR_OUTER_CLASS_WHEN_NESTED_REFERENCED"]`              | Semantic analysis | Emitted |
| `K09004` | `KVarianceOnTypeParameterNotAllowed`          | Error   | `kotlinc["VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED"]`                                                           | Syntax analysis   | Emitted |
| `K09005` | `KLocalVariableWithTypeParameters`            | Error   | `kotlinc["LOCAL_VARIABLE_WITH_TYPE_PARAMETERS"]`                                                              | Syntax analysis   | Emitted |
| `K09006` | `KUpperBoundViolated`                         | Error   | `kotlinc["UPPER_BOUND_VIOLATED"]`                                                                             | Semantic analysis | Emitted |
| `K09007` | `KProjectionConflict`                         | Error   | `kotlinc["CONFLICTING_PROJECTION"]`                                                                           | Semantic analysis | Emitted |
| `K09008` | `KConflictingUpperBounds`                     | Error   | `kotlinc["CONFLICTING_UPPER_BOUNDS", "ONLY_ONE_CLASS_BOUND_ALLOWED"]`                                         | Semantic analysis | Emitted |
| `K09009` | `KCyclicUpperBound`                           | Error   | `kotlinc["CYCLIC_GENERIC_UPPER_BOUND"]`                                                                       | Semantic analysis | Emitted |
| `K09010` | `KNameInConstraintIsNotATypeParameter`        | Error   | `kotlinc["NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER"]`                                                       | Semantic analysis | Emitted |
| `K09011` | `KBoundedByTypeParameterWithAdditionalBounds` | Error   | `kotlinc["BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER"]`                                                  | Semantic analysis | Emitted |
| `K09012` | `KUpperBoundIsExtensionFunctionType`          | Error   | `kotlinc["UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE"]`                                                | Semantic analysis | Emitted |
| `K09013` | `KNullableTypeParameterInKClassSignature`     | Error   | `kotlinc["KCLASS_WITH_NULLABLE_TYPE_PARAMETER_IN_SIGNATURE", "UPPER_BOUND_VIOLATED"]`                         | Semantic analysis | Emitted |
| `K09014` | `KTypeParameterInCatchClause`                 | Error   | `kotlinc["TYPE_PARAMETER_IN_CATCH_CLAUSE"]`                                                                   | Semantic analysis | Emitted |
| `K09015` | `KCompanionExtensionReceiverIsTypeParameter`  | Error   | `kotlinc["COMPANION_EXTENSION_RECEIVER_IS_TYPE_PARAMETER", "UNRESOLVED_REFERENCE"]`                           | Semantic analysis | Emitted |
| `K09016` | `KTypeParameterNotAValue`                     | Error   | `kotlinc["TYPE_PARAMETER_IS_NOT_AN_EXPRESSION", "TYPE_PARAMETER_ON_LHS_OF_DOT", "TYPE_PARAMETER_AS_REIFIED"]` | Inference         | Emitted |
| `K09017` | `KExpansiveInheritance`                       | Error   | `kotlinc["EXPANSIVE_INHERITANCE"]`                                                                            | Semantic analysis | Emitted |
| `K09018` | `KRedundantProjection`                        | Warning | `kotlinc["REDUNDANT_PROJECTION"]`                                                                             | Semantic analysis | Emitted |

### K09001 ReifiedWithoutInline

- Trigger: a `KT_TYPE_PARAM` carries a `reified` modifier whose nearest
  `KT_FUN_DECL` ancestor (stopping at class, object, and file
  boundaries) lacks `inline`; emitted at the `reified` token range.
  (REQ-6001)
- Message: `"'reified' type parameter requires 'inline' function"`
- Emission: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/function.rs`); FIR
  `REIFIED_TYPE_PARAMETER_NO_INLINE`.
- Gold fixture:
  `tests/diagnostics/kotlin/09-generics-and-type-arguments/ReifiedWithoutInline_non-inline-function.kt`.

### K09002 WrongNumberOfTypeArguments

- Trigger: a written `KT_USER_TYPE` whose base resolves to a declaration
  supplies a type-argument count different from `type_params(db).len`,
  each segment of a qualified type by itself; a non-generic classifier
  or typealias takes none. One written type reports `K09002` or `K09003`
  once, at the last of its wrong lists, and a type that doesn't resolve
  reports neither. A type-parameter head is `K09003`'s. The forbidden
  arguments of an outer class before a non-`inner` nested class are also
  `K09003`'s, regardless of their count and of whether that class has
  type parameters. When syntax recovery retains arguments without commas
  between them, arity is ambiguous between the number of comma-separated
  argument slots and the number of recovered arguments. Only a declared
  arity outside that range reports `K09002`. Bound and projection
  violations remain independent. (REQ-6002)
- Message:
  `"{1} type argument(s) expected for '{0}'. Supply the correct number of type arguments."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`);
  FIR `WRONG_NUMBER_OF_TYPE_ARGUMENTS`, `NO_TYPE_ARGUMENTS_ON_RHS`,
  `OUTER_CLASS_ARGUMENTS_REQUIRED`,
  `TYPE_ARGUMENTS_FOR_OUTER_CLASS_WHEN_NESTED_REFERENCED`.

### K09003 TypeArgumentsNotAllowed

- Trigger: type arguments appear on a type-parameter head. A qualified
  type is checked segment by segment, including extension receiver
  types, whose bare identifier tokens and type-argument lists identify
  the same segments as ordinary type name-reference nodes.
  `Outer<Int>.Nested` with a `Nested` that isn't `inner` reports the
  arguments of `Outer`. Empty lists from syntax recovery report no arity
  diagnostic. Type parameter lookup stops at a non-`inner` member class
  or object, including a companion object. (REQ-6003)
- Message:
  `"Type arguments are not allowed here. Remove the angle-bracket arguments."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`);
  FIR `TYPE_ARGUMENTS_NOT_ALLOWED`.
- Gold fixture: `TypeArgumentsNotAllowed_type-parameter-head.kt`.

### K09004 VarianceOnTypeParameterNotAllowed

- Trigger: a `KT_TYPE_PARAM` modifier list carries `out` (an `IDENT`) or
  `in` (`KT_IN_KW` or `IDENT`) and the nearest declaration is a
  `KT_FUN_DECL` or `KT_PROPERTY_DECL`; silent for class, object, and
  file declarations, so a local class's type parameter attributes to the
  class. (REQ-6004)
- Message:
  `"Variance modifier 'in'/'out' is not allowed on the type parameter of a function or property. Declaration-site variance can only be used on classes and interfaces."`
- Emission: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/function.rs`); FIR
  `VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED`.

### K09005 LocalVariableWithTypeParameters

- Trigger: a `KT_PROPERTY_DECL` whose parent is a `KT_BLOCK` carries a
  `KT_TYPE_PARAM_LIST`; emitted at the type-parameter list range.
  (REQ-6005)
- Message:
  `"A local variable cannot declare type parameters. Remove the type parameters."`
- Emission: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/function.rs`); FIR
  `LOCAL_VARIABLE_WITH_TYPE_PARAMETERS`.

### K09006 UpperBoundViolated

- Trigger: `KotlinTypeArgBoundsCheck` on `KT_USER_TYPE` resolves the
  head's declaration type parameters; when argument and parameter counts
  match, it reads each parameter's bounds from the head's declaration,
  which resolves them in that declaration's header scope, without its
  own nested classifiers, and reports the first bound the argument
  breaks. Arguments are resolved with the same semantic signature
  resolver as declaration types, using local class and type-variable
  identities from their lexical scope. Bounds are substituted with the
  actual sibling and enclosing class arguments before the subtype
  comparison. (REQ-6006)
  - Function types compare parameter types contravariantly and result
    types covariantly, with the receiver as the first parameter.
  - Typealiases retain the complete expansion and its nullability.
  - Type parameters are checked through their resolved bounds, including
    nullable and implicit bounds. Generic extension properties and local
    functions use their own type parameters and the bounds of enclosing
    parameters. Kotlin checks alias-parameter-dependent constraints at
    expansion. The definition check compares concrete arguments where
    they are written.
  - A projected type is judged as the type it projects, and a star
    supplies no argument to check. Unresolved types absorb mismatches.
  - The non-null bound of `kotlin.reflect.KClass` is checked by
    `K09013`.
- Message:
  `"Type argument '{0}' is not within the bound of type parameter '{1}': it must be a subtype of '{2}'. Use a conforming type."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`);
  FIR `UPPER_BOUND_VIOLATED`.

### K09007 ProjectionConflict

- Trigger: `KotlinProjectionConflictCheck` on `KT_USER_TYPE` resolves
  the head through the shared class declaration reader and finds a
  use-site `in` projection on a declared-`out` parameter or `out` on a
  declared-`in` parameter; invariant parameters permit any projection,
  and a star projection has no variance: its modifier is `K02011`. It
  inspects direct class-type arguments and skips typealias expansions,
  non-class arguments, qualifiers, and immediate supertype arguments.
  (REQ-6007)
- Message:
  `"Use-site projection '{0}' conflicts with the declaration-site variance '{1}' of type parameter '{2}'. Remove the projection."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`);
  FIR `CONFLICTING_PROJECTION`.

### K09008 ConflictingUpperBounds

- Trigger: `KotlinTypeParamBoundErrorsCheck` (dispatched on
  `KT_CLASS_DECL`, `KT_FUN_DECL`, and `KT_PROPERTY_DECL`, merging inline
  `<T : Bound>` bounds with `where` constraints) excludes bare
  sibling-type-parameter bounds and finds bounds that resolve to
  different classes, an `enum class` and an `object` included; the first
  two are reported. A bound that repeats the class of another is no
  second class. (REQ-6008)
- Message:
  `"Upper bounds '{0}' and '{1}' cannot be satisfied simultaneously: a type parameter can have at most one class bound. Use compatible bounds."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics/bounds.rs`);
  FIR `CONFLICTING_UPPER_BOUNDS`, `ONLY_ONE_CLASS_BOUND_ALLOWED`.

### K09009 CyclicUpperBound

- Trigger: `KotlinTypeParamBoundErrorsCheck` walks from each parameter
  through every bare sibling type parameter it is bounded by, in the
  order the bounds are written, including `T : T`. The walk enters each
  parameter once, as kotlinc's does. Where a bound leads back to the
  path the walk is on, it reports each parameter on that part of the
  path and names the next one. Parameters leading into a cycle remain
  unmarked, and so does one whose cycle closes only through a parameter
  the walk has left: `C` in `A : B, A : C, B : D, C : D, D : A`, where
  `A`, `B`, and `D` are reported. Which one that is depends on the order
  of the parameters and of their bounds. A name index connects bounds
  and `where` constraints to parameters, and a name that two parameters
  declare names neither. (REQ-6009)
- Message:
  `"Type parameter '{0}' has a cyclic upper bound through '{1}'. Break the cyclic bound chain."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics/bounds.rs`);
  FIR `CYCLIC_GENERIC_UPPER_BOUND`.

### K09010 NameInConstraintIsNotATypeParameter

- Trigger: `KotlinTypeParamBoundErrorsCheck` finds a
  `KT_TYPE_CONSTRAINT` whose name matches no parameter in the
  declaration's own `KT_TYPE_PARAM_LIST`. (REQ-6010)
- Message:
  `"'{0}' in the where-clause constraint is not a type parameter of this declaration. Use a declared type parameter name."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics/bounds.rs`);
  FIR `NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER`.

### K09011 BoundedByTypeParameterWithAdditionalBounds

- Trigger: `KotlinTypeParamBoundErrorsCheck` finds a type parameter that
  has a bare sibling-type-parameter bound and a bound other than it. A
  repeated mention of that sibling is no further bound. Cycles are taken
  apart in declaration order: a parameter that is on a cycle when its
  turn comes loses its bounds, for this rule, `K09008`, and `K09012`,
  and a later parameter that the cycle no longer reaches keeps its own.
  The cycle-breaking walk partitions the shared graph into strongly
  connected components and reexamines only a component whose first
  member has lost its bounds. (REQ-6011)
- Message:
  `"Type parameter '{0}' is already bounded by type parameter '{1}' and cannot declare additional bounds. Remove the extra bounds."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics/bounds.rs`);
  FIR `BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER`.

### K09012 UpperBoundIsExtensionFunctionType

- Trigger: `KotlinTypeParamBoundErrorsCheck` finds a bound that is a
  `vlie_def::TypeRef::Function` carrying a receiver
  (`kotlin_function_type` recognizes a receiver both inside
  `KT_RECEIVER_TYPE` and as a bare type child before the parameter
  list). `TypeRef::Function` does not distinguish context-function-type
  bounds, so this check covers extension function types only. (REQ-6012)
- Message:
  `"Upper bound of type parameter '{0}' cannot be an extension function type. Use a plain function type or class bound."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics/bounds.rs`);
  FIR `UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE` (extension
  subset).

### K09013 NullableTypeParameterInKClassSignature

- Trigger: `KotlinNullableKClassTypeArgCheck` on `KT_USER_TYPE` finds a
  head resolving to `kotlin.reflect.KClass` whose single type argument,
  beneath any use-site projection, parentheses, and annotations, is
  written nullable, a function type included. A `typealias` of `KClass`
  is skipped. (REQ-6013)
- Message:
  `"Type argument '{0}' to 'KClass' cannot be nullable. Use the non-nullable type."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`);
  FIR `KCLASS_WITH_NULLABLE_TYPE_PARAMETER_IN_SIGNATURE`,
  `UPPER_BOUND_VIOLATED`.

### K09014 TypeParameterInCatchClause

- Trigger: `KotlinTypeParameterInCatchClauseCheck` on `KT_CATCH_CLAUSE`
  matches the declared exception parameter type, also written `T?` or
  `T & Any`, against the type parameters in lexical scope; a non-`inner`
  member classifier stops lookup of outer parameters. A `reified`
  parameter is allowed where the language feature
  `AllowReifiedTypeInCatchClause` is on, by default from Kotlin 2.4
  (`SPC-0180`). (REQ-6014)
- Message:
  `"Type parameter '{0}' cannot be used as a 'catch' clause's exception type. Catch a concrete 'Throwable' subtype."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics/parameter_uses.rs`);
  FIR `TYPE_PARAMETER_IN_CATCH_CLAUSE`, and `UNSUPPORTED_FEATURE` for a
  `reified` parameter.

### K09015 CompanionExtensionReceiverIsTypeParameter

- Trigger: `KotlinCompanionExtensionReceiverCheck` inspects direct
  member `KT_FUN_DECL` and `KT_PROPERTY_DECL` declarations of a
  `companion object` body (treating `KT_OBJECT_LITERAL` as a class-like
  container alongside `KT_CLASS_DECL` and `KT_OBJECT_DECL`, so members
  of anonymous object expressions and local functions are excluded). For
  a bare `KT_RECEIVER_TYPE` name matching a type parameter of the
  companion's owning class, it checks the actual lexical type-parameter,
  classifier and typealias scopes. It reports `K09015` when none binds
  that name, accepting companion members that bind the receiver to their
  own type parameter or a visible classifier. The unresolved-type check
  uses the same predicate. (REQ-6015, REQ-9716)
- Message:
  `"A companion object's extension receiver cannot be the outer class's type parameter '{0}'. Use a concrete type."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics/parameter_uses.rs`);
  FIR `COMPANION_EXTENSION_RECEIVER_IS_TYPE_PARAMETER`.
- `quickfix` code action: none; there is no evident automated repair
  because fixing the receiver depends on whether the author intended a
  concrete type, a member-scoped type parameter, or a member on the
  enclosing class rather than its companion object.

### Conditions

Conditions and exclusions for `K09015` (`REQ-3435`, `REQ-9433`):

| Code     | Condition                                      | Kind        | What the fixture shows / exclusion reason                                                                                                                                                        |
| -------- | ---------------------------------------------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `K09015` | `unrelated-own-type-param`                     | `fires`     | Companion extension declares its own `<U>` while using the outer class's `T` as receiver (`CompanionExtensionReceiverIsTypeParameter_unrelated-own-type-param.kt`)                               |
| `K09015` | `annotated-receiver`                           | `fires`     | Companion extension with a type-use-annotated outer type parameter receiver (`CompanionExtensionReceiverIsTypeParameter_continues-after-companion-receiver.kt`)                                  |
| `K09015` | `factory-object-expression-override`           | `near-miss` | Anonymous object expression inside a generic companion factory overrides an extension on the factory's `<T>` (`CompanionExtensionReceiverIsTypeParameter_factory-object-expression-override.kt`) |
| `K09015` | `own-type-parameter`                           | `near-miss` | Companion extension function and property declare their own shadowing `<T>` (`CompanionExtensionReceiverIsTypeParameter_own-type-parameter.kt`)                                                  |
| `K09015` | `local-extension-in-companion-method`          | `near-miss` | Local extension function inside a generic companion method uses the method's `<T>` (`CompanionExtensionReceiverIsTypeParameter_local-extension-in-companion-method.kt`)                          |
| `K09015` | `companion-class-shadows-outer-type-param`     | `near-miss` | Nested class `T` declared in the companion object shadows the outer type parameter (`CompanionExtensionReceiverIsTypeParameter_companion-class-shadows-outer-type-param.kt`)                     |
| `K09015` | `companion-object-shadows-outer-type-param`    | `near-miss` | Nested object `T` declared in the companion object shadows the outer type parameter (`CompanionExtensionReceiverIsTypeParameter_companion-object-shadows-outer-type-param.kt`)                   |
| `K09015` | `companion-typealias-shadows-outer-type-param` | `near-miss` | Nested type alias `T` declared in the companion object shadows the outer type parameter (`CompanionExtensionReceiverIsTypeParameter_companion-typealias-shadows-outer-type-param.kt`)            |
| `K09015` | -                                              | `unknown`   | Rule checks bare receiver names against lexical type-parameter declarations and direct companion classifiers in the same file; unrelated unresolved names stay silent                            |
| `K09015` | -                                              | `gate`      | Companion objects never bring the enclosing class's type parameters into scope in any supported Kotlin language version                                                                          |
| `K09015` | -                                              | `binary`    | Rule inspects source-level companion declarations in the analyzed file; compiled class files cannot declare an outer-type-parameter companion extension                                          |
| `K09015` | `continues-after-companion-receiver`           | `recovery`  | Reports `K09015` once on the invalid receiver and continues analyzing subsequent companion members (`CompanionExtensionReceiverIsTypeParameter_continues-after-companion-receiver.kt`)           |

### K09016 TypeParameterNotAValue

- Trigger: `type_parameter_misuse_diagnostics` finds a single-segment
  `Expr::Path` in a function body, bare or as the receiver of `.`, that
  matches the enclosing function's or class's type-parameter names while
  the name reaches nothing else there: no value, neither a nearer local
  or parameter nor a member, no classifier, and before a dot no package.
  In an expression a Kotlin type parameter hides none of them. The
  operand of `T::class` is skipped when `T` is a `reified` type
  parameter of the function or of the property an accessor belongs to.
  The class-reference inference reads the lexical type parameter and
  produces its parameterized `KClass`. (REQ-6016)
- Message:
  `"Type parameter '{0}' cannot be used here. Use a concrete type, or restructure the declaration."`
- Emission: inference (`crates/infer/vlie-inference-bodies/src/lib.rs`);
  FIR `TYPE_PARAMETER_IS_NOT_AN_EXPRESSION`,
  `TYPE_PARAMETER_ON_LHS_OF_DOT`.

### K09017 ExpansiveInheritance

- Trigger: `KotlinExpansiveInheritanceCheck` on `KT_CLASS_DECL` reads
  the class's own written `KT_SUPER_TYPE_LIST` as nested
  `TypeRef::Named` trees, locates each nested reference that resolves to
  the same declaration, and flags a type parameter whose argument at
  that occurrence wraps the parameter in a further type application.
  Projections, annotations, and definitely-non-null wrappers alone do
  not constitute an additional type application. A direct cyclic
  supertype belongs to `K13001`, even when annotated. A pass-through
  such as `abstract class Node<T> : Comparable<Node<T>>` (the curiously
  recurring generic pattern) is not flagged. (REQ-6017)
- Design boundary: inspecting only the class's written `TypeRef` trees
  avoids an inheritance walk and keeps `K09017` in theme `09`'s
  declaration checks. Although `SupertypeTypeArg::Concrete` in
  `vlie-declaration-index` preserves recursive nesting,
  `vlie-inference-bodies`'s `parameterized_supertypes` deduplicates
  `(current_base, super_type_id)` edges by declaration identity, and a
  separate multi-class expansion graph overlaps with plain cyclic
  inheritance (`K13001`). The worklist traverses written type arguments
  including function types and qualified argument lists. Arguments
  captured by an inner classifier belong to that classifier, so the
  qualifier itself is not a self application of the outer class. A
  nested type with the same simple name in another scope does not match
  the class. Type parameter occurrences must be unqualified. A typealias
  application is outside this check because the written argument
  positions may differ from those of its expanded class.
- Message:
  `"Expansive (non-terminating) generic inheritance detected through type parameter '{0}'. Break the recursive type-argument chain."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-inheritance-kotlin/src/semantic/expansive_inheritance.rs`);
  FIR `EXPANSIVE_INHERITANCE`.

### K09018 RedundantProjection

- Trigger: `KotlinProjectionConflictCheck` on `KT_USER_TYPE` resolves
  the head through the shared class declaration reader and finds a
  use-site projection whose variance matches the declaration-site
  variance of a non-invariant type parameter. A star projection has no
  variance. (REQ-6041)
- Level: `Warning`, `DiagnosticTag::Unnecessary`.
- Compiler release: a compiler before 2.0.20 checks the types that
  declarations state for themselves, and not a type that an expression,
  a `when` condition, a receiver, a bound or a getter names (SPC-0180).
- Message:
  `"Projection '{0}' is redundant: type parameter '{1}' is already declared '{0}'. Remove the projection."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/generics.rs`);
  `Counterpart::Kotlinc(&["REDUNDANT_PROJECTION"])`.
- Kotlin suppression annotations match `K09018` exactly and
  `REDUNDANT_PROJECTION` ignoring ASCII case (`SPC-0240`). Gold fixtures
  cover declaration, expression, file, property, accessor, and parameter
  scopes, plus code-only comment matching.

### Conditions

The conditions below identify the diagnostic rule and its fixture
coverage (`REQ-9433`).

| Code     | Condition                                                          | Kind       | What the fixture shows                                                                                                                       |
| -------- | ------------------------------------------------------------------ | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `K09001` | -                                                                  | binary     | A reified modifier is checked on the source declaration.                                                                                     |
| `K09001` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09001` | -                                                                  | unknown    | The syntax check reads the written modifiers rather than types or names.                                                                     |
| `K09001` | `inline-reified`                                                   | near-miss  | An inline function declares a reified type parameter.                                                                                        |
| `K09001` | `non-inline-function`                                              | fires      | A non-inline function declares a reified type parameter.                                                                                     |
| `K09001` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09002` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09002` | `binary-nongeneric-type`                                           | binary     | The Kotlin Int classifier takes zero type arguments.                                                                                         |
| `K09002` | `non-generic-recovery`                                             | recovery   | A later independent initializer is checked after a non-generic classifier arity error.                                                       |
| `K09002` | `binary-map-arity`                                                 | binary     | The stdlib Map declaration supplies its two type parameters.                                                                                 |
| `K09002` | `correct-arity`                                                    | near-miss  | Correct Arity.                                                                                                                               |
| `K09002` | `outer-class-type-arguments`                                       | fires      | Outer Class Type Arguments.                                                                                                                  |
| `K09002` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09002` | `unknown-head`                                                     | unknown    | An unresolved classifier head cannot establish a type-argument violation.                                                                    |
| `K09002` | `wrong-arity-on-map`                                               | binary     | Wrong Arity On Map.                                                                                                                          |
| `K09002` | `wrong-arity-on-user-type`                                         | fires      | Wrong Arity On User Type.                                                                                                                    |
| `K09002` | `outer-arity`                                                      | fires      | The qualified outer class has the wrong number of type arguments.                                                                            |
| `K09002` | `non-capturing-member-scope`                                       | fires      | type arguments in a non-inner member class scope                                                                                             |
| `K09003` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09003` | `binary-nongeneric-type`                                           | binary     | A binary non-generic classifier reports K09002; a type-parameter head reports K09003.                                                        |
| `K09003` | `generic-head`                                                     | near-miss  | A generic classifier accepts its type arguments.                                                                                             |
| `K09003` | `outer-class-type-arguments`                                       | fires      | Outer Class Type Arguments.                                                                                                                  |
| `K09003` | `recovery`                                                         | recovery   | A type-parameter violation reports after an independent classifier arity error.                                                              |
| `K09003` | `type-parameter-head`                                              | fires      | A type parameter cannot take type arguments.                                                                                                 |
| `K09003` | `unknown-head`                                                     | unknown    | An unresolved classifier head cannot establish a type-argument violation.                                                                    |
| `K09003` | `nested-class-has-no-outer`                                        | fires      | A nested class does not permit type arguments on its outer qualifier.                                                                        |
| `K09003` | `non-capturing-member-scope`                                       | near-miss  | type arguments in a non-inner member class scope                                                                                             |
| `K09003` | `wrong-outer-arity`                                                | fires      | the outer type argument arity of a qualified non-inner class                                                                                 |
| `K09004` | -                                                                  | binary     | Variance modifier placement is source syntax.                                                                                                |
| `K09004` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09004` | -                                                                  | unknown    | The syntax check reads variance modifiers and the declaration kind.                                                                          |
| `K09004` | `invariant-function-type-parameter`                                | near-miss  | Invariant Function Type Parameter.                                                                                                           |
| `K09004` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09004` | `variance-on-class-and-interface`                                  | near-miss  | Variance On Class And Interface.                                                                                                             |
| `K09004` | `variance-on-extension-property-type-parameter`                    | fires      | Variance On Extension Property Type Parameter.                                                                                               |
| `K09004` | `variance-on-function-type-parameter`                              | fires      | Variance On Function Type Parameter.                                                                                                         |
| `K09004` | `variance-on-local-class`                                          | near-miss  | Variance On Local Class.                                                                                                                     |
| `K09005` | -                                                                  | binary     | Local type-parameter declarations occur in source bodies.                                                                                    |
| `K09005` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09005` | -                                                                  | unknown    | The syntax check reads whether the local declaration writes a type-parameter list.                                                           |
| `K09005` | `local-val-type-parameter`                                         | fires      | A local val declaration writes a type parameter.                                                                                             |
| `K09005` | `local-var-with-multiple-type-parameters`                          | fires      | Local Var With Multiple Type Parameters.                                                                                                     |
| `K09005` | `plain-local-variable`                                             | near-miss  | Plain Local Variable.                                                                                                                        |
| `K09005` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09006` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09006` | `binary-bound`                                                     | binary     | The declared upper bound comes from a JDK class.                                                                                             |
| `K09006` | `callable-parameter-bounds`                                        | fires      | Generic extension properties and local functions use their declared bounds. The definition check compares concrete arguments in typealiases. |
| `K09006` | `function-type-argument`                                           | fires      | A function type breaks an incompatible resolved signature.                                                                                   |
| `K09006` | `nullable-argument`                                                | fires      | A nullable argument breaks a non-null bound and meets a nullable one.                                                                        |
| `K09006` | `class-bound`                                                      | fires      | A type argument fails the class’s declared numeric upper bound.                                                                              |
| `K09006` | `in-where-clause`                                                  | fires      | Upper Bound Violated In Where Clause.                                                                                                        |
| `K09006` | `members-through-multi-bound-type-param-are`                       | near-miss  | Members Through Multi Bound Type Param Are.                                                                                                  |
| `K09006` | `on-second-arg`                                                    | fires      | Upper Bound Violated On Second Arg.                                                                                                          |
| `K09006` | `resolved-type-bounds`                                             | fires      | Local class, type variable, function signature and dependent sibling arguments fail their resolved bounds.                                   |
| `K09006` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09006` | `unknown-head`                                                     | unknown    | An unresolved classifier head cannot establish a type-argument violation.                                                                    |
| `K09006` | `upper-bound-in-header-scope`                                      | fires      | A supertype argument fails a bound whose namesake the class body declares.                                                                   |
| `K09006` | `upper-bound-satisfied`                                            | near-miss  | Upper Bound Satisfied.                                                                                                                       |
| `K09006` | `upper-bound-in-header-scope`                                      | fires      | a type parameter upper bound resolved in the declaration header scope                                                                        |
| `K09006` | `where-bound-in-header-scope`                                      | fires      | A type argument fails a `where` bound whose namesake the class body declares.                                                                |
| `K09007` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09007` | `binary-variance`                                                  | binary     | The declaration-site variance comes from a Kotlin library class.                                                                             |
| `K09007` | `declared-variance-argument-against-variance`                      | near-miss  | Declared Variance Argument Against Variance.                                                                                                 |
| `K09007` | `declared-variance-argument`                                       | near-miss  | Declared Variance Argument.                                                                                                                  |
| `K09007` | `declared-variance-of-mapped-collection-argument-against-variance` | near-miss  | Declared Variance Of Mapped Collection Argument Against Variance.                                                                            |
| `K09007` | `declared-variance-of-mapped-collection-argument`                  | near-miss  | Declared Variance Of Mapped Collection Argument.                                                                                             |
| `K09007` | `in-param-out-use`                                                 | fires      | Projection Conflict In Param Out Use.                                                                                                        |
| `K09007` | `out-param-in-use`                                                 | fires      | Projection Conflict Out Param In Use.                                                                                                        |
| `K09007` | `projection-on-invariant-param`                                    | near-miss  | Projection On Invariant Param.                                                                                                               |
| `K09007` | `star-projection`                                                  | near-miss  | A plain star projection has no variance; `in *` is reported as K02011.                                                                       |
| `K09007` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09007` | `unknown-head`                                                     | unknown    | An unresolved classifier head cannot establish a type-argument violation.                                                                    |
| `K09008` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09008` | `binary-bounds`                                                    | binary     | Both upper bounds resolve to JDK class declarations.                                                                                         |
| `K09008` | `object-and-enum-bound`                                            | fires      | An enum class or an object is a class bound, and a repeated class is not.                                                                    |
| `K09008` | `class-bound-with-interface-bound`                                 | near-miss  | Class Bound With Interface Bound.                                                                                                            |
| `K09008` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09008` | `two-class-bounds-among-multiple-type-params`                      | fires      | Two Class Bounds Among Multiple Type Params.                                                                                                 |
| `K09008` | `two-class-bounds-on-class-type-param`                             | fires      | Two Class Bounds On Class Type Param.                                                                                                        |
| `K09008` | `two-class-bounds-on-function-type-param`                          | fires      | Two Class Bounds On Function Type Param.                                                                                                     |
| `K09008` | `unknown-bound`                                                    | unknown    | An unresolved class bound cannot establish a second class bound.                                                                             |
| `K09009` | -                                                                  | binary     | Only the declaration’s own written sibling bounds participate.                                                                               |
| `K09009` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09009` | -                                                                  | unknown    | The cycle follows written sibling type-parameter names alone.                                                                                |
| `K09009` | `ambient-wrapper-around-bare-self-reference`                       | near-miss  | Ambient Wrapper Around Bare Self Reference.                                                                                                  |
| `K09009` | `crtp-self-reference`                                              | near-miss  | Crtp Self Reference.                                                                                                                         |
| `K09009` | `cycle-through-second-sibling`                                     | fires      | A later sibling bound closes the cycle.                                                                                                      |
| `K09009` | `direct-cyclic-type-parameter-bound`                               | fires      | Direct Cyclic Type Parameter Bound.                                                                                                          |
| `K09009` | `indirect-cyclic-type-parameter-bound`                             | fires      | Indirect Cyclic Type Parameter Bound.                                                                                                        |
| `K09009` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09009` | `self-cyclic-type-parameter-bound`                                 | fires      | Self Cyclic Type Parameter Bound.                                                                                                            |
| `K09009` | `unbounded-type-param`                                             | near-miss  | Unbounded Type Param.                                                                                                                        |
| `K09010` | -                                                                  | binary     | The constraint name is compared with the declaration’s own written parameter list.                                                           |
| `K09010` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09010` | -                                                                  | unknown    | Membership in the declaration’s own type-parameter list is a syntactic fact.                                                                 |
| `K09010` | `name-in-constraint-matching`                                      | near-miss  | Name In Constraint Matching.                                                                                                                 |
| `K09010` | `name-in-constraint-mixed-matched-and-unmatched`                   | fires      | Name In Constraint Mixed Matched And Unmatched.                                                                                              |
| `K09010` | `name-in-constraint-not-a-type-parameter-on-class`                 | fires      | Name In Constraint Not A Type Parameter On Class.                                                                                            |
| `K09010` | `name-in-constraint-not-a-type-parameter-on-function`              | fires      | Name In Constraint Not A Type Parameter On Function.                                                                                         |
| `K09010` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09011` | -                                                                  | binary     | Only the written bounds and sibling parameters of this declaration participate.                                                              |
| `K09011` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09011` | -                                                                  | unknown    | The rule counts written bounds when a bound names a sibling parameter.                                                                       |
| `K09011` | `bounded-by-type-parameter-with-additional-bound`                  | fires      | Bounded By Type Parameter With Additional Bound.                                                                                             |
| `K09011` | `bounded-by-type-parameter-with-additional-interface-bound`        | fires      | Bounded By Type Parameter With Additional Interface Bound.                                                                                   |
| `K09011` | `class-bounded-by-type-parameter-with-additional-bound`            | fires      | Class Bounded By Type Parameter With Additional Bound.                                                                                       |
| `K09011` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09011` | `rest-of-cycle`                                                    | fires      | A later parameter of a broken cycle keeps its other sibling bound.                                                                           |
| `K09011` | `type-parameter-bounded-by-another`                                | near-miss  | Type Parameter Bounded By Another.                                                                                                           |
| `K09012` | -                                                                  | binary     | The written bound syntax is the input.                                                                                                       |
| `K09012` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09012` | -                                                                  | unknown    | The rule reads the written extension-function type shape.                                                                                    |
| `K09012` | `among-multiple-bounds`                                            | fires      | Upper Bound Is Extension Function Type Among Multiple Bounds.                                                                                |
| `K09012` | `on-class`                                                         | fires      | Upper Bound Is Extension Function Type On Class.                                                                                             |
| `K09012` | `on-function`                                                      | fires      | Upper Bound Is Extension Function Type On Function.                                                                                          |
| `K09012` | `plain-function-type-bound`                                        | near-miss  | Plain Function Type Bound.                                                                                                                   |
| `K09012` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09013` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09013` | `binary-kclass`                                                    | binary     | The stdlib KClass declaration supplies the classifier.                                                                                       |
| `K09013` | `non-nullable-type-argument-to-k-class`                            | near-miss  | Non Nullable Type Argument To K Class.                                                                                                       |
| `K09013` | `nullable-type-argument-to-k-class-on-property`                    | binary     | Nullable Type Argument To K Class On Property.                                                                                               |
| `K09013` | `nullable-type-argument-to-k-class-via-import`                     | binary     | Nullable Type Argument To K Class Via Import.                                                                                                |
| `K09013` | `nullable-type-argument-to-k-class`                                | fires      | Nullable Type Argument To K Class.                                                                                                           |
| `K09013` | `written-forms`                                                    | fires      | A parenthesized type and a function type are nullable as written.                                                                            |
| `K09013` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09013` | `unknown-head`                                                     | unknown    | An unresolved classifier head cannot establish a type-argument violation.                                                                    |
| `K09014` | -                                                                  | binary     | The catch clause and its type parameter are declared in source.                                                                              |
| `K09014` | `reified-below-2-4`                                                | gate       | A reified parameter is rejected at 2.3.                                                                                                      |
| `K09014` | `reified-since-2-4`                                                | gate       | A reified parameter is allowed from 2.4, and a plain one is not.                                                                             |
| `K09014` | `reified-feature-on`                                               | gate       | The feature switch allows a reified parameter at 2.3.                                                                                        |
| `K09014` | `reified-feature-off`                                              | gate       | The feature switch rejects a reified parameter at 2.5.                                                                                       |
| `K09014` | -                                                                  | unknown    | The rule reports only when the catch type binds to a known type parameter.                                                                   |
| `K09014` | `concrete-throwable-catch`                                         | near-miss  | Concrete Throwable Catch.                                                                                                                    |
| `K09014` | `nested-try`                                                       | fires      | Type Parameter In Catch Clause Nested Try.                                                                                                   |
| `K09014` | `on-class-method`                                                  | fires      | Type Parameter In Catch Clause On Class Method.                                                                                              |
| `K09014` | `on-function`                                                      | fires      | Type Parameter In Catch Clause On Function.                                                                                                  |
| `K09014` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09014` | `nested-class-outer-parameter-name`                                | near-miss  | A non-inner nested class resolves the catch type to the class instead of an outer type parameter.                                            |
| `K09015` | -                                                                  | binary     | The companion extension’s written receiver is checked against source type parameters.                                                        |
| `K09015` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09015` | -                                                                  | unknown    | The rule reports only a receiver bound to a known enclosing type parameter.                                                                  |
| `K09015` | `companion-extension-property-receiver-is-outer-type-param`        | fires      | Companion Extension Property Receiver Is Outer Type Param.                                                                                   |
| `K09015` | `companion-extension-receiver-is-concrete-type`                    | near-miss  | Companion Extension Receiver Is Concrete Type.                                                                                               |
| `K09015` | `companion-extension-receiver-is-outer-type-param`                 | fires      | Companion Extension Receiver Is Outer Type Param.                                                                                            |
| `K09015` | `named-companion-extension-receiver-is-outer-type-param`           | fires      | Named Companion Extension Receiver Is Outer Type Param.                                                                                      |
| `K09015` | `non-companion-object-extension-receiver`                          | near-miss  | Non Companion Object Extension Receiver.                                                                                                     |
| `K09015` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09015` | `top-level-extension-property-type-param`                          | near-miss  | Top Level Extension Property Type Param.                                                                                                     |
| `K09015` | `shadowed-outer-type-parameter`                                    | near-miss  | shadowed outer type parameter                                                                                                                |
| `K09016` | -                                                                  | binary     | The type-parameter-as-value rule concerns a parameter in the source lexical scope.                                                           |
| `K09016` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09016` | `class-type-parameter-used-in-method-body`                         | fires      | Class Type Parameter Used In Method Body.                                                                                                    |
| `K09016` | `ordinary-identifier-use`                                          | near-miss  | Ordinary Identifier Use.                                                                                                                     |
| `K09016` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09016` | `reified-class-literal`                                            | fires      | Reified Class Literal.                                                                                                                       |
| `K09016` | `type-parameter-named-as-class`                                    | near-miss  | The name reaches a class that the file imports or an outer class declares.                                                                   |
| `K09016` | `type-parameter-named-as-package`                                  | near-miss  | Before a dot, the name reaches a package.                                                                                                    |
| `K09016` | `type-parameter-names-no-package`                                  | fires      | The receiver of a dot names no value, class or package.                                                                                      |
| `K09016` | `type-parameter-shadowed-by-local`                                 | near-miss  | Type Parameter Shadowed By Local.                                                                                                            |
| `K09016` | `type-parameter-shadowed-by-parameter`                             | near-miss  | Type Parameter Shadowed By Parameter.                                                                                                        |
| `K09016` | `type-parameter-used-as-argument`                                  | fires      | Type Parameter Used As Argument.                                                                                                             |
| `K09016` | `type-parameter-used-as-receiver`                                  | fires      | Type Parameter Used As Receiver.                                                                                                             |
| `K09016` | `type-parameter-used-as-standalone-expression`                     | fires      | Type Parameter Used As Standalone Expression.                                                                                                |
| `K09016` | `unknown-name`                                                     | unknown    | An unresolved expression name does not bind to a type parameter.                                                                             |
| `K09016` | `erased-type-parameter`                                            | fires      | A non-reified type parameter cannot supply a class literal.                                                                                  |
| `K09017` | -                                                                  | binary     | The rule reads written source supertype trees.                                                                                               |
| `K09017` | -                                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                        |
| `K09017` | -                                                                  | unknown    | The expansive edge test reads written supertype trees without resolving types.                                                               |
| `K09017` | `doubled-self-reference-via-interface`                             | fires      | Doubled Self Reference Via Interface.                                                                                                        |
| `K09017` | `doubled-self-reference-via-superclass`                            | fires      | Doubled Self Reference Via Superclass.                                                                                                       |
| `K09017` | `identity-supertype-substitution`                                  | near-miss  | Identity Supertype Substitution.                                                                                                             |
| `K09017` | `recovery`                                                         | recovery   | A later independent initializer is checked after the reported error.                                                                         |
| `K09017` | `triple-nested-self-reference`                                     | fires      | Triple Nested Self Reference.                                                                                                                |
| `K09017` | `wrapped-but-non-cyclic-supertype`                                 | near-miss  | Wrapped But Non Cyclic Supertype.                                                                                                            |
| `K09017` | `direct-cycle-owned-elsewhere`                                     | near-miss  | a direct self-supertype reported by the inheritance cycle check                                                                              |
| `K09017` | `function-supertype`                                               | fires      | a function supertype whose expansion grows type arguments                                                                                    |
| `K09017` | `transparent-arguments`                                            | near-miss  | supertype arguments that do not grow under expansion                                                                                         |
| `K09018` | -                                                                  | gate       | Compiler 2.0.20 extends the check from declared types to all type positions.                                                                 |
| `K09018` | `binary-variance`                                                  | binary     | The declaration-site variance comes from a Kotlin library class.                                                                             |
| `K09018` | `in-param-in-use`                                                  | fires      | Redundant Projection In Param In Use.                                                                                                        |
| `K09018` | `invariant-parameter`                                              | near-miss  | An invariant parameter permits a use-site projection.                                                                                        |
| `K09018` | `invariant-projection`                                             | near-miss  | Projection is useful on an invariant type parameter.                                                                                         |
| `K09018` | `star-projection`                                                  | near-miss  | A plain star projection has no variance; `in *` is reported as K02011.                                                                       |
| `K09018` | `kotlinc-name-for-file`                                            | suppressed | Redundant Projection Kotlinc Name For File.                                                                                                  |
| `K09018` | `kotlinc-name-on-accessors`                                        | suppressed | Redundant Projection Kotlinc Name On Accessors.                                                                                              |
| `K09018` | `kotlinc-name-on-declaration`                                      | suppressed | Redundant Projection Kotlinc Name On Declaration.                                                                                            |
| `K09018` | `kotlinc-name-on-expression`                                       | suppressed | Redundant Projection Kotlinc Name On Expression.                                                                                             |
| `K09018` | `kotlinc-name-on-parameters`                                       | suppressed | Redundant Projection Kotlinc Name On Parameters.                                                                                             |
| `K09018` | `nowarn`                                                           | configured | The compiler warning is disabled by the nowarn option.                                                                                       |
| `K09018` | `out-param-out-use`                                                | fires      | Redundant Projection Out Param Out Use.                                                                                                      |
| `K09018` | `suppressed-by-comment`                                            | suppressed | Redundant Projection Suppressed By Comment.                                                                                                  |
| `K09018` | `suppressed-for-file`                                              | suppressed | Redundant Projection Suppressed For File.                                                                                                    |
| `K09018` | `suppressed-on-declaration`                                        | suppressed | Redundant Projection Suppressed On Declaration.                                                                                              |
| `K09018` | `suppressing-another-code`                                         | suppressed | Redundant Projection Suppressing Another Code.                                                                                               |
| `K09018` | `unknown-head`                                                     | unknown    | An unresolved classifier head cannot establish a type-argument violation.                                                                    |
| `K09018` | `compiler-name-in-comment`                                         | fires      | A compiler diagnostic name in a comment does not suppress the projection warning.                                                            |
| `K09018` | `getter-outside-setter-scope`                                      | fires      | A setter-only suppression leaves the getter warning.                                                                                         |
| `K09018` | `off-in-generated-source`                                          | configured | Generated-source configuration disables this warning.                                                                                        |
| `K09018` | `property-outside-accessor-and-field-scopes`                       | fires      | A property warning is outside accessor and field suppression scopes.                                                                         |
| `K09018` | `property-outside-setter-parameter-scope`                          | fires      | The property warning survives suppression of a setter parameter.                                                                             |
| `K09018` | `setter-body-outside-setter-parameter-scope`                       | fires      | The setter body lies outside its parameter suppression scope.                                                                                |
| `K09018` | `setter-outside-getter-scope`                                      | fires      | A getter-only suppression leaves the setter warning.                                                                                         |
| `K09018` | `sibling-constructor-parameter`                                    | fires      | Suppression on one constructor parameter leaves its sibling warning.                                                                         |
| `K09018` | `suppression-names-another-code`                                   | fires      | A suppression naming a different diagnostic leaves the warning.                                                                              |
| `K09018` | `unannotated-expression`                                           | fires      | The warning on an unannotated expression survives a neighboring suppression.                                                                 |
| `K09018` | `unsuppressed-sibling`                                             | fires      | A sibling outside the suppression scope still reports.                                                                                       |
| `K09018` | `vlie-code-remains-case-sensitive`                                 | fires      | A differently cased Vlie code does not suppress the warning.                                                                                 |
| `K09018` | `declared-type`                                                    | fires      | A compiler before 2.0.20 reports it in the types that declarations state.                                                                    |

## Failure paths

- Syntax checks `K09001`, `K09004`, and `K09005` emit and continue;
  `K09004` treats the parameter as invariant and `K09005` ignores the
  type parameters.
- `K09002` types from the base at its declared arity; `K09003` ignores
  the type arguments; `K09006` still resolves to the head declaration;
  `K09007` drops the projection; `K09018` analyzes as if the projection
  were absent; `K09013` treats the argument as non-nullable.
- `K09008`, `K09009`, and `K09012` treat the parameter as bounded by
  `Any?`; `K09010` ignores the constraint; `K09011` keeps only the
  sibling bound.
- `K09017` runs as a read-only check in `vlie-analysis` and emits the
  diagnostic without modifying supertype edges.
- `K09014`, `K09015`, and `K09016` emit and continue.
