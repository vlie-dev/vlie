---
id: SPC-1660
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-6301]
---

# Kotlin annotation diagnostics (K15)

## Status

| Metric            | Value                                                            |
| ----------------- | ---------------------------------------------------------------- |
| Theme             | `15` (`annotations`, compiler rule)                              |
| Implemented codes | `1` (`K15001`; severity: `1` error, `0` warnings)                |
| Counterparts      | `1` mapped (`Counterpart::Kotlinc`) in `kind.rs`                 |
| Gold fixtures     | `24`                                                             |
| Emitting crate    | `vlie-analysis` (`crates/vlie-analysis/src/hir/kotlin/optin.rs`) |

## Scope

Theme `15` covers Kotlin annotation-use and opt-in rules. Its
implemented member, `K15001` OptInUsageError, enforces opt-in when
Kotlin code calls or reads an `ERROR`-level experimental API without
opting in.

## Boundary

- `K15001` runs as a HIR analysis check (`KotlinOptInUsageCheck` in
  `crates/vlie-analysis/src/hir/kotlin/optin.rs`) over function bodies
  in `vlie-hir`, reading the call, constructor, path, and field
  resolutions from `InferenceResult`.
- Annotation-class declaration shape rules (for example, forbidding
  members, explicit supertypes, and local annotation classes) belong to
  theme `14` (`SPC-1650`).
- Warning-tier deprecation and opt-in rules belong to theme `30`
  (`deprecation-and-opt-in`, `SPC-1500`).

## Behaviour

| Code     | Variant            | Level | Lint | Counterpart (`kind.rs`)         | Stage        |
| -------- | ------------------ | ----- | ---- | ------------------------------- | ------------ |
| `K15001` | `KOptInUsageError` | Error | none | `kotlinc["OPT_IN_USAGE_ERROR"]` | HIR analysis |

### K15001 OptInUsageError

- **Trigger**: a Kotlin call or property read inside a function body
  resolves to a declaration carrying an opt-in marker with error
  severity, or to a constructor, static member, or resolved dispatch
  receiver type carrying that marker, and neither compilation `-opt-in`
  flags, the file, an enclosing declaration or annotated expression, nor
  the enclosing function, method, or constructor opts in or propagates
  the marker. For non-constructor, non-static member accesses (explicit
  receivers, implicit receivers such as `with(x) { ... }`, and member
  extensions), class-level opt-in markers are checked on the resolved
  dispatch receiver type recorded by inference rather than on an
  intermediate superclass that a non-experimental subclass inherits
  through. (REQ-6301)
- **Covered use sites**: unqualified and explicit-receiver calls,
  constructor calls, bare property and field reads, and qualified
  property or field reads. Safe-call expressions use the resolved call
  or field access they wrap.
- **Marker resolution and level**: a marker is an annotation class
  bearing `kotlin.RequiresOptIn` or `kotlin.Experimental`. Source
  annotations resolve in the declaring class and file scope. Classpath
  annotations carry qualified names and decoded argument values. The
  level is read from the resolved enum constant in the source annotation
  body or the decoded binary enum entry, by the entry's name alone,
  whichever enum declares it. An entry named `WARNING` does not emit
  K15001, any other entry does, and an unresolved source reference
  leaves the level unknown. Omitting `level` defaults to `ERROR`.
- **Opt-in and propagation**: compilation `-opt-in=<fqn>` and
  `-Xopt-in=<fqn>` flags from `vlie_salsa::kotlinc_options_of`, file
  annotations (`@file:...`), every enclosing class, the enclosing
  function, method, or constructor, and enclosing CST annotation
  containers covering the use site (including properties covering
  initializers and `by` delegates, accessors, constructors, parameters,
  local declarations, object literals, and annotated expressions)
  suppress `K15001` respecting Kotlin annotation use-site targets
  (`@get:` applies only inside getters, `@set:` / `@setparam:` apply
  only inside setters, and untargeted or `@property:` annotations apply
  across the property) when either a propagated annotation or an
  `@OptIn` or `@UseExperimental` class-literal argument resolves to the
  same marker identity. Import aliases do not change marker identity.
  Binary nested marker names resolve to the same declaration identity as
  their source-qualified class literals.
- **Severity and stage**: `Error` (default level, no lint category);
  emitted in HIR analysis
  (`crates/vlie-analysis/src/hir/kotlin/optin.rs`) on the use-site
  expression's source range.
- **Counterpart**: `kotlinc["OPT_IN_USAGE_ERROR"]` in
  `crates/vlie-common/src/diagnostics/kind.rs`.
