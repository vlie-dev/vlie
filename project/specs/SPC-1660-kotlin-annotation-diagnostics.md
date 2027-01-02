---
id: SPC-1660
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-6301]
---

# Kotlin annotation diagnostics (K15)

## Status

| Metric            | Value                                                                                    |
| ----------------- | ---------------------------------------------------------------------------------------- |
| Theme             | `15` (`annotations`, compiler rule)                                                      |
| Implemented codes | `1` (`K15001`; severity: `1` error, `0` warnings)                                        |
| Counterparts      | `1` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                         |
| Gold fixtures     | `35`                                                                                     |
| Emitting crate    | `vlie-analysis-hir-kotlin` (`crates/analysis/vlie-analysis-hir-kotlin/src/hir/optin.rs`) |

## Scope

Theme `15` covers Kotlin annotation-use and opt-in rules. Its
implemented member, `K15001` OptInUsageError, enforces opt-in when
Kotlin code calls or reads an `ERROR`-level experimental API without
opting in.

## Boundary

- `K15001` runs as a HIR analysis check (`KotlinOptInUsageCheck` in
  `crates/analysis/vlie-analysis-hir-kotlin/src/hir/optin.rs`) over
  function bodies in `vlie-hir-queries`, reading the call, constructor,
  path, and field resolutions from `InferenceResult`.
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
- **Class markers**: a constructor call requires the markers of the
  class it constructs, and a static member those of its declaring class.
  An instance member requires those of the class it is called on, the
  dispatch receiver type that inference records for an explicit
  receiver, an implicit one such as `with(x) { ... }` gives, and a
  member extension, and not those of the superclass that declares it: a
  class that opts in to a marked superclass gives its users that
  superclass's members without a marker. An object or companion object
  named as the receiver is of its own class. A receiver whose type is a
  type parameter requires none, nor does a written receiver whose type
  its declaration names by a type alias, as the compiler keeps the
  alias. A local without a type has that of its initializer. A captured
  binding and its initializer are read in the declaring body. Each
  body's parameter and local sources are indexed on demand. An implicit
  receiver is of its class also where an alias names it.
- **Covered use sites**: unqualified and explicit-receiver calls,
  constructor calls, bare property and field reads, and qualified
  property or field reads. Safe-call expressions use the resolved call
  or field access they wrap.
- **Marker resolution and level**: a marker is an annotation class
  bearing `kotlin.RequiresOptIn` or `kotlin.Experimental`, whether
  Kotlin or Java declares it. Source annotations resolve in the
  declaring class and file scope. Classpath annotations carry qualified
  names and decoded argument values, in the metadata of a Kotlin class
  file and in the `RuntimeVisibleAnnotations` and
  `RuntimeInvisibleAnnotations` attributes of a Java one. The level is
  read from the resolved enum constant in the annotation body of a
  Kotlin source, the enum constant a Java source names or the decoded
  binary enum entry, by the entry's name alone, whichever enum declares
  it. An entry named `WARNING` does not emit K15001, any other entry
  does, and an unresolved source reference leaves the level unknown.
  Omitting `level` defaults to `ERROR`. The `requires_opt_in` query
  holds whether uses of what a marker marks require an opt-in, per
  compilation view and marker, so the files of a compilation share it
  and an edit to the marker's file that keeps the answer checks none of
  them again (`SPC-0120`). Class markers and accepted markers, by syntax
  container and applicable property or constructor part, are shared by
  all bodies in the file's HIR query and expire with the query run.
- **Java declarations**: a method, field or constructor requires the
  markers on it, and a class those on it, from a Java source and from a
  class file alike. A synthetic property, as `api.name` for `getName()`,
  requires none of the markers on the accessors it calls, and those of
  its receiver's class as any member does.
