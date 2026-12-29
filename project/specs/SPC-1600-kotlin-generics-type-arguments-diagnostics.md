---
id: SPC-1600
artifact: spec
status: live
revised: 2026-12-29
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
  emitted with `Counterpart::Kotlinc`, with 94 gold fixtures total:
- **17 errors (`K09001`–`K09017`):** all `Error` (`K09001` has 1 gold
  fixture: `ReifiedWithoutInlineIsFlagged.kt`).
- **1 warning (`K09018`):** `Warning` with `tag = Unnecessary` and
  `Counterpart::Kotlinc(&["REDUNDANT_PROJECTION"])` (11 gold fixtures).
- **Emitting crates:**
- `vlie-parser` (`analysis/kotlin/function.rs`): `K09001`, `K09004`,
  `K09005`.
- `vlie-analysis` (`semantic/kotlin/generics.rs`,
  `semantic/kotlin/companion_extensions.rs`,
  `semantic/kotlin/expansive_inheritance.rs`): `K09002`, `K09003`,
  `K09006`–`K09015`, `K09017`, `K09018`.
- `vlie-infer` (`lib.rs`, `type_parameter_misuse_diagnostics`):
  `K09016`.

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
  in `vlie-parser` (`analysis/kotlin/function.rs`) over type-parameter
  placement.
- `K09002`, `K09003`, `K09006`, `K09007`, `K09013`, `K09014`, `K09015`,
  and `K09018` are semantic-analysis checks in `vlie-analysis`
  (`semantic/kotlin/generics.rs`) over the declaration model, resolving
  each written type's head against the classpath-independent Kotlin
  builtin type provider plus workspace and classpath. `K09008` through
  `K09012` inspect a declaration's own type-parameter list and `where`
  clause, resolving only each bound's head. `K09017`
  (`semantic/kotlin/expansive_inheritance.rs`) inspects a class's
  written supertype clauses structurally.
- Declaration-site checks live in `vlie-analysis` rather than
  `vlie-infer` because a written type is not a call: checking it on the
  declaration reports once per written type regardless of how many calls
  reach it. Bound violations that arise only through call-site type
  inference belong to theme `10`.
