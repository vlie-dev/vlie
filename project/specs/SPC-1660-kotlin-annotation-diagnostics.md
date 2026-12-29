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
| Gold fixtures     | `21`                                                             |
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

- **Trigger**: a Kotlin call or property read inside a body resolves to
  a declaration carrying an opt-in marker with error severity, or to a
  member of a class carrying that marker, and no annotation around the
  use and no compiler option accepts or propagates the marker.
  (REQ-6301)
- **Covered use sites**: unqualified and explicit-receiver calls,
  constructor calls, bare property and field reads, and qualified
  property or field reads. Safe-call expressions use the resolved call
  or field access they wrap.
- **Marker resolution and level**: a marker is an annotation class
  bearing `kotlin.RequiresOptIn` or `kotlin.Experimental`. Source
  annotations resolve in the declaring class and file scope. Classpath
  annotations carry qualified names and decoded argument values. The
  level is read from the resolved enum constant in the source annotation
  body or the decoded binary enum entry. An unresolved or unrelated
  source enum reference leaves the level unknown. Omitting `level`
  defaults to `ERROR`. `WARNING` does not emit K15001.
- **Opt-in and propagation**: `allowed_markers` walks the syntax tree
  from the use to the file and takes the annotations of the file
  (`@file:...`), of every declaration around the use, a local function,
  local variable, property accessor or anonymous object's member
  included, and of every annotated expression or statement around it. A
  use in a class's supertype list also takes the annotations of its
  primary constructor. An annotation suppresses `K15001` when it is the
  marker itself or an `@OptIn` or `@UseExperimental` whose class-literal
  argument resolves to the same marker identity. Import aliases do not
  change marker identity. Binary nested marker names resolve to the same
  declaration identity as their source-qualified class literals.
- **Module opt-in**: a marker whose fully qualified name the module's
  `-opt-in` compiler option lists (`kotlinc_options_of`) is accepted in
  the whole module. The option accepts no other marker.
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

| Code     | Condition                         | Kind      | Trigger                                                                              |
| -------- | --------------------------------- | --------- | ------------------------------------------------------------------------------------ |
| `K15001` | `top-level-call`                  | fires     | A resolved top-level function requires opt-in.                                       |
| `K15001` | `implicit-member-call`            | fires     | An implicit-receiver member call requires opt-in.                                    |
| `K15001` | `constructor-call`                | fires     | A call constructs a marked class.                                                    |
| `K15001` | `bare-property`                   | fires     | A bare property read requires opt-in.                                                |
| `K15001` | `explicit-receiver-call`          | fires     | A member call with an explicit receiver requires opt-in.                             |
| `K15001` | `safe-receiver-call`              | fires     | A safe-navigation call requires opt-in.                                              |
| `K15001` | `default-error-level`             | fires     | The marker omits its level.                                                          |
| `K15001` | `default-level-constant-message`  | fires     | A positional constant message leaves the level at ERROR.                             |
| `K15001` | `constant-level-property`         | fires     | A qualified property read reaches a marker whose level is an imported enum constant. |
| `K15001` | `classpath-marker`                | binary    | A classpath member carries an error-level marker from a JAR.                         |
| `K15001` | `nested-classpath-marker`         | binary    | A nested marker in a JAR requires opt-in.                                            |
| `K15001` | `nested-classpath-opt-in`         | near-miss | A qualified class literal or propagation opts into a nested binary marker.           |
| `K15001` | `binary-property-and-constructor` | binary    | A classpath property, field or constructor requires opt-in.                          |
| `K15001` | `warning-level`                   | near-miss | The source marker has warning severity.                                              |
| `K15001` | `classpath-warning-level`         | near-miss | The binary marker has warning severity.                                              |
| `K15001` | `function-opt-in`                 | near-miss | The enclosing function opts in.                                                      |
| `K15001` | `explicit-receiver-opt-in`        | near-miss | The explicit-receiver caller opts in.                                                |
| `K15001` | `aliased-opt-in`                  | near-miss | An opt-in annotation names the binary marker through an import alias.                |
| `K15001` | `file-opt-in`                     | near-miss | The file opts in.                                                                    |
| `K15001` | `propagated-marker`               | near-miss | The caller propagates the marker.                                                    |
| `K15001` | `statement-opt-in`                | near-miss | An annotated statement or local variable opts in.                                    |
| `K15001` | `local-scope-opt-in`              | near-miss | A local function, object member or primary constructor opts in.                      |
| `K15001` | `beside-local-opt-in`             | fires     | A use beside an opted-in local declaration or statement isn't covered.               |
| `K15001` | `module-opt-in`                   | near-miss | The `-opt-in` option lists the marker.                                               |
| `K15001` | `module-opt-in-other-marker`      | fires     | The `-opt-in` option lists another marker.                                           |
| `K15001` | `unresolved-call`                 | unknown   | An unresolved call cannot establish a marker requirement.                            |
| `K15001` | `recovery`                        | recovery  | A reported call leaves a subsequent opted-in caller clean.                           |
| `K15001` | -                                 | gate      | The rule does not depend on a language-level gate.                                   |

Choosing local opt-in or propagation changes the caller's experimental
API obligations. No automatic quick fix is offered because that choice
requires the caller's intent.

## Failure paths

- The target declaration resolves normally, so expression typing and
  downstream analyses continue without cascading errors.
- Unresolved use sites and unresolved marker annotations produce no
  `K15001` diagnostic.