- **Opt-in and propagation**: `remove_allowed` walks the syntax tree
  from the file to the use and takes the annotations of the file
  (`@file:...`), of every declaration around the use, a local function,
  local variable, property accessor, parameter or anonymous object's
  member included, and of every annotated expression or statement around
  it. A use in a class's supertype list also takes the annotations of
  its primary constructor. Use-site targets limit an annotation: `@get:`
  applies only inside the getter, `@set:` and `@setparam:` only inside
  the setter, and untargeted or `@property:` annotations across the
  property, its initializer and its `by` delegate included. An
  annotation on one statement or argument covers no other. An annotation
  suppresses `K15001` when it is the marker itself or an `@OptIn` or
  `@UseExperimental` whose class-literal argument resolves to the same
  marker identity. The literal can be an argument of its own, in
  parentheses, or an element of an array that an argument holds or
  spreads, as in `@OptIn(*[Marker::class])` and
  `@OptIn(*arrayOf(Marker::class))`. Only the top-level classes of
  `kotlin` named so accept a marker, and no class nested in another.
  Import aliases do not change marker identity. Binary nested marker
  names resolve to the same declaration identity as their
  source-qualified class literals.
- **Module opt-in**: a marker whose fully qualified name the
  compilation's `-opt-in` or `-Xopt-in` compiler option lists
  (`vlie_salsa::kotlinc_options_of`) is accepted in the whole module.
  The option accepts no other marker.
- **Source suppression**: `@Suppress("OPT_IN_USAGE_ERROR")` silences
  this diagnostic within its annotated scope (`SPC-0240`).
- **Severity and stage**: `Error` (default level, no lint category);
  emitted in HIR analysis
  (`crates/analysis/vlie-analysis-hir-kotlin/src/hir/optin.rs`) on the
  use-site expression's source range.