- Kotlin generics checks stay separate from Java's
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs` versus
  `crates/vlie-analysis/src/semantic/java/generics.rs`) because
  projections, `where` clauses, and `KClass` signatures are Kotlin-only
  rules; sharing one checker with Java would branch on language at most
  steps, at the cost of maintaining shared arity and bound logic
  separately. New declaration-site Kotlin generics rules belong in
  `crates/vlie-analysis/src/semantic/kotlin/generics.rs`.
- When a written type's head fails to resolve, theme `09` stays silent
  so only the unresolved-type diagnostic fires. A rule moves from
  `vlie-analysis` to `vlie-infer` only if it requires an expression type
  to be sound or if a false positive traces to resolving a written head
  without its enclosing walk scope.
- `K09016` is emitted by `type_parameter_misuse_diagnostics` in
  `vlie-infer` (`lib.rs`) over Kotlin HIR lowering and body scopes
  without running full expression-type inference.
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
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Descriptor                                    | Level   | Counterpart                                                                      | Stage             | Status  |
| -------- | --------------------------------------------- | ------- | -------------------------------------------------------------------------------- | ----------------- | ------- |
| `K09001` | `KReifiedWithoutInline`                       | Error   | `kotlinc["REIFIED_TYPE_PARAMETER_NO_INLINE"]`                                    | Syntax analysis   | Emitted |
| `K09002` | `KWrongNumberOfTypeArguments`                 | Error   | `kotlinc["WRONG_NUMBER_OF_TYPE_ARGUMENTS"]`                                      | Semantic analysis | Emitted |
| `K09003` | `KTypeArgumentsNotAllowed`                    | Error   | `kotlinc["TYPE_ARGUMENTS_NOT_ALLOWED"]`                                          | Semantic analysis | Emitted |
| `K09004` | `KVarianceOnTypeParameterNotAllowed`          | Error   | `kotlinc["VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED"]`                              | Syntax analysis   | Emitted |
| `K09005` | `KLocalVariableWithTypeParameters`            | Error   | `kotlinc["LOCAL_VARIABLE_WITH_TYPE_PARAMETERS"]`                                 | Syntax analysis   | Emitted |
| `K09006` | `KUpperBoundViolated`                         | Error   | `kotlinc["UPPER_BOUND_VIOLATED"]`                                                | Semantic analysis | Emitted |
| `K09007` | `KProjectionConflict`                         | Error   | `kotlinc["CONFLICTING_PROJECTION"]`                                              | Semantic analysis | Emitted |
| `K09008` | `KConflictingUpperBounds`                     | Error   | `kotlinc["CONFLICTING_UPPER_BOUNDS"]`                                            | Semantic analysis | Emitted |
| `K09009` | `KCyclicUpperBound`                           | Error   | `kotlinc["CYCLIC_GENERIC_UPPER_BOUND"]`                                          | Semantic analysis | Emitted |
| `K09010` | `KNameInConstraintIsNotATypeParameter`        | Error   | `kotlinc["NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER"]`                          | Semantic analysis | Emitted |
| `K09011` | `KBoundedByTypeParameterWithAdditionalBounds` | Error   | `kotlinc["BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER"]`                     | Semantic analysis | Emitted |
| `K09012` | `KUpperBoundIsExtensionFunctionType`          | Error   | `kotlinc["UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE"]`                   | Semantic analysis | Emitted |
| `K09013` | `KNullableTypeParameterInKClassSignature`     | Error   | `kotlinc["KCLASS_WITH_NULLABLE_TYPE_PARAMETER_IN_SIGNATURE"]`                    | Semantic analysis | Emitted |
| `K09014` | `KTypeParameterInCatchClause`                 | Error   | `kotlinc["TYPE_PARAMETER_IN_CATCH_CLAUSE"]`                                      | Semantic analysis | Emitted |
| `K09015` | `KCompanionExtensionReceiverIsTypeParameter`  | Error   | `kotlinc["COMPANION_EXTENSION_RECEIVER_IS_TYPE_PARAMETER"]`                      | Semantic analysis | Emitted |
| `K09016` | `KTypeParameterNotAValue`                     | Error   | `kotlinc["TYPE_PARAMETER_IS_NOT_AN_EXPRESSION", "TYPE_PARAMETER_ON_LHS_OF_DOT"]` | Inference         | Emitted |
| `K09017` | `KExpansiveInheritance`                       | Error   | `kotlinc["EXPANSIVE_INHERITANCE"]`                                               | Semantic analysis | Emitted |
| `K09018` | `KRedundantProjection`                        | Warning | `kotlinc["REDUNDANT_PROJECTION"]`                                                | Semantic analysis | Emitted |

### K09001 ReifiedWithoutInline

- Trigger: a `KT_TYPE_PARAM` carries a `reified` modifier whose nearest
  `KT_FUN_DECL` ancestor (stopping at class, object, and file
  boundaries) lacks `inline`; emitted at the `reified` token range.
  (REQ-6001)
- Message: `"'reified' type parameter requires 'inline' function"`
- Emission: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/function.rs`); FIR
  `REIFIED_TYPE_PARAMETER_NO_INLINE`.
- Gold fixture:
  `tests/diagnostics/kotlin/09-generics-and-type-arguments/ReifiedWithoutInlineIsFlagged.kt`.

### K09002 WrongNumberOfTypeArguments

- Trigger: a written `KT_USER_TYPE` whose base resolves to a declaration
  supplies a type-argument count different from `type_params(db).len`,
  each segment of a qualified type by itself; a non-generic classifier
  or typealias takes none. An unresolved head is skipped, and a
  type-parameter head is `K09003`'s. (REQ-6002)
- Message:
  `"{1} type argument(s) expected for '{0}'. Supply the correct number of type arguments."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `WRONG_NUMBER_OF_TYPE_ARGUMENTS`, `NO_TYPE_ARGUMENTS_ON_RHS`,
  `OUTER_CLASS_ARGUMENTS_REQUIRED`,
  `TYPE_ARGUMENTS_FOR_OUTER_CLASS_WHEN_NESTED_REFERENCED`.

### K09003 TypeArgumentsNotAllowed

- Trigger: type arguments appear on a type-parameter head. A qualified
  type is checked segment by segment, including extension receiver
  types, whose bare identifier tokens and type-argument lists identify
  the same segments as ordinary type name-reference nodes.
  `Outer<Int>.Nested` with a `Nested` that isn't `inner` reports the
  arguments of `Outer`. (REQ-6003)
- Message:
  `"Type arguments are not allowed here. Remove the angle-bracket arguments."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `TYPE_ARGUMENTS_NOT_ALLOWED`.

