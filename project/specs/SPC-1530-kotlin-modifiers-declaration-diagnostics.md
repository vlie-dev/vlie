---
id: SPC-1530
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-5651,
    REQ-5652,
    REQ-5653,
    REQ-5654,
    REQ-5655,
    REQ-5656,
    REQ-5657,
    REQ-5658,
    REQ-5659,
    REQ-5660,
    REQ-5661,
    REQ-5662,
    REQ-5663,
    REQ-5664,
    REQ-5665,
    REQ-5666,
    REQ-5667,
    REQ-5668,
    REQ-5669,
    REQ-5670,
    REQ-5671,
    REQ-5672,
    REQ-5673,
    REQ-5674,
    REQ-5675,
    REQ-5676,
    REQ-5677,
    REQ-5678,
    REQ-5679,
    REQ-8450,
  ]
---

# Kotlin modifiers and declaration-shape diagnostics (theme 02)

## Status

| Field                         | Value                                                                                                                                       |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **29** (`29 Error`, `0 Warning`, `0 Information`, `0 Hint`): `K02001`–`K02029`                                                              |
| Emitting crate                | `vlie-parser` (9 parser codes in `parser/kotlin/`; 20 syntax-analysis codes in `analysis/kotlin/{modifier.rs,property/mod.rs,function.rs}`) |

All 29 descriptors are declared in
`crates/vlie-common/src/diagnostics/kind.rs` with
`LevelRule::Fixed(Severity::Error)` and `Counterpart::Kotlinc`.

## Scope

Theme `02` (`modifiers-and-declaration`) covers Kotlin declaration-shape
and modifier errors: modifier legality, duplication, and conflicts;
illegal or missing bodies; property and accessor shape; `const`,
`lateinit`, and `abstract` placement; `vararg` arity; and misplaced
`val`/`var` keywords. The whole-catalog contract lives in `SPC-1500`.

## Boundary

- The Kotlin parser (`crates/vlie-parser/src/parser/kotlin/`) emits nine
  codes (`K02001`–`K02008`, `K02024`). `syntax_diagnostics` includes
  them from the full parse. `parser_diagnostics` includes them for
  declarations parsed in diet mode.