- **Counterpart**: `kotlinc["OPT_IN_USAGE_ERROR"]` in
  `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.
- **Message template**:
  `"'{0}' is experimental and requires opt-in. Add '@OptIn({1}::class)' to the use site, or propagate '@{1}' to the caller."`
  (where `{0}` is the callee simple name and `{1}` is the marker simple
  name).

### Conditions

| Code     | Condition                          | Kind       | What the fixture shows                                                                                           |
| -------- | ---------------------------------- | ---------- | ---------------------------------------------------------------------------------------------------------------- |
| `K15001` | `top-level-call`                   | fires      | A resolved top-level function requires opt-in.                                                                   |
| `K15001` | `contract-suppression`             | suppressed | The compiler's diagnostic name suppresses contract opt-in errors within the annotation's scope.                  |
| `K15001` | `implicit-member-call`             | fires      | An implicit-receiver member call requires opt-in.                                                                |
| `K15001` | `constructor-call`                 | fires      | A call constructs a marked class.                                                                                |
| `K15001` | `bare-property`                    | fires      | A bare property read requires opt-in.                                                                            |
| `K15001` | `explicit-receiver-call`           | fires      | A member call with an explicit receiver requires opt-in.                                                         |
| `K15001` | `safe-receiver-call`               | fires      | A safe-navigation call requires opt-in.                                                                          |
| `K15001` | `default-error-level`              | fires      | The marker omits its level.                                                                                      |
| `K15001` | `default-level-constant-message`   | fires      | A positional constant message leaves the level at ERROR.                                                         |
| `K15001` | `constant-level-property`          | fires      | A qualified property read reaches a marker whose level is an imported enum constant.                             |
| `K15001` | `marked-class-member`              | fires      | A member of a marked class is called.                                                                            |
| `K15001` | `compiler-opt-in-unrelated-marker` | fires      | A compilation `-opt-in=<fqn>` option names another marker.                                                       |
| `K15001` | `classpath-marker`                 | binary     | A classpath member carries an error-level marker from a JAR.                                                     |
| `K15001` | `nested-classpath-marker`          | binary     | A nested marker in a JAR requires opt-in.                                                                        |
| `K15001` | `nested-classpath-opt-in`          | near-miss  | A qualified class literal or propagation opts into a nested binary marker.                                       |
| `K15001` | `binary-property-and-constructor`  | binary     | A classpath property, field or constructor requires opt-in.                                                      |
| `K15001` | `warning-level`                    | near-miss  | The source marker has warning severity.                                                                          |
| `K15001` | `data-copy-in-generic-callbacks`   | near-miss  | An ordinary data class copy selected inside a generic mapping callback requires no opt-in.                       |
| `K15001` | `classpath-warning-level`          | near-miss  | The binary marker has warning severity.                                                                          |
| `K15001` | `function-opt-in`                  | near-miss  | The enclosing function opts in.                                                                                  |
| `K15001` | `explicit-receiver-opt-in`         | near-miss  | The explicit-receiver caller opts in.                                                                            |
| `K15001` | `aliased-opt-in`                   | near-miss  | An opt-in annotation names the binary marker through an import alias.                                            |
| `K15001` | `file-opt-in`                      | near-miss  | The file opts in.                                                                                                |
| `K15001` | `compiler-option-opt-in`           | near-miss  | A compilation `-opt-in=<fqn>` option opts into the marker.                                                       |
| `K15001` | `property-and-delegate-opt-in`     | near-miss  | An enclosing property declaration or annotated expression opts in for its use site.                              |
| `K15001` | `property-use-site-target-opt-in`  | fires      | `@get:OptIn` and `@set:OptIn` apply to accessors only and do not cover initializers.                             |
| `K15001` | `dispatch-receiver-opt-in`         | near-miss  | Public explicit, implicit, and member-extension dispatch receivers stay clean while experimental receivers fire. |
| `K15001` | `propagated-marker`                | near-miss  | The caller propagates the marker.                                                                                |
| `K15001` | `statement-opt-in`                 | near-miss  | An annotated statement or local variable opts in.                                                                |
| `K15001` | `local-scope-opt-in`               | near-miss  | A local function, object member or primary constructor opts in.                                                  |
| `K15001` | `beside-local-opt-in`              | fires      | A use beside an opted-in local declaration or statement isn't covered.                                           |
| `K15001` | `module-opt-in`                    | near-miss  | The `-opt-in` option lists the marker.                                                                           |
| `K15001` | `module-opt-in-other-marker`       | fires      | The `-opt-in` option lists another marker.                                                                       |
| `K15001` | `class-opt-in`                     | near-miss  | The enclosing class opts in.                                                                                     |
| `K15001` | `enclosing-element-opt-in`         | near-miss  | A parameter, constructor, property, lambda or expression around the use opts in.                                 |
| `K15001` | `other-element-opt-in`             | fires      | Another statement or argument of the caller opts in.                                                             |
| `K15001` | `receiver-class-marker`            | fires      | The receiver's own class is marked, beside a marked superclass.                                                  |
| `K15001` | `named-object-receiver`            | fires      | An object's or companion's own marker is required, its superclass's is not.                                      |
| `K15001` | `receiver-class-opt-in`            | near-miss  | The receiver's own class opts in to its marked superclass.                                                       |
| `K15001` | `captured-alias-receiver`          | near-miss  | A local class captures an alias-typed value and its inferred copy.                                               |
| `K15001` | `alias-receiver`                   | near-miss  | The receiver's declared type is an alias of the marked class.                                                    |
| `K15001` | `unresolved-call`                  | unknown    | An unresolved call cannot establish a marker requirement.                                                        |
| `K15001` | `recovery`                         | recovery   | A reported call leaves a subsequent opted-in caller clean.                                                       |
| `K15001` | -                                  | gate       | no language feature changes the result                                                                           |
| `K15001` | `level-of-another-enum`            | fires      | The marker's level is an `ERROR` entry of another enum; its `WARNING` entry isn't reported.                      |
| `K15001` | `java-library-declaration`         | binary     | A marked method, field, constructor or class of a Java class file requires opt-in.                               |
| `K15001` | `java-synthetic-property`          | near-miss  | A property of marked Java accessors requires no opt-in.                                                          |
| `K15001` | `java-warning-level`               | near-miss  | A Java marker with warning severity, and an annotation that is no marker.                                        |
| `K15001` | `nested-opt-in-name`               | fires      | An annotation class named `OptIn` inside a class of `kotlin` accepts no marker.                                  |
| `K15001` | `spread-opt-in`                    | near-miss  | An opt-in annotation spreads an array that names the marker.                                                     |
| `K15001` | `spread-other-marker`              | fires      | An annotation spreads an array without the marker.                                                               |

Choosing local opt-in or propagation changes the caller's experimental
API obligations. No automatic `quickfix` code action is offered because
that choice requires the caller's intent.

## Failure paths

- The target declaration resolves normally, so expression typing and
  downstream analyses continue without cascading errors.
- Unresolved use sites and unresolved marker annotations produce no
  `K15001` diagnostic.