### K09004 VarianceOnTypeParameterNotAllowed

- Trigger: a `KT_TYPE_PARAM` modifier list carries `out` (an `IDENT`) or
  `in` (`KT_IN_KW` or `IDENT`) and the nearest declaration is a
  `KT_FUN_DECL` or `KT_PROPERTY_DECL`; silent for class, object, and
  file declarations, so a local class's type parameter attributes to the
  class. (REQ-6004)
- Message:
  `"Variance modifier 'in'/'out' is not allowed on the type parameter of a function or property. Declaration-site variance can only be used on classes and interfaces."`
- Emission: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/function.rs`); FIR
  `VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED`.

### K09005 LocalVariableWithTypeParameters

- Trigger: a `KT_PROPERTY_DECL` whose parent is a `KT_BLOCK` carries a
  `KT_TYPE_PARAM_LIST`; emitted at the type-parameter list range.
  (REQ-6005)
- Message:
  `"A local variable cannot declare type parameters. Remove the type parameters."`
- Emission: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/function.rs`); FIR
  `LOCAL_VARIABLE_WITH_TYPE_PARAMETERS`.

### K09006 UpperBoundViolated

- Trigger: `KotlinTypeArgBoundsCheck` on `KT_USER_TYPE` resolves the
  head's `ClassItem`; when argument and parameter counts match, it
  resolves each argument to a `TypeId`, reads each bound's class from
  the head's declaration (`type_param_bounds`, which resolves it in that
  declaration's header scope, without its own nested classifiers) and
  reports when `SubtypeChecker::is_subtype(arg, bound)` returns `false`.
  Intersection bounds are flattened and each conjunct is checked;
  unbounded parameters and unresolved arguments or bounds are skipped.
  (REQ-6006)
- Message:
  `"Type argument '{0}' is not within the bound of type parameter '{1}': it must be a subtype of '{2}'. Use a conforming type."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `UPPER_BOUND_VIOLATED`.

### K09007 ProjectionConflict

- Trigger: `KotlinProjectionConflictCheck` on `KT_USER_TYPE` resolves
  the head through `class_item_of` and finds a use-site `in` projection
  on a declared-`out` parameter or `out` on a declared-`in` parameter;
  invariant parameters permit any projection. It inspects direct
  class-type arguments and skips typealias expansions, non-class
  arguments, qualifiers, and immediate supertype arguments. (REQ-6007)
- Message:
  `"Use-site projection '{0}' conflicts with the declaration-site variance '{1}' of type parameter '{2}'. Remove the projection."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `CONFLICTING_PROJECTION`.

### K09008 ConflictingUpperBounds

- Trigger: `KotlinTypeParamBoundErrorsCheck` (dispatched on
  `KT_CLASS_DECL`, `KT_FUN_DECL`, and `KT_PROPERTY_DECL`, merging inline
  `<T : Bound>` bounds with `where` constraints) excludes bare
  sibling-type-parameter bounds and finds more than one bound resolving
  to a class-kind declaration; the first two are reported. (REQ-6008)
- Message:
  `"Upper bounds '{0}' and '{1}' cannot be satisfied simultaneously: a type parameter can have at most one class bound. Use compatible bounds."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `CONFLICTING_UPPER_BOUNDS`.

### K09009 CyclicUpperBound

- Trigger: `KotlinTypeParamBoundErrorsCheck` follows bare
  sibling-type-parameter bounds with a visited set (including `T : T`)
  and returns to the starting parameter; reported at that parameter
  naming the first hop. (REQ-6009)
- Message:
  `"Type parameter '{0}' has a cyclic upper bound through '{1}'. Break the cyclic bound chain."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `CYCLIC_GENERIC_UPPER_BOUND`.

### K09010 NameInConstraintIsNotATypeParameter

- Trigger: `KotlinTypeParamBoundErrorsCheck` finds a
  `KT_TYPE_CONSTRAINT` whose name matches no parameter in the
  declaration's own `KT_TYPE_PARAM_LIST`. (REQ-6010)
- Message:
  `"'{0}' in the where-clause constraint is not a type parameter of this declaration. Use a declared type parameter name."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER`.

### K09011 BoundedByTypeParameterWithAdditionalBounds

