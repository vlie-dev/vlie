---
id: SPC-1780
artifact: spec
status: live
revised: 2026-12-29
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

| Metric            | Value                                                                                                                 |
| ----------------- | --------------------------------------------------------------------------------------------------------------------- |
| Theme             | `27` (`version-gates`, compiler rule)                                                                                 |
| Implemented codes | `10` (`K27005`, `K27006`, `K27009`, `K27011`, `K27013`–`K27018`; severity: `10` errors, `0` warnings)                 |
| Reserved codes    | `0`                                                                                                                   |
| Counterparts      | `10` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                     |
| Gold fixtures     | `52` fixtures in the theme directory                                                                                  |
| Emitting crates   | `vlie-syntax-check-kotlin` (`src/{version_gates,feature_gates}.rs`), `vlie-cfg-queries` (`kotlin_jumps.rs`, `K27013`) |

## Scope

Theme `27` covers syntactically valid Kotlin constructs that require a
newer target language version than the module's configured Kotlin
version. It also covers constructs of experimental features, which no
released version turns on. Ten error codes are implemented.

A construct that every supported version has, one stable in 2.0 or
earlier, has no gate, and no compiler option turns it off: kotlinc 2.4
refuses `-XXLanguage:-Feature` for a feature of an unsupported version.

### Retired codes

`K27001`–`K27004`, `K27007`, `K27008`, `K27010` and `K27012` gated
constructs of Kotlin 1.3–1.9. Nothing can report them, and they are
never reused (`REQ-0800`).

## Boundary

- The Kotlin parser accepts every gated construct unconditionally
  regardless of target version (`REQ-1172`). Each check emits its error
  only when `SyntaxContext::kotlin_version`
  (`crates/syntax/vlie-syntax/src/analysis/context.rs`) is strictly
  below the construct's stable-release threshold (`REQ-7220`).
