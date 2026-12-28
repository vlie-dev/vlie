---
id: SPC-1780
artifact: spec
status: live
revised: 2026-12-28
states:
  [
    REQ-6851,
    REQ-6852,
    REQ-6853,
    REQ-6854,
    REQ-6855,
    REQ-6856,
    REQ-6857,
    REQ-6858,
    REQ-6859,
    REQ-6850,
    REQ-6862,
    REQ-6863,
    REQ-6877,
    REQ-6879,
    REQ-6881,
    REQ-6883,
    REQ-6957,
    REQ-8175,
  ]
---

# Kotlin language-version gate diagnostics (K27)

## Status

| Metric            | Value                                                                                                                                                                              |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `27` (`version-gates`, compiler rule)                                                                                                                                              |
| Implemented codes | `18` (`K27001`–`K27018`; severity: `18` errors, `0` warnings)                                                                                                                      |
| Reserved codes    | `0`                                                                                                                                                                                |
| Counterparts      | `18` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                                                  |
| Gold fixtures     | `48` in `27-version-gates/` (a rejecting fixture for every code but `K27015`–`K27017`, and stable, opt-in, explicit-disable and near-miss ones); `K27015`–`K27017` in `01-syntax/` |
| Emitting crates   | `vlie-parser` (`analysis/kotlin/{version_gates,feature_gates}.rs`), `vlie-cfg` (`kotlin_jumps.rs`, `K27013`)                                                                       |

## Scope

Theme `27` covers syntactically valid Kotlin constructs that require a
newer target language version than the module's configured Kotlin
version. It also covers constructs of experimental features, which no
released version turns on. Eighteen error codes (`K27001` through
`K27018`) are implemented.

## Boundary

- The Kotlin parser accepts every gated construct unconditionally
  regardless of target version (`REQ-1172`). Each check emits its error
  only when `SyntaxContext::kotlin_version`
  (`crates/vlie-parser/src/analysis/mod.rs`) is strictly below the
  construct's stable-release threshold (`REQ-7220`).