- Trigger: `KotlinTypeParamBoundErrorsCheck` finds a type parameter that
  has a bare sibling-type-parameter bound and more than one bound in
  total. (REQ-6011)
- Message:
  `"Type parameter '{0}' is already bounded by type parameter '{1}' and cannot declare additional bounds. Remove the extra bounds."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER`.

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
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE` (extension
  subset).

### K09013 NullableTypeParameterInKClassSignature

- Trigger: `KotlinNullableKClassTypeArgCheck` on `KT_USER_TYPE` finds a
  head resolving to `kotlin.reflect.KClass` whose single type argument,
  after unwrapping any use-site projection, is a `KT_NULLABLE_TYPE`.
  (REQ-6013)
- Message:
  `"Type argument '{0}' to 'KClass' cannot be nullable. Use the non-nullable type."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `KCLASS_WITH_NULLABLE_TYPE_PARAMETER_IN_SIGNATURE`.

### K09014 TypeParameterInCatchClause

- Trigger: `KotlinTypeParameterInCatchClauseCheck` on `KT_CATCH_CLAUSE`
  matches the declared exception parameter type against the type
  parameters of every enclosing class or function. (REQ-6014)
- Message:
  `"Type parameter '{0}' cannot be used as a 'catch' clause's exception type. Catch a concrete 'Throwable' subtype."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`); FIR
  `TYPE_PARAMETER_IN_CATCH_CLAUSE`.

### K09015 CompanionExtensionReceiverIsTypeParameter

- Trigger: `KotlinCompanionExtensionReceiverCheck` inspects direct
  member `KT_FUN_DECL` and `KT_PROPERTY_DECL` declarations of a
  `companion object` body (treating `KT_OBJECT_LITERAL` as a class-like
  container alongside `KT_CLASS_DECL` and `KT_OBJECT_DECL`, so members
  of anonymous object expressions and local functions are excluded). For
  a bare `KT_RECEIVER_TYPE` name, it checks that the companion object
  body declares no shadowing classifier or type alias of that name and
  resolves the nearest enclosing type-parameter owner in lexical scope;
  it reports `K09015` only when that owner is the companion object's
  owning class, accepting companion members that bind the receiver to
  their own type parameter. (REQ-6015, REQ-9716)
- Message:
  `"A companion object's extension receiver cannot be the outer class's type parameter '{0}'. Use a concrete type."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/companion_extensions.rs`);
  FIR `COMPANION_EXTENSION_RECEIVER_IS_TYPE_PARAMETER`.
- Quick fix: none; there is no evident automated repair because fixing
  the receiver depends on whether the author intended a concrete type, a
  member-scoped type parameter, or a member on the enclosing class
  rather than its companion object.

### Conditions

Conditions and exclusions for `K09015` (`REQ-3435`, `REQ-9433`):

