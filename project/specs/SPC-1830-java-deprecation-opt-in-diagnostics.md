---
id: SPC-1830
artifact: spec
status: live
revised: 2026-12-19
states:
  [
    REQ-5798,
    REQ-6840,
    REQ-6842,
    REQ-6844,
    REQ-5725,
    REQ-5726,
    REQ-5721,
    REQ-9900,
    REQ-5697,
    REQ-5700,
    REQ-5708,
    REQ-5698,
    REQ-5719,
    REQ-9904,
    REQ-5699,
    REQ-5680,
    REQ-5722,
    REQ-9992,
    REQ-9999,
    REQ-5739,
    REQ-6860,
  ]
---

# Java deprecation and opt-in diagnostics (theme 30)

## Status

- **Implemented codes:** 5 (`J30001`–`J30005`) — 4 `Warning` codes
  (`J30001` `removal`, on by default; `J30002` `deprecation`, off by
  default; `J30003` `always`, on by default; `J30004` `restricted`, off
  by default) and 1 `Error` code (`J30005`).
- **Reserved codes:** 0.
- **Emitting crates:**
- `vlie-analysis-annotations-java` (`DeprecatedTypeUseCheck`,
  `DeprecatedAnnotationElementCheck`, `DeprecatedOverrideCheck`, and
  `ProfileImportCheck` in
  `crates/analysis/vlie-analysis-annotations-java/src/deprecation/` for
  `J30001`, `J30002`, `J30003`, and `J30005`).