- `K27005`, `K27006`, `K27009` and `K27018` run in syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/version_gates.rs`) as
  direct `SyntaxCheck` implementations matched on a dedicated CST node,
  anchored on `node.text_range`; `K27018` anchors on `[` for bracket
  destructuring and on each component's `val`/`var` for full-form
  parenthesized destructuring.
- `K27011` and `K27014`–`K27017` are rows of the `GATES` table in
  `crates/syntax/vlie-syntax-check-kotlin/src/feature_gates.rs`. A row
  names the feature, its code and the syntax that uses it, and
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
- The named context parameter fixtures record the
  [reference kotlinc](SPC-0790-gold-test-harness.md#reference-compilers)
  accepting `-Xcontext-parameters` at language levels 2.1 and 2.2, the
  language switch at 2.1, and no flag at 2.4. At 2.3 without a flag the
  compiler reports `UNSUPPORTED_FEATURE`. That compiler rejects the
  legacy receiver flag itself (`CONTEXT_PARAMETERS_ARE_DEPRECATED`) and
  reports `CONTEXT_RECEIVERS_DEPRECATED` on a bare list. Vlie retains
  the legacy opt-in for older projects under REQ-6856.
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
  release notes and `LanguageFeature.sinceVersion`: multi-dollar
  interpolation in 2.2 (`kotlinlang.org/docs/whatsnew22.html`) and
  name-based destructuring in 2.5
  (`LanguageFeature.NameBasedDestructuring`, KT-19627). Each is reported
  once per construct at the offending token. The short form
  `val (x = y) = ...` (`EnableNameBasedDestructuringShortForm`) has no
  stable version and is deliberately left ungated (a documented
  divergence from `kotlinc`, which reports `UNSUPPORTED_FEATURE` for
  `EnableNameBasedDestructuringShortForm` when that experimental feature
  is off, as recorded in
  `NameBasedDestructuringBelowMinVersion_short_and_positional_near_miss.kt`).
- Per-file target-version resolution and the full threshold catalog live
  in `SPC-0180`.

## Behaviour

Every implemented code in this theme has default severity `Error` and no
lint category. Every code carries
`Counterpart::Kotlinc(&["UNSUPPORTED_FEATURE"])` (with `UNSUPPORTED` as
well for `K27016`) in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

### Checks and thresholds

| Code     | Check and trigger                                                                                                                                                                                                                        | Threshold | Kotlin feature                 |
| -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------- | ------------------------------ |
| `K27005` | `WhenGuardVersionCheck`: `KT_WHEN_GUARD`; anchored on `KT_WHEN_GUARD` (REQ-6855)                                                                                                                                                         | `V2_2`    | `WhenGuards`                   |
| `K27006` | `ContextReceiverVersionCheck`: `KT_CONTEXT_RECEIVER_LIST` (covers `context(Type)` and `context(name: Type)`); anchored on the list (REQ-6856)                                                                                            | `V2_4`    | `ContextParameters`            |
| `K27009` | `NestedTypeAliasVersionCheck`: `KT_TYPEALIAS_DECL` whose parent is `KT_CLASS_BODY`; anchored on `KT_TYPEALIAS_DECL` (REQ-6859)                                                                                                           | `V2_3`    | `NestedTypeAliases`            |
| `K27011` | `KT_STRING_TEMPLATE_EXPR` with a direct `INTERPOLATION_PREFIX` token; anchored on the prefix (REQ-6863)                                                                                                                                  | `V2_2`    | `MultiDollarInterpolation`     |
| `K27013` | A `break` or `continue` that crosses only inline lambdas on the way to its loop; anchored on the jump (REQ-6850)                                                                                                                         | `V2_2`    | `BreakContinueInInlineLambdas` |
| `K27014` | `KT_BACKING_FIELD`; anchored on the field (REQ-6957)                                                                                                                                                                                     | `V2_4`    | `ExplicitBackingFields`        |
| `K27015` | `KT_TYPEALIAS_DECL` outside the source file and a class body; anchored on the declaration (REQ-6879)                                                                                                                                     | none      | `LocalTypeAliases`             |
| `K27016` | The outermost `KT_COLLECTION_LITERAL_EXPR` outside an annotation and an annotation class's parameter default (REQ-6881)                                                                                                                  | none      | `CollectionLiterals`           |
| `K27017` | The `[...]` of a `contract` clause in a file that imports from `kotlin.contracts`; anchored on both brackets, or only the opening bracket when recovery leaves it unclosed. kotlinc ignores the clause without such an import (REQ-6883) | none      | `ContractSyntaxV2`             |
| `K27018` | `NameBasedDestructuringVersionCheck`: `KT_DESTRUCTURING_DECL` with `[` (anchored on `[`) or parenthesized components carrying `val`/`var` (anchored on each `val`/`var`); short form `val (x = y) = ...` stays ungated (REQ-8175)        | `V2_5`    | `NameBasedDestructuring`       |

### Message templates

- `K27005`:
  `"When guards require Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or restructure the branches using nested if-expressions."`
- `K27006`:
  `"Context parameters require Kotlin 2.4+ for the stable form. Set 'languageVersion' to 2.4 or higher, or pass dependencies as explicit parameters."`
- `K27009`:
  `"A 'typealias' declared inside a class, interface, or object requires Kotlin 2.3+. Set 'languageVersion' to 2.3 or higher, or move the typealias to the top level."`
- `K27011`:
  `"Multi-dollar string interpolation requires Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or use a single-dollar string template."`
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

### `quickfix` code action decision for `K27018`

`K27018` offers no `quickfix` code action. Rewriting full-form
name-based destructuring `(val a = x, var b = y) = p` to positional
destructuring depends on the receiver's `componentN()` declaration order
and can silently swap bindings or fail to compile when property order
differs from names, while raising `languageVersion` to `2.5` is a
build-file configuration change outside the Kotlin source file.

### Conditions

The table lists conditions and fixture targets for gates with stable
releases after Kotlin 2.0 and for experimental gates (`REQ-3435`,
`REQ-9433`). A dash records why a kind is inapplicable.

| Code     | Condition                                          | Kind        | What the fixture shows                                                                                                                                                                                |
| -------- | -------------------------------------------------- | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K27005` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27005` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27005` | `at-stable`                                        | `gate`      | The construct is accepted at Kotlin 2.2.                                                                                                                                                              |
| `K27005` | `below-stable`                                     | `gate`      | The construct is rejected one language level below the stable release.                                                                                                                                |
| `K27005` | `early-opt-in`                                     | `gate`      | The feature flag admits the construct below its stable release.                                                                                                                                       |
| `K27005` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27005` | `unguarded-when`                                   | `near-miss` | A when branch without a guard remains valid.                                                                                                                                                          |
| `K27005` | `when-guard-without-opt-in`                        | `fires`     | WhenGuard requires Kotlin 2.2 or a feature opt-in.                                                                                                                                                    |
| `K27006` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27006` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27006` | `at-stable`                                        | `gate`      | Named parameters are accepted at Kotlin 2.4.                                                                                                                                                          |
| `K27006` | `below-stable`                                     | `gate`      | The named parameter gate rejects at Kotlin 2.3 without a flag.                                                                                                                                        |
| `K27006` | `early-opt-in`                                     | `gate`      | The flag admits named parameters in Kotlin 2.1.                                                                                                                                                       |
| `K27006` | `language-switch`                                  | `gate`      | The explicit language feature switch admits named parameters in Kotlin 2.1.                                                                                                                           |
| `K27006` | `legacy-opt-in`                                    | `gate`      | Vlie accepts bare receivers with the legacy flag, which the current compiler rejects.                                                                                                                 |
| `K27006` | `legacy-receiver-without-opt-in`                   | `fires`     | A bare legacy context list at 2.3 without its corresponding opt-in reports. The current reference compiler rejects legacy context receivers as deprecated.                                            |
| `K27006` | `named-context-parameters-without-opt-in`          | `fires`     | Named context parameters are rejected in Kotlin 2.3.                                                                                                                                                  |
| `K27006` | `named-parameter-on-receiver-flag`                 | `fires`     | The legacy receiver flag does not enable named parameters.                                                                                                                                            |
| `K27006` | `opt-in-2-2`                                       | `gate`      | The flag admits named parameters in Kotlin 2.2.                                                                                                                                                       |
| `K27006` | `ordinary-parameter`                               | `near-miss` | An ordinary value parameter needs no context feature.                                                                                                                                                 |
| `K27006` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27006` | `soft-keyword-names`                               | `gate`      | Parameters named by soft keywords, on an anonymous function, are rejected at Kotlin 2.3.                                                                                                              |
| `K27006` | `soft-keyword-names-at-stable`                     | `gate`      | The same parameters are accepted at Kotlin 2.4.                                                                                                                                                       |
| `K27009` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27009` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27009` | `at-stable`                                        | `gate`      | The construct is accepted at Kotlin 2.3.                                                                                                                                                              |
| `K27009` | `below-stable`                                     | `gate`      | The construct is rejected one language level below the stable release.                                                                                                                                |
| `K27009` | `early-opt-in`                                     | `gate`      | The feature flag admits the construct below its stable release.                                                                                                                                       |
| `K27009` | `nested-type-alias-without-opt-in`                 | `fires`     | NestedTypeAlias requires Kotlin 2.3 or a feature opt-in.                                                                                                                                              |
| `K27009` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27009` | `top-level-type-alias`                             | `near-miss` | A top-level type alias remains legal.                                                                                                                                                                 |
| `K27011` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27011` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27011` | `at-stable`                                        | `gate`      | Prefixed string accepted at Kotlin 2.2.                                                                                                                                                               |
| `K27011` | `below-stable`                                     | `gate`      | The feature is rejected at Kotlin 2.1.                                                                                                                                                                |
| `K27011` | `early-opt-in`                                     | `gate`      | Feature flag accepts prefixed string below 2.2.                                                                                                                                                       |
| `K27011` | `multi-dollar-interpolation-below-2-2`             | `fires`     | A prefixed string preserving a literal dollar reports below 2.2.                                                                                                                                      |
| `K27011` | `multi-dollar-without-opt-in`                      | `fires`     | A prefixed string with interpolated expression reports below 2.2.                                                                                                                                     |
| `K27011` | `ordinary-string`                                  | `near-miss` | Ordinary string interpolation needs no prefix feature.                                                                                                                                                |
| `K27011` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27013` | `at-stable`                                        | `gate`      | Both non-local jumps are accepted at 2.2.                                                                                                                                                             |
| `K27013` | `below-stable`                                     | `gate`      | Both jumps report at 2.1.                                                                                                                                                                             |
| `K27013` | `binary-inline`                                    | `binary`    | The standard library inline function supplies the lambda boundary.                                                                                                                                    |
| `K27013` | `early-opt-in`                                     | `gate`      | The feature flag admits both jumps below 2.2.                                                                                                                                                         |
| `K27013` | `inline-break-without-opt-in`                      | `fires`     | Non-local break through an inline lambda reports below 2.2.                                                                                                                                           |
| `K27013` | `inline-continue-without-opt-in`                   | `fires`     | Non-local continue through an inline lambda reports below 2.2.                                                                                                                                        |
| `K27013` | `local-loop-jumps`                                 | `near-miss` | Jumps within their own loop need no inline-lambda feature.                                                                                                                                            |
| `K27013` | `report-once`                                      | `recovery`  | Each non-local jump reports once while the remaining jumps in the loop are still checked.                                                                                                             |
| `K27013` | `unknown-target`                                   | `unknown`   | An unresolved callable cannot establish a transparent inline lambda; the unresolved reference and opaque jump report instead.                                                                         |
| `K27014` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27014` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27014` | `at-stable`                                        | `gate`      | Explicit backing field is accepted at 2.4.                                                                                                                                                            |
| `K27014` | `backing-field-without-opt-in`                     | `fires`     | An explicit backing field reports at Kotlin 2.3.                                                                                                                                                      |
| `K27014` | `below-stable`                                     | `gate`      | Kotlin 2.3 rejects the field without opt-in.                                                                                                                                                          |
| `K27014` | `early-opt-in`                                     | `gate`      | Feature flag accepts explicit field before 2.4.                                                                                                                                                       |
| `K27014` | `implicit-field`                                   | `near-miss` | Implicit property backing fields remain legal.                                                                                                                                                        |
| `K27014` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27015` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27015` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27015` | `feature-disabled`                                 | `gate`      | The experimental feature remains disabled at the latest language level.                                                                                                                               |
| `K27015` | `feature-enabled`                                  | `gate`      | The explicit language feature opt-in admits the construct.                                                                                                                                            |
| `K27015` | `local-type-alias-without-opt-in`                  | `fires`     | Experimental feature reports without the opt-in.                                                                                                                                                      |
| `K27015` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27015` | `top-level-type-alias`                             | `near-miss` | Top-level aliases need no experimental feature.                                                                                                                                                       |
| `K27016` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27016` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27016` | `annotation-literal`                               | `near-miss` | Annotation literals and annotation defaults need no feature.                                                                                                                                          |
| `K27016` | `collection-literal-without-opt-in`                | `fires`     | Experimental feature reports without the opt-in.                                                                                                                                                      |
| `K27016` | `feature-disabled`                                 | `gate`      | The experimental feature remains disabled at the latest language level.                                                                                                                               |
| `K27016` | `feature-enabled`                                  | `gate`      | The explicit language feature opt-in admits the construct.                                                                                                                                            |
| `K27016` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27017` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27017` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27017` | `body-contract`                                    | `near-miss` | A body contract does not use the experimental clause.                                                                                                                                                 |
| `K27017` | `commented-and-backticked-contract-import`         | `fires`     | A `kotlin.contracts` import with comments and backticked segments enables the contract-clause gate.                                                                                                   |
| `K27017` | `commented-and-backticked-contract-import-enabled` | `gate`      | The commented and backticked `kotlin.contracts` import is accepted when `-XXLanguage:+ContractSyntaxV2` is enabled.                                                                                   |
| `K27017` | `contract-clause-without-opt-in`                   | `fires`     | Experimental feature reports without the opt-in.                                                                                                                                                      |
| `K27017` | `feature-disabled`                                 | `gate`      | The experimental feature remains disabled at the latest language level.                                                                                                                               |
| `K27017` | `feature-enabled`                                  | `gate`      | The explicit language feature opt-in admits the construct.                                                                                                                                            |
| `K27017` | `no-contract-import`                               | `near-miss` | An unresolved contract effect without a contracts import does not enable the gate check.                                                                                                              |
| `K27017` | `non-contract-import-near-miss`                    | `near-miss` | A commented and backticked import of another package does not enable the contract-clause gate.                                                                                                        |
| `K27017` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27018` | -                                                  | `binary`    | The gate applies to source constructs, independent of binary declarations.                                                                                                                            |
| `K27018` | -                                                  | `unknown`   | The gate inspects parsed syntax and target features without resolving a symbol or type.                                                                                                               |
| `K27018` | `below-stable`                                     | `gate`      | Local, loop and lambda forms report at Kotlin 2.4.                                                                                                                                                    |
| `K27018` | `bracket-form-for`                                 | `fires`     | `NameBasedDestructuringBelowMinVersion_full_form_local_val.kt`: `for ([g, h] in points)` reports `K27018` on `[` at Kotlin 2.4                                                                        |
| `K27018` | `bracket-form-lambda`                              | `fires`     | `NameBasedDestructuringBelowMinVersion_full_form_local_val.kt`: lambda parameter `{ [j, k] -> j + k }` reports `K27018` on `[` at Kotlin 2.4                                                          |
| `K27018` | `bracket-form-local`                               | `fires`     | `NameBasedDestructuringBelowMinVersion_full_form_local_val.kt`: local bracket destructuring `val [c, d] = p` reports `K27018` on `[` at Kotlin 2.4                                                    |
| `K27018` | `disabled-at-25-bracket`                           | `gate`      | `NameBasedDestructuringBelowMinVersion_disabled_at_25_full_val.kt`: `-XXLanguage:-NameBasedDestructuring` at Kotlin 2.5 re-enables `K27018` on `[` in bracket destructuring                           |
| `K27018` | `disabled-at-25-full-val`                          | `gate`      | `NameBasedDestructuringBelowMinVersion_disabled_at_25_full_val.kt`: `-XXLanguage:-NameBasedDestructuring` at Kotlin 2.5 re-enables `K27018` on `val` in multi-component full-form destructuring       |
| `K27018` | `disabled-at-25-full-var`                          | `gate`      | `NameBasedDestructuringBelowMinVersion_disabled_at_25_full_val.kt`: `-XXLanguage:-NameBasedDestructuring` at Kotlin 2.5 re-enables `K27018` on `var` in multi-component full-form destructuring       |
| `K27018` | `full-form-for`                                    | `fires`     | `NameBasedDestructuringBelowMinVersion_full_form_local_val.kt`: `for ((val e = x) in points)` reports `K27018` on `val` at Kotlin 2.4                                                                 |
| `K27018` | `full-form-lambda`                                 | `fires`     | `NameBasedDestructuringBelowMinVersion_full_form_local_val.kt`: lambda parameter `{ (val i = x) -> i }` reports `K27018` on `val` at Kotlin 2.4                                                       |
| `K27018` | `full-form-local-val`                              | `fires`     | `NameBasedDestructuringBelowMinVersion_full_form_local_val.kt`: multi-component full-form local destructuring `val` component reports `K27018` on `val` at Kotlin 2.4                                 |
| `K27018` | `full-form-local-var`                              | `fires`     | `NameBasedDestructuringBelowMinVersion_full_form_local_val.kt`: multi-component full-form local destructuring `var` component reports `K27018` on `var` at Kotlin 2.4                                 |
| `K27018` | `opt-in-below-25`                                  | `gate`      | `NameBasedDestructuringBelowMinVersion_opt_in_below_25.kt`: full and bracket forms across local, `for`, and lambda positions are accepted at Kotlin 2.4 with `-Xname-based-destructuring=only-syntax` |
| `K27018` | `report-once`                                      | `recovery`  | Each offending construct reports once and the parser preserves the surrounding source.                                                                                                                |
| `K27018` | `short-and-positional-near-miss`                   | `near-miss` | `NameBasedDestructuringBelowMinVersion_short_and_positional_near_miss.kt`: short form `val (a = x) = p` and positional `val (b, c) = p` stay ungated at Kotlin 2.4                                    |
| `K27018` | `stable-source-below-25`                           | `fires`     | `NameBasedDestructuringBelowMinVersion_stable_at_25_source_at_24.kt`: the source `_stable_at_25.kt` accepts at 2.5 reports `K27018` at 2.4                                                            |
| `K27018` | `stable-at-25`                                     | `gate`      | `NameBasedDestructuringBelowMinVersion_stable_at_25.kt`: full and bracket forms across local, `for`, and lambda positions are accepted at Kotlin 2.5                                                  |

### Compiler verdicts

The named version fixtures state the language level and feature options
under which each construct is analyzed. The reference compilers support
language versions from 2.0 onward. `DeclaredVersion14.kt` and
`DeclaredVersion19.kt` declare an older version and record the
diagnostics of `DeclaredVersion20.kt`, which declares 2.0 (`REQ-1173`).
Legacy context receiver opt-ins remain supported in Vlie under REQ-6856
even though the reference kotlinc rejects the legacy flag. The short
destructuring form remains ungated in Vlie under REQ-8175 and the
fixture records the compiler's `UNSUPPORTED_FEATURE` for that
experimental syntax.

## Failure paths

- Every gate leaves the CST intact and continues; the gated declaration,
  `when` guard, context parameter list, type, range expression, or
  nested `typealias` remains fully parsed and passes through downstream
  semantic analysis.