- Twenty codes (`K02009`–`K02023`, `K02025`–`K02029`) are emitted by
  syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/{modifier.rs,property/mod.rs,function.rs}`),
  walking the CST without mutating it. When two pipeline stages can
  detect the same Kotlin condition, one canonical card—ordinarily the
  earlier structural or syntax-analysis check—owns it and later stages
  stay silent so one root cause produces one diagnostic; redundant
  later-stage twin cards and detectors are omitted. Accordingly,
  `K02012` (`ValWithSetter`) and `K02025` (whose sole name is
  `InitializerRequiredForDestructuringDeclaration`) live solely in
  syntax analysis. Ownership shifts or splits only if a condition proves
  soundly detectable solely at a later stage in some shapes so the
  structural card misses real cases, or if cross-stage suppression
  cannot be kept consistent without a single root cause firing two
  codes.
- Position-specific parser codes stay where their parser rule detects
  them: `K02001` is the function-type analogue of `K02009`; `K02003` and
  `K02006` are the function-type and `for`-header analogues of `K02011`;
  `K02004`, `K02007`, and `K02008` are parser-stage twins of `K02028`.
  To prevent double-reporting against parser-owned `K02004`, `K02007`,
  and `K02008`, `K02028` (`ValOrVarOnParameter`) stays strictly scoped
  to `KT_PARAM` inside a `KT_PARAM_LIST` owned by `KT_FUN_DECL` or
  `KT_SECONDARY_CONSTRUCTOR`.
- Theme `02` defines no umbrella `AbstractDeclarationShape` code because
  `K02015`, `K02019`, `K02020`, and `K02022` already cover each distinct
  abstract-declaration violation and an umbrella would double-report
  (`REQ-7713`).
- Theme `02` omits type-dependent property checks (`AccessorReturnType`
  and `ConstValInitializerError`) rather than approximating them
  structurally, because text-level approximations are unsound across
  Kotlin typealiases and imports (`REQ-7907`); those checks belong only
  where full Kotlin accessor/property type resolution and compile-time
  constant evaluation exist.
- Java (`J`) and Kotlin (`K`) catalogs are separate (`SPC-0780`).

## Behaviour

Every code in this theme has `Error` severity and is non-configurable.

### Parser codes

| Code     | Name                           | Trigger                                                                                                                                                                                                                    | Message                                                                                                                                          |
| -------- | ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `K02001` | `DuplicateSuspendModifier`     | A second `suspend` modifier in a function type (`types/03_function_type.rs`) (`REQ-5651`)                                                                                                                                  | `"The 'suspend' modifier appears more than once in this function type. Remove the duplicate."`                                                   |
| `K02002` | `FunTypeParamNoDefault`        | `=` after a function-type parameter type (`types/03_function_type.rs`) (`REQ-5652`)                                                                                                                                        | `"Function-type parameters cannot have default values. Remove '= <expr>' — defaults are only allowed in function declarations."`                 |
| `K02003` | `ModifierNotAllowedInFunType`  | A modifier other than `suspend` on a function-type parameter (`types/03_function_type.rs`) (`REQ-5653`)                                                                                                                    | `"This modifier is not valid in a function-type parameter. Only 'suspend' applies to function types — remove the modifier."`                     |
| `K02004` | `ValVarNotAllowedInFunType`    | `val` or `var` on a function-type parameter (`types/03_function_type.rs`) (`REQ-5654`)                                                                                                                                     | `"'val' and 'var' are not valid in function-type parameters, which are types only, e.g. '(Int, String) -> Boolean'. Remove the keyword."`        |
| `K02005` | `CatchParamNoDefault`          | `=` after a `catch` parameter type (`expressions/08_try_expression.rs`) (`REQ-5655`)                                                                                                                                       | `"A catch-clause parameter cannot have a default value. Remove '= <expr>' — catch parameters only declare the exception variable and its type."` |
| `K02006` | `ModifierNotAllowedInForParam` | A modifier before the loop variable in a `for` header (`statements/01_for_loop.rs`) (`REQ-5656`)                                                                                                                           | `"Modifiers are not allowed on a for-loop variable binding. Remove the modifier."`                                                               |
| `K02007` | `ValVarNotAllowedInForParam`   | `val` or `var` before the loop variable in a `for` header (`statements/01_for_loop.rs`) (`REQ-5657`)                                                                                                                       | `"In a Kotlin 'for' loop the binding is implicit. Remove 'val'/'var': 'for (x in list)'."`                                                       |
| `K02008` | `ValVarNotAllowedInCatchParam` | `val` or `var` before a `catch` parameter name (`expressions/08_try_expression.rs`) (`REQ-5658`)                                                                                                                           | `"Catch-clause parameters do not take 'val' or 'var'. Remove the keyword: 'catch (e: Exception)'."`                                              |
| `K02024` | `ConcreteFunctionWithoutBody`  | In diet and full mode, `parse_fun_decl` finishes a named function that lacks a required body. Abstract, external, and expect functions and functions in an interface, expect, or external context are exempt (`REQ-5674`). | `"Add a function body '{ … }' or '= expr', or mark the function 'abstract' or 'external'."`                                                      |

`K02024` corresponds to `kotlinc`'s `NON_ABSTRACT_FUNCTION_WITH_NO_BODY`
for members and `NON_MEMBER_FUNCTION_NO_BODY` for top-level functions.

### Syntax-analysis codes

#### Modifier checks (`analysis/kotlin/modifier.rs`)

- **`K02009` `DuplicateModifier`** (`REQ-5659`) and **`K02010`
  `ConflictingModifiers`** (`REQ-5660`): `ModifierListCheck` reads the
  soft-keyword `IDENT` and `in` keyword tokens of a `KT_MODIFIER_LIST`,
  on declarations, parameters, type parameters and type projections, and
  compares each modifier with every earlier one, as `kotlinc` does:
  - A repeated modifier is `K02009` at the repetition:
    `"This modifier appears more than once on this declaration. Remove the duplicate."`;
    `kotlinc` `REPEATED_MODIFIER`.
  - An incompatible pair is `K02010` at both modifiers; `kotlinc`
    `INCOMPATIBLE_MODIFIERS`. The pairs are `in` + `out`; two of
    `public`, `protected`, `private`, `internal`; two of `abstract`,
    `open`, `final`, `sealed`, except `abstract` with `open` or
    `sealed`; `data` with `open`, `inner`, `abstract`, `sealed`,
    `inline`, `value` or `expect`; `inline` + `value`; `const` with
    `abstract`, `open` or `override`; `private` + `override`;
    `crossinline` + `noinline`; `sealed` + `inner`; `expect` + `actual`.
  - `private` with `open` or `abstract` is `K02010` except on a class,
    interface or object.
  - A modifier gets at most one of `K02009`, `K02010` and `K02011`: the
    first found. It is compared with each earlier modifier in source
    order, then checked for applicability, and a later modifier's
    comparison can report an earlier one that has no error yet. So the
    third modifier of `in out in` is `K02009`, and the third of
    `final open open` is `K02010`.
  - Neither code offers a quick fix. Message:
    `"These modifiers are incompatible on the same declaration. Remove one of them."`;
    `kotlinc` `INCOMPATIBLE_MODIFIERS`.
- **`K02011` `ModifierNotApplicable`** (`REQ-5661`):
  `modifier_not_applicable_to_kind` tests a modifier against the
  modifier list's parent kind: `const` and `lateinit` require
  `KT_PROPERTY_DECL`; `vararg` requires `KT_PARAM` or `KT_CLASS_PARAM`;
  `reified` requires `KT_TYPE_PARAM`; `tailrec`, `operator`, and `infix`
  require `KT_FUN_DECL`. `public`, `private`, `protected`, and
  `internal` are rejected on a `KT_CLASS_PARAM` without `val` or `var`.
  Message:
  `"This modifier is not allowed on this declaration kind or in this position. Remove it."`;
  `kotlinc` `WRONG_MODIFIER_TARGET`.

#### Property and destructuring checks (`analysis/kotlin/property/mod.rs`)

`PropertyDeclCheck` visits each `KT_PROPERTY_DECL` and builds a
`PropertySummary` of its tokens and child nodes:

- **`K02012` `ValWithSetter`** (`REQ-5662`): `is_val` with non-empty
  `setter_ranges`, emitting once per `KT_SETTER`. Message:
  `"A 'val' property is read-only and cannot have a 'set' accessor. Change 'val' to 'var', or remove the setter."`;
  `kotlinc` `VAL_WITH_SETTER`.
- **`K02013` `ConstWithoutInitializer`** (`REQ-5663`): `has_const`
  without a direct `EQ` child. Message:
  `"A 'const val' must have an initializer. Add '= <constant expression>'."`;
  `kotlinc` `CONST_VAL_WITHOUT_INITIALIZER`.
- **`K02014` `ConstInWrongScope`** (`REQ-5664`): `has_const` while
  `SyntaxContext::kotlin_const_scope_valid` is `false` (valid at file
  root and as a direct member of a plain or companion `KT_OBJECT_DECL`;
  invalid in classes, object literals, functions, accessors, secondary
  constructors, lambdas, and statement blocks). Message:
  `"'const val' is only allowed at the top level, in an 'object', or in a 'companion object'. Move the declaration, or use plain 'val'."`;
  `kotlinc` `CONST_VAL_NOT_TOP_LEVEL_OR_OBJECT`.
- **`K02015` `AbstractPropertyWithInitializer`** (`REQ-5665`,
  `REQ-8450`): `has_abstract` with any of `has_initializer`,
  `has_delegate` (`KT_PROPERTY_DELEGATE`), `has_getter_body`, or
  `has_setter_body`. It reports zero false positives on the Kotlin
  compiler's `codegen/box` test data (`REQ-8450`). Message:
  `"An 'abstract' property cannot have an initializer, a delegate, or accessor bodies. Remove them, or drop 'abstract'."`;
  `kotlinc` `ABSTRACT_PROPERTY_WITH_INITIALIZER`,
  `ABSTRACT_PROPERTY_WITH_GETTER`, `ABSTRACT_PROPERTY_WITH_SETTER`.
- **`K02016` `LateinitOnVal`** (`REQ-5666`): `has_lateinit` and
  `is_val`. Message:
  `"'lateinit' can only be applied to a 'var'. Change 'val' to 'var', or remove 'lateinit'."`;
  `kotlinc` `INAPPLICABLE_LATEINIT_MODIFIER`.
- **`K02017` `LateinitWithInitializer`** (`REQ-5667`): `has_lateinit`
  and `has_initializer`. Message:
  `"A 'lateinit' property defers initialization and cannot have an initializer. Remove the initializer, or drop 'lateinit'."`;
  `kotlinc` `INAPPLICABLE_LATEINIT_MODIFIER`.
- **`K02018` `GetterWithExplicitParameters`** (`REQ-5668`): A
  `KT_GETTER`'s `KT_PARAM_LIST` contains tokens other than parentheses
  and trivia. Message:
  `"A property getter never takes parameters — it is called implicitly when the property is read. Remove the parameter list."`;
  `kotlinc` `SYNTAX`.
- **`K02019` `AbstractPropertyInNonAbstractClass`** (`REQ-5669`):
  `has_abstract` while
  `SyntaxContext::kotlin_abstract_or_interface_scope` is `false`
  (allowed in interfaces, `abstract`, `enum`, and `sealed` classes).
  Message:
  `"An 'abstract' property is only allowed in an 'abstract' class, interface, sealed class, or enum class. Make the enclosing class 'abstract', or give the property a body and initializer."`;
  `kotlinc` `ABSTRACT_PROPERTY_IN_NON_ABSTRACT_CLASS`.
- **`K02025` `InitializerRequiredForDestructuringDeclaration`**
  (`REQ-5675`): `has_destructuring` (`KT_DESTRUCTURING_DECL`) without a
  direct `EQ` child (`KT_PROPERTY_DELEGATE` does not satisfy the
  requirement). Message:
  `"Add an '= expr' initializer; destructuring declarations cannot use 'by' delegation."`;
  `kotlinc` `INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION`.
- **`K02026` `VariableWithNoTypeNoInitializer`** (`REQ-5676`): A
  non-destructuring `KT_PROPERTY_DECL` with no direct `COLON` type
  annotation, no direct `EQ` initializer, no `KT_PROPERTY_DELEGATE`, and
  no `KT_GETTER`. Message:
  `"A 'val' or 'var' needs either a declared type or an initializer. Add ': Type' or '= value'."`;
  `kotlinc` `VARIABLE_WITH_NO_TYPE_NO_INITIALIZER`,
  `PROPERTY_WITH_NO_TYPE_NO_INITIALIZER`.
- **`K02027` `PropertyInitializerError`** (`REQ-5677`): A non-`abstract`
  property (`PropertyDeclCheck` in `property/mod.rs` guards `K02027`
  with `!summary.has_abstract`) with a direct `EQ` initializer that is a
  direct member of an interface
  (`SyntaxContext::kotlin_interface_member_scope` is `true` and the
  property's direct parent is `KT_CLASS_BODY`). Local properties inside
  interface accessors, nested expression scopes, or nested types are not
  flagged. Explicitly `abstract` properties report `K02015` alone.
  Message:
  `"This property cannot have an initializer for its declaration shape (abstract, interface, no backing field, or an explicit 'field'). Remove the initializer, or change the declaration."`;
  `kotlinc` `PROPERTY_INITIALIZER_IN_INTERFACE`.

#### Function and parameter checks (`analysis/kotlin/function.rs`)

- **`K02020` `AbstractFunctionWithBody`** (`REQ-5670`): `FunDeclCheck`
  on `KT_FUN_DECL` finds `abstract` together with a `KT_BLOCK` or direct
  `EQ` expression body. Message:
  `"An 'abstract' function cannot have an implementation body. Remove the body, or drop 'abstract'."`;
  `kotlinc` `ABSTRACT_FUNCTION_WITH_BODY`.
- **`K02021` `ExternalFunctionWithBody`** (`REQ-5671`): `FunDeclCheck`
  finds `external` together with a body other than `= definedExternally`
  (`body_is_defined_externally`). Message:
  `"An 'external' function's implementation is provided by the platform. Remove the body."`;
  `kotlinc` `EXTERNAL_DECLARATION_CANNOT_HAVE_BODY`.
- **`K02022` `AbstractFunctionInNonAbstractClass`** (`REQ-5672`):
  `FunDeclCheck` finds `abstract` while
  `SyntaxContext::kotlin_abstract_or_interface_scope` is `false`.
  Message:
  `"An 'abstract' function is only allowed in an 'abstract' class, interface, sealed class, or enum class. Make the enclosing class 'abstract', or give the function a body."`;
  `kotlinc` `ABSTRACT_FUNCTION_IN_NON_ABSTRACT_CLASS`.
- **`K02023` `MultipleVarargParameters`** (`REQ-5673`): On
  `KT_PARAM_LIST` and `KT_CLASS_PARAM_LIST`, records the first `vararg`
  parameter and flags each subsequent `vararg` parameter at its own
  range, across functions and primary/secondary constructors. Message:
  `"A function can have at most one 'vararg' parameter. Remove the extra 'vararg'."`;
  `kotlinc` `MULTIPLE_VARARG_PARAMETERS`.
- **`K02028` `ValOrVarOnParameter`** (`REQ-5678`): `ValOrVarOnParameter`
  on `KT_PARAM` inside a `KT_PARAM_LIST` owned by `KT_FUN_DECL` or
  `KT_SECONDARY_CONSTRUCTOR` flags a direct `KT_VAL_KW` or `KT_VAR_KW`
  token. Message:
  `"'val'/'var' is not allowed on a function parameter. Remove the modifier (use a primary-constructor parameter to declare a property)."`;
  `kotlinc` `VAL_OR_VAR_ON_FUN_PARAMETER`,
  `VAL_OR_VAR_ON_SECONDARY_CONSTRUCTOR_PARAMETER`.
- **`K02029` `InlineParameterModifierWithoutInline`** (`REQ-5679`): On
  `KT_PARAM` inside a `KT_PARAM_LIST` whose parent `KT_FUN_DECL` lacks
  `inline`, flags each `noinline` or `crossinline` modifier token
  (`KT_CONTEXT_RECEIVER_LIST` entries are excluded). Message:
  `"'noinline'/'crossinline' is only allowed on a parameter of an 'inline' function. Mark the function 'inline', or remove the modifier."`;
  `kotlinc` `ILLEGAL_INLINE_PARAMETER_MODIFIER`.

### Conditions

| Code     | Condition                | Trigger                                    |
| -------- | ------------------------ | ------------------------------------------ |
| `K02024` | `missing-member-body`    | A concrete member function has no body.    |
| `K02024` | `missing-top-level-body` | A concrete top-level function has no body. |

Modifier comparison conditions:

| Code     | Condition                                   | Kind        | What the fixture shows / exclusion reason                                                                                         |
| -------- | ------------------------------------------- | ----------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `K02009` | `repeated-in-on-type-parameter`             | `fires`     | `in in` on a type parameter (`RepeatedInVarianceModifierIsFlagged.kt`)                                                            |
| `K02009` | `repeated-in-on-type-projection`            | `fires`     | `in in` on a type projection (`RepeatedInVarianceModifierIsFlagged.kt`)                                                           |
| `K02009` | `repeated-in-on-local-class-type-parameter` | `fires`     | `in in` on a local class (`RepeatedInVarianceModifierIsFlagged.kt`)                                                               |
| `K02009` | `repeated-modifier`                         | `fires`     | a repeated soft keyword (`MixedModifierErrorsReportOncePerModifier.kt`)                                                           |
| `K02009` | `single-modifier`                           | `near-miss` | each modifier written once (`CompatibleModifiersAreClean.kt`)                                                                     |
| `K02009` | `repeated-before-incompatible`              | `recovery`  | the repetition wins over a later pair, and the other modifiers are still compared (`MixedModifierErrorsReportOncePerModifier.kt`) |
| `K02010` | `variance`                                  | `fires`     | `in` with `out` (`IncompatibleModifiersAreFlagged.kt`)                                                                            |
| `K02010` | `visibility-pair`                           | `fires`     | two visibilities (`IncompatibleModifiersAreFlagged.kt`)                                                                           |
| `K02010` | `modality-pair`                             | `fires`     | `final` or `sealed` with `open` (`IncompatibleModifiersAreFlagged.kt`, `ScriptSyntaxErrors.kt`)                                   |
| `K02010` | `data-pair`                                 | `fires`     | `data` with a modifier it excludes (`IncompatibleModifiersAreFlagged.kt`)                                                         |
| `K02010` | `sealed-inner`                              | `fires`     | `sealed inner` (`IncompatibleModifiersAreFlagged.kt`)                                                                             |
| `K02010` | `const-pair`                                | `fires`     | `const` with `open`, `abstract` or `override` (`IncompatibleModifiersAreFlagged.kt`)                                              |
| `K02010` | `private-override`                          | `fires`     | `private override` (`IncompatibleModifiersAreFlagged.kt`)                                                                         |
| `K02010` | `crossinline-noinline`                      | `fires`     | `crossinline noinline` (`IncompatibleModifiersAreFlagged.kt`)                                                                     |
| `K02010` | `inline-value`                              | `fires`     | `inline value` (`IncompatibleModifiersAreFlagged.kt`)                                                                             |
| `K02010` | `private-outside-class`                     | `fires`     | `private` with `open` or `abstract` on a member (`IncompatibleModifiersAreFlagged.kt`)                                            |
| `K02010` | `expect-actual`                             | `fires`     | `expect actual` (`ExpectActualModifiersAreIncompatible.kt`)                                                                       |
| `K02010` | `class-only-exception`                      | `near-miss` | `private open` and `private abstract` classes and interfaces (`CompatibleModifiersAreClean.kt`)                                   |
| `K02010` | `warning-only-pair`                         | `near-miss` | `abstract open` and `sealed abstract` (`CompatibleModifiersAreClean.kt`)                                                          |
| `K02010` | `separate-modifiers`                        | `near-miss` | exclusive modifiers on separate declarations (`CompatibleModifiersAreClean.kt`)                                                   |
| `K02010` | `one-error-per-modifier`                    | `recovery`  | each modifier of a mixed list is marked once (`MixedModifierErrorsReportOncePerModifier.kt`)                                      |
| `K02010` | `incompatible-before-repeated`              | `recovery`  | a repetition that already conflicts with an earlier modifier (`MixedModifierErrorsReportOncePerModifier.kt`)                      |
| `K02009` | -                                           | `unknown`   | modifier tokens only; no name or type is resolved                                                                                 |
| `K02009` | -                                           | `gate`      | no language version or feature changes the result                                                                                 |
| `K02009` | -                                           | `binary`    | source modifiers only, never class files                                                                                          |
| `K02010` | -                                           | `unknown`   | modifier tokens only; no name or type is resolved                                                                                 |
| `K02010` | -                                           | `gate`      | no language version or feature changes the result                                                                                 |
| `K02010` | -                                           | `binary`    | source modifiers only, never class files                                                                                          |

Property scope and initializer conditions:

| Code     | Condition                                | Kind        | What the fixture shows / exclusion reason                                                                                                               |
| -------- | ---------------------------------------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K02014` | `const-in-accessor`                      | `fires`     | `const val` inside an object getter or setter (`ConstValInObjectAccessorIsFlagged.kt`)                                                                  |
| `K02014` | `const-in-init`                          | `fires`     | `const val` inside an object `init` block (`ConstValInObjectAccessorIsFlagged.kt`)                                                                      |
| `K02014` | `const-in-lambda`                        | `fires`     | `const val` inside a lambda in an object (`ConstValInObjectAccessorIsFlagged.kt`)                                                                       |
| `K02014` | `const-in-secondary-constructor`         | `fires`     | `const val` inside a secondary constructor body (`ConstValInObjectAccessorIsFlagged.kt`)                                                                |
| `K02014` | `object-member-const-val`                | `near-miss` | direct `const val` before and after nested scopes in an `object` (`ConstValInObjectAccessorIsFlagged.kt`)                                               |
| `K02014` | `scope-restored-after-wrong-scope-const` | `recovery`  | subsequent invalid and valid `const val` declarations in the same `object` are each diagnosed or accepted once (`ConstValInObjectAccessorIsFlagged.kt`) |
| `K02014` | -                                        | `unknown`   | syntax-tree scope only; no name or type is resolved                                                                                                     |
| `K02014` | -                                        | `gate`      | no language version or feature changes the result                                                                                                       |
| `K02014` | -                                        | `binary`    | source declarations only, never class files                                                                                                             |
| `K02027` | `interface-property-initializer`         | `fires`     | direct initialized `val`, `var`, `when`-initialized property, and nested interface member (`InterfacePropertyInitializerIsFlagged.kt`)                  |
| `K02027` | `interface-accessor-local-properties`    | `near-miss` | initialized local `val`s in interface getter, expression-body lambda, `if` block, and setter (`InterfaceAccessorLocalPropertiesAreClean.kt`)            |
| `K02027` | `non-interface-member-in-interface`      | `near-miss` | initialized properties in an anonymous object literal, nested class, companion object, and `when` subject (`InterfacePropertyInitializerIsFlagged.kt`)  |
| `K02027` | `interface-property-after-nested-scope`  | `recovery`  | direct initialized interface property after nested scopes is still flagged once without cascading (`InterfacePropertyInitializerIsFlagged.kt`)          |
| `K02027` | -                                        | `unknown`   | syntax-tree declaration shape only; no name or type is resolved                                                                                         |
| `K02027` | -                                        | `gate`      | no language version or feature changes the result                                                                                                       |
| `K02027` | -                                        | `binary`    | source declarations only, never class files                                                                                                             |

## Failure paths

- **Parser codes**: `K02001` consumes the duplicate `suspend`; `K02002`
  and `K02005` parse and absorb `= expr`; `K02003`, `K02004`, `K02006`,
  `K02007`, and `K02008` wrap the offending keyword in an `ERROR` node
  via `error_and_bump_diagnostic` and continue; `K02024` wraps the
  missing-body site in an `ERROR` node so the declaration still lowers.
- **Syntax-analysis codes**: every check emits and continues without
  mutating the CST; `K02009` keeps the first modifier occurrence as
  canonical; `K02010` marks each incompatible modifier once; `K02023`
  keeps the first `vararg` parameter as canonical.
- **Downstream lowering**: `K02025` lowers each destructuring
  component's `Stmt::Let` with `initializer: None`; `K02026` lowers the
  binding with `TypeKind::Error` and no initializer; `K02027` lowers the
  property without the offending initializer; `K02028` lowers the
  parameter as a plain value parameter.
