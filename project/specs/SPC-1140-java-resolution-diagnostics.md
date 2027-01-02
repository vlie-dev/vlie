---
id: SPC-1140
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-5826,
    REQ-2326,
    REQ-2327,
    REQ-6898,
    REQ-5723,
    REQ-5715,
    REQ-5521,
    REQ-5523,
    REQ-5544,
    REQ-5546,
    REQ-6900,
    REQ-4400,
    REQ-4401,
    REQ-4402,
    REQ-4403,
    REQ-4404,
    REQ-4405,
    REQ-4406,
    REQ-4407,
    REQ-9728,
    REQ-5481,
    REQ-5497,
    REQ-5499,
    REQ-5547,
    REQ-5549,
    REQ-6820,
    REQ-6821,
    REQ-6813,
    REQ-6835,
    REQ-5624,
    REQ-6843,
    REQ-5735,
    REQ-5748,
    REQ-5749,
    REQ-5755,
    REQ-6866,
    REQ-6870,
    REQ-6876,
    REQ-6880,
  ]
---

# Java resolution diagnostics (theme 06)

## Status

Theme `06` defines **10 implemented codes** (`J06001`–`J06010`). Every
code has `Error` severity and no lint category, matching
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`. Fixture counts
include Java sources across `tests/diagnostics/java/` that name the
code, including negative cases.

| Code     | Variant                            | Level | Fixtures | Emitting crates                                                  |
| -------- | ---------------------------------- | ----- | -------- | ---------------------------------------------------------------- |
| `J06001` | `UnresolvedQualifierSegment`       | Error | 17       | `vlie-inference-bodies`, `vlie-analysis`                         |
| `J06002` | `JUndefinedLabel`                  | Error | 6        | `vlie-parse-queries`                                             |
| `J06003` | `AmbiguousReference`               | Error | 18       | `vlie-inference-bodies`, `vlie-analysis`                         |
| `J06004` | `UnresolvedName`                   | Error | 75       | `vlie-inference-bodies`, `vlie-analysis`                         |
| `J06005` | `UnresolvedMethod`                 | Error | 100      | `vlie-inference-bodies` (aggregated in `vlie-analysis`)          |
| `J06006` | `UnresolvedField`                  | Error | 12       | `vlie-inference-bodies`, `vlie-analysis`                         |
| `J06007` | `UnresolvedTypeRef`                | Error | 151      | `vlie-inference-bodies`, `vlie-analysis`                         |
| `J06008` | `IllegalReferenceToRestrictedType` | Error | 1        | `vlie-analysis`                                                  |
| `J06009` | `ClassFileUnreadable`              | Error | 10       | `vlie-name-resolution`, `vlie-analysis`, `vlie-inference-bodies` |
| `J06010` | `SourceFileWithoutClass`           | Error | 9        | `vlie-analysis`, `vlie-inference-bodies`                         |

- **Emitting stages**: `vlie-syntax-check-java` (`label.rs`),
  `vlie-name-resolution` (`import_map.rs`),
  `vlie-inference-receiver-lookup` (`lib.rs`),
  `vlie-inference-member-attribution` (`call.rs`),
  `vlie-inference-diagnostics` (`deprecation.rs`),
  `vlie-analysis-declarations-java` (`resolution.rs`),
  `vlie-analysis-annotations-java` (`annotations/`,
  `annotation_values/`, `deprecation/`), and `vlie-analysis`
  (`module_graph/services.rs`, and `lib.rs` aggregation).

## Scope

Theme `06` covers "cannot find symbol" and related resolution failures
in Java: unresolved qualifier segments (`J06001`), undefined labels
(`J06002`), ambiguous references (`J06003`), unresolved value names
(`J06004`), unresolved methods (`J06005`), unresolved fields (`J06006`),
unresolved type references (`J06007`), restricted type names with type
arguments (`J06008`), unreadable class files (`J06009`), and source-path
files that fail to declare a referenced class (`J06010`).

## Boundary

- Emission spans four stages:
- `vlie-parse-queries` (`UndefinedLabel` in `analysis/java/label.rs`)
  emits `J06002`.
- `vlie-name-resolution` (`import_map.rs`) emits `J06009` when a
  single-type import loads an unreadable class file.
- `vlie-inference-bodies` (`inference`, surfaced via `type_diagnostics`)
  emits `J06001`, `J06003`, `J06004`, `J06005`, `J06006`, `J06007`,
  `J06009`, and `J06010` during expression typing and post-pass checks.
- `vlie-analysis` emits `J06001`, `J06003`, `J06004`, `J06006`,
  `J06007`, `J06008`, `J06009`, and `J06010` from semantic checks
  (`vlie-analysis-declarations-java/src/resolution.rs`,
  `vlie-analysis-annotations-java/src/{annotations,annotation_values,deprecation}/`)
  and module-graph checks (`module_graph/services.rs`).
  `all_diagnostics` (`lib.rs`) deduplicates `J06010` to once per
  compilation and suppresses classpath-dependent codes (`J06001`,
  `J06004`–`J06007`) when the workspace classpath is incomplete.
- Each failing reference binds to an absorbing poison value
  (`ResolvedName::Error` or `TypeKind::Error`) so sibling code continues
  resolving and typing.
- For Java files, syntax errors do not suppress theme `06` diagnostics
  during aggregation.
- An inaccessible but resolved symbol belongs to theme `04`; jump-target
  validity belongs to theme `19`.
- All theme `06` codes have `Error` severity and no lint category.

## Behaviour

### J06001 UnresolvedQualifierSegment

- **Severity**: Error
- **javac ref:** `compiler.err.doesnt.exist`,
  `compiler.err.cant.resolve.location`,
  `compiler.err.cant.resolve.location[variable]`
- **Message**:
  `"Cannot resolve the qualifier '{0}'. Check the package or type name, add the dependency, or import the type."`,
  where `{0}` is the unresolved segment or package qualifier.

In the inference walk (`vlie-inference-bodies`), an unresolved
single-segment base heading a field-access chain (`classify_qualifier`)
is classified as a qualifier. Its segments are rebuilt from the CST and
resolved left to right: the leading segment must name a type through the
file's imports (such as `System` or `Math`) or an in-scope type
parameter; otherwise each segment naming an existing package
(`vlie_def::package_exists`, source or classpath) extends the prefix,
and the first segment that is neither type nor package is reported
(REQ-4400). A leading segment that forms the entire qualifier of a field
access or call (`LOG.debug`) and names an inaccessible field reports
`J04001` instead, because javac does not read that qualifier as a
package; at the head of a longer qualifier (`LOG.value.length`), it
reports `J06001` (REQ-6880).

In module analysis (`vlie-analysis/src/module_graph/services.rs`), each
type named by a module declaration's `uses` and `provides ... with`
directives (including the service of a `provides` lacking `with`) is
resolved. A qualified name that resolves to no type and whose qualifier
is neither a type nor a package declaring a type of its own reports
`J06001` with the whole qualifier as `{0}` and `reported_at` on the `.`
before the last segment, matching javac's `compiler.err.doesnt.exist`
(REQ-5521). A package exists once javac can read a type of it or a
subpackage (a package named `java` is never reported missing), so
`javax.Nope` reports `J06001` even when `javax.sql` exists. Any other
unresolved directive type reports `J06007` (REQ-5523).

The semantic validator
(`vlie-analysis-declarations-java/src/resolution.rs`) applies the same
package-qualified rule to qualified class types in declaration
signatures (REQ-5544), and `AnnotationValueNameCheck`
(`vlie-analysis-annotations-java/src/annotation_values/mod.rs`) applies
it to multi-segment package-qualified names in annotation element values
(REQ-6821).

### J06002 JUndefinedLabel

- **Severity**: Error
- **javac ref:** `compiler.err.undef.label`
- **Message**:
  `"Undefined label. Use a label attached to an enclosing statement, or remove it."`

Emitted by syntax analysis (`UndefinedLabel` in
`vlie-parse-queries/src/analysis/java/label.rs`). When a labeled `break`
or `continue` targets an identifier that matches no enclosing labeled
statement before the nearest method, constructor, lambda, or class body
boundary, as read from the traversal context, `J06002` fires at the jump
statement (REQ-4401).

### J06003 AmbiguousReference

- **Severity**: Error
- **javac ref:** `compiler.err.ref.ambiguous`
- **Message**:
  `"Reference is ambiguous — it matches members from multiple sources. Qualify the reference to disambiguate."`

In `infer_path` (`vlie-inference-bodies/src/walk/resolve.rs`), a simple
value name resolves through the enclosing type's members across the
supertype chain: a member declared in the class shadows inherited ones,
and a diamond resolves to a single declaration, whereas field-like
members inherited from two unrelated supertypes yield candidates with
distinct owners and trigger `J06003` (REQ-4402). A field hides
declarations farther along its own inheritance path (JLS 8.3). An
unrelated path still contributes its accessible fields, even at a
greater depth.

`J06003` also fires at each use of a simple type name made visible as
two distinct types by the on-demand tier of the Java type chain
(`SPC-0600`) when no earlier tier answers it (REQ-9728, JLS 7.5.2), or
by two inherited member types (JLS 8.5). Because the implicit
`import java.lang.*;` belongs to the on-demand tier, `import q.*;` with
a public `q.String` makes `String` ambiguous, and
`import java.util.*; import java.awt.*;` makes `List` ambiguous. Import
declarations themselves never fire `J06003`, because clashing on-demand
imports are legal until the name is used, and a single-type import,
same-package top-level type, or enclosing member type shadows the clash.

For a qualified type such as `C.M`, lookup follows the resolved type
prefix one segment at a time. A declared member type hides inherited
names. Two distinct unhidden inherited types report `J06003` on the
ambiguous segment including the preceding `.` (JLS 8.5).

Both `vlie-analysis-declarations-java/src/resolution.rs` (declaration
signatures and type positions) and
`vlie-inference-bodies/src/walk/resolve.rs` (casts, `new`, `instanceof`,
class literals, and leading qualifiers such as `List.of`) emit `J06003`
rather than `J06001` or `J06007`, typing the use as `TypeKind::Error`.

### J06004 UnresolvedName

- **Severity**: Error
- **javac ref:** `compiler.err.cant.resolve.location`,
  `compiler.err.cant.resolve.location[variable]`,
  `compiler.err.cant.resolve`, `compiler.err.cant.resolve[variable]`
- **Message**:
  `"Cannot find symbol '{0}'. Check the spelling, import the type, or declare the variable."`,
  where `{0}` is the unresolved name.

In `infer_path` (`vlie-inference-bodies/src/walk/resolve.rs`), a
single-segment value name resolves against the scope chain (locals,
parameters, fields, enclosing types, and imports); an empty candidate
set fires `J06004` (REQ-4403). In a member class's body, fields and
methods are searched in the innermost enclosing class that owns or
inherits a member of that name, then outward (JLS 6.5.6.1, 15.12.1).
Guards require every enclosing type's supertype chain to be fully
resolved and skip names that resolve as a type (static-access receiver),
an in-scope type parameter, a type declared in the file, an enum
constant, or an inaccessible symbol (which reports `J04001` or `J04006`
instead). Only single-segment value names report `J06004`; an unresolved
member on a known receiver reports `J06006`, and an unresolved leading
qualifier reports `J06001`. In a method invocation such as
`missing.g(1, 2)`, a simple receiver that resolves to neither a type nor
a package is a value name (JLS 15.12.1). The simple-name checks report
`J06004` on `missing`, and the erroneous receiver suppresses method
lookup and argument diagnostics. A longer qualifier such as
`missing.field` in `missing.field.g()` follows the segment checks for
`J06001`.

In annotation element values (`AnnotationValueNameCheck` in
`vlie-analysis-annotations-java/src/annotation_values/mod.rs`), names
outside a body resolve through `vlie_resolve::resolve_name_in_class` in
the annotation's scope: the surrounding scope for a class annotation,
the class scope for a member annotation, and the method's parameter
scope for annotations on a method or its parameters. A simple name or
the first segment of a two-segment name that resolves to neither a
variable nor a type fires `J06004` (REQ-5547). An annotation on a local
variable or local class in a method, initializer, lambda, or nested
class inside a body resolves through
`vlie_inference_bodies::resolve_name_in_body` at the declaring
statement, checking its locals and parameters first as javac's `Attr`
does (REQ-6820). For an annotation on a member of a local class, the
statement is outside the class. Lookup first checks fields declared or
inherited by each intervening class, innermost first, then the
statement's scope. A name of three or more segments with no prefix
naming a variable or type counts as a package-qualified type and reports
`J06001` or `J06007` (REQ-6821). Names inside annotations on a type use
inside a body (where no lowered statement maps the annotation in
`statement_scope`) and qualified names whose leading segment is a local
variable or method parameter are skipped rather than guessed.

Values of an annotation whose own type is unresolved are checked in the
same way wherever javac attributes the annotation — on a declaration,
type parameter, or type use outside an `ERROR` recovery node — using
`annotations::attributed_by_javac` (REQ-6843).

### J06005 UnresolvedMethod

- **Severity**: Error
- **javac ref:** `compiler.err.cant.resolve.location.args`,
  `compiler.err.cant.resolve.args`,
  `compiler.err.cant.resolve.args.params`,
  `compiler.err.cant.resolve.location.args.params`
- **Message**:
  `"Cannot find method '{0}'. Check the name, the argument types, or the receiver's type."`,
  where `{0}` is the method name.

In `infer_call` (`vlie-inference-bodies/src/walk/call.rs`), `J06005`
fires when member lookup on the receiver type finds no match and, for
receiverless calls, scope resolution's candidate set is also empty
across every overload phase (REQ-4404). In Java, a call with an explicit
receiver searches only the receiver's type and never falls back to
enclosing scope resolution (JLS 15.12.1): letting a resolved explicit
receiver fall back to the scope tower silently binds unrelated enclosing
or statically imported methods (such as `type.isPrimitive` binding a
statically imported `isPrimitive(JCTree)`), which corrupts hover,
go-to-definition, and result type and turns `J06005` into misattributed
diagnostics like `J11001` (by contrast, Kotlin keeps the scope-tower
fallback on explicit receivers because extension callables live outside
the receiver type). Because explicit Java receivers never fall back to
the scope tower, receiver member lookup must cover every receiver shape
with implicit or compound members before emitting `J06005` — array
`Object` members and covariant `clone` (JLS 10.7), unbounded type
parameters' implicit `Object` bound, every arm of multi-bound type
parameters (`F extends Enum<F> & ConfigFeature`) and transitive
type-variable bounds, captured type variables' upper bounds plus
`Object`, and all intersection components; regressing any of these
shapes directly produces `J06005` false positives.

For a Kotlin internal member with a known module name, Java lookup reads
its JVM name from the declaration projection (SPC-0700). The unsuffixed
source name fails lookup and the module-suffixed name resolves. When no
module name is known, the unsuffixed projected name resolves.

A Java call whose receiver type is `TypeKind::Error` is silent
(REQ-4407): an unknown receiver cannot establish whether the method
exists, so reporting `J06005` would cascade off the receiver's
root-cause diagnostic (`J06001`, `J06003`, `J06004`, `J06006`, or
`J06007`), and falling back to the scope tower would bind unrelated
same-named enclosing or statically imported methods and misdirect hover,
go-to-definition, result type, and call-application diagnostics (such as
`J11001`). Such a call records no `call_resolutions` entry (hover and
go-to-definition on the method name yield nothing), skips Lombok
`@ExtensionMethod` `BeforeBase` lookup, and types to `TypeKind::Error`,
leaving any genuinely missing method on that receiver unreported until
the receiver's root-cause diagnostic is fixed. This anti-cascade silence
depends on every path that types a receiver as `TypeKind::Error`
emitting a root-cause diagnostic on the receiver; a receiver typed as
`TypeKind::Error` without a diagnostic turns calls on it into silent
misses and breaks the invariant.

Method search covers the receiver type's own methods and those it
inherits (JLS 15.12.2.1). `CallMembers`
(`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`)
gates `lookup_method_in_type` per declaring class (`contributes`) rather
than by membership in `members_over_type_closure`'s deduplicated set,
because the deduplicated set keeps one method per signature and a
shallower interface redeclaration would otherwise hide a deeper
interface's method with a more specific return type; in
`members_over_type_closure_keyed`, a method declared by a subtype
reached deeper in the BFS replaces an overridden method claimed earlier
on a shorter path (JLS 8.4.8, 9.4.1). Neither a class nor a subinterface
inherits an interface's `static` method (JLS 8.4.8, 9.4.1), so
`Square.unit`, `square.unit`, `Polygon.unit`, and a bare `unit` inside
`Square` fire `J06005` when only the superinterface `Shape` declares
`static unit` (REQ-2326). Per-class gating applies only to Java calls
(Kotlin calls ask every class in the chain). A class's simple type name
reads an inherited member type only when the class can access it: an
inaccessible supertype member type (`private` or cross-package
package-private) is not inherited and still hides whatever member type
that supertype would otherwise pass on under the same name (for example,
`LinkedHashMap`'s package-private `Entry` hides `Map.Entry`), leaving
the name to imports or outer scopes (JLS 8.5, REQ-2327).

javac reports `cant.resolve.location.args` for a named receiver or
enclosing class, `cant.resolve.args` in an anonymous class body (which
has no location name), and adds `.params` to either key when the call
supplies explicit type arguments.

### J06006 UnresolvedField

- **Severity**: Error
- **javac ref:** `compiler.err.cant.resolve.location`,
  `compiler.err.cant.resolve.location[variable]`
- **Message**:
  `"Cannot resolve field '{0}' on type '{1}'. Check the spelling or the receiver's type."`,
  where `{0}` is the field name and `{1}` is the receiver type.

In `infer_field_access` (`vlie-inference-bodies/src/walk/resolve.rs`),
when the receiver infers to an `Applied` class type and lookup across
the type and its full supertype chain finds no field of that name,
`J06006` fires provided the owner is a source or class-file type whose
supertype chain is fully resolved (`supertypes_fully_resolved`)
(REQ-4405). Even when that guard suppresses reporting, the field access
types as `TypeKind::Error`. It must not fall back to `Object` or the
receiver's own type: `TypeKind::Error` is absorbing, so downstream
checks stay silent and the actual root cause (the unresolved supertype
or missing classpath type) is reported rather than a spurious downstream
type mismatch such as `J08001` naming `Object`. The trade-off is that
real type errors further along an expression reading a held-back field
remain silent while the guard suppresses `J06006`.

A Kotlin binary enum's generated `entries` property has no JVM field and
reports `J06006` when read as one. Java calls its real static
`getEntries()` method when the class file declares that method
(`SPC-0730`).

In an annotation element value (`AnnotationValueNameCheck` in
`vlie-analysis-annotations-java/src/annotation_values/mod.rs`), whether
inside or outside a body, a qualified name whose qualifier resolves to a
type and whose last segment names no field or nested type of that owner
fires `J06006` at the last segment with `reported_at` on the `.` before
it (REQ-5549). Qualified values resolve local and nested type prefixes
using their lexical declaration identities. Methods are excluded from
the value namespace when checking a qualified field name.

### J06007 UnresolvedTypeRef

- **Severity**: Error
- **javac ref:** `compiler.err.cant.resolve.location`,
  `compiler.err.cant.resolve`
- **Message**:
  `"Cannot resolve type '{0}'. Import it, add the dependency, or correct the name."`,
  where `{0}` is the unresolved type name.

`enclosing_class_path` includes the file-derived name of a compact
compilation unit's implicit class from the item tree (JLS 7.3,
`REQ-9749`). Member types are in scope throughout its body, including in
the supertype clauses of sibling member types.

`J06007` is emitted across declaration signatures, annotations,
expressions, and module directives:

- **Declaration signatures and local declarations**
  (`JavaUnresolvedDeclarationTypeCheck` in
  `vlie-analysis-declarations-java/src/resolution.rs`): reports any
  unresolved class type in a field, method, or constructor signature,
  record component, supertype clause (`extends`, `implements`, and
  `permits` where `JavaFeature::SealedClasses.parsed_in` holds for the
  file's release), `throws` clause, type-parameter bound, local
  variable, `catch` clause, enhanced `for` variable, explicit lambda
  parameter, type argument, or an array type standing in a value
  position (`Nope[] + 1`, REQ-6813). The check skips types and their
  arguments when the parser wraps a malformed expression operand in
  `ERROR`, as in `a < b > [0]`. Unqualified names report where javac
  emits `compiler.err.cant.resolve`. For a qualified name `a.b.C` whose
  qualifier has no prefix naming a type in scope (JLS 6.5.5.2), `a.b` is
  read as a package: when that package declares a type of its own,
  exists on the source path, or ends in `java`, `C` reports `J06007`
  with `reported_at` on the `.` before `C` (REQ-5546); otherwise the
  qualifier reports `J06001` (REQ-5544). A qualifier with a prefix
  naming a type is looked up as that type's member types, and a name no
  member type has reports `J06007` as an unresolved name in a body does.
- **Pre-Java 10 `var`** (`resolution.rs`): below release 10, `var` is an
  ordinary type name (JLS 3.9), so a `VAR_TYPE` on a local variable,
  `for` variable, try resource, or lambda parameter reports `J06007` at
  `var` when no type `var` is in scope (REQ-5260, `SPC-1480`).
- **Annotation types**
  (`vlie-analysis-annotations-java/src/annotations/mod.rs`): an
  annotation whose simple type name resolves to no type fires `J06007`
  at the name wherever javac's `Annotate` attributes it — on a
  declaration, a type parameter, or any type use, inside or outside a
  body (REQ-5499). Annotations wrapped in a parser `ERROR` node (such as
  a dangling `@Bar }` or `int x @A = 5`) are not attributed by javac and
  fire nothing.
- **Expression-position type references**
  (`vlie-inference-bodies/src/walk/resolve.rs`): reports an unresolved
  `Named` type reference in a cast, `new`, `instanceof`, or
  class-literal position that resolves to no source or classpath type
  visible to the file's build module (REQ-4406), skipping in-scope type
  parameters and resolved source, nested, local, or classpath types.
- **Module directives** (`vlie-analysis/src/module_graph/services.rs`):
  a type named by `uses` or `provides ... with` that resolves to no type
  reports `J06007` at its last segment (with `reported_at` on the
  preceding `.`) when it is a simple name, a missing member of an
  existing enclosing type, or a missing type of an existing package
  (REQ-5523).

Mixed lambda parameter recovery resolves a bare name as a type in its
lexical scope. A type variable or a local class in scope does not
produce J06007 (REQ-5497).

### J06008 IllegalReferenceToRestrictedType

- **Severity**: Error
- **javac ref:** `compiler.err.illegal.ref.to.restricted.type`
- **Message**:
  `"'{0}' is a restricted identifier, which names no type, so it takes no type arguments. Write the type out."`,
  where `{0}` is the restricted identifier (such as `var`).

Emitted by `JavaUnresolvedDeclarationTypeCheck`
(`vlie-analysis-declarations-java/src/resolution.rs`). From release 10
onward, `var` written with type arguments as a type — in a method or
field signature, parameter, or body — fires `J06008` at the `VAR_TYPE`
node (REQ-5481, JLS 3.9, 14.4). Syntax analysis (`J01087`) leaves such a
`var` alone because javac reports it during attribution rather than
parsing.

### J06009 ClassFileUnreadable

- **Severity**: Error
- **javac ref:** `compiler.err.cant.access` (fragment
  `compiler.misc.bad.class.file.header`)
- **Message**:
  `"Class '{0}' can't be used, because javac can't read its class file: {1}. Rebuild or replace the archive that holds it."`,
  where `{0}` is the class name and `{1}` is the reason javac rejects
  the class file.

`J06009` fires when code references a class whose selected class file
javac rejects as unreadable (REQ-6835). For a multi-release dependency,
the importing compilation's archive view determines which entry the
reader validates (SPC-0740). Other entries in the same JAR have no
effect on that use. Parse failures report `J04005` through the
class-load check (SPC-1100).

- At a single-type import in `vlie-name-resolution/src/import_map.rs`
  (with `reported_at` on the `.` selecting the class name).
- At a class type in a declaration signature or any type position via
  `DeprecatedTypeUseCheck`
  (`vlie-analysis-annotations-java/src/deprecation/mod.rs`).
- At a static qualifier or class creation in a body via inference's use
  post-pass (`vlie-inference-bodies/src/walk/deprecation.rs`).

The class-file reader records why javac rejects the class
(`vlie_def::class_file_unreadable`), covering:

- Invalid `ConstantValue` attributes on `final` fields (`ClassReader`):
  a constant on a field whose descriptor type is a reference type other
  than `String` (`bad.constant.value.type`), a constant of a different
  kind than the field (`bad.constant.value`), or an `int` constant
  outside the range of `boolean`, `byte`, `char`, or `short`
  (`bad.constant.range`); constants on non-`final` or array fields are
  ignored.
- Class files whose version javac rejects (`wrong.version`,
  `REQ-6040, REQ-6042`): class files below version `45.3`, preview class
  files one major version newer than the compiling JDK
  (`(N + 45, 0xFFFF)`), and class files two or more major versions newer
  (`> N + 45`).
- Class files containing malformed modified UTF-8 strings at source
  level 22 or newer (`Feature.WARN_ON_ILLEGAL_UTF8`).

javac reports `cant.access` once per compilation when it first completes
the class, whereas Vlie reports at each import or use site because
completion order depends on compilation phases across files; every
reported site belongs to a compilation javac rejects. Fixtures store
unreadable class files as hexadecimal bytes under `classfiles/`.

### J06010 SourceFileWithoutClass

- **Severity**: Error
- **javac ref:** `compiler.err.cant.access` (fragment
  `compiler.misc.bad.source.file.header`)
- **Message**:
  `"Class '{0}' is read from '{1}' on the source path, which doesn't declare it. Correct the file's package or class name, or move the file to the path its class names."`,
  where `{0}` is the class name and `{1}` is the source-path file name.

Fires when a type name resolves to no compiled or source type, javac
looks it up as `p.C` and locates `p/C.java` on the compilation's source
path, and that file declares no top-level `p.C` (REQ-5624). A qualified
name `p.C` is looked up as written; a simple name `C` is looked up in
the file's own package and then in each type-import-on-demand package.
`JavaUnresolvedDeclarationTypeCheck`
(`vlie-analysis-declarations-java/src/resolution.rs`) reports names in
declaration signatures, and the inference walk
(`vlie-inference-bodies/src/walk/resolve.rs`) reports names in bodies.

Because javac's `JavaCompiler.complete` reads the file and reports
`cant.access` only once, `keep_first_source_path_miss` in
`vlie-analysis/src/composition/javac.rs` retains only the first
occurrence per compilation: a signature occurrence before any body
occurrence within a file (matching `MemberEnter` running before `Attr`),
and only the first file in workspace order that references the class and
remains eligible for full semantic analysis (`SPC-0240`). A static
member access through such a name (`A.foo`) still fires `J06004`. A
source-path directory containing any `.java` file counts as an existing
package, so a qualified name `p.Nope` there reports `J06007`.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                       | What the fixture shows                                                                                                                                                                                                                                                                                                                                                         |
| -------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `J06003` | `release-on-demand-type`                                        | near miss: Only types available in the compilation's JDK API participate in on-demand import ambiguity.                                                                                                                                                                                                                                                                        |
| `J06005` | `kotlin-jvm-projection`                                         | near miss: Java calls Kotlin source through its projected facade methods, property accessors, overloads, and companion declarations.                                                                                                                                                                                                                                           |
| `J06005` | `kotlin-internal-module-name`                                   | near miss: A Java call uses the Kotlin member or accessor's normalized module-suffixed JVM name.                                                                                                                                                                                                                                                                               |
| `J06005` | `kotlin-internal-overload`                                      | near miss: An internal overload has the module suffix and the public overload retains its name and covariant return type.                                                                                                                                                                                                                                                      |
| `J06005` | `kotlin-internal-unknown-module`                                | near miss: A Kotlin member with no known module name retains its unsuffixed name.                                                                                                                                                                                                                                                                                              |
| `J06005` | `kotlin-value-class`                                            | `new` of a Kotlin value class, with and without its argument: its constructors are synthetic on the JVM                                                                                                                                                                                                                                                                        |
| `J06005` | `enum-super-method`                                             | near miss: In an enum `E`, `super` exposes the instance methods of `Enum<E>`.                                                                                                                                                                                                                                                                                                  |
| `J06006` | `array-switch-length`                                           | near miss: A switch joining unrelated reference arrays retains the array member `length`.                                                                                                                                                                                                                                                                                      |
| `J06001` | `leading-segment-neither-type-nor-package`                      | the first segment of a qualified name is neither a type nor a package                                                                                                                                                                                                                                                                                                          |
| `J06001` | `segment-after-existing-package`                                | a segment after an existing package is neither a type nor a package                                                                                                                                                                                                                                                                                                            |
| `J06001` | `inaccessible-type-through-on-demand-import`                    | the first segment names a package-private type of another package, which an on-demand import doesn't bring in                                                                                                                                                                                                                                                                  |
| `J06001` | `leading-segment-is-a-type`                                     | near miss: the first segment names a type in scope                                                                                                                                                                                                                                                                                                                             |
| `J06001` | `qualifier-chain-through-inaccessible-field`                    | the first segment of a longer qualifier names only a superclass's private field, which javac reads as a missing package (REQ-6880)                                                                                                                                                                                                                                             |
| `J06001` | `service-qualifier-not-a-package`                               | a module's `uses` or `provides ... with` names a type whose qualifier is neither a type nor an existing package, a `provides` without its `with` included                                                                                                                                                                                                                      |
| `J06001` | `service-qualifier-is-a-package`                                | near miss: a module's `uses` and `provides ... with` name types of existing packages and a nested type                                                                                                                                                                                                                                                                         |
| `J06001` | `declaration-names-type-of-missing-package`                     | a field type, a return type, a parameter type and a type argument in a field's type name `nope.pkg.Widget`, `nope.Gadget`, `gone.Part` and `missing.Item`                                                                                                                                                                                                                      |
| `J06007` | `missing-field-type`                                            | A field names an unresolved type. Declaring the type in another source file clears the diagnostic on the unchanged field.                                                                                                                                                                                                                                                      |
| `J06007` | `declaration-names-missing-type-of-existing-package`            | a superclass `java.util.Nope`, a field `p.Absent` of a source package `p`, a parameter `java.lang.Missing` and a `throws java.io.NoSuchProblem`                                                                                                                                                                                                                                |
| `J06007` | `qualified-declaration-types-that-resolve`                      | near miss: `java.util.List<java.lang.String>`, `java.util.Map.Entry`, `p.Outer.Inner`, a member type `p.Sub.Inherited` that `p.Sub` inherits, a qualified bound and `implements java.io.Serializable`                                                                                                                                                                          |
| `J06007` | `type-variable-bound-lacks-member-type`                         | `T.Q` in a field, with `T extends Base` and `Base` declaring no `Q`, where an outer class's member class `T` and, in another fixture, an inherited member class `T` declare `Q`, as the type variable shadows both; `T.Member` as a local's type with `T` unbounded, where `Object` declares no `Member` (javac `cant.resolve.location` in the bound, at the `.`)              |
| `J06001` | `field-inherited-from-an-inner-class-by-an-anonymous-subclass`  | near miss: an anonymous subclass of an inner member class reads the field it inherits, its supertype resolving in the creating class's scope                                                                                                                                                                                                                                   |
| `J06002` | `undefined-break-label`                                         | a `break` names a label no enclosing statement has                                                                                                                                                                                                                                                                                                                             |
| `J06002` | `undefined-continue-label`                                      | a `continue` names a label no enclosing statement has                                                                                                                                                                                                                                                                                                                          |
| `J06002` | `label-outside-class-body`                                      | a jump in an inner class initializer names an outer label                                                                                                                                                                                                                                                                                                                      |
| `J06002` | `label-outside-lambda-body`                                     | a `break` in a lambda body names a label outside the lambda                                                                                                                                                                                                                                                                                                                    |
| `J06002` | `enclosing-label`                                               | near miss: a `break` and a `continue` name an enclosing label                                                                                                                                                                                                                                                                                                                  |
| `J06002` | `after-failed-parse`                                            | `break nowhere;` in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                                                                                                                        |
| `J06003` | `field-from-two-interfaces`                                     | a simple name matches fields of two unrelated superinterfaces                                                                                                                                                                                                                                                                                                                  |
| `J06003` | `unrelated-inherited-fields`                                    | a superclass and an unrelated interface contribute fields at different depths                                                                                                                                                                                                                                                                                                  |
| `J06003` | `qualified-inherited-member-types`                              | `Both.M` refers to two inherited types while `Hides.M` resolves to its own declaration                                                                                                                                                                                                                                                                                         |
| `J06003` | `field-from-three-interfaces`                                   | a simple name matches fields of three unrelated superinterfaces                                                                                                                                                                                                                                                                                                                |
| `J06003` | `one-field-through-a-diamond`                                   | near miss: two superinterfaces inherit one field from a common superinterface                                                                                                                                                                                                                                                                                                  |
| `J06003` | `type-from-two-on-demand-imports`                               | a type name both `import java.util.*;` and `import java.awt.*;` make visible is used                                                                                                                                                                                                                                                                                           |
| `J06003` | `on-demand-type-beside-java-lang`                               | a type name an on-demand import and the implicit `java.lang` both make visible is used                                                                                                                                                                                                                                                                                         |
| `J06003` | `single-type-import-shadows-on-demand`                          | near miss: a single-type import of the name shadows the clashing on-demand types                                                                                                                                                                                                                                                                                               |
| `J06003` | `own-package-type-shadows-on-demand`                            | near miss: a type of the file's own package shadows the clashing on-demand types                                                                                                                                                                                                                                                                                               |
| `J06003` | `inaccessible-member-type-beside-java-lang`                     | near miss: under `import lib.Holder.*;` from another package, a class implements `Runnable` beside `Holder`'s private member interface `Runnable`, which the import doesn't bring in, so the name is `java.lang.Runnable` alone (JLS 6.6.1, 7.5.2)                                                                                                                             |
| `J06003` | `clashing-name-never-used`                                      | near miss: two on-demand imports clash on a name the file never uses                                                                                                                                                                                                                                                                                                           |
| `J06003` | `field-name-bound-by-two-single-static-imports`                 | a field name two single-static imports of different types' fields bind is used                                                                                                                                                                                                                                                                                                 |
| `J06003` | `type-in-class-literal`                                         | `List.class` with `java.util.*` and `java.awt.*` imported                                                                                                                                                                                                                                                                                                                      |
| `J06003` | `type-as-qualifier`                                             | `List.of()` with `java.util.*` and `java.awt.*` imported, beside an unambiguous `Map.of()`                                                                                                                                                                                                                                                                                     |
| `J06007` | `unknown-type-in-class-literal`                                 | `Missing.class` names no type                                                                                                                                                                                                                                                                                                                                                  |
| `J06007` | `member-type-of-local-class-in-class-literal`                   | near miss: `Outer.Sub.class` names a member type of a local class `Outer` (JLS 6.5.5.2)                                                                                                                                                                                                                                                                                        |
| `J06007` | `untyped-lambda-parameter-read-as-a-type`                       | `(int x, y) -> x + y`, whose `y` javac reads as a type                                                                                                                                                                                                                                                                                                                         |
| `J06007` | `unresolved-annotation-type`                                    | `@Missing` on a method, whose name resolves to no type                                                                                                                                                                                                                                                                                                                         |
| `J06007` | `resolved-annotation-type`                                      | near miss: a nested `@interface` and `@Deprecated`                                                                                                                                                                                                                                                                                                                             |
| `J06007` | `unresolved-type-use-annotation`                                | unresolved annotations on a type argument, an array dimension, a supertype, a `throws` type, a cast, a creation, an `instanceof` type and a qualified type's segment (REQ-5499)                                                                                                                                                                                                |
| `J06007` | `unresolved-type-parameter-annotation`                          | unresolved annotations on a class's and a method's type parameter (REQ-5499)                                                                                                                                                                                                                                                                                                   |
| `J06007` | `resolved-type-use-annotation`                                  | near miss: the same places annotated with an imported `TYPE_USE` annotation interface                                                                                                                                                                                                                                                                                          |
| `J06007` | `restricted-type-name-without-a-declaration`                    | `yield make() {}` at release 13, where no type `yield` exists                                                                                                                                                                                                                                                                                                                  |
| `J06004` | `enum-label-of-anonymous-class-member-enum`                     | near miss: `case START ->` on a field of an anonymous class typed by the enum the anonymous class declares, whose name the field's type resolves in the anonymous class's body (JLS 6.3, 14.11.1)                                                                                                                                                                              |
| `J06004` | `untyped-lambda-parameter-use-in-the-body`                      | the `y` of that lambda's body, which no parameter declares                                                                                                                                                                                                                                                                                                                     |
| `J06003` | `member-type-in-own-supertype-clause`                           | near miss: a member class's `extends` names its enclosing interface's `AbstractBase`, which hides the `AbstractBase` that interface inherits; the class's own inherited member types are not in scope there (JLS 6.3, 8.1.4)                                                                                                                                                   |
| `J06007` | `module-import-in-supertype`                                    | near miss: a Java 25 superclass clause names a class from `import module java.base;`                                                                                                                                                                                                                                                                                           |
| `J06007` | `type-from-module-import`                                       | near miss: a cast names a type `import module java.base;` brings in                                                                                                                                                                                                                                                                                                            |
| `J06007` | `module-import-of-package-only-a-test-descriptor-exports`       | under `import module a;` in module `b`, a field names a type of a package only the descriptor of `a`'s test compilation exports (REQ-2856)                                                                                                                                                                                                                                     |
| `J06007` | `module-import-of-own-test-descriptor-export`                   | near miss: a test source of `a` with `import module a;` names a type of the package its own test descriptor exports (REQ-2856)                                                                                                                                                                                                                                                 |
| `J06007` | `on-demand-import-shadows-module-import`                        | near miss: `java.awt.*` shadows `java.base`'s `List`, so the use isn't ambiguous                                                                                                                                                                                                                                                                                               |
| `J06007` | `inherited-member-type`                                         | near miss: a `new` names a member type inherited from a superclass                                                                                                                                                                                                                                                                                                             |
| `J06007` | `member-type-shadows-top-level`                                 | near miss: a member type shadows a top-level type of the same name in the package                                                                                                                                                                                                                                                                                              |
| `J06004` | `outer-instance-of-super-call`                                  | `missing.super()`, a qualified superclass constructor invocation whose outer instance names nothing in scope                                                                                                                                                                                                                                                                   |
| `J06004` | `annotation-value-undeclared-name`                              | `@Mark(MISSING)`, `@Mark(1 + MISSING)` on fields, and `@Anno(name == "fred", ...)`, whose names nothing in scope declares                                                                                                                                                                                                                                                      |
| `J06004` | `annotation-value-undeclared-qualifier`                         | `Missing.TEXT`, and `ElementType.TYPE_USE` with `ElementType` unimported, in annotation values                                                                                                                                                                                                                                                                                 |
| `J06004` | `class-annotation-outside-the-class-scope`                      | `@Mark(OWN)` on a class that declares `OWN`, which the class's own annotation doesn't see                                                                                                                                                                                                                                                                                      |
| `J06004` | `annotation-value-names-in-scope`                               | near miss: an own, an inherited and a class-file-inherited constant, single and on-demand static imports, imported and qualified enum constants, a nested enum's constant, nested and qualified nested constants, a record component's annotation and a local's annotation in a body                                                                                           |
| `J06006` | `annotation-value-missing-member`                               | `Values.UNKNOWN` and `Integer.NO_SUCH_VALUE` in annotation values                                                                                                                                                                                                                                                                                                              |
| `J06004` | `annotation-value-in-body`                                      | undeclared names in the annotations of a local variable, the first statement of a body included, a local class, a `for` variable and a lambda's local; near miss: a constant local, a field, a qualified field, a sum of a local and a field, a local read in an anonymous class's method, and a local class's constant on a field or method, even when it shadows a parameter |
| `J06004` | `annotation-value-of-unresolved-annotation`                     | `ElementType` in `@Target(ElementType.TYPE_USE)` with neither imported, and `UNKNOWN` in `@Missing(value = UNKNOWN, ...)`; near miss: a field and a qualified field in an unresolved annotation's value                                                                                                                                                                        |
| `J06006` | `annotation-value-in-body-missing-member`                       | `Body.NOPE` in a local variable's annotation                                                                                                                                                                                                                                                                                                                                   |
| `J06001` | `annotation-value-missing-package`                              | `no.such.pkg.X` and `nope.Thing.X` in annotation values, on a field and on a local variable                                                                                                                                                                                                                                                                                    |
| `J06007` | `annotation-value-missing-class-of-package`                     | `java.util.MISSING.X` in an annotation value; near miss: `java.lang.Integer.MAX_VALUE`                                                                                                                                                                                                                                                                                         |
| `J06004` | `undeclared-name`                                               | a simple name matches no local, parameter, field or type                                                                                                                                                                                                                                                                                                                       |
| `J06004` | `name-in-scope`                                                 | near miss: the names are a local, a parameter, a field and an inherited field                                                                                                                                                                                                                                                                                                  |
| `J06004` | `local-outside-its-declaring-scope`                             | a local read above its declaration, after the block declaring it closes, and in the `else` of an `if` whose then branch declares it, in a body of many sequential locals (JLS 6.3)                                                                                                                                                                                             |
| `J06004` | `locals-of-sibling-and-nested-scopes`                           | near miss: sibling blocks and sequential `for` loops declare one name at different types, a lambda's local shares a name with a later local, and nested blocks read locals of a long declaration chain, each use binding the declaration whose scope holds it                                                                                                                  |
| `J06004` | `undeclared-name-in-member-class`                               | an inner class's method reads a name nothing in scope declares                                                                                                                                                                                                                                                                                                                 |
| `J06004` | `undeclared-name-in-anonymous-class-field-initializer`          | a field initializer of an anonymous class reads a name nothing in scope declares, javac's `CantResolve` example                                                                                                                                                                                                                                                                |
| `J06004` | `undeclared-name-in-anonymous-class-initializer-block`          | an initializer block of an anonymous class reads a name nothing in scope declares                                                                                                                                                                                                                                                                                              |
| `J06004` | `undeclared-name-in-class-nested-in-an-anonymous-class-method`  | a field initializer of an anonymous class created in a method of another anonymous class reads a name nothing in scope declares                                                                                                                                                                                                                                                |
| `J06004` | `inner-class-bodies-reach-their-scopes`                         | near miss: field initializers, initializer blocks and methods of anonymous and local classes, nested three deep, read their own class's fields, an enclosing anonymous class's fields, captured locals and parameters, and the enclosing class's field (JLS 6.3, 8.1.3)                                                                                                        |
| `J06004` | `member-class-reaches-enclosing-members`                        | near miss: inner, doubly nested, static nested and interface-nested classes use their enclosing classes' fields and methods, inherited ones included                                                                                                                                                                                                                           |
| `J06004` | `enum-case-label-beside-same-named-field`                       | near miss: an enum `case` label shares its name with a static field                                                                                                                                                                                                                                                                                                            |
| `J06004` | `local-enum-constant`                                           | near miss: a method reads `Local.ONE` from a local enum and switches on it with `case ONE` (JLS 6.4.1, 14.11.1)                                                                                                                                                                                                                                                                |
| `J06004` | `pattern-in-else-of-positive-test`                              | the `else` of `if (o instanceof String s)` reads `s` (JLS 6.3.2.2)                                                                                                                                                                                                                                                                                                             |
| `J06004` | `pattern-after-if-completing-normally`                          | `s` is read after an `if` whose branch that would introduce it can complete normally (JLS 6.3.2.2, 14.22)                                                                                                                                                                                                                                                                      |
| `J06004` | `pattern-in-operand-of-wrong-polarity`                          | `s` is read in an operand of a conditional-and, a conditional-or, `!` or `?:`, or after a conditional, that its test doesn't introduce it into (JLS 6.3.1)                                                                                                                                                                                                                     |
| `J06004` | `pattern-after-loop-with-break`                                 | `s` is read after a `while`, `do` or `for`, labeled or not, with a reachable `break` to it (JLS 6.3.2.3 to 6.3.2.5)                                                                                                                                                                                                                                                            |
| `J06004` | `pattern-outside-rest-of-block`                                 | `s` is read before its test, after the block holding the test, after an enclosing statement, in a `do` body before its condition, or in the switch group its group falls into                                                                                                                                                                                                  |
| `J06004` | `pattern-after-compound-statement-completing-normally`          | the then branch ends in a `try` whose `catch` completes, a `switch` without `default`, or a labeled statement a `break` leaves (JLS 14.22)                                                                                                                                                                                                                                     |
| `J06004` | `pattern-in-scope-of-its-operand`                               | near miss: `s` is read in the operands of a conditional-and, a conditional-or, `!` and `?:` its test introduces it into, and after an `if` on `!(a && b)`                                                                                                                                                                                                                      |
| `J06004` | `pattern-in-scope-of-switch-guard`                              | near miss: a switch rule's body and a guarded colon group read what the guard's `instanceof` binds (JLS 6.3.3)                                                                                                                                                                                                                                                                 |
| `J06004` | `pattern-in-scope-of-if-branches`                               | near miss: the then branch of a positive test and the `else` of a negated one read `s`                                                                                                                                                                                                                                                                                         |
| `J06004` | `pattern-after-abrupt-if`                                       | near miss: `s` is read after an `if` that returns or throws, in a labeled statement, a lambda block and a `case` group (JLS 6.3.2.2)                                                                                                                                                                                                                                           |
| `J06004` | `pattern-after-abrupt-compound-statement`                       | near miss: the then branch ends in a returning `try`, `synchronized` or exhaustive `switch`, or a `while` on a constant `true` (JLS 14.22)                                                                                                                                                                                                                                     |
| `J06004` | `pattern-after-exhaustive-switch`                               | near miss: `str` is read after an `if` or `else` whose abrupt branch ends in an enhanced switch over a sealed interface with qualified enum constant labels, including chained introductions, field shadowing, and lambda or anonymous-class capture (JLS 6.3.2, 14.11.2, 14.22)                                                                                               |
| `J06004` | `pattern-after-completing-switch`                               | `str` is read after an `if` whose branch ends in a legacy enum switch without `default` or an enhanced switch with a completing arm or reachable `break` (JLS 6.3.2, 14.11.2, 14.22)                                                                                                                                                                                           |
| `J06004` | `enum-constant-outside-a-case-label`                            | an arm's body and a statement of a `case` group name a constant of the selector's enum without the enum, which only a label may do                                                                                                                                                                                                                                             |
| `J06004` | `pattern-after-loop-without-break`                              | near miss: `s` is read after loops with no reachable `break` to them, and in a loop body and `for` update                                                                                                                                                                                                                                                                      |
| `J06005` | `interface-static-method-through-subtype`                       | `Square.unit()`, `square.unit()`, `Polygon.unit()` and a bare `unit()` in `Square`, where only the interface `Shape` that `Square` and `Polygon` extend declares the static `unit`; `Shape.unit()` resolves                                                                                                                                                                    |
| `J06005` | `method-missing-on-source-type`                                 | a call's source receiver type has no method of that name                                                                                                                                                                                                                                                                                                                       |
| `J06005` | `private-method-of-a-superclass`                                | `new p.B().m()` from another class, where `B` extends `A` and only `A` declares `m`, privately: a private method is no member of a subclass (JLS 8.4.8), so the call finds no method, as javac's `Symbol.isInheritedIn` decides, and isn't reported for the access                                                                                                             |
| `J06005` | `method-missing-on-jdk-type`                                    | a call's JDK receiver type has no method of that name                                                                                                                                                                                                                                                                                                                          |
| `J06005` | `method-found-on-jdk-type`                                      | near miss: a JDK receiver type declares the methods called                                                                                                                                                                                                                                                                                                                     |
| `J06005` | `signature-polymorphic-call-through-foreign-stub-name`          | near miss: `invokeExact` on a `MethodHandle` local whose type, in a module that depends on another module's methodless source `java.lang.invoke.MethodHandle`, is the platform class                                                                                                                                                                                           |
| `J06005` | `method-found-on-type-parameter-bound`                          | near miss: the receiver is a type parameter whose bound declares the method                                                                                                                                                                                                                                                                                                    |
| `J06005` | `method-missing-on-unconstrained-variable-result`               | `make().foo()` on `<X> X make()`, whose `X` nothing bounds and so resolves to `Object` (JLS 18.4)                                                                                                                                                                                                                                                                              |
| `J06005` | `method-missing-on-captured-super-wildcard`                     | `first(l).intValue()` with `l` a `List<? super Integer>`, whose capture bounds `X` only by `Object` (JLS 5.1.10, 18.4)                                                                                                                                                                                                                                                         |
| `J06005` | `method-found-on-captured-extends-wildcard`                     | near miss: `first(l).intValue()` with `l` a `List<? extends Number>` takes the capture's `Number` bound, and `swap(any, 0, 1)` takes a `List<?>` through its capture (JLS 5.1.10)                                                                                                                                                                                              |
| `J06005` | `method-found-through-a-capture-bounded-by-a-type-variable`     | near miss: `found.get(0).getSymbol()` with `found` a `List<? extends T>` and `T extends Mirror`, and with `T extends Mirror & Comparable<T>`, takes the members of the type variable's bounds through the capture's upper bound (JLS 4.4, 5.1.10)                                                                                                                              |
| `J06005` | `method-found-through-local-class-field`                        | near miss: the receiver is a field of a local class                                                                                                                                                                                                                                                                                                                            |
| `J06005` | `local-class-overloads-by-arity`                                | near miss: a local and an anonymous class each declare one method name with one and with two parameters, and a call of each arity finds its own                                                                                                                                                                                                                                |
| `J06005` | `method-on-inherited-static-import-result`                      | near miss: `check(flag).isTrue()`, where `import static a.MoreChecks.check` brings in the inherited `check(boolean)` beside a generic overload of another signature (JLS 7.5.3, 8.4.8), so the strict phase takes it                                                                                                                                                           |
| `J06005` | `method-found-on-record-superclass`                             | near miss: `hashCode()`, `equals(Object)` and `getClass()` on a record find the methods of its superclass `java.lang.Record` (JLS 8.10)                                                                                                                                                                                                                                        |
| `J06005` | `member-of-a-class-whose-superclass-is-missing`                 | `tester.run()` and `tester.getClass()` on a class whose superclass doesn't resolve, which javac reports at each call                                                                                                                                                                                                                                                           |
| `J06005` | `bounded-type-parameter-of-an-anonymous-class-method`           | near miss: `set.addAll(...)` on `S extends Set<E>`, a type parameter of a method of an anonymous class, finds the bound's method                                                                                                                                                                                                                                               |
| `J06005` | `qualified-anonymous-creation`                                  | near miss: `new From<Integer>().new To<String>() {}.type()` and `red.new Yellow<Integer>(other) {}` name a member type of the outer instance's type, whose methods the creation has (JLS 15.9.1)                                                                                                                                                                               |
| `J06006` | `missing-field-on-source-type`                                  | a source receiver type has no field of that name                                                                                                                                                                                                                                                                                                                               |
| `J06006` | `missing-field-through-source-supertype`                        | neither a source receiver type nor its source supertype has the field                                                                                                                                                                                                                                                                                                          |
| `J06007` | `unknown-type-in-cast`                                          | a cast names a type that doesn't exist                                                                                                                                                                                                                                                                                                                                         |
| `J06007` | `own-member-in-permits`                                         | a sealed interface's `permits` clause names a member type of the interface by its simple name; near miss: it names one through the interface                                                                                                                                                                                                                                   |
| `J06007` | `member-of-shadowed-type-variable`                              | `T.Missing` where `T` is a member type that shadows the class's type variable; near miss: `T.Known`                                                                                                                                                                                                                                                                            |
| `J06007` | `missing-member-type-in-declaration`                            | a field, return and parameter type names a member its qualifier's type and supertypes don't have, reported at the first missing name                                                                                                                                                                                                                                           |
| `J06007` | `unknown-type-in-new`                                           | a `new` expression names a type that doesn't exist                                                                                                                                                                                                                                                                                                                             |
| `J06007` | `unknown-type-in-instanceof`                                    | an `instanceof` names a type that doesn't exist                                                                                                                                                                                                                                                                                                                                |
| `J06007` | `type-parameter-after-comment`                                  | near miss: a class's and a constructor's type parameters with a line comment or a documentation comment before their names, named in an earlier parameter's bound, a field and a parameter; a name's comments are not part of its identifier                                                                                                                                   |
| `J06007` | `known-type-and-type-parameter`                                 | near miss: a cast names a declared type and a type parameter, and a `new` the declared type                                                                                                                                                                                                                                                                                    |
| `J06007` | `qualified-inner-class-creation`                                | near miss: `outer.new Inner()` creates an inner class of an imported type                                                                                                                                                                                                                                                                                                      |
| `J06007` | `local-class-from-inner-class-method`                           | near miss: a method of an anonymous class and one of a local class create a local class the enclosing method declares                                                                                                                                                                                                                                                          |
| `J06007` | `type-in-unrelated-module`                                      | a `new` names a type declared only in a build module the file's module doesn't depend on                                                                                                                                                                                                                                                                                       |
| `J06007` | `type-in-dependency-module`                                     | near miss: a `new` names a type of a build module the file's module depends on                                                                                                                                                                                                                                                                                                 |
| `J06007` | `member-type-of-an-anonymous-class`                             | near miss: a method of an anonymous class, and of a member type of it, creates a member type the anonymous class declares; that member type names a field the anonymous class inherits (JLS 8.1.3, 15.9.5)                                                                                                                                                                     |
| `J06007` | `type-variable-of-enclosing-inner-method-or-local-class`        | near miss: `(T) new Bar()` in a class declared in an anonymous class's generic `getConverter`, and `(This) this` in a field and a method of a local `class B<This extends B<This>>` (REQ-6870)                                                                                                                                                                                 |
| `J06007` | `qualified-member-type-inherited-by-an-anonymous-class`         | near miss: `new Cancelable.ForFuture(f)`, a local of that type and a cast to it in an anonymous class that inherits `Cancelable` from its interface (REQ-6866)                                                                                                                                                                                                                 |
| `J06007` | `missing-member-of-inherited-type-in-anonymous-body`            | `new Cancelable.Missing()` there, a member `Cancelable` doesn't declare (REQ-6866)                                                                                                                                                                                                                                                                                             |
| `J06007` | `member-type-inherited-by-an-anonymous-class`                   | near miss: a method of an anonymous `ForwardingMap` subclass creates `StandardKeySet`, which that class inherits; an anonymous class created there names an inherited member type as its base and inherits one more; and `new Outer().new Inner()` names a local class's member type (JLS 6.4.1, 8.5, 15.9.1)                                                                  |
| `J06007` | `anonymous-member-type-out-of-scope`                            | a method outside the anonymous class names a member type declared only in the anonymous class's body                                                                                                                                                                                                                                                                           |
| `J06007` | `local-class-out-of-scope-in-signature`                         | a local class's method signature names a sibling local class of a block that has ended or one declared later in the block (JLS 6.3)                                                                                                                                                                                                                                            |
| `J06007` | `missing-type-in-local-class-signature`                         | a local class's own type parameter's bound, a field type, a constructor's parameter, and a method's return type, parameter, type argument, bound and `throws` clause name a type that doesn't exist                                                                                                                                                                            |
| `J06007` | `missing-type-in-anonymous-class-signature`                     | an anonymous class's field type and a method's return type, parameter, bound and `throws` clause name a type that doesn't exist                                                                                                                                                                                                                                                |
| `J06007` | `body-class-signature-types-in-scope`                           | near miss: local and anonymous class signatures, in a method, a lambda, a local class's generic method, a constructor and a field initializer, name the member's, the class's, the enclosing methods' and class's type parameters, own, inherited and enclosing member types, an earlier sibling local class, and imported, same-package and `java.lang` types                 |
| `J06007` | `qualified-type-in-body-class-signature`                        | `java.util.Nope`, `Base.Missing`, `Map.Nope`, and `T.Missing`, `G.Missing` and `M.Gone` with the variables bounded by a class that declares no such member, in local and anonymous class signatures (javac's position is the `.`)                                                                                                                                              |
| `J06007` | `qualified-types-in-body-class-signature-resolve`               | near miss: a package's, an imported, an enclosing and an own member type, and member types of type variables' bounds, one through the bound's superclass                                                                                                                                                                                                                       |
| `J06001` | `body-class-signature-names-type-of-missing-package`            | `nope.pkg.Widget` and `gone.Part` in a local and an anonymous class's signature                                                                                                                                                                                                                                                                                                |
| `J06001` | `unresolved-import-qualifies-body-class-signature`              | `X.Y` in a local class's field, where `import nope.X;` names a class that doesn't exist, so `X` reads as a missing package                                                                                                                                                                                                                                                     |
| `J06003` | `inherited-member-types-in-body-class-signature`                | `Inner` in a local class's method, where the class implements two interfaces that each declare a member type `Inner` (JLS 8.5)                                                                                                                                                                                                                                                 |
| `J06003` | `on-demand-imports-in-body-class-signature`                     | `List` in a local class's method, where `java.util.*` and `java.awt.*` both make a `List` visible (JLS 7.5.2)                                                                                                                                                                                                                                                                  |
| `J06010` | `body-class-signature`                                          | a local class's field names a class a source path file without the class answers                                                                                                                                                                                                                                                                                               |
| `J06007` | `member-of-unbounded-type-variable-in-body-class-signature`     | `T.Missing` with `T` unbounded, in a local and an anonymous class's generic method (JLS 4.9)                                                                                                                                                                                                                                                                                   |
| `J06007` | `type-variable-bounded-by-type-variable`                        | `U.Missing` with `U extends T` and `T extends Base`, in a local class's field and generic method and in a named class's field; near miss: `U.Nested`, which `Base` declares                                                                                                                                                                                                    |
| `J06007` | `local-record-component`                                        | a local record's component names a type that doesn't exist; near miss: components naming an imported type and the record's own member type                                                                                                                                                                                                                                     |
| `J06007` | `local-enum-member-signature`                                   | a local enum's field and method after its constants name types that don't exist                                                                                                                                                                                                                                                                                                |
| `J06007` | `own-member-type-in-type-parameter-bound`                       | a local and a named class's type parameter bound names the class's own member type, which isn't in scope in its header (JLS 6.3); near miss: a local class's bound names an earlier sibling local class of the same name                                                                                                                                                       |
| `J06007` | `unknown-supertype-of-body-class`                               | a local class's `extends` and `implements`, a local interface's `extends`, a local class extending a sibling declared after it, and an anonymous class's creation name a type that doesn't exist there                                                                                                                                                                         |
| `J06007` | `known-supertype-of-body-class`                                 | near miss: local classes extend and implement themselves as type arguments, their own type parameters, earlier sibling and member classes, the enclosing method's and class's type parameters and member types and imported types, and anonymous classes extend an earlier local class and a member class                                                                      |
| `J06007` | `qualified-anonymous-creation-signature`                        | `outer.new Inner() {}` names a member type `Inner` declares and one nothing declares; `outer.new Missing() {}` names a member class the outer instance's type doesn't declare                                                                                                                                                                                                  |
| `J06007` | `local-class-out-of-scope-in-sibling-body`                      | a local class's method body names a sibling local class declared later in the block, read where the sibling is declared (JLS 6.3)                                                                                                                                                                                                                                              |
| `J06007` | `local-class-out-of-scope-past-its-switch-group`                | a sibling local class declared in the next switch block statement group, or after the switch, names a local class of an earlier group; near miss: one declared later in the same group (JLS 6.3)                                                                                                                                                                               |
| `J06007` | `local-class-used-before-its-declaration`                       | a method body creates a local class before the statement declaring it in the same block; near miss: a creation after the declaration (JLS 6.3)                                                                                                                                                                                                                                 |
| `J06007` | `unknown-supertype`                                             | a class's `extends`, an interface's `extends` and an enum's `implements` name a type that doesn't exist                                                                                                                                                                                                                                                                        |
| `J06007` | `service-type-missing-from-existing-package`                    | a module's `uses` and `provides ... with` name a type an existing package doesn't hold                                                                                                                                                                                                                                                                                         |
| `J06007` | `service-simple-name-unresolved`                                | a module's `uses` names a simple name no import of the module declaration brings in                                                                                                                                                                                                                                                                                            |
| `J06007` | `service-member-type-missing`                                   | a module's `uses` names a member type its existing enclosing type doesn't declare                                                                                                                                                                                                                                                                                              |
| `J06007` | `service-types-resolve`                                         | near miss: a module's `uses` names an imported type, a nested type and a qualified type, and its `provides ... with` a class of the module                                                                                                                                                                                                                                     |
| `J06007` | `known-supertype`                                               | near miss: a member class extends and implements member types it inherits through its enclosing class, a nested class extends a sibling declared after it and a top-level class declared later, and a generic class extends a classpath class                                                                                                                                  |
| `J06007` | `own-member-type-in-supertype-clause`                           | a class's `implements` names a member type the class itself declares, which is not in scope outside its body                                                                                                                                                                                                                                                                   |
| `J06007` | `supertype-through-own-type-import-on-demand`                   | `import p.A.*;` above `class A extends Missing`: the import brings in only the member types `A` declares, none named `Missing`, so `Missing` is reported once (JLS 7.5.2, 8.1.4)                                                                                                                                                                                               |
| `J06007` | `inaccessible-member-type-by-type-import-on-demand`             | under `import lib.Outer.*;` from another package, classes implement `Outer`'s private and package-private member interfaces, which the import doesn't bring in (JLS 6.6.1, 7.5.2)                                                                                                                                                                                              |
| `J06007` | `inherited-member-type-by-static-import-on-demand`              | near miss: under `import static lib.Sub.*;` a class implements `Listener`, a member interface `Sub` inherits from `Base`, and is returned as a `Base.Listener` (JLS 7.5.4)                                                                                                                                                                                                     |
| `J06007` | `repeated-unresolved-interface`                                 | an `implements` names one missing type twice, reported at each, with no `J13003`                                                                                                                                                                                                                                                                                               |
| `J06007` | `member-type-shadows-unrelated-module`                          | near miss: a member type shares its name with a type of an unrelated build module                                                                                                                                                                                                                                                                                              |
| `J06007` | `var-names-no-type-below-release-10`                            | at release 8 a local, a for-each variable, a basic `for` variable and a resource declared with `var`, no type `var` in scope, each reported at its `var` beside `J27015`                                                                                                                                                                                                       |
| `J06007` | `var-names-a-declared-class-below-release-10`                   | near miss: at release 8 with a class `var` declared, locals initialized with `new var()` and `null`, one with no initializer, a `var[]`, a for-each variable and a resource                                                                                                                                                                                                    |
| `J06007` | `element-of-array-type-as-value`                                | `Nope[] + 1` and `a[] + 1`, an array type standing as a value whose element type names nothing, beside `J01089` and `J08006`; `String[] + 3` reports only those two (REQ-6813)                                                                                                                                                                                                 |
| `J06007` | `erroneous-type-operand`                                        | near miss: `a < b > [0]` reports the missing array bracket without resolving the apparent type argument `b`                                                                                                                                                                                                                                                                    |
| `J06005` | `unresolved-method-in-anonymous-class`                          | an initializer block of an anonymous class calls a method nothing declares, javac's `cant.resolve.args`                                                                                                                                                                                                                                                                        |
| `J06005` | `unresolved-method-with-type-arguments-in-anonymous-class`      | the same with explicit type arguments, javac's `cant.resolve.args.params`                                                                                                                                                                                                                                                                                                      |
| `J06005` | `unresolved-method-with-type-arguments-on-a-type`               | `List.<String>assemble()`, javac's `cant.resolve.location.args.params`                                                                                                                                                                                                                                                                                                         |
| `J06005` | `pattern-binding-selects-overload`                              | near miss: `assertThat(custom.processCount).isZero()` where `custom` is an `instanceof` pattern variable of a member class named by its simple name, in a method and in a lambda typed against the selected method (REQ-5735)                                                                                                                                                  |
| `J06005` | `local-class-type-variable-bound`                               | near miss: a local class's `N extends Number & Comparable<? super N>` inside a lambda, and a local class's `T extends E` of the enclosing class, call their bounds' methods (REQ-5748)                                                                                                                                                                                         |
| `J06005` | `local-class-type-variable-bound-lacks-member`                  | a local class's `N extends Number & Comparable<? super N>` calls `size()`, which neither bound declares (REQ-5748)                                                                                                                                                                                                                                                             |
| `J06005` | `member-of-standalone-switch`                                   | near miss: a `var` initialized by a switch expression over `List<? extends Expr>` and `List<Expr>` results calls `stream()` (REQ-5755)                                                                                                                                                                                                                                         |
| `J06005` | `type-variable-bounded-by-type-variable`                        | near miss: a class's, a method's and an inner class's type variable bounded by `E extends CharSequence` call `length()` (REQ-5749)                                                                                                                                                                                                                                             |
| `J06005` | `qualified-anonymous-class-member-it-does-not-inherit`          | in `outer.new Inner() {}`, a call to a method neither the class nor `Inner` declares; near miss: a call to `Inner`'s method and a read of its field (REQ-5723)                                                                                                                                                                                                                 |
| `J06005` | `lambda-parameter-of-unbounded-wildcard-target`                 | near miss: a lambda cast to and assigned to `Listener<?>` for `Listener<M extends CharSequence>` calls `message.length()`, and one for `Plain<?>` takes an `Object` (REQ-6876)                                                                                                                                                                                                 |
| `J06005` | `lambda-skips-a-primitive-overload`                             | near miss: `oldest(stream -> ...)` beside `oldest(int limit)` takes `oldest(Function<Stream<CacheEntry<K, V>>, T>)` as the lambda's target, so `T` is the lambda's result and `assertThat` of it picks its `Iterable` overload (JLS 15.12.2.1, REQ-5770)                                                                                                                       |
| `J06005` | `inherited-method-gives-its-lambda-a-target`                    | near miss: `loading.invoke(1, (entry, args) -> entry.exists())` through a class that inherits `invoke` takes the inherited method's parameter as the lambda's target, so `T` is `Boolean` and `check` of it picks its `Boolean` overload (JLS 15.12.1, REQ-5776)                                                                                                               |
| `J06005` | `protected-overload-of-another-package`                         | near miss: `extracting(String::length, String::trim).size()` from another package beside a protected two-parameter `extracting`, which is no candidate there (JLS 6.6.2, REQ-6898)                                                                                                                                                                                             |
| `J06005` | `inner-class-method-named-like-a-variable`                      | near miss: methods of anonymous and local classes named like an enclosing field and a captured parameter, whose simple names in expressions read the variables (REQ-5715)                                                                                                                                                                                                      |
| `J06005` | `super-call-through-shadowing-member-type`                      | near miss: `super.setService(service)` in `Defs.Impl extends Base<String>`, whose `Base` is the enclosing class's member type and shadows the package's `Base` (JLS 6.4.1)                                                                                                                                                                                                     |
| `J06005` | `super-call-through-inherited-member-type`                      | near miss: `super.add(segment)` in a member class of `MatchTemplate` whose superclass `Parser` is the member type `MatchTemplate` inherits from `Template`, which shadows the package's `Parser` (JLS 6.4.1, 8.5)                                                                                                                                                              |
| `J06005` | `lombok-accessor-resolves`                                      | near miss: a Lombok getter and setter, as SPC-0331 lists them                                                                                                                                                                                                                                                                                                                  |
| `J06005` | `lombok-host-cross-file`                                        | near miss: a separate source file calls Lombok-generated getters on a top-level class and its nested class (REQ-8491, SPC-0331)                                                                                                                                                                                                                                                |
| `J06005` | `lombok-nested-value-builder-resolves`                          | near miss: a nested `@Value @Builder` class's members (SPC-0331)                                                                                                                                                                                                                                                                                                               |
| `J06005` | `lombok-data-and-constructors-resolve`                          | near miss: `@Data` and the constructor annotations (SPC-0331)                                                                                                                                                                                                                                                                                                                  |
| `J06005` | `lombok-builder-options-resolve`                                | near miss: `@Builder`'s renaming options and `toBuilder` (SPC-0331)                                                                                                                                                                                                                                                                                                            |
| `J06005` | `lombok-no-setter-for-a-final-field`                            | `@Setter` gives a final field no setter (SPC-0331)                                                                                                                                                                                                                                                                                                                             |
| `J06005` | `lombok-annotation-without-its-processor`                       | a Lombok annotation in a compilation that doesn't run Lombok adds nothing (SPC-0331)                                                                                                                                                                                                                                                                                           |
| `J06005` | `lombok-accessors-fluent-chain-prefix-resolve`                  | near miss: `@Accessors`' fluent, chained and prefixed accessors and a lazy getter (SPC-0331)                                                                                                                                                                                                                                                                                   |
| `J06005` | `lombok-tostring-equals-resolve`                                | near miss: `@ToString`, `@EqualsAndHashCode`, `@With` on a record and a `@Tolerate` method (SPC-0331)                                                                                                                                                                                                                                                                          |
| `J06005` | `lombok-singular-constructor-method-and-super-builders-resolve` | near miss: `@Singular` adders, `@Builder` on a constructor and a static method, and `@SuperBuilder` (SPC-0331)                                                                                                                                                                                                                                                                 |
| `J06005` | `lombok-api-v1-method-return-types`                             | near miss: a Java processor plugin using API 1.x generates builders for static methods returning a primitive or void (SPC-0330, SPC-0331)                                                                                                                                                                                                                                      |
| `J06005` | `lombok-loggers-locks-and-field-names-resolve`                  | near miss: logger fields, `@Synchronized`'s lock, `@FieldNameConstants` and `@StandardException` (SPC-0331)                                                                                                                                                                                                                                                                    |
| `J06005` | `lombok-config-changes-names`                                   | near miss: `lombok.config` keys rename accessors, the logger and the builder, and `config.stopBubbling` stops the outer file (SPC-0331)                                                                                                                                                                                                                                        |
| `J06005` | `lombok-val-takes-initializer-type`                             | near miss: a `val` local takes its initializer's type (REQ-1471)                                                                                                                                                                                                                                                                                                               |
| `J06005` | `lombok-extension-method-resolves`                              | near miss: `@ExtensionMethod` resolves an instance call to a static method (REQ-1473)                                                                                                                                                                                                                                                                                          |
| `J06005` | `callback-input-resolved-before-the-callbacks`                  | `cycle(t -> t.trim(), x -> x)` for `<T, U> U cycle(Function<T, U>, Function<U, T>)` and `alone(t -> t.length())`: an input no other callback decides resolves to `Object` first; near miss: `decided(t -> t.intValue(), () -> 1)` waits for the supplier (JLS 18.5.2.2)                                                                                                        |
| `J06005` | `var-local-takes-a-callback-output`                             | near miss: `var response = until(responseRef::get, notNullValue())` for `<T> T until(Callable<T>, Matcher<? super T>)` and an `AtomicReference<Response>` is a `Response`, whose `getStatus()` resolves, because the reference decides `T` (JLS 18.5.2.2; REQ-5822)                                                                                                            |
| `J06005` | `lombok-delegate-method-resolves`                               | near miss: `@Delegate` gives the class its field's methods (REQ-1474)                                                                                                                                                                                                                                                                                                          |
| `J06005` | `lombok-delegate-on-a-record-component-resolves`                | near miss: `@Delegate` on a record component gives the record the component type's methods, and `types` limits them (REQ-1474)                                                                                                                                                                                                                                                 |
| `J06005` | `lombok-static-field-accessors-are-static`                      | near miss: a static field's own `@Getter`, `@Setter` and `@Getter(lazy = true)` give it static accessors, never chained, beside a chained instance setter (SPC-0331)                                                                                                                                                                                                           |
| `J06005` | `qualified-super-constructor-call-with-type-arguments`          | near miss: `outer.super()`, `outer.<String>super()` and `outer.<String>super(value)` invoke the superclass constructor, not a method named `super`                                                                                                                                                                                                                             |
| `J06005` | `lombok-abstract-super-builder-has-no-builder-method`           | `@SuperBuilder` on an abstract class gives it no `builder()` (REQ-1469)                                                                                                                                                                                                                                                                                                        |
| `J06005` | `lombok-field-name-constants-as-enum`                           | near miss: `@FieldNameConstants(asEnum = true)`'s `Fields` is an enum a `switch` covers, with `valueOf`, `values` and `name`, its constants in upper case where `lombok.fieldNameConstants.uppercase` says (REQ-1492)                                                                                                                                                          |
| `J06005` | `lombok-with-by-resolves`                                       | near miss: `@WithBy` gives each field a `withXBy` taking the operator its type asks for (REQ-1469)                                                                                                                                                                                                                                                                             |
| `J06005` | `lombok-helper-methods-resolve`                                 | near miss: a `@Helper` local class's methods resolve unqualified after it, in a nested block, a lambda and an anonymous class, over the enclosing class's own `foo()` (REQ-1494)                                                                                                                                                                                               |
| `J06005` | `lombok-helper-out-of-reach`                                    | a call before the `@Helper` class and one in another method find nothing (REQ-1494)                                                                                                                                                                                                                                                                                            |
| `J06005` | `lombok-delegate-types-and-excludes-limit-the-methods`          | `@Delegate(types = {Adds.class, Sizes.class})` gives no `isEmpty()`, while the class's own body calls `size()` unqualified and `excludes` leaves `add(int, String)` (REQ-1474, REQ-1495)                                                                                                                                                                                       |
| `J06005` | `lombok-config-renames-the-getter`                              | `lombok.accessors.fluent = true` in the package's `lombok.config` names the getter `size()`, so `getSize()` is unresolved (SPC-0331)                                                                                                                                                                                                                                           |
| `J06005` | `lombok-config-import-applies`                                  | `lombok.config`'s `import ../shared/base.config` brings that file's `lombok.accessors.fluent = true`, so `getSize()` is unresolved (REQ-1498)                                                                                                                                                                                                                                  |
| `J06005` | `lombok-extension-method-must-be-public-static`                 | an `@ExtensionMethod` class's package-private static method and its public instance method serve no call (REQ-1499)                                                                                                                                                                                                                                                            |
| `J06006` | `field-missing-from-class-file-type`                            | a field read that an `Object` or `String` class file does not declare, or a Kotlin binary enum's generated `entries` property read as a Java field                                                                                                                                                                                                                             |
| `J06006` | `class-file-fields-and-constants`                               | near miss: `Point.x`, an array's `length`, `Integer.MAX_VALUE`, `String.CASE_INSENSITIVE_ORDER`, `System.out`, a nested enum's constant and `File.separator`                                                                                                                                                                                                                   |
| `J06006` | `receiver-takes-no-target`                                      | near miss: `p.apply(Euler::simplify)._2` initializes an `int` and is returned, its generic call `apply` inferring `U` from the method reference alone, because a field access's receiver is a standalone expression that the enclosing target never reaches (JLS 15.11.1, javac's `Attr.visitSelect` attributing the qualifier with no expected type)                          |
| `J06006` | `missing-local-field`                                           | a missing member or method name qualified by a body-local class in an annotation element value                                                                                                                                                                                                                                                                                 |
| `J06007` | `package-on-source-path`                                        | `p.Nope` where the source path holds `p/A.java`, so package `p` exists and `Nope` is the missing type                                                                                                                                                                                                                                                                          |
| `J06007` | `type-on-a-sibling-compilations-source-path`                    | `p.Only`, which lies on the source path of another compilation of the project alone; a class both paths hold is each compilation's own (REQ-9509)                                                                                                                                                                                                                              |
| `J06007` | `type-on-own-source-path`                                       | near miss: `p.Only` and the class it extends lie on the compilation's own source path, beside a sibling given another (REQ-9509)                                                                                                                                                                                                                                               |
| `J06007` | `type-without-a-platform-library`                               | `String` in a compilation with no platform library (`J33062`)                                                                                                                                                                                                                                                                                                                  |
| `J06007` | `comment-before-type-parameter`                                 | near miss: `</** invalid */E extends CharSequence>` and `</* first */ A, /* second */ B>`, a comment before a type parameter's name, which the parameters' types still name                                                                                                                                                                                                    |
| `J06007` | `missing-type-name`                                             | an unresolved explicit parameter type name inside a mixed-style lambda header                                                                                                                                                                                                                                                                                                  |
| `J06008` | `var-with-type-arguments`                                       | `var<String>` as a return type, a field type, a parameter type and a local's type                                                                                                                                                                                                                                                                                              |
| `J06009` | `constant-on-a-class-typed-field`                               | a static qualifier names a class whose `final Object` field has a `String` constant                                                                                                                                                                                                                                                                                            |
| `J06009` | `constant-of-another-kind-than-the-field`                       | a field's type names a class whose `final int` field has a `String` constant                                                                                                                                                                                                                                                                                                   |
| `J06009` | `int-constant-out-of-the-field-type-range`                      | a static qualifier names a class whose `final byte` field has the constant 200                                                                                                                                                                                                                                                                                                 |
| `J06009` | `a-constant-the-field-type-allows`                              | near miss: a class whose `final int` field has an `int` constant                                                                                                                                                                                                                                                                                                               |
| `J06009` | `a-constant-on-a-field-that-is-not-final`                       | near miss: a class whose `Object` field that isn't `final` has a `String` constant                                                                                                                                                                                                                                                                                             |
| `J06009` | `class-file-two-major-versions-newer`                           | a static call on a class whose class file has major version 73, which javac 27 rejects as `wrong.version`, so the class is kept and each use reports, not `J06007`                                                                                                                                                                                                             |
| `J06009` | `readable-base-class`                                           | a Java 8 compilation imports and uses a Java 7 base class without an unreadable-class diagnostic                                                                                                                                                                                                                                                                               |
| `J06009` | `versioned-entry-above-the-release`                             | a Java 8 compilation imports a class of a multi-release archive whose `META-INF/versions/26` entry has major version 71, and reads its base entry, as `javac --release 8` does                                                                                                                                                                                                 |
| `J06009` | `malformed-string-from-release-22`                              | a static call on a class whose class file holds a string that isn't modified UTF-8, which javac rejects from source level 22 (`Feature.WARN_ON_ILLEGAL_UTF8`)                                                                                                                                                                                                                  |
| `J06010` | `qualified-name-in-declaration`                                 | a field `p.A` whose source path file `p/A.java` declares `package q`                                                                                                                                                                                                                                                                                                           |
| `J06010` | `same-package-simple-name`                                      | a field `A` of a file of package `p`, read from the source path's `p/A.java` of package `q`                                                                                                                                                                                                                                                                                    |
| `J06010` | `declaration-before-body`                                       | the same file creates `new A()` in a method above the field, and javac reports the field                                                                                                                                                                                                                                                                                       |
| `J06010` | `once-per-file`                                                 | the same file names `A` again as a type argument, which javac doesn't report                                                                                                                                                                                                                                                                                                   |
| `J06010` | `on-demand-import-in-body`                                      | `new A()` through `import p.*;`, where the source path's `p/A.java` declares only `B`                                                                                                                                                                                                                                                                                          |
| `J06010` | `once-per-compilation`                                          | near miss in the analyzed file: two files name `p.A`, and javac reports only the first                                                                                                                                                                                                                                                                                         |
| `J06010` | `source-path-file-declares-class`                               | near miss: the source path's `p/A.java` declares `p.A`                                                                                                                                                                                                                                                                                                                         |
| `J06010` | `compiled-file-declares-class`                                  | near miss: a compiled `p/A.java` declares `p.A`, so javac never reads the source path's file                                                                                                                                                                                                                                                                                   |
| `J06010` | `unread-source-path-file`                                       | near miss: a source path file nothing names holds errors, which javac never reports                                                                                                                                                                                                                                                                                            |
| `J06010` | `mixed-compilation-scope`                                       | an earlier file in another compilation scope referencing `p.A` does not suppress `J06010` on a file in a different scope referencing `p.A`                                                                                                                                                                                                                                     |
| `J06005` | `inexact-constructor-reference-infers-class-type-arguments`     | near miss: `collect(LinkedHashMap::new, (map, item) -> map.put(item, item), Map::putAll)`; the reference gives `LinkedHashMap`'s type arguments fresh variables, so `map.put` resolves (JLS 15.13.1, 18.2.1, REQ-5836)                                                                                                                                                         |
| `J06005` | `method-missing-through-raw-local-supertype`                    | `first(c).intValue()` with `<X> X first(A<X>)` and `c` a local `C extends B` naming the generic local `B<T extends Number> extends A<T>` raw; `C` reaches the erased `A`, so the call is unchecked and types `Object` (JLS 4.8, 15.12.2.6, REQ-5868)                                                                                                                           |
| `J06005` | `method-inherited-from-generic-local-class`                     | near miss: `get()` and a generic `pick` called through a local `C extends B<String>` over a generic local `B<T>` return `String` and resolve their members (JLS 8.4.8, 4.5.2, REQ-5868)                                                                                                                                                                                        |
| `J06005` | `field-inherited-from-generic-local-class`                      | near miss: a field of a generic local `B<T>` read through `C extends B<String>` has the type `String` (REQ-5868)                                                                                                                                                                                                                                                               |
| `J06005` | `nested-generic-return-inherited-from-local-class`              | near miss: `List<T>` and a generic `<K> Map<K, T>` returned by a generic local superclass take the subclass's type argument (REQ-5868)                                                                                                                                                                                                                                         |
| `J06005` | `anonymous-subclass-of-generic-local-class`                     | near miss: an anonymous subclass of `B<String>`, for a generic local `B<T>`, calls inherited members typed with `String` (REQ-5868)                                                                                                                                                                                                                                            |
| `J06005` | `local-class-over-enclosing-method-type-variable`               | near miss: a local class over the enclosing method's own type variable keeps that variable, which no substitution of the local class's parameters replaces (REQ-5868)                                                                                                                                                                                                          |
| `J06005` | `lambda-in-nested-call-at-variable-arity-position`              | near miss: `check(s, prop(it -> true), prop(it -> it.count() == 0))` at a variable-arity position, and `new TreeSet<>(Comparator.comparingLong(o -> o.getValue()...))`; `it` and `o` are inferred with the enclosing call (JLS 18.5.2.2, REQ-5830)                                                                                                                             |
| `J06005` | `lambda-body-of-the-most-specific-inherited-method`             | `b.build(s -> s.nope())` through an interface inheriting two abstract `build`s of one signature: the call selects the one with the most specific return type once and attributes the lambda once, so the missing `nope` is reported (JLS 15.12.2.5)                                                                                                                            |
| `J06005` | `var-of-a-recursive-capture`                                    | `builder.missing()` and `builder.self().missing()` on `var builder = builder().self()`, where `builder()` is a `Builder<?>` and `T extends Builder<T>`: the variable is a `Builder<?>`, so `builder.self().done()` finds its method (JLS 4.10.5)                                                                                                                               |
| `J06005` | `missing-method-on-inferred-field-type`                         | a missing method on an element of a list a Kotlin field of inferred type yields                                                                                                                                                                                                                                                                                                |
| `J06005` | `missing-method-on-facade-field`                                | a missing method on an element of a top-level `@JvmField` of inferred type                                                                                                                                                                                                                                                                                                     |
| `J06005` | `missing-method-on-constant`                                    | a missing method on a `const val` of inferred type                                                                                                                                                                                                                                                                                                                             |
| `J06005` | `missing-method-on-getter-body-property`                        | a missing method on a property typed by its getter body                                                                                                                                                                                                                                                                                                                        |
| `J06005` | `missing-method-on-inherited-field`                             | a missing method on an element of an inherited Kotlin field of inferred type                                                                                                                                                                                                                                                                                                   |
| `J06005` | `missing-method-on-inherited-generic-field`                     | a missing method on an inherited field typed by the superclass type argument                                                                                                                                                                                                                                                                                                   |
| `J06005` | `erased-field-of-raw-superclass`                                | a method of the type argument called on a field inherited from a raw superclass                                                                                                                                                                                                                                                                                                |

### Shared unresolved-type decision and local/anonymous class signatures (`REQ-6900`, `REQ-5544`)

`vlie_resolve::unresolved_type_name` decides the diagnostic code
uniformly for named and body classes (`J06003` for ambiguous
inherited/on-demand names, `J06010` for missing source-path classes,
`J06007` for missing simple names or types in existing packages, and
`J06001` at the `.` before the last segment for missing package
qualifiers). A class's own type-parameter bounds and `permits` clause
sit in its header where member types are not in scope (JLS §6.3,
§8.1.2). In a declaration, a qualified name whose prefix names a type
reports `J06007` at the first segment that isn't a member type of it,
unless a supertype of that type doesn't resolve.

For Java local and anonymous classes,
`vlie_hir_queries::java_body_class_signatures` extracts all signature
type references (header bounds/`extends`/`implements` and member
signatures/record components) and the inference pass validates them via
`java_body_class_signature` and `supertypes::body_class_signature_name`
in javac's enclosing-scope order (JLS §6.3, §6.4.1, §8.1.4). Qualified
selections off a type variable inspect the variable's bounds (delegating
header self-variable selections to `J09001`). Class instance creation
type references report at the class type range with the `.` position
recorded for qualified names.

## Failure paths

| Code     | Recovery                                                                                                                                                                                                                                                                                               |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `J06001` | the reference types to `TypeKind::Error`; siblings are unaffected                                                                                                                                                                                                                                      |
| `J06002` | the label resolves to `ResolvedName::Error` and the jump is a plain unlabeled CFG edge so flow analysis continues                                                                                                                                                                                      |
| `J06003` | the first candidate in source order is picked for values, and `TypeKind::Error` for ambiguous types, so type-checking proceeds                                                                                                                                                                         |
| `J06004` | the path binds to `ResolvedName::Error` and the node types to `TypeKind::Error`                                                                                                                                                                                                                        |
| `J06005` | the call types to `TypeKind::Error` and records no `call_resolutions` entry on an `Error` receiver (hover and go-to-definition yield nothing on the method name); each argument and the statement keep typing; similarly named receiver methods are recorded for a did-you-mean `quickfix` code action |
| `J06006` | the access types to `TypeKind::Error` so a bogus field cannot pose as a real type                                                                                                                                                                                                                      |
| `J06007` | the reference binds to `TypeKind::Error`; an auto-import `quickfix` code action is offered                                                                                                                                                                                                             |
| `J06008` | the restricted type binds to `TypeKind::Error`; the enclosing declaration or body continues checking                                                                                                                                                                                                   |
| `J06009` | the class stays indexed so references bind to `TypeKind::Error` without cascading into `J06007` or missing-member errors                                                                                                                                                                               |
| `J06010` | the reference binds to `TypeKind::Error`, as for `J06007`                                                                                                                                                                                                                                              |