- `K27001`–`K27009`, `K27012`, and `K27018` run in syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/version_gates.rs`) as direct
  `SyntaxCheck` implementations matched on a dedicated CST node or
  operator token, anchored on `node.text_range`; `K27012` anchors on the
  annotation entry, and `K27018` anchors on `[` for bracket
  destructuring and on each component's `val`/`var` for full-form
  parenthesized destructuring.
- `K27010`, `K27011` and `K27014`–`K27017` are rows of the `GATES` table
  in `analysis/kotlin/feature_gates.rs`. A row names the feature, its
  code and the syntax that uses it, and
  `TargetVersions::kotlin_feature_enabled` answers from
  `KOTLIN_FEATURES` (`SPC-0180`), which holds the release and the opt-in
  flag. `K27013` needs the call a lambda is passed to, so flow analysis
  reports it.
- One code and check per construct: each version-gated Kotlin construct
  owns a finalized `K27NNN` code and dedicated structural CST/token
  check rather than a single generic `UnsupportedFeature` catch-all
  diagnostic. Every construct has its own `sinceVersion` and syntactic
  shape (mirroring kotlinc's per-`LanguageFeature` table), and no
  generic token-to-version lookup covers constructs without enumerating
  them. Adding a gate requires a finalized `K27NNN` code, a
  `sinceVersion` verified from a primary source (`kotlinlang.org`
  release notes or kotlinc's `LanguageFeature` table), and sound
  structural CST detection. This per-construct model holds unless
  kotlinc exposes a machine-readable `LanguageFeature` table pairing
  `sinceVersion` with syntactic markers for a generic reporter, or
  per-construct card count causes threshold drift caught by fixtures.
- Each gate defaults to the construct's stable release (`REQ-7220`).
  Explicit opt-ins apply to the individual feature in the requesting
  compilation.
- The named context parameter fixtures record kotlinc 2.4.20 accepting
  `-Xcontext-parameters` at language levels 2.1 and 2.2, the language
  switch at 2.1, and no flag at 2.4. At 2.3 without a flag the compiler
  reports `UNSUPPORTED_FEATURE`. Kotlinc 2.4.20 rejects the legacy
  receiver flag itself (`CONTEXT_PARAMETERS_ARE_DEPRECATED`) and reports
  `CONTEXT_RECEIVERS_DEPRECATED` on a bare list. Vlie retains the legacy
  opt-in for older projects under REQ-6856.
- `K27006` (`ContextReceiverBelowMinVersion`) single-code threshold:
  `KT_CONTEXT_RECEIVER_LIST` gates at `KotlinVersion::V2_4`, where named
  `context(name: Type)` parameters are stable; legacy unnamed
  `context(Type)` receivers never stabilize. One diagnostic covers both
  forms, which share the node. A list naming its parameters is admitted
  when the kotlinc arguments pass `-Xcontext-parameters` (or
  `-XXLanguage:+ContextParameters`), and a list of bare receiver types
  at any version when they pass `-Xcontext-receivers` (or
  `-XXLanguage:+ContextReceivers`); a list is named when any of its
  `KT_PARAM` children has a `:`.
- **Opt-ins:** `K27005` is not reported under `-Xwhen-guards` and
  `K27009` not under `-Xnested-type-aliases`, and `K27011` not under
  `-Xmulti-dollar-interpolation`, as kotlinc accepts those constructs
  early with the flag. `K27011` accepts `-Xmulti-dollar-interpolation`,
  `K27013` `-Xnon-local-break-continue`, `K27014`
  `-Xexplicit-backing-fields`, `K27015` `-Xlocal-type-aliases`, `K27016`
  `-Xcollection-literals`, and `K27018` `-Xname-based-destructuring`
  (`=only-syntax`, `=name-mismatch`, or `=complete`). Every feature also
  has its `-XXLanguage:+Feature` switch, the only one that enables
  `ContractSyntaxV2` (`K27017`). The flags reach the check through
  `TargetVersions::kotlin_features` (`SPC-0180`).
- Thresholds are the construct's stable release, per the official Kotlin
  release notes and `LanguageFeature.sinceVersion`: trailing commas in
  1.4 (`kotlinlang.org/docs/whatsnew14.html`), multi-dollar
  interpolation in 2.2 (`kotlinlang.org/docs/whatsnew22.html`),
  `@JvmStatic`/`@JvmField` in interface companions in 1.3
  (`kotlinlang.org/docs/whatsnew13.html`), and name-based destructuring
  in 2.5 (`LanguageFeature.NameBasedDestructuring`, KT-19627). Each is
  reported once per construct at the offending token or annotation
  entry, so nested lists each report their own comma. The short form
  `val (x = y) = ...` (`EnableNameBasedDestructuringShortForm`) has no
  stable version and is deliberately left ungated (a documented
  divergence from `kotlinc`, which reports `UNSUPPORTED_FEATURE` for
  `EnableNameBasedDestructuringShortForm` when that experimental feature
  is off, as recorded in `NameBasedDestructuringShortFormUngated.kt`).
- Per-file target-version resolution and the full threshold catalog live
  in `SPC-0180`.

## Behaviour

Every implemented code in this theme has default severity `Error` and no
lint category. Every code but `K27012` carries
`Counterpart::Kotlinc(&["UNSUPPORTED_FEATURE"])` (with `UNSUPPORTED` as
well for `K27016`) in `crates/vlie-common/src/diagnostics/kind.rs`.
`K27012` carries
`Counterpart::Kotlinc(&["JVM_STATIC_NOT_IN_OBJECT_OR_CLASS_COMPANION", "INAPPLICABLE_JVM_FIELD"])`,
the names kotlinc reports for the construct below Kotlin 1.3
(`LanguageFeature.JvmStaticInInterface` and `JvmFieldInInterface`).

| Code     | Variant                                             | Level | Lint | Counterpart (`kind.rs`)                                                            | Stage           |
| -------- | --------------------------------------------------- | ----- | ---- | ---------------------------------------------------------------------------------- | --------------- |
| `K27001` | `KSealedInterfaceBelowMinVersion`                   | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27002` | `KValueClassBelowMinVersion`                        | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27003` | `KFunInterfaceBelowMinVersion`                      | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27004` | `KDataObjectBelowMinVersion`                        | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27005` | `KWhenGuardBelowMinVersion`                         | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27006` | `KContextReceiverBelowMinVersion`                   | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27007` | `KDefinitelyNonNullTypeBelowMinVersion`             | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27008` | `KRangeUntilOperatorBelowMinVersion`                | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27009` | `KNestedTypeAliasBelowMinVersion`                   | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27010` | `KTrailingCommaBelowMinVersion`                     | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27011` | `KMultiDollarInterpolationBelowMinVersion`          | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27012` | `KJvmAnnotationInInterfaceCompanionBelowMinVersion` | Error | none | `kotlinc["JVM_STATIC_NOT_IN_OBJECT_OR_CLASS_COMPANION", "INAPPLICABLE_JVM_FIELD"]` | syntax analysis |
| `K27013` | `KBreakContinueInInlineLambdaBelowMinVersion`       | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | flow analysis   |
| `K27014` | `KExplicitBackingFieldBelowMinVersion`              | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27015` | `KLocalTypeAliasNotEnabled`                         | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27016` | `KCollectionLiteralNotEnabled`                      | Error | none | `kotlinc["UNSUPPORTED_FEATURE", "UNSUPPORTED"]`                                    | syntax analysis |
| `K27017` | `KContractSyntaxNotEnabled`                         | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |
| `K27018` | `KNameBasedDestructuringBelowMinVersion`            | Error | none | `kotlinc["UNSUPPORTED_FEATURE"]`                                                   | syntax analysis |

### Checks and thresholds

| Code     | Check and trigger                                                                                                                                                                                                                                                                                                                                      | Threshold | Kotlin feature                                |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------- | --------------------------------------------- |
| `K27001` | `ClassModifierVersionCheck`: interface `KT_CLASS_DECL` with `sealed` modifier; anchored on `KT_CLASS_DECL` (REQ-6851)                                                                                                                                                                                                                                  | `V1_5`    | `SealedInterfaces`                            |
| `K27002` | `ClassModifierVersionCheck`: `KT_CLASS_DECL` with `value` modifier; anchored on `KT_CLASS_DECL` (REQ-6852)                                                                                                                                                                                                                                             | `V1_5`    | `ValueClasses`                                |
| `K27003` | `ClassModifierVersionCheck`: interface `KT_CLASS_DECL` with `KT_FUN_KW` modifier; anchored on `KT_CLASS_DECL` (REQ-6853)                                                                                                                                                                                                                               | `V1_4`    | `FunctionalInterfaceConversion`               |
| `K27004` | `DataObjectVersionCheck`: `KT_OBJECT_DECL` with `data` modifier; anchored on `KT_OBJECT_DECL` (REQ-6854)                                                                                                                                                                                                                                               | `V1_9`    | `DataObjects`                                 |
| `K27005` | `WhenGuardVersionCheck`: `KT_WHEN_GUARD`; anchored on `KT_WHEN_GUARD` (REQ-6855)                                                                                                                                                                                                                                                                       | `V2_2`    | `WhenGuards`                                  |
| `K27006` | `ContextReceiverVersionCheck`: `KT_CONTEXT_RECEIVER_LIST` (covers `context(Type)` and `context(name: Type)`); anchored on the list (REQ-6856)                                                                                                                                                                                                          | `V2_4`    | `ContextParameters`                           |
| `K27007` | `DefinitelyNonNullTypeVersionCheck`: `KT_DEFINITELY_NON_NULL_TYPE`; anchored on `KT_DEFINITELY_NON_NULL_TYPE` (REQ-6857)                                                                                                                                                                                                                               | `V1_7`    | `DefinitelyNonNullableTypes`                  |
| `K27008` | `RangeUntilOperatorVersionCheck`: `KT_RANGE_EXPR` with a direct `RANGE_UNTIL` (`..<`) token; anchored on `KT_RANGE_EXPR` (REQ-6858)                                                                                                                                                                                                                    | `V1_8`    | `RangeUntilOperator`                          |
| `K27009` | `NestedTypeAliasVersionCheck`: `KT_TYPEALIAS_DECL` whose parent is `KT_CLASS_BODY`; anchored on `KT_TYPEALIAS_DECL` (REQ-6859)                                                                                                                                                                                                                         | `V2_3`    | `NestedTypeAliases`                           |
| `K27010` | A `COMMA` before the closing token of a parameter, argument, type, index, destructuring, `context`, lambda parameter or collection literal list, or before the `->` of a `when` entry; anchored on the comma. An enum's last entry may always end with one (REQ-6862)                                                                                  | `V1_4`    | `TrailingCommas`                              |
| `K27011` | `KT_STRING_TEMPLATE_EXPR` with a direct `INTERPOLATION_PREFIX` token; anchored on the prefix (REQ-6863)                                                                                                                                                                                                                                                | `V2_2`    | `MultiDollarInterpolation`                    |
| `K27012` | `JvmAnnotationInInterfaceCompanionVersionCheck`: a `KT_ANNOTATION` naming `JvmStatic` or `JvmField` (simple or qualified) on a direct member of a companion `KT_OBJECT_DECL` declared in an interface body, or on a getter or setter of such a property, in any entry of a bracketed annotation list; anchored on the `KT_ANNOTATION_ENTRY` (REQ-6877) | `V1_3`    | `JvmStaticInInterface`, `JvmFieldInInterface` |
| `K27013` | A `break` or `continue` that crosses only inline lambdas on the way to its loop; anchored on the jump (REQ-6850)                                                                                                                                                                                                                                       | `V2_2`    | `BreakContinueInInlineLambdas`                |
| `K27014` | `KT_BACKING_FIELD`; anchored on the field (REQ-6957)                                                                                                                                                                                                                                                                                                   | `V2_4`    | `ExplicitBackingFields`                       |
| `K27015` | `KT_TYPEALIAS_DECL` outside the source file and a class body; anchored on the declaration (REQ-6879)                                                                                                                                                                                                                                                   | none      | `LocalTypeAliases`                            |
| `K27016` | The outermost `KT_COLLECTION_LITERAL_EXPR` outside an annotation and an annotation class's parameter default (REQ-6881)                                                                                                                                                                                                                                | none      | `CollectionLiterals`                          |
| `K27017` | The `[...]` of a `contract` clause in a file that imports from `kotlin.contracts`; anchored on the brackets. kotlinc ignores the clause without such an import (REQ-6883)                                                                                                                                                                              | none      | `ContractSyntaxV2`                            |
| `K27018` | `NameBasedDestructuringVersionCheck`: `KT_DESTRUCTURING_DECL` with `[` (anchored on `[`) or parenthesized components carrying `val`/`var` (anchored on each `val`/`var`); short form `val (x = y) = ...` stays ungated (REQ-8175)                                                                                                                      | `V2_5`    | `NameBasedDestructuring`                      |

### Message templates

- `K27001`:
  `"Sealed interfaces require Kotlin 1.5+. Set 'languageVersion' to 1.5 or higher, or use an abstract class instead."`
- `K27002`:
  `"Value classes require Kotlin 1.5+. Set 'languageVersion' to 1.5 or higher, or use a regular class."`
- `K27003`:
  `"Functional interfaces require Kotlin 1.4+. Set 'languageVersion' to 1.4 or higher, or use a regular interface with a single abstract method."`
- `K27004`:
  `"Data objects require Kotlin 1.9+. Set 'languageVersion' to 1.9 or higher, or use a regular object."`
- `K27005`:
  `"When guards require Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or restructure the branches using nested if-expressions."`
- `K27006`:
  `"Context parameters require Kotlin 2.4+ for the stable form. Set 'languageVersion' to 2.4 or higher, or pass dependencies as explicit parameters."`
- `K27007`:
  `"Definitely non-nullable types ('T & Any') require Kotlin 1.7+. Set 'languageVersion' to 1.7 or higher, or restructure the generic bound to avoid the intersection type."`
- `K27008`:
  `"The '..<' operator requires Kotlin 1.8+. Set 'languageVersion' to 1.8 or higher, or use the 'until' function instead."`
- `K27009`:
  `"A 'typealias' declared inside a class, interface, or object requires Kotlin 2.3+. Set 'languageVersion' to 2.3 or higher, or move the typealias to the top level."`
- `K27010`:
  `"A trailing comma requires Kotlin 1.4+. Set 'languageVersion' to 1.4 or higher, or remove the comma before the closing delimiter."`
- `K27011`:
  `"Multi-dollar string interpolation requires Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or use a single-dollar string template."`
- `K27012`:
  `"'@JvmStatic' and '@JvmField' on a member of an interface companion object require Kotlin 1.3+. Set 'languageVersion' to 1.3 or higher, or remove the annotation."`
- `K27013`:
  `"A 'break' or 'continue' out of an inline lambda requires Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or restructure the loop."`
- `K27014`:
  `"An explicit backing field requires Kotlin 2.4+. Set 'languageVersion' to 2.4 or higher, or declare a separate private property."`
- `K27015`:
  `"Local type aliases are experimental. Enable them with '-Xlocal-type-aliases', or move the typealias to the top level."`
- `K27016`:
  `"Collection literals outside annotations are experimental. Enable them with '-Xcollection-literals', or call a function such as 'listOf'."`
- `K27017`:
  `"The 'contract [...]' clause is experimental. Enable it with '-XXLanguage:+ContractSyntaxV2', or call 'contract { ... }' in the body."`
- `K27018`:
  `"Name-based destructuring requires Kotlin 2.5+. Set 'languageVersion' to 2.5 or higher, or use positional destructuring with parentheses."`

### Quick-fix decision for `K27018`

`K27018` offers no quick fix. Rewriting full-form name-based
destructuring `(val a = x, var b = y) = p` to positional destructuring
depends on the receiver's `componentN()` declaration order and can
silently swap bindings or fail to compile when property order differs
from names, while raising `languageVersion` to `2.5` is a build-file
configuration change outside the Kotlin source file.

### Conditions

Each condition for `K27018`, paired with its fixture under
`tests/diagnostics/kotlin/27-version-gates/` (`REQ-9433`):

| Code     | Condition                        | Kind        | Fixture and what it shows                                                                                                                                                          |
| -------- | -------------------------------- | ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K27018` | `full-form-local-val`            | `fires`     | `NameBasedDestructuringBelowMinVersion.kt`: multi-component full-form local destructuring `val` component reports `K27018` on `val` at Kotlin 2.4                                  |
| `K27018` | `full-form-local-var`            | `fires`     | `NameBasedDestructuringBelowMinVersion.kt`: multi-component full-form local destructuring `var` component reports `K27018` on `var` at Kotlin 2.4                                  |
| `K27018` | `bracket-form-local`             | `fires`     | `NameBasedDestructuringBelowMinVersion.kt`: local bracket destructuring `val [c, d] = p` reports `K27018` on `[` at Kotlin 2.4                                                     |
| `K27018` | `full-form-for`                  | `fires`     | `NameBasedDestructuringBelowMinVersion.kt`: `for ((val e = x) in points)` reports `K27018` on `val` at Kotlin 2.4                                                                  |
| `K27018` | `bracket-form-for`               | `fires`     | `NameBasedDestructuringBelowMinVersion.kt`: `for ([g, h] in points)` reports `K27018` on `[` at Kotlin 2.4                                                                         |
| `K27018` | `full-form-lambda`               | `fires`     | `NameBasedDestructuringBelowMinVersion.kt`: lambda parameter `{ (val i = x) -> i }` reports `K27018` on `val` at Kotlin 2.4                                                        |
| `K27018` | `bracket-form-lambda`            | `fires`     | `NameBasedDestructuringBelowMinVersion.kt`: lambda parameter `{ [j, k] -> j + k }` reports `K27018` on `[` at Kotlin 2.4                                                           |
| `K27018` | `short-and-positional-near-miss` | `near-miss` | `NameBasedDestructuringShortFormUngated.kt`: short form `val (a = x) = p` and positional `val (b, c) = p` stay ungated at Kotlin 2.4                                               |
| `K27018` | `stable-at-25`                   | `gate`      | `NameBasedDestructuringAtStable.kt`: full and bracket forms across local, `for`, and lambda positions are accepted at Kotlin 2.5                                                   |
| `K27018` | `opt-in-below-25`                | `gate`      | `NameBasedDestructuringOptIn.kt`: full and bracket forms across local, `for`, and lambda positions are accepted at Kotlin 2.4 with `-Xname-based-destructuring=only-syntax`        |
| `K27018` | `disabled-at-25-full-val`        | `gate`      | `NameBasedDestructuringDisabledAt25.kt`: `-XXLanguage:-NameBasedDestructuring` at Kotlin 2.5 re-enables `K27018` on `val` in multi-component full-form destructuring               |
| `K27018` | `disabled-at-25-full-var`        | `gate`      | `NameBasedDestructuringDisabledAt25.kt`: `-XXLanguage:-NameBasedDestructuring` at Kotlin 2.5 re-enables `K27018` on `var` in multi-component full-form destructuring               |
| `K27018` | `disabled-at-25-bracket`         | `gate`      | `NameBasedDestructuringDisabledAt25.kt`: `-XXLanguage:-NameBasedDestructuring` at Kotlin 2.5 re-enables `K27018` on `[` in bracket destructuring                                   |
| `K27018` | -                                | `unknown`   | Inapplicable: `NameBasedDestructuringVersionCheck` is a pure CST syntax check reading only tokens and `TargetVersions`, never resolving symbols or types                           |
| `K27018` | -                                | `binary`    | Inapplicable: `NameBasedDestructuringVersionCheck` reads only parsed Kotlin source syntax and never inspects compiled class files                                                  |
| `K27018` | -                                | `recovery`  | Covered by `NameBasedDestructuringBelowMinVersion.kt`: seven gated forms in one function each report once while subsequent statements and the return expression continue analyzing |

### Oracle verification (`27-version-gates/`)

A directory-wide `kotlinc 2.4.20` oracle sweep (using
`-language-version 2.5` for default/2.5 fixtures and each fixture's
`//! language-version:` and `//! options:` headers) over all 48 fixtures
in `tests/diagnostics/kotlin/27-version-gates/` agrees on all 26
eligible `language-version >= 2.0` fixtures (including all four
rejecting, stable, opt-in, and explicit-disable `K27018` fixtures at
exact `UNSUPPORTED_FEATURE` line:column positions). The remaining 22
fixtures fall into three documented categories: 19 target
`language-version <= 1.9` (rejected by `kotlinc 2.4.20` with
`UNSUPPORTED_LANGUAGE_VERSION`; Vlie retains Kotlin 1.0–1.9 support
under `REQ-1173`), 2 pass deprecated `-Xcontext-receivers`
(`ContextReceiversOptIn.kt`, `ContextReceiversDoNotAdmitNamed.kt`;
retained under `REQ-6856`), and 1 is the documented short-form
divergence (`NameBasedDestructuringShortFormUngated.kt`; `kotlinc`
reports `UNSUPPORTED_FEATURE@8:12` for experimental
`EnableNameBasedDestructuringShortForm`, whereas Vlie leaves it ungated
under `REQ-8175`).

## Failure paths

- Every gate leaves the CST intact and continues; the gated declaration,
  `when` guard, context parameter list, type, range expression, or
  nested `typealias` remains fully parsed and passes through downstream
  semantic analysis.