- **Message template**:
  `"'{0}' is experimental and requires opt-in. Add '@OptIn({1}::class)' to the use site, or propagate '@{1}' to the caller."`
  (where `{0}` is the callee simple name and `{1}` is the marker simple
  name).

### Conditions

| Code     | Condition                          | Kind      | What the fixture shows                                                                                           |
| -------- | ---------------------------------- | --------- | ---------------------------------------------------------------------------------------------------------------- |
| `K15001` | `top-level-call`                   | fires     | A resolved top-level function requires opt-in.                                                                   |
| `K15001` | `implicit-member-call`             | fires     | An implicit-receiver member call requires opt-in.                                                                |
| `K15001` | `constructor-call`                 | fires     | A call constructs a marked class.                                                                                |
| `K15001` | `bare-property`                    | fires     | A bare property read requires opt-in.                                                                            |
| `K15001` | `explicit-receiver-call`           | fires     | A member call with an explicit receiver requires opt-in.                                                         |
| `K15001` | `safe-receiver-call`               | fires     | A safe-navigation call requires opt-in.                                                                          |
| `K15001` | `default-error-level`              | fires     | The marker omits its level.                                                                                      |
| `K15001` | `default-level-constant-message`   | fires     | A positional constant message leaves the level at ERROR.                                                         |
| `K15001` | `constant-level-property`          | fires     | A qualified property read reaches a marker whose level is an imported enum constant.                             |
| `K15001` | `marked-class-member`              | fires     | A member of a marked class is called.                                                                            |
| `K15001` | `compiler-opt-in-unrelated-marker` | fires     | A compilation `-opt-in=<fqn>` option names another marker.                                                       |
| `K15001` | `classpath-marker`                 | binary    | A classpath member carries an error-level marker from a JAR.                                                     |
| `K15001` | `nested-classpath-marker`          | binary    | A nested marker in a JAR requires opt-in.                                                                        |
| `K15001` | `nested-classpath-opt-in`          | near-miss | A qualified class literal or propagation opts into a nested binary marker.                                       |
| `K15001` | `binary-property-and-constructor`  | binary    | A classpath property, field or constructor requires opt-in.                                                      |
| `K15001` | `warning-level`                    | near-miss | The source marker has warning severity.                                                                          |
| `K15001` | `data-copy-in-generic-callbacks`   | near-miss | An ordinary data class copy selected inside a generic mapping callback requires no opt-in.                       |
| `K15001` | `classpath-warning-level`          | near-miss | The binary marker has warning severity.                                                                          |
| `K15001` | `function-opt-in`                  | near-miss | The enclosing function opts in.                                                                                  |
| `K15001` | `explicit-receiver-opt-in`         | near-miss | The explicit-receiver caller opts in.                                                                            |
| `K15001` | `aliased-opt-in`                   | near-miss | An opt-in annotation names the binary marker through an import alias.                                            |
| `K15001` | `file-opt-in`                      | near-miss | The file opts in.                                                                                                |
| `K15001` | `compiler-option-opt-in`           | near-miss | A compilation `-opt-in=<fqn>` option opts into the marker.                                                       |
| `K15001` | `property-and-delegate-opt-in`     | near-miss | An enclosing property declaration or annotated expression opts in for its use site.                              |
| `K15001` | `property-use-site-target-opt-in`  | fires     | `@get:OptIn` and `@set:OptIn` apply to accessors only and do not cover initializers.                             |
| `K15001` | `dispatch-receiver-opt-in`         | near-miss | Public explicit, implicit, and member-extension dispatch receivers stay clean while experimental receivers fire. |
| `K15001` | `propagated-marker`                | near-miss | The caller propagates the marker.                                                                                |
| `K15001` | `class-opt-in`                     | near-miss | The enclosing class opts in.                                                                                     |
| `K15001` | `unresolved-call`                  | unknown   | An unresolved call cannot establish a marker requirement.                                                        |
| `K15001` | `recovery`                         | recovery  | A reported call leaves a subsequent opted-in caller clean.                                                       |
| `K15001` | -                                  | gate      | no language feature changes the result                                                                           |
| `K15001` | `level-of-another-enum`            | fires     | The marker's level is an `ERROR` entry of another enum; its `WARNING` entry isn't reported.                      |

Choosing local opt-in or propagation changes the caller's experimental
API obligations. No automatic quick fix is offered because that choice
requires the caller's intent.

## Failure paths

- The target declaration resolves normally, so expression typing and
  downstream analyses continue without cascading errors.
- Unresolved use sites and unresolved marker annotations produce no
  `K15001` diagnostic.