| Code     | Condition                                      | Kind        | What the fixture shows / exclusion reason                                                                                                                                    |
| -------- | ---------------------------------------------- | ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K09015` | `unrelated-own-type-param`                     | `fires`     | Companion extension declares its own `<U>` while using the outer class's `T` as receiver (`CompanionExtensionWithOwnUnrelatedTypeParamIsFlagged.kt`)                         |
| `K09015` | `annotated-receiver`                           | `fires`     | Companion extension with a type-use-annotated outer type parameter receiver (`CompanionExtensionAnnotatedReceiverIsFlagged.kt`)                                              |
| `K09015` | `factory-object-expression-override`           | `near-miss` | Anonymous object expression inside a generic companion factory overrides an extension on the factory's `<T>` (`CompanionFactoryObjectExpressionExtensionReceiverIsClean.kt`) |
| `K09015` | `own-type-parameter`                           | `near-miss` | Companion extension function and property declare their own shadowing `<T>` (`CompanionExtensionReceiverIsOwnTypeParamIsClean.kt`)                                           |
| `K09015` | `local-extension-in-companion-method`          | `near-miss` | Local extension function inside a generic companion method uses the method's `<T>` (`CompanionLocalExtensionReceiverIsClean.kt`)                                             |
| `K09015` | `companion-class-shadows-outer-type-param`     | `near-miss` | Nested class `T` declared in the companion object shadows the outer type parameter (`CompanionExtensionReceiverShadowedByCompanionClassIsClean.kt`)                          |
| `K09015` | `companion-object-shadows-outer-type-param`    | `near-miss` | Nested object `T` declared in the companion object shadows the outer type parameter (`CompanionExtensionReceiverShadowedByCompanionObjectIsClean.kt`)                        |
| `K09015` | `companion-typealias-shadows-outer-type-param` | `near-miss` | Nested type alias `T` declared in the companion object shadows the outer type parameter (`CompanionExtensionReceiverShadowedByCompanionTypeAliasIsClean.kt`)                 |
| `K09015` | -                                              | `unknown`   | Rule checks bare receiver names against lexical type-parameter declarations and direct companion classifiers in the same file; unrelated unresolved names stay silent        |
| `K09015` | -                                              | `gate`      | Companion objects never bring the enclosing class's type parameters into scope in any supported Kotlin language version                                                      |
| `K09015` | -                                              | `binary`    | Rule inspects source-level companion declarations in the analyzed file; compiled class files cannot declare an outer-type-parameter companion extension                      |
| `K09015` | `continues-after-companion-receiver`           | `recovery`  | Reports `K09015` once on the invalid receiver and continues analyzing subsequent companion members (`CompanionExtensionAnnotatedReceiverIsFlagged.kt`)                       |

### K09016 TypeParameterNotAValue

- Trigger: `type_parameter_misuse_diagnostics` finds a single-segment
  `Expr::Path` in a function body, bare or as the receiver of `.`, that
  matches the enclosing function's or class's type-parameter names while
  the name resolves to no value there, neither a nearer local or
  parameter nor a member. The operand of `T::class` is skipped when `T`
  is a `reified` type parameter of the function or of the property an
  accessor belongs to. (REQ-6016)
- Message:
  `"Type parameter '{0}' cannot be used here. Use a concrete type, or restructure the declaration."`
- Emission: inference (`crates/vlie-infer/src/lib.rs`); FIR
  `TYPE_PARAMETER_IS_NOT_AN_EXPRESSION`, `TYPE_PARAMETER_ON_LHS_OF_DOT`.

### K09017 ExpansiveInheritance

- Trigger: `KotlinExpansiveInheritanceCheck` on `KT_CLASS_DECL` reads
  the class's own written `KT_SUPER_TYPE_LIST` as nested
  `TypeRef::Named` trees without declaration resolution, locates each
  nested bare reference matching the class's simple name, and flags a
  type parameter whose argument at that occurrence wraps the parameter
  in a further type application. A pass-through such as
  `abstract class Node<T> : Comparable<Node<T>>` (the curiously
  recurring generic pattern) is not flagged. (REQ-6017, REQ-6017)
- Design boundary: inspecting only the class's written `TypeRef` trees
  avoids an inheritance walk and keeps `K09017` in theme `09`'s
  declaration checks. Although `SupertypeTypeArg::Concrete` in
  `vlie-def` preserves recursive nesting, `vlie-infer`'s
  `parameterized_supertypes` deduplicates
  `(current_base, super_type_id)` edges by declaration identity, and a
  separate multi-class expansion graph overlaps with plain cyclic
  inheritance (`K13001`). Multi-class expansive cycles, typealias
  expansions, and same-simple-name disambiguation are outside this
  structural check; replace it with a resolved supertype-graph expansion
  check if a corpus project or `kotlinc` test triggers a false positive
  on an accepted supertype clause, hits a same-simple-name clash, or
  requires detecting multi-class or alias-mediated expansive cycles.
- Message:
  `"Expansive (non-terminating) generic inheritance detected through type parameter '{0}'. Break the recursive type-argument chain."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/expansive_inheritance.rs`);
  FIR `EXPANSIVE_INHERITANCE`.

### K09018 RedundantProjection

- Trigger: `KotlinProjectionConflictCheck` on `KT_USER_TYPE` resolves
  the head through `class_item_of` and finds a use-site projection whose
  variance matches the declaration-site variance of a non-invariant type
  parameter. (REQ-6041)
- Level: `Warning`, `DiagnosticTag::Unnecessary`.
- Message:
  `"Projection '{0}' is redundant: type parameter '{1}' is already declared '{0}'. Remove the projection."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/generics.rs`);
  `Counterpart::Kotlinc(&["REDUNDANT_PROJECTION"])`.
- Kotlin suppression annotations match `K09018` exactly and
  `REDUNDANT_PROJECTION` ignoring ASCII case (`SPC-0240`). Gold fixtures
  cover declaration, expression, file, property, accessor, and parameter
  scopes, plus code-only comment matching.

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