- `vlie-analysis-hir-java` (`AnonymousConstructorDeprecationCheck` in
  `crates/analysis/vlie-analysis-hir-java/src/java/anonymous_deprecation.rs`
  for `J30001` and `J30002` at the superclass constructor an anonymous
  class's implicit constructor calls).
- `vlie-inference-bodies`
  (`crates/infer/vlie-inference-diagnostics/src/deprecation.rs` for
  `J30001`–`J30005`).

## Scope

Theme `30` holds the Java diagnostics (`J30001`–`J30005`) that mirror
javac 25's warnings and errors for deprecated APIs, internal proprietary
JDK APIs, restricted methods, and compact-profile violations. Advisory
rules for migrating off legacy APIs belong to theme `80`. A `requires`
directive on a deprecated module is `J25040` or `J25041` (`SPC-1460`),
and using a preview API without preview enabled is `J27019`
(`SPC-1480`). The whole-catalog contract is defined in `SPC-1000`.

## Boundary

- **Suppression and mandatory warnings:** Warnings in this theme are
  silenced by code or by javac lint category in `@SuppressWarnings`
  (`SPC-0240`); errors (`J30005`) cannot be silenced (`SPC-0780`). Under
  `-nowarn`, `J30001` and `J30002` still fire because javac reports them
  as mandatory warnings, whereas `J15016` (`dep-ann`) and `J15017`
  (`deprecation`, but not mandatory) are suppressed (REQ-1292).
- **Deprecation sources:** Class files carry deprecation via
  `@Deprecated` (including `forRemoval`) or the class-file `Deprecated`
  attribute, stored in class stubs as `vlie_stubs::Deprecation`. Source
  declarations carry `@Deprecated` / `@java.lang.Deprecated` (with
  literal `forRemoval = true`) in the item tree. A source declaration
  without `@Deprecated` is also deprecated (not for removal) when any
  doc comment in leading trivia before its first token contains a
  `@deprecated` block tag (scanning every leading doc comment, not only
  the last one, matching `Tokens.Token.deprecatedFlag` in
  `JavacParser.modifiersOpt` and `enumeratorDeclaration` and javac's
  `Flags.DEPRECATED`): classes, constructors, methods, annotation
  elements, field declarators, and enum constants record
  `Modifiers::DEPRECATED_BY_DOC` or
  `EnumConstantItem::deprecated_by_doc` on `ItemTree` (REQ-6840).
  Storing these flags on `ItemTree` avoids cross-file Salsa dependencies
  on the declaring file's full CST or source text at each use site. A
  `@deprecated` tag after the first token, in a non-doc comment, inline,
  or as a prefix of a longer word does not mark the declaration, and a
  `@deprecated` doc-comment tag on a Java record component is not
  recorded and stays unreported for `J30002` (javac rejects
  record-component field modifiers with
  `record.cant.declare.field.modifiers`). Doc-comment deprecation
  tracking depends on javac's parser setting `Flags.DEPRECATED` from the
  `@deprecated` doc-comment tag. Both sources are exposed through the
  declaration provider's `deprecation` and `member_deprecation`.
- **Reporting passes:**
- **Type inference post-pass (`vlie-inference-bodies`):** Reports body
  uses — method calls, field accesses, class instance creations (using
  `constructor_resolutions`), static type qualifiers (simple or
  package-qualified), class literals, and restricted method
  calls/references. Local and anonymous class member resolutions carry
  placeholder member indexes and are skipped here. It also reports
  deprecated classes appearing in the inferred type of an unannotated
  variable declaration — a bare or `var` lambda parameter or a `var`
  enhanced-`for` variable — at the name or `var`, including enclosing
  classes of a member class such as `Task` in `Task.Complete`; a local
  `var` with an initializer does not synthesize such a type tree
  (REQ-5708).
- **Semantic checks (`vlie-analysis`):** `DeprecatedTypeUseCheck`
  reports each `CLASS_TYPE` and `ANNOTATION` use outside import and
  package declarations (and class literals in annotation values) at its
  last name, plus each enclosing class selected by a plain-name
  qualifier (`Old` in `Old.Inner` or `@Old.Inner`, REQ-5725), including
  qualifiers of expression-shaped class literals such as
  `Old.Inner.class`. `DeprecatedAnnotationElementCheck` reports `J30001`
  and `J30002` on deprecated annotation elements (at the element name
  for `name = value`, or at `javac_expression_position` of the value
  expression when `value =` is elided, exempting elements of the
  annotation's own outermost class, `REQ-6844`) as well as deprecated
  fields and enum constants named in annotation element values.
  `DeprecatedOverrideCheck` reports deprecated overrides and anonymous
  class bodies (`REQ-5699`, `REQ-5726`), pairing written body methods
  with the same HIR member indexes used by override checks.
  `ProfileImportCheck` reports import qualifiers, below-release-9
  single-type imports, proprietary imports, and out-of-profile imports
  (`REQ-5680`, `REQ-5722`, `REQ-5698`, `REQ-9999`).
- **JLS 9.6.4.6 exemptions:** Uses inside the outermost class declaring
  the deprecated element are exempt for both `J30001` and `J30002`.
  Ordinary deprecation (`J30002`) is also exempt inside an enclosing
  declaration that is itself deprecated (via `@Deprecated` or a
  doc-comment `@deprecated` tag), except that a `@Deprecated` local
  variable or method parameter does not suppress `J30002` (REQ-5798).
- **Import deprecation:** From Java 9 onward, javac suppresses
  deprecation warnings on the imported type itself
  (`JavaFeature::ImportDeprecationElided`), while classes selected in an
  import's qualifier — such as `.Dep` in `import static p.Dep.f;`,
  `import static p.Dep.*;`, or `import p.Dep.Inner;` — are still checked
  by `ProfileImportCheck` as `J30001` or `J30002` (REQ-5680). Below
  release 9, import suppression is absent, so a single-type import's
  entire name is checked again (reporting the imported type and
  reporting any deprecated qualifier class a second time, matching javac
  25 `--release 8`, REQ-5722). Only classes javac knows are deprecated
  during enter are checked on imports: classes read from class files
  (`vlie_salsa::javac_reads_class_file`) and source classes marked
  `deprecated_by_doc`. On imports, javac knows a source class's
  `@Deprecated` annotation only when that class's source file precedes
  the importing file on javac's command line
  (`TypeEnter.attribImportType` runs with completion off while
  `HeaderPhase` reads annotations); because Vlie is independent of build
  file order, those order-dependent source-import warnings are not
  emitted.

## Behaviour

### Kind

Compiler rule. Every diagnostic in this theme mirrors a javac 25 error
or warning: javac errors are fixed at `Error`, and warnings take javac
25's default state and lint category (`SPC-1000`). Diagnostics marking
use of a deprecated declaration carry `DiagnosticTag::Deprecated`
(`SPC-0230`).

### Summary

| Code     | Name                        | Level   | Tag        | Lint category | Default | Stage                                            | javac counterpart                 |
| -------- | --------------------------- | ------- | ---------- | ------------- | ------- | ------------------------------------------------ | --------------------------------- |
| `J30001` | `ForRemovalApiUse`          | Warning | Deprecated | `removal`     | on      | Type inference, Semantic validator, HIR analysis | `has.been.deprecated.for.removal` |
| `J30002` | `DeprecatedApiUse`          | Warning | Deprecated | `deprecation` | off     | Type inference, Semantic validator, HIR analysis | `has.been.deprecated`             |
| `J30003` | `InternalProprietaryApiUse` | Warning | —          | `always`      | on      | Type inference, Semantic validator               | `sun.proprietary`                 |
| `J30004` | `RestrictedMethodUse`       | Warning | —          | `restricted`  | off     | Type inference                                   | `restricted.method`               |
| `J30005` | `NotInProfile`              | Error   | —          | —             | on      | Type inference, Semantic validator               | `not.in.profile`                  |

### J30001 ForRemovalApiUse

A use of a type, constructor, method, field, or annotation element
deprecated with `forRemoval = true`, from a class file or from source,
fires at the name (or at the creation for a constructor), tagged
`Deprecated` (REQ-9900, REQ-9900). Uses inside a deprecated declaration
still fire, matching javac. Level: Warning. Tag: `Deprecated`. Stage:
type inference (`vlie-inference-bodies`), semantic validator
(`vlie-analysis`), and HIR analysis (`vlie-analysis`) for the superclass
constructor an anonymous class calls. Lint: `removal` (on by default).
javac ref: `compiler.warn.has.been.deprecated.for.removal`. Message:
`"'{0}' in '{1}' is deprecated and marked for removal. Move off it before it is removed."`
(with `{0}` as the member or qualified type name and `{1}` as the
declaring type or package).

### J30002 DeprecatedApiUse

The same uses of an element deprecated without `forRemoval = true` fire
unless an enclosing declaration (other than a local variable or
parameter) is deprecated (REQ-9904, REQ-5798). Level: Warning. Tag:
`Deprecated`. Stage: type inference (`vlie-inference-bodies`), semantic
validator (`vlie-analysis`), and HIR analysis (`vlie-analysis`) for the
superclass constructor an anonymous class calls. Lint: `deprecation`
(off by default). javac ref: `compiler.warn.has.been.deprecated`.
Message: `"'{0}' in '{1}' is deprecated. Move to its replacement."`

Both `J30001` and `J30002` also report:

- Explicit constructor invocations (`super(...)` and `this(...)`) at
  their keyword, implicit `super` calls at the constructor body's `{`,
  and default constructors at the `class` keyword.
- Anonymous class creations twice: at `new` and, for the implicitly
  declared constructor, at the class body's `{` (JLS 15.9.5.1).
- Each enclosing class selected in a class type (`Old` in `Old.Inner`,
  reported at `Old` or `.Old`, matching `Attr.visitSelect`, REQ-5725).
- Overriding a deprecated method in a named, local, or anonymous class,
  reported at the overriding method's name (`DeprecatedOverrideCheck`,
  REQ-5699), matching javac's `Check.checkOverride`
  (`isDeprecatedOverrideIgnorable`): always for `forRemoval`, and for
  ordinary deprecation only when the overriding method is not itself
  deprecated by `java.lang.Deprecated` (ignoring shadowed non-platform
  `Deprecated` annotations) or a doc-comment `@deprecated` tag. An
  enum's `finalize` is reported as `J14022` and checked no further.
- Inheriting a superclass method that implements a deprecated abstract
  method of an interface the class names directly (in `implements` or as
  an anonymous class superinterface), reported at the class keyword or
  body `{`, matching `Check.checkImplementations` — for ordinary
  deprecation only when the implementing method and enclosing
  declarations are not deprecated, and never when both methods share an
  outermost class (REQ-5726).

### J30003 InternalProprietaryApiUse

A type position, an expression naming a type (such as the qualifier of
`Providers.getProviderList` or a class literal), or a class selected by
an import (including the imported type, from Java 9 onward as well
because no import suppression reaches javac's `Check.checkSunAPI`) fires
at the type's last name with its selecting `.` when javac marks the
class proprietary (REQ-5698), as decided by
`vlie_def::is_internal_proprietary`:

- At a source level below 9 with no `--release`, the compilation reads
  the runtime image without the module system, and a class is
  proprietary when `ct.properties` in the image's `jdk.compiler` module
  marks its package proprietary (such as `sun.security.jca`). Reading
  `ct.properties` rather than flagging every non-exported JDK package is
  necessary because `ct.properties` marks some non-exported packages
  `hidden` rather than `proprietary`, and javac does not warn on
  `hidden`-only packages. `vlie_stubs::jdk_proprietary_packages` reads
  the compiled `ListResourceBundle`
  `/jdk.compiler/com/sun/tools/javac/resources/ct.class` from
  `lib/modules` once per process per image, parsing `getContents`
  `ldc`/`ldc_w` string pairs for the whitespace-separated `proprietary`
  token; this extractor depends on the JDK keeping `ct.properties` in
  `ct.class` rather than dropping it or moving proprietary marks into
  class files.
- Otherwise, a JDK class is proprietary when its package is exported by
  `jdk.unsupported` (such as `sun.misc.Unsafe`).
- A compilation with `--system` (including a build toolchain platform at
  release 9 or later, REQ-5710) marks no class proprietary because
  javac's `JRTIndex` covers only its own runtime image
  (`ClassFinder.getSupplementaryFlags`, REQ-5698); verified against the
  disruptor corpus project on a Java 21 toolchain.

No hard-coded package list is maintained, and
`sun.Proprietary+Annotation` on a class file outside the JDK is not
checked. Level: Warning. Stage: semantic validator (`vlie-analysis`) for
type positions and imports; type inference (`vlie-inference-bodies`) for
expressions. Lint: `always` (on by default, silenced by no `-Xlint`
option). javac ref: `compiler.warn.sun.proprietary`. Message:
`"'{0}' is internal proprietary API of the Java Development Kit and may be removed in a future release. Move to a supported API."`

### J30004 RestrictedMethodUse

A call or method reference in a body resolving to a method marked
`@jdk.internal.javac.Restricted`
(`jdk/internal/javac/Restricted+Annotation` in `ct.sym`, kept as the
member's `restricted` flag in class stubs) fires at the call's member
selection or at the method reference, matching `Attr.checkId` calling
`Check.checkRestricted` (REQ-9992). Level: Warning. Stage: type
inference (`vlie-inference-bodies`). Lint: `restricted` (off by
default). javac ref: `compiler.warn.restricted.method`. Message:
`"'{0}.{1}' is a restricted method, which can crash the virtual machine or corrupt memory if misused. Grant native access to the module that calls it, and use it with care."`

### J30005 NotInProfile

In a compilation at language level 8 or lower whose javac options
specify `-profile compact1`, `compact2`, or `compact3`, each reference
to a class whose `ct.sym` profile (`jdk.Profile+Annotation`, `1`–`3` for
compact profiles and `4` for the full platform) exceeds the target
profile fires at the class name (`.Frame` for `java.awt.Frame`,
REQ-9999). Profile values are read per class from `ct.sym`'s invisible
`jdk.Profile+Annotation` for release 8 rather than a hard-coded package
table, so profile checking depends on the JDK's `ct.sym` emitting that
annotation. Above language level 8, `-profile` takes no effect
(`compact_profile_of` returns `None`), matching javac rejecting
`-profile` at target 9 and later (`option.not.allowed.with.target`).
Checked sites are all type and body positions above plus every import's
class (single-type imports, static imports, and on-demand class imports,
checked by `ProfileImportCheck`); because javac's `Check.checkProfile`
has no `importSuppression`, imports are always checked regardless of
release. Packages and members carry no profile. Level: Error. Stage:
semantic validator (`vlie-analysis`) and type inference
(`vlie-inference-bodies`). javac ref: `compiler.err.not.in.profile`.
Message:
`"'{0}' is not in profile '{1}', which this compilation is limited to. Use a class of that profile, or compile for a larger one."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                 | What the fixture shows                                                                                                                                                                                                                                                                                                                                                                                                                       |
| -------- | --------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J30001` | `interface-finalize-overrides-nothing`                    | near miss: an interface's `void finalize`, and a subinterface's `@Override` of it, override no method of `Object`, whose protected `finalize` is no member of an interface (JLS 9.2)                                                                                                                                                                                                                                                         |
| `J30001` | `lint-none-turns-the-default-off`                         | near miss: calls of `Thread.stop` and `Runtime.runFinalization` in a compilation with `-Xlint:none`, which turns the default `removal` category off (REQ-1289)                                                                                                                                                                                                                                                                               |
| `J30001` | `named-after-lint-none`                                   | a call of `Thread.stop` with `-Xlint:none -Xlint:removal`, where naming the category turns it back on (REQ-1289)                                                                                                                                                                                                                                                                                                                             |
| `J30001` | `call-of-member-for-removal`                              | calls of `Thread.stop` and `Runtime.runFinalization`, one inside a `@Deprecated` method                                                                                                                                                                                                                                                                                                                                                      |
| `J30001` | `suppressed-or-not-for-removal`                           | near miss: the same call under `@SuppressWarnings("removal")`, and a call of `Thread.interrupt`, which isn't for removal                                                                                                                                                                                                                                                                                                                     |
| `J30001` | `method-reference-to-member-for-removal`                  | a bound method reference to a method for removal, as an argument of an overloaded generic method and as a variable's initializer, and a constructor reference to a constructor for removal, each reported at the reference; near miss: the same constructor reference inside its own class                                                                                                                                                   |
| `J30001` | `after-a-noinspection-comment`                            | a class for removal as a local variable's type and a static qualifier, a getter for removal at the end of a call chain and a cast to a class for removal, each on the line after `// noinspection removal`, which javac doesn't read, so the category name silences nothing (REQ-1268)                                                                                                                                                       |
| `J30001` | `use-of-source-declaration-for-removal`                   | a source class for removal as a field type, a type argument and a static qualifier, a constructor and a field, inside a `@Deprecated` method                                                                                                                                                                                                                                                                                                 |
| `J30001` | `use-inside-the-declaring-outermost-class`                | near miss: a method and a nested class for removal used in their own outermost class and a nested class of it                                                                                                                                                                                                                                                                                                                                |
| `J30001` | `lambda-rules-out-non-functional-overload`                | near miss: overloads for removal taking an interface with two abstract methods, which a lambda argument can't meet, beside ones taking a `Consumer` (REQ-5719)                                                                                                                                                                                                                                                                               |
| `J30002` | `use-of-deprecated-member-or-type`                        | with `-Xlint:deprecation`, a deprecated class as a field type, a constructor, a method and a field                                                                                                                                                                                                                                                                                                                                           |
| `J30002` | `annotation-class-literal-qualifier`                      | a class qualifying a class literal in an annotation value is deprecated                                                                                                                                                                                                                                                                                                                                                                      |
| `J30001` | `annotation-class-literal`                                | an annotation class literal names a class marked for removal                                                                                                                                                                                                                                                                                                                                                                                 |
| `J30001` | `annotation-for-removal-use`                              | an annotation use names an annotation interface marked for removal                                                                                                                                                                                                                                                                                                                                                                           |
| `J30002` | `annotation-use-and-local-override`                       | with `-Xlint:deprecation`, deprecated annotation uses and qualifiers, and local class overrides of `@Deprecated` and doc-comment `@deprecated` methods, with shadowed `@Deprecated` near miss                                                                                                                                                                                                                                                |
| `J30002` | `use-inside-a-deprecated-declaration`                     | near miss: a deprecated method called inside a `@Deprecated` method and a `@Deprecated` class                                                                                                                                                                                                                                                                                                                                                |
| `J30002` | `use-inside-a-deprecated-member-body-class`               | near miss: a deprecated method called in the body of a `@Deprecated` enum constant and in an anonymous class of a `@Deprecated` method (REQ-5798)                                                                                                                                                                                                                                                                                            |
| `J30002` | `deprecated-class-in-import-qualifier`                    | with `-Xlint:deprecation`, a class its doc comment's tag deprecates qualifying a static import, a static on-demand import and a nested class's import; a source class only `@Deprecated` marks reports nothing, though javac reports it here because its file comes first (REQ-5680)                                                                                                                                                         |
| `J30002` | `field-hidden-by-an-inaccessible-field`                   | a deprecated field a class inherits, named where the enclosing class declares a field of the name; near miss: the same field hidden from the subclass by its superclass's private field, so the name is the enclosing class's (REQ-6842)                                                                                                                                                                                                     |
| `J30002` | `use-of-a-deprecated-annotation-element`                  | a deprecated annotation element named, given as the elided `value` and as another name; near miss: an element that isn't deprecated and one of an annotation interface of the same outermost class (REQ-6844)                                                                                                                                                                                                                                |
| `J30001` | `use-of-an-annotation-element-for-removal`                | an annotation element for removal named, and given as the elided `value` on a `@Deprecated` method (REQ-6844)                                                                                                                                                                                                                                                                                                                                |
| `J30001` | `class-for-removal-in-import-qualifier`                   | a class deprecated for removal qualifying a static import                                                                                                                                                                                                                                                                                                                                                                                    |
| `J30002` | `deprecated-class-imported-by-name`                       | near miss: a deprecated class and a deprecated nested class imported by name, and a static import from a class that isn't deprecated                                                                                                                                                                                                                                                                                                         |
| `J30002` | `import-of-a-source-class-deprecated-by-its-doc-comment`  | at release 8, an import of a source class of the same compilation whose doc comment before its first token carries `@deprecated`; one deprecated by `@Deprecated` alone, and one whose tagged doc comment follows an annotation, report nothing, though javac reports them here because their files come first (REQ-5722)                                                                                                                    |
| `J30002` | `deprecated-class-imported-below-release-9`               | at release 8, the JDK's deprecated `LineNumberInputStream` and `StringBufferInputStream` imported by name; a class that isn't deprecated and an on-demand import report nothing                                                                                                                                                                                                                                                              |
| `J30002` | `off-by-default`                                          | near miss: the same call with no lint category on                                                                                                                                                                                                                                                                                                                                                                                            |
| `J30002` | `use-of-a-declaration-its-doc-comment-deprecates`         | a class, a nested class, an interface, a constructor, a method whose tag follows text, one with a second doc comment, an annotation element, each declarator of a field, an enum constant and a record accessor deprecated by a doc comment's `@deprecated` alone (REQ-6840)                                                                                                                                                                 |
| `J30002` | `use-of-a-declaration-its-doc-comment-deprecates`         | near miss: a tagged doc comment after an annotation, `@deprecated` in a block or line comment, inline as `{@deprecated}`, as `@deprecatedX` and mid-line                                                                                                                                                                                                                                                                                     |
| `J30002` | `use-inside-a-deprecated-declaration`                     | near miss: a deprecated method used inside a method, a field initializer, a constructor, a nested class and an enum constant body their doc comments deprecate                                                                                                                                                                                                                                                                               |
| `J30001` | `mandatory-under-nowarn`                                  | a call of a method for removal under `-nowarn`, beside a doc comment's `@deprecated` with no annotation, whose `dep-ann` warning `-nowarn` drops (REQ-1292)                                                                                                                                                                                                                                                                                  |
| `J30002` | `explicit-type-arguments-select-another-overload`         | near miss: static, receiver and `this` calls whose explicit type arguments make the deprecated `is(Class<T>)` inapplicable, so `is(T)` is used, one with a `Class<?>` argument and one with a `Class<T>` of the calling class's `T`                                                                                                                                                                                                          |
| `J30002` | `inherited-primitive-overload`                            | near miss: `put`, `get` and `remove` with `long` arguments through an interface that declares deprecated boxed overloads and inherits `long` ones, and through a subinterface of it that declares none, which the strict phase selects among all the methods it has of the name (JLS 15.12.2.1, REQ-5807)                                                                                                                                    |
| `J30002` | `override-of-deprecated-method`                           | with `-Xlint:deprecation`, a class overrides a deprecated superclass method and a deprecated method of an interface it implements                                                                                                                                                                                                                                                                                                            |
| `J30002` | `override-itself-deprecated-or-suppressed`                | near miss: a deprecated override, an override under `@SuppressWarnings("deprecation")`, and one of a method its own outermost class declares                                                                                                                                                                                                                                                                                                 |
| `J30002` | `explicit-constructor-invocation`                         | `super(name, description)` invoking a deprecated constructor; near miss: `super(name)` invoking one that isn't                                                                                                                                                                                                                                                                                                                               |
| `J30002` | `inherited-field-simple-name`                             | inherited deprecated fields read by their simple names, as javac's `Attr.visitIdent` checks them; near miss: an inherited field that isn't deprecated                                                                                                                                                                                                                                                                                        |
| `J30002` | `implicit-super-call`                                     | a constructor with no explicit constructor invocation, whose implicit `super` selects a deprecated constructor, at its body's `{`; near miss: `this` and `super(name)`                                                                                                                                                                                                                                                                       |
| `J30002` | `default-constructor`                                     | a class that declares no constructor, whose default constructor's `super` selects the deprecated constructor, at the class's `class` keyword                                                                                                                                                                                                                                                                                                 |
| `J30002` | `anonymous-class-creation`                                | `new Definition("n", "d") {}` with a deprecated constructor, at `new` and at the class body's `{`                                                                                                                                                                                                                                                                                                                                            |
| `J30002` | `local-class-own-method-receiver`                         | a deprecated method called on what an anonymous and a local class's own method returns, that method named by its simple name                                                                                                                                                                                                                                                                                                                 |
| `J30002` | `anonymous-class-field-argument`                          | near miss: an anonymous class's field, read in an anonymous class created in its method, is passed with its members to a constructor overloaded beside a deprecated one of the same arity, which its types don't select (REQ-5721)                                                                                                                                                                                                           |
| `J30002` | `lambda-argument-of-overloaded-call`                      | a deprecated method called in the body of a lambda passed to a method overloaded as `then(Step...)` and `<T> then(Step2<T>)`; near miss: the overload that isn't deprecated                                                                                                                                                                                                                                                                  |
| `J30002` | `subinterface-overload-beats-deprecated`                  | near miss: a lambda and a method reference passed to a deprecated `channelFactory(OldFactory)` and a `channelFactory(NewFactory)` whose interface extends `OldFactory` select the subinterface's overload (REQ-5739)                                                                                                                                                                                                                         |
| `J30002` | `inferred-variable-type`                                  | bare and `var` lambda parameters and `var` enhanced `for` variables whose inferred types name a deprecated class, itself, as a nested type argument, as an array's element type and as the class enclosing a member class, the last as the target of overloads of which one takes a lambda of another arity; near miss: a local `var`, a bare lambda parameter inside a deprecated method and one of a type that isn't deprecated (REQ-5708) |
| `J30002` | `local-class-constructor`                                 | local classes whose default constructor and whose constructor's implicit `super` select a deprecated constructor, one in a lambda body; near miss: an explicit `super(name)`                                                                                                                                                                                                                                                                 |
| `J30002` | `class-qualifying-a-type`                                 | with `-Xlint:deprecation`, a deprecated `Old` qualifying `Old.Inner` as a field, a parameter and a creation's type, and `p.Old.Inner` as a cast's, at `Old` or `.Old` (REQ-5725)                                                                                                                                                                                                                                                             |
| `J30002` | `class-qualifying-a-type-exempt`                          | near miss: `Old.Inner` inside `Old` and in a `@Deprecated` field, and a class that isn't deprecated qualifying its nested class                                                                                                                                                                                                                                                                                                              |
| `J30001` | `override-in-local-or-anonymous-class`                    | `finalize` overridden in an anonymous class in a method and in a field initializer and in a local class (REQ-5699)                                                                                                                                                                                                                                                                                                                           |
| `J30001` | `class-literal-in-annotation-value`                       | `@Typed({Codec.class, Base.class})` on `Codec`, itself deprecated for removal, names the class `Base` deprecated for removal, which `DeprecatedTypeUseCheck` checks as a type use because `Annotate` attributes the value and inference never types it; `Codec.class` is a use inside its own outermost class                                                                                                                                |
| `J30001` | `enum-constant-in-annotation-value`                       | an element value names a deprecated field or enum constant, `@Disabled({Jre.JAVA_14})`, reported from the `.` that selects it; one of the file's outermost class is exempt                                                                                                                                                                                                                                                                   |
| `J30002` | `enum-constant-in-annotation-value`                       | an element value names a deprecated field or enum constant, `@Disabled({Jre.JAVA_14})`, reported from the `.` that selects it; one of the file's outermost class is exempt                                                                                                                                                                                                                                                                   |
| `J30002` | `inherited-implementation-of-deprecated-interface-method` | with `-Xlint:deprecation`, an abstract class and an anonymous class implementing an interface whose deprecated `hashCode` `Object` implements, and a nested class implementing such an interface of its own outermost class (REQ-5726)                                                                                                                                                                                                       |
| `J30002` | `long-literal-product-selects-long-overload`              | near miss: `withRowGroupSize(64L * 1024 * 1024)` and `withScale(1.5 + 2f)` beside deprecated `int` and `float` overloads: two literal operands promote to the wider type (JLS 5.6, REQ-6860)                                                                                                                                                                                                                                                 |
| `J30002` | `inherited-implementation-exempt`                         | near miss: the interface reached through a superclass, a class that declares the method deprecated, and a deprecated class                                                                                                                                                                                                                                                                                                                   |
| `J30002` | `lombok-on-x-annotates-the-member`                        | with `-Xlint:deprecation`, calls of the getter, setter and constructor that `onMethod_` and `onConstructor_` mark `@Deprecated` (REQ-1492)                                                                                                                                                                                                                                                                                                   |
| `J30002` | `inside-deprecated-local-or-parameter`                    | with `-Xlint:deprecation`, a deprecated method called in the initializer of a `@Deprecated` local and in a method with a `@Deprecated` parameter, neither of which suppresses the lint (REQ-5798)                                                                                                                                                                                                                                            |
| `J30003` | `jdk-unsupported-type`                                    | `sun.misc.Unsafe` and `com.sun.nio.file.ExtendedOpenOption` as field types                                                                                                                                                                                                                                                                                                                                                                   |
| `J30003` | `supported-jdk-type`                                      | near miss: `java.util.List` and `com.sun.net.httpserver.HttpServer`, which no `jdk.unsupported` package holds                                                                                                                                                                                                                                                                                                                                |
| `J30003` | `package-proprietary-without-modules`                     | under `source: 8`, `sun.security.jca.ProviderList` and `sun.nio.ch.DirectBuffer` as variable types, packages `ct.properties` marks proprietary                                                                                                                                                                                                                                                                                               |
| `J30003` | `import-selects-proprietary-class`                        | single-type imports of `sun.security.jca` classes under `source: 8`, and of `sun.misc.Unsafe` and a static import of its method                                                                                                                                                                                                                                                                                                              |
| `J30003` | `static-qualifier`                                        | under `source: 8`, `Providers.getProviderList`, whose qualifier names a proprietary class                                                                                                                                                                                                                                                                                                                                                    |
| `J30003` | `package-not-proprietary-without-modules`                 | near miss: under `source: 8`, `com.sun.net.httpserver.HttpServer`, which `ct.properties` marks with a profile alone                                                                                                                                                                                                                                                                                                                          |
| `J30004` | `restricted-method-call`                                  | with `-Xlint:restricted`, calls of `System.loadLibrary`, `MemorySegment.reinterpret` and, in a lambda, `System.load`                                                                                                                                                                                                                                                                                                                         |
| `J30004` | `restricted-method-reference`                             | with `-Xlint:restricted`, `System::load`                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J30004` | `unrestricted-methods`                                    | near miss: `System.getProperty`, `MemorySegment.byteSize` and a source method named `load`                                                                                                                                                                                                                                                                                                                                                   |
| `J30004` | `restricted-lint-off-by-default`                          | near miss: `System.loadLibrary` with no lint category on                                                                                                                                                                                                                                                                                                                                                                                     |
| `J30003` | `suppressed-by-eclipse`                                   | `@SuppressWarnings("restriction")` silences `J30003` (`sun.misc.Unsafe`) while leaving unrelated enabled warnings (`J32002`) and wrong case (`Restriction`) visible                                                                                                                                                                                                                                                                          |
| `J30004` | `suppressed-by-eclipse`                                   | `@SuppressWarnings("restriction")` silences `J30004` (`System.loadLibrary`) while leaving unrelated enabled warnings (`J32002`) and wrong case (`Restriction`) visible                                                                                                                                                                                                                                                                       |
| `J30005` | `class-outside-profile`                                   | under `compact1`, `java.awt.Frame` in an import, a class literal, a field type, a type argument, a creation, a local, a static field's qualifier and a static call's qualifier                                                                                                                                                                                                                                                               |
| `J30005` | `class-of-a-larger-compact-profile`                       | under `compact1`, `java.sql.Connection`, of `compact2`, imported and as a field type                                                                                                                                                                                                                                                                                                                                                         |
| `J30005` | `class-of-a-static-or-on-demand-import`                   | under `compact1`, `java.awt.Frame` as a static import's class and an on-demand import's class, with `import java.awt.*` silent                                                                                                                                                                                                                                                                                                               |
| `J30005` | `class-within-profile`                                    | near miss: under `compact2`, `java.sql.Connection`, `java.util.List` and `java.util.ArrayList.class`                                                                                                                                                                                                                                                                                                                                         |
| `J30005` | `compilation-without-profile`                             | near miss: `java.awt.Frame` at release 8 with no `-profile`                                                                                                                                                                                                                                                                                                                                                                                  |

## Failure paths

| Code              | Recovery                                        |
| ----------------- | ----------------------------------------------- |
| `J30001`–`J30004` | report and keep the use's resolution            |
| `J30005`          | report and keep the resolved class for analysis |
