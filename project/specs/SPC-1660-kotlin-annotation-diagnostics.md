---
id: SPC-1660
artifact: spec
status: live
revised: 2026-12-19
states: [REQ-6301]
---

# Kotlin annotation diagnostics (K15)

## Status

| Metric            | Value                                                                 |
| ----------------- | --------------------------------------------------------------------- |
| Theme             | `15` (`annotations`, compiler rule)                                   |
| Implemented codes | `1` (`K15001`; severity: `1` error, `0` warnings)                     |
| Counterparts      | `1` mapped (`Counterpart::Kotlinc`) in `kind.rs`                      |
| Gold fixtures     | `4`                                                                   |
| Emitting crate    | `vlie-analysis` (`crates/vlie-analysis/src/semantic/kotlin/optin.rs`) |

## Scope

Theme `15` covers Kotlin annotation-use and opt-in rules. Its
implemented member, `K15001` OptInUsageError, enforces opt-in when
Kotlin code calls or reads an `ERROR`-level experimental API without
opting in.

## Boundary

- `K15001` runs as a semantic analysis check (`KotlinOptInUsageCheck` in
  `crates/vlie-analysis/src/semantic/kotlin/optin.rs`) over function
  bodies in `vlie-hir`, resolving receiverless use sites through the
  scope tower (`vlie_resolve::resolve_name_in_body`).
- Annotation-class declaration shape rules (for example, forbidding
  members, explicit supertypes, and local annotation classes) belong to
  theme `14` (`SPC-1650`).
- Warning-tier deprecation and opt-in rules belong to theme `30`
  (`deprecation-and-opt-in`, `SPC-1500`).

## Behaviour

| Code     | Variant            | Level | Lint | Counterpart (`kind.rs`)         | Stage             |
| -------- | ------------------ | ----- | ---- | ------------------------------- | ----------------- |
| `K15001` | `KOptInUsageError` | Error | none | `kotlinc["OPT_IN_USAGE_ERROR"]` | semantic analysis |

### K15001 OptInUsageError

- **Trigger**: a receiverless Kotlin use site inside a function body
  resolves to a source declaration carrying an annotation whose
  declaration is an `annotation class` annotated with `@RequiresOptIn`
  or `@Experimental` with an explicit `ERROR` level argument, and
  neither the file, an enclosing class, nor the enclosing function,
  method, or constructor opts in or propagates the marker. (REQ-6301)
- **Covered use sites**:
- Unqualified calls (`Expr::Call` with `receiver: None`): top-level
  function calls, same-class implicit-`this` method calls, in-scope
  extension calls, and Kotlin constructor calls (falling back from
  `Namespace::Value` to `Namespace::Type`).
- Single-segment bare references (`Expr::Path` with one segment): bare
  property and field reads resolved in `Namespace::Value`.
- Explicit-receiver expressions (`obj.unstableApi`), qualified paths,
  type references, and override declarations are not checked by
  `KotlinOptInUsageCheck`, because it queries `resolve_name_in_body`
  rather than reading resolved receiver types from `vlie-infer`.
- **Marker resolution and `level` check**:
- Target annotations resolve against the target declaration's own file
  import map (and declaring class scope for members) so the marker need
  not be imported in the caller's file.
- Only workspace source targets (`DeclOrigin::Source`) are inspected;
  classpath and built-in targets carry no annotation-argument text in
  `vlie-def` and are skipped.
- The marker's `level` argument (named `level = ...` or sole positional
  argument) is read from `AnnotationArgument::enum_constant` and must
  equal `ERROR`. A bare `@RequiresOptIn` with no `level` argument does
  not match and is not reported by `KotlinOptInUsageCheck`.
- **Narrow token-capture rationale and replacement conditions**: During
  item-tree collection, `kt_enum_constant_target` accepts only an
  unambiguous bare or dotted identifier path (rejecting calls, string,
  numeric, or collection literals, and class literals) so
  collection-time capture never guesses in the absence of a general
  Kotlin constant evaluator. Token-based `enum_constant` scanning yields
  only once a general Kotlin constant evaluator handles arbitrary
  constant `level` expressions or once bytecode and Kotlin metadata stub
  decoding carries annotation argument values so classpath markers'
  `level` is known without source text.
- **Opt-in and propagation**: annotations on the file (`@file:...`),
  every enclosing class, and the enclosing function, method, or
  constructor suppress `K15001` when either an annotation's simple name
  matches the marker (propagation) or a class-literal argument's final
  segment matches the marker (such as `@OptIn(Marker::class)`).
- **Severity and stage**: `Error` (default level, no lint category);
  emitted in semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/optin.rs`) on the use-site
  expression's source range.
- **Counterpart**: `kotlinc["OPT_IN_USAGE_ERROR"]` in
  `crates/vlie-common/src/diagnostics/kind.rs`.
- **Message template**:
  `"'{0}' is experimental and requires opt-in. Add '@OptIn({1}::class)' to the use site, or propagate '@{1}' to the caller."`
  (where `{0}` is the callee simple name and `{1}` is the marker simple
  name).

## Failure paths

- The target declaration resolves normally, so expression typing and
  downstream analyses continue without cascading errors.
- Unresolved use sites, unresolved marker annotations, and targets
  without source item-tree declarations produce no `K15001` diagnostic.
